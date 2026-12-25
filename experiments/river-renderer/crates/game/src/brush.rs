//! Pinselanzeige: der Rand des Wirkbereichs als dünne Linie auf der gezeigten Fläche,
//! innen fast frei, damit man die Stelle sieht. Was hinter einem Berg liegt, ist nur
//! angedeutet, und wo Eis kein Werkzeug wirken lässt, ist die Linie eisblau. Wenige feine
//! Linien sagen dazu, was das Werkzeug tut (`mark`), und Farbe zeigt vorab, was Einebnen und
//! Spitzhacke bewegen (`outlook`). Der Hieb der Spitzhacke ist aus der Ferne nur ein paar
//! Pixel groß: Statt des Rands steht dort die Kante, an der er endet, und daneben derselbe
//! Schnitt vergrößert (`profile`). Gezeichnet NACH dem Tonemapping in voller Auflösung, sonst
//! verschmiert das TAA die Linie.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use renderer::timer::GpuTimer;
use renderer::{Camera, Gpu};
use sim::Tool;

use crate::outlook::{self, Cells, Slice, Strike};
use crate::refill::Refill;
use crate::tools::TOOLS;

const LIFT: f32 = 0.05;
const SEGMENTS: usize = 128;

/// Farbe (linear), Kern und Halo je Seite in logischen Pixeln.
#[derive(PartialEq)]
struct Line {
    color: [f32; 4],
    core: f32,
    halo: f32,
}
const RIM: Line = Line { color: [0.85, 0.97, 1.0, 0.8], core: 1.5, halo: 1.0 };
const HIDDEN: Line = Line { color: [0.85, 0.97, 1.0, 0.15], core: 1.5, halo: 0.0 };
/// Zeichen des Werkzeugs im Rand.
const MARK: Line = Line { color: [0.85, 0.97, 1.0, 0.55], core: 1.25, halo: 0.75 };
/// Zeichen, das im Berg liegt.
const BURIED: Line = Line { color: [0.85, 0.97, 1.0, 0.28], core: 1.25, halo: 0.0 };
/// Hier hält Eis das Werkzeug auf (`outlook::ICE`).
const FROZEN: Line = Line { color: [0.42, 0.88, 1.0, 1.0], core: 1.75, halo: 1.0 };
/// Hier endet der Hieb der Spitzhacke.
const EDGE: Line = Line { color: [1.0, 0.36, 0.06, 1.0], core: 1.75, halo: 1.0 };
/// Gelände und Eis im Profil, seine Fläche, sein Fels und sein Rahmen.
const SURFACE: Line = Line { color: [0.85, 0.97, 1.0, 0.95], core: 1.5, halo: 0.0 };
const CAP: Line = Line { core: 4.0, halo: 0.0, ..FROZEN };
const FRAME: Line = Line { color: [0.85, 0.97, 1.0, 0.22], core: 1.0, halo: 0.0 };
const PLATE: [f32; 4] = [0.006, 0.009, 0.013, 0.86];
const ROCK: [f32; 4] = [0.45, 0.55, 0.6, 0.3];
/// Größe des Profils, so weit bleiben der Hieb und das Gelände vom Rahmen weg, und der Abstand
/// vom Rand des Pinsels (logische Pixel).
const PROFILE: Vec2 = Vec2::new(128.0, 80.0);
const INSET: f32 = 12.0;
const TRIM: f32 = 2.0;
const AWAY: f32 = 22.0;
/// Deckkraft des Ausblicks, wo sich am meisten bewegt.
const TINT: f32 = 0.6;
const ARC: Line = Line { color: [0.69, 0.93, 1.0, 1.0], core: 3.0, halo: 1.5 };

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Vertex {
    ndc: [f32; 2],
    across: f32,
    /// Halbe Breite von Kern und Halo; Ausblick: `across` = Höhenänderung, −[`outlook::half`].
    width: [f32; 2],
    color: [f32; 4],
}

pub struct Brush {
    pipeline: wgpu::RenderPipeline,
    vertices: Refill,
}

/// Was der Pinsel gerade täte.
pub struct Preview<'a> {
    /// Wirksames Werkzeug (Platz in [`TOOLS`]).
    pub tool: usize,
    pub strength: f32,
    /// Welteinheiten je Sim-Höhe.
    pub height_scale: f32,
    pub cells: Cells<'a>,
    /// Liegt zwischen diesen Ecken (Bildschirm-Pixel, links oben und rechts unten) Oberfläche?
    pub taken: &'a dyn Fn(Vec2, Vec2) -> bool,
    /// Punkt der gezeigten Fläche unter dem Zeiger.
    pub center: Vec3,
    /// Wirksamer Radius.
    pub radius: f32,
    /// Darauf zieht „Einebnen" (Welt-Y).
    pub level: f32,
}

type Stroke = (Vec3, Vec3, &'static Line);

impl Brush {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Brush {
        let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("brush"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("brush"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Float32x2, 3 => Float32x4],
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Brush { pipeline, vertices: Refill::new("brush", wgpu::BufferUsages::VERTEX) }
    }

    /// `scale` = Bildschirm-Pixel je logischem Pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        camera: &Camera,
        size: [u32; 2],
        scale: f32,
        ground: &Ground,
        look: &Preview,
        timer: Option<&GpuTimer>,
    ) {
        self.submit(gpu, view, &vertices(camera, size, scale, ground, look), wgpu::LoadOp::Load, timer);
    }

    /// Ladezustand: dunkle Fläche mit einem umlaufenden Bogen, `t` in Sekunden.
    pub fn loading(&mut self, gpu: &Gpu, view: &wgpu::TextureView, size: [u32; 2], scale: f32, t: f32) {
        let middle = Vec2::new(size[0] as f32, size[1] as f32) * 0.5;
        let at = |k: usize| middle + Vec2::from_angle(t * 3.0 + k as f32 * 0.1) * 28.0 * scale;
        let mut vertices = Vec::new();
        for k in 0..40 {
            band(&mut vertices, at(k), at(k + 1), &ARC, size, scale);
        }
        let dark = wgpu::Color { r: 0.01, g: 0.02, b: 0.03, a: 1.0 };
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Clear(dark), None);
    }

    fn submit(
        &mut self,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        vertices: &[Vertex],
        load: wgpu::LoadOp<wgpu::Color>,
        timer: Option<&GpuTimer>,
    ) {
        if vertices.is_empty() {
            return;
        }
        let buffer = self.vertices.fill(gpu, bytemuck::cast_slice(vertices));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("brush"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                timestamp_writes: timer.and_then(|t| t.pass("Pinselring")),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

/// `brush.wgsl` mit den Farben und Schwellen von hier.
fn shader() -> String {
    let rgb = |c: Vec3| format!("vec3f({:?}, {:?}, {:?})", c.x, c.y, c.z);
    format!(
        "const CUT = {};\nconst FILL = {};\nconst TINT = {TINT:?};\nconst LEAST = {:?};\n{}",
        rgb(outlook::CUT),
        rgb(outlook::FILL),
        outlook::LEAST,
        include_str!("brush.wgsl")
    )
}

/// Alles, was am Pinsel zu zeichnen ist.
pub(crate) fn vertices(camera: &Camera, size: [u32; 2], scale: f32, ground: &Ground, look: &Preview) -> Vec<Vertex> {
    let projector = camera.projector(size);
    let project = |p: Vec3| projector(p).map(|(x, y, _)| Vec2::new(x, y));
    let mut vertices = Vec::new();
    // So groß (Welteinheiten) ist ein logischer Pixel am Pinsel.
    let far = (look.center - camera.position()).dot(camera.forward()).max(0.1);
    let pixel = 2.0 * far * (0.5 * camera.fov_y).tan() / size[1] as f32 * scale;
    let (eye, spec) = (camera.position(), &TOOLS[look.tool]);
    let effect = (look.level, look.strength, look.height_scale);
    let middle = Vec2::new(look.center.x, look.center.z);
    let place = (middle, look.radius);
    let strike = (spec.tool == Tool::Pickaxe)
        .then(|| Strike::new(ground, &look.cells, place, spec, (look.strength, look.height_scale)));
    let aspect = size[0] as f32 / size[1] as f32;
    let net = outlook::net(ground, camera, aspect, place, spec, effect, &look.cells, strike.as_ref());
    let width = [-outlook::half(look.radius), 0.0];
    let tint = |p: &outlook::Point| {
        project(p.at).map(|at| Vertex { ndc: ndc(at, size), across: p.by, width, color: [0.0; 4] })
    };
    let tints: Vec<_> = net.points.iter().map(tint).collect();
    vertices.extend(net.triangles().filter_map(|t| Some([tints[t[0]]?, tints[t[1]]?, tints[t[2]]?])).flatten());
    let right = Vec2::new(-camera.forward().z, camera.forward().x).normalize_or(Vec2::X);
    let mut lines = rim(ground, eye, look);
    if let Some(strike) = &strike {
        lines = cut(ground, eye, strike, lines);
        // Von Nahem auch im Gelände, was das Profil vergrößert.
        if look.radius > 24.0 * pixel {
            lines.extend(floor(ground, eye, strike, (middle, right), look.radius));
        }
    }
    for (a, b, line) in lines.into_iter().chain(mark(ground, look)) {
        if let (Some(a), Some(b)) = (project(a), project(b)) {
            band(&mut vertices, a, b, line, size, scale);
        }
    }
    if let (Some(strike), Some(at)) = (&strike, project(look.center)) {
        let spot = Spot { at, rim: look.radius / pixel * scale, taken: look.taken };
        profile(&mut vertices, &|reach| strike.section(middle, right, reach), look.radius, &spot, size, scale);
    }
    vertices
}

/// Rand des Pinsels auf der Fläche, geschlossen, je Strecke mit ihrer Sichtbarkeit.
fn rim(ground: &Ground, eye: Vec3, look: &Preview) -> Vec<Stroke> {
    let point = |k: usize| {
        let turn = Vec2::from_angle(TAU * k as f32 / SEGMENTS as f32);
        let xz = Vec2::new(look.center.x, look.center.z) + turn * look.radius;
        Vec3::new(xz.x, ground.at(xz) + LIFT, xz.y)
    };
    let raw: Vec<_> = (0..SEGMENTS).map(point).collect();
    // Über fünf Punkte gemittelt: An einer Kante stünde sonst eine Spitze wie ein Pfeil.
    let smooth = |k: usize| {
        let y = (0..5).map(|d| raw[(k + SEGMENTS + d - 2) % SEGMENTS].y).sum::<f32>() / 5.0;
        raw[k % SEGMENTS].with_y(y)
    };
    let points: Vec<_> = (0..=SEGMENTS).map(smooth).collect();
    let line = |p: Vec3| match outlook::open(ground, p, eye, look.cells.cell) {
        false => &HIDDEN,
        true if (look.cells.still)(Vec2::new(p.x, p.z)) => &FROZEN,
        true => &RIM,
    };
    points.windows(2).map(|p| (p[0], p[1], line((p[0] + p[1]) * 0.5))).collect()
}

/// Bei der Spitzhacke steht die Schnittkante für den Rand: Der Hieb endet deutlich davor. Vom Rand
/// bleibt nur, was auf Eis liegt. Zusammen umfahren beide das Eis, das stehen bleibt. Hinterlässt
/// der Hieb nichts, bleibt der Rand.
fn cut(ground: &Ground, eye: Vec3, strike: &Strike, mut rim: Vec<Stroke>) -> Vec<Stroke> {
    let edge = strike.edge();
    if edge.is_empty() {
        return rim;
    }
    rim.retain(|(_, _, line)| **line == FROZEN);
    let on = |xz: Vec2| Vec3::new(xz.x, ground.at(xz) + LIFT, xz.y);
    rim.extend(edge.into_iter().map(|(a, b, ice)| {
        let (a, b) = (on(a), on(b));
        let open = outlook::open(ground, (a + b) * 0.5, eye, strike.cells.cell);
        (
            a,
            b,
            if !open {
                &HIDDEN
            } else if ice {
                &FROZEN
            } else {
                &EDGE
            },
        )
    }));
    rim
}

/// Der Boden der Kerbe, quer zum Blick. Er liegt noch im Gelände: Zu sehen ist er, wo es die Fläche
/// über ihm ist.
fn floor(ground: &Ground, eye: Vec3, strike: &Strike, (middle, right): (Vec2, Vec2), reach: f32) -> Vec<Stroke> {
    let at = |along: f32, y: f32| Vec3::new(middle.x + right.x * along, y, middle.y + right.y * along);
    let stretch = |[a, b]: &[Slice; 2]| {
        let above = at(0.5 * (a.along + b.along), 0.5 * (a.now + b.now) + LIFT);
        let line = if outlook::open(ground, above, eye, strike.cells.cell) { &MARK } else { &HIDDEN };
        (at(a.along, a.after), at(b.along, b.after), line)
    };
    strike.section(middle, right, reach).array_windows().filter(|[a, b]| a.cut() || b.cut()).map(stretch).collect()
}

/// Der Pinsel im Bild (Pixel).
struct Spot<'a> {
    at: Vec2,
    /// Sein Radius.
    rim: f32,
    taken: &'a dyn Fn(Vec2, Vec2) -> bool,
}

impl Spot<'_> {
    /// Mitte des Profils von halber Größe `half`: über dem Pinsel, sonst daneben oder darunter, wo
    /// es ganz im Bild und auf keinem Panel liegt.
    fn plate(&self, half: Vec2, size: Vec2, scale: f32) -> Vec2 {
        let gap = half + self.rim + AWAY * scale;
        let edge = half + 8.0 * scale;
        let free = |m: &Vec2| {
            let inside = m.cmpge(edge).all() && m.cmple(size - edge).all();
            inside && !(self.taken)(*m - edge, *m + edge)
        };
        let near = |p: Vec2| p.max(edge).min((size - edge).max(edge));
        // Am Bildrand rückt es quer zu seiner Richtung herein.
        let ways = [Vec2::NEG_Y, Vec2::X, Vec2::NEG_X, Vec2::Y].map(|way| {
            let at = self.at + way * gap;
            if way.x == 0.0 { at.with_x(near(at).x) } else { at.with_y(near(at).y) }
        });
        ways.into_iter().find(free).unwrap_or(near(ways[0]))
    }
}

/// Der Schnitt quer zum Blick, vergrößert, Höhe und Breite im selben Maßstab: das Gelände nach dem
/// Hieb, darüber farbig, was er wegnimmt, Striche, wo er im Gelände endet, und als blauer Deckel
/// das Eis, das bleibt.
fn profile(
    out: &mut Vec<Vertex>,
    section: &dyn Fn(f32) -> Vec<Slice>,
    radius: f32,
    spot: &Spot,
    size: [u32; 2],
    scale: f32,
) {
    let [half, inner, full] = [0.0, INSET, TRIM].map(|inset| (PROFILE * 0.5 - inset) * scale);
    let middle = spot.plate(half, Vec2::new(size[0] as f32, size[1] as f32), scale);
    // Der Hieb passt ganz hinein, das Gelände daneben läuft über den Rahmen hinaus.
    let core = section(0.75 * radius);
    let low = core.iter().map(|s| s.after).fold(f32::MAX, f32::min);
    let high = core.iter().map(|s| s.now).fold(f32::MIN, f32::max);
    let zoom = (inner.x / (1.2 * radius)).min(2.0 * inner.y / (high - low).max(1e-3));

    let away = middle - spot.at;
    let reach = (half / away.abs().max(Vec2::splat(1e-3))).min_element().min(1.0);
    band(out, spot.at, middle - away * reach, &RIM, size, scale);

    let corners: Vec<Vec2> = (0..24)
        .map(|k| {
            let quarter = (k / 6) as f32;
            let turn = Vec2::from_angle(TAU * 0.25 * (quarter + (k % 6) as f32 / 5.0));
            let at = Vec2::from_angle(TAU * (0.125 + 0.25 * quarter)).signum();
            middle + at * (half - 6.0 * scale) + turn * 6.0 * scale
        })
        .collect();
    for k in 0..corners.len() {
        flat(out, [middle, corners[k], corners[(k + 1) % corners.len()]], PLATE, size);
    }
    for k in 0..corners.len() {
        band(out, corners[k], corners[(k + 1) % corners.len()], &FRAME, size, scale);
    }

    let bottom = middle.y + full.y;
    let x = |s: &Slice| middle.x + s.along * zoom;
    let up = |y: f32| middle.y - (y - 0.5 * (low + high)) * zoom;
    let fit = |y: f32| up(y).clamp(middle.y - full.y, bottom);
    let line = section(full.x / zoom);
    for [a, b] in line.array_windows() {
        let mut quad = |top: [f32; 2], low: [f32; 2], color: [f32; 4]| {
            let [p, q] = [Vec2::new(x(a), top[0]), Vec2::new(x(b), top[1])];
            let [r, s] = [Vec2::new(x(a), low[0]), Vec2::new(x(b), low[1])];
            flat(out, [p, r, s], color, size);
            flat(out, [p, s, q], color, size);
        };
        quad([fit(a.after), fit(b.after)], [bottom; 2], ROCK);
        if a.cut() || b.cut() {
            quad([fit(a.now), fit(b.now)], [fit(a.after), fit(b.after)], outlook::CUT.extend(0.9).to_array());
        }
    }
    for [a, b] in line.array_windows() {
        // Außerhalb des Rahmens liefe die Linie an ihm entlang.
        if [a, b].iter().all(|s| (up(s.after) - middle.y).abs() <= full.y) {
            let ice = a.ice || b.ice;
            // Das Eis liegt auf dem Gelände.
            let lift = if ice { Vec2::new(0.0, 1.5 * scale) } else { Vec2::ZERO };
            let at = |s: &Slice| Vec2::new(x(s), up(s.after)) - lift;
            band(out, at(a), at(b), if ice { &CAP } else { &SURFACE }, size, scale);
        }
        if a.cut() != b.cut() && !a.ice && !b.ice {
            let end = Vec2::new(0.5 * (x(a) + x(b)), fit(0.5 * (a.now + b.now)));
            let tick = Vec2::new(0.0, 9.0 * scale);
            band(out, end - tick, end, &EDGE, size, scale);
        }
    }
}

/// Zeichen je Werkzeug: Anheben und Absenken zeigen ihre Kuppel als zwei gekreuzte Bögen nach
/// oben bzw. unten, Glätten einen zweiten Ring, Einebnen die Zielhöhe als waagerechten Ring mit
/// Stützen, Aufrauen einen gezackten Ring. Was im Berg läge, ist blasser. Die Spitzhacke hat
/// Kante und Profil.
fn mark(ground: &Ground, look: &Preview) -> Vec<Stroke> {
    let (spec, c, r) = (&TOOLS[look.tool], look.center, look.radius);
    // Punkt der Fläche im Abstand `d` (Anteil am Radius) in Richtung `turn` (Umläufe).
    let on = |turn: f32, d: f32| {
        let xz = Vec2::new(c.x, c.z) + Vec2::from_angle(TAU * turn) * r * d;
        Vec3::new(xz.x, ground.at(xz) + LIFT, xz.y)
    };
    let chain = |points: Vec<Vec3>| points.windows(2).map(|p| (p[0], p[1], &MARK)).collect::<Vec<Stroke>>();
    let ring = |at: &dyn Fn(f32) -> Vec3, count: usize| {
        chain((0..=count).map(|k| at((k % count) as f32 / count as f32)).collect())
    };
    // Schnitte durch den Pinsel, die Wirkung ist `height` hoch. Ein breiter Pinsel überdeckt
    // sonst als Kuppel, was er formt.
    let arcs = |height: f32| {
        let arc = |turn: f32| {
            let at = |k: i32| k as f32 / 16.0;
            chain((-16..=16).map(|k| on(turn, at(k)) + Vec3::Y * height * spec.weight(at(k))).collect())
        };
        [arc(0.125), arc(0.375)].concat()
    };
    match spec.tool {
        Tool::Raise => arcs((0.5 * r).min(4.0)),
        Tool::Lower => arcs(-(0.5 * r).min(4.0)),
        Tool::Smooth => ring(&|t| on(t, 0.55), 64),
        Tool::Flatten => {
            let level = |t: f32| on(t, 1.0).with_y(look.level + LIFT);
            let style = |p: Vec3| if ground.at(Vec2::new(p.x, p.z)) > p.y { &BURIED } else { &MARK };
            let posts = (0..12).map(|k| k as f32 / 12.0).map(|t| (on(t, 1.0), level(t), style(level(t))));
            let ring = ring(&level, 64).into_iter().map(|(a, b, _)| (a, b, style(a)));
            ring.chain(posts).collect()
        }
        Tool::Roughen => {
            let tooth = |t: f32| on(t, if (t * 48.0).round() as i32 % 2 == 0 { 0.62 } else { 0.72 });
            ring(&tooth, 48)
        }
        Tool::Pickaxe => Vec::new(),
    }
}

/// Bildschirm-Pixel → Gerätekoordinaten.
fn ndc(at: Vec2, size: [u32; 2]) -> [f32; 2] {
    (at / Vec2::new(size[0] as f32, size[1] as f32) * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0)).into()
}

/// Fläche ohne Rand.
fn flat(out: &mut Vec<Vertex>, corners: [Vec2; 3], color: [f32; 4], size: [u32; 2]) {
    out.extend(corners.map(|at| Vertex { ndc: ndc(at, size), across: 0.0, width: [1.0, 0.0], color }));
}

fn band(out: &mut Vec<Vertex>, a: Vec2, b: Vec2, line: &Line, size: [u32; 2], scale: f32) {
    let width = [line.core * 0.5 * scale, line.halo * scale];
    let half = width[0] + width[1] + 0.5;
    let across = (b - a).normalize_or(Vec2::X).perp() * half;
    let corner = |p: Vec2, side: f32| Vertex {
        ndc: ndc(p + across * side, size),
        across: side * half,
        width,
        color: line.color,
    };
    let [a0, a1, b0, b1] = [corner(a, -1.0), corner(a, 1.0), corner(b, -1.0), corner(b, 1.0)];
    out.extend([a0, a1, b0, b0, a1, b1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: Vec3 = Vec3::new(4.0, 2.0, -3.0);
    const EYE: Vec3 = Vec3::new(0.0, 30.0, 20.0);
    const SIZE: [u32; 2] = [1200, 800];

    fn look(tool: usize, radius: f32, level: f32, still: &dyn Fn(Vec2) -> bool) -> Preview<'_> {
        let cells = Cells { origin: Vec2::ZERO, cell: 0.15, still };
        Preview { tool, strength: 1.0, height_scale: 24.0, cells, taken: &|_, _| false, center: CENTER, radius, level }
    }

    /// Ebene auf Höhe 2 über einem Meer auf 0.
    fn plain() -> Ground {
        let mut ground = Ground::flat(0.0);
        ground.set_heights(&[2.0; 4], 1.0);
        ground
    }

    #[test]
    fn the_rim_rests_on_the_ground() {
        let line = rim(&Ground::flat(2.0), EYE, &look(0, 10.0, 2.0, &|_| false));
        assert_eq!((line.len(), line[0].0), (SEGMENTS, line[SEGMENTS - 1].1));
        for (p, _, style) in line {
            assert!((p.y - 2.0 - LIFT).abs() < 1e-5 && (p.with_y(CENTER.y).distance(CENTER) - 10.0).abs() < 1e-3);
            assert_eq!(style.color, RIM.color, "freie Sicht");
        }
    }

    /// Eis färbt den Rand bei jedem Werkzeug. Bei der Spitzhacke tritt sonst die Schnittkante an
    /// seine Stelle, außer der Hieb hinterlässt nichts.
    #[test]
    fn ice_and_the_cut_have_their_own_edge() {
        let half = |p: Vec2| p.x > CENTER.x + 0.1;
        let count = |lines: &[Stroke], line: &Line| lines.iter().filter(|l| l.2.color == line.color).count();
        let icy = rim(&plain(), EYE, &look(0, 10.0, 2.0, &half));
        assert!((60..=68).contains(&count(&icy, &FROZEN)) && count(&icy, &RIM) + count(&icy, &FROZEN) == SEGMENTS);

        let lines = |ground: &Ground, still: &dyn Fn(Vec2) -> bool| {
            let look = look(5, 0.45, 2.0, still);
            let place = (Vec2::new(CENTER.x, CENTER.z), look.radius);
            let strike = Strike::new(ground, &look.cells, place, &TOOLS[5], (1.0, 24.0));
            let lines = cut(ground, EYE, &strike, rim(ground, EYE, &look));
            [&RIM, &EDGE, &FROZEN].map(|l| count(&lines, l))
        };
        let free = lines(&plain(), &|_| false);
        assert!(free[0] == 0 && free[1] > 20 && free[2] == 0, "{free:?}");
        let mixed = lines(&plain(), &half);
        assert!(mixed[0] == 0 && mixed[1] > 10 && mixed[2] > 30, "{mixed:?}");
        assert_eq!(lines(&plain(), &|_| true), [0, 0, SEGMENTS], "nur Eis");
        assert_eq!(lines(&Ground::flat(2.0), &|_| false), [SEGMENTS, 0, 0], "unter Wasser");
    }

    /// Verdeckt eine Kuppe vor dem Hieb sein eines Ende, ist der Boden der Kerbe nur dort blass, in der
    /// Mitte unter dem Zeiger nicht.
    #[test]
    fn the_floor_of_the_cut_fades_behind_a_peak() {
        let dir = std::env::temp_dir().join(format!("riversim-kuppe-{}", std::process::id()));
        scene::synth::write(&dir, 128).unwrap();
        let scene = scene::Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let (mut ground, w) = (Ground::new(&scene).unwrap(), &scene.manifest.world);
        let place = |k: usize| Vec2::from(w.grid_origin) + Vec2::new((k % w.n) as f32, (k / w.n) as f32) * w.cell;
        // Blick nach −z, die Kuppe steht drei Zellen davor und zwei rechts.
        let middle = place(64 * w.n + 64);
        let peak = middle + Vec2::new(2.0, 3.0) * w.cell;
        let height = |k: usize| 20.0 + (3.0 - 3.0 * place(k).distance(peak) / w.cell).max(0.0);
        ground.set_heights(&(0..w.n * w.n).map(height).collect::<Vec<_>>(), 1.0);
        let cells = Cells { origin: w.grid_origin.into(), cell: w.cell, still: &|_| false };
        let radius = TOOLS[5].radius(10.0, w.cell);
        let strike = Strike::new(&ground, &cells, (middle, radius), &TOOLS[5], (1.0, w.height_scale));
        let eye = Vec3::new(middle.x, 20.0 + 12.0 * w.cell, middle.y + 30.0 * w.cell);
        let lines = floor(&ground, eye, &strike, (middle, Vec2::X), radius);
        assert!(lines.len() > 20 && lines.iter().all(|(a, b, _)| a.y < 20.0 || b.y < 20.0), "{}", lines.len());
        let hidden: Vec<f32> = lines.iter().filter(|l| *l.2 == HIDDEN).map(|l| l.0.x - middle.x).collect();
        assert!(!hidden.is_empty() && hidden.iter().all(|x| *x > 0.5 * w.cell), "{hidden:?}");
        assert!(lines.iter().filter(|l| *l.2 != HIDDEN).all(|l| *l.2 == MARK));
        // Von oben gesehen verdeckt sie nichts.
        let lines = floor(&ground, eye.with_y(400.0), &strike, (middle, Vec2::X), radius);
        assert!(lines.iter().all(|l| *l.2 == MARK));
    }

    /// Das Profil bleibt im Bild und neben den Panels, auch einer schmalen Leiste, und neben dem
    /// Pinsel, solange Platz ist.
    #[test]
    fn the_profile_finds_a_free_place() {
        let (half, size) = (PROFILE * 0.5, Vec2::new(SIZE[0] as f32, SIZE[1] as f32));
        let card = |low: Vec2, _: Vec2| low.x < 290.0 && low.y < 290.0;
        for (x, y) in (0..=24).flat_map(|x| (0..=16).map(move |y| (50.0 * x as f32, 50.0 * y as f32))) {
            let spot = Spot { at: Vec2::new(x, y), rim: 8.0, taken: &card };
            let m = spot.plate(half, size, 1.0);
            assert!((m - half).cmpge(Vec2::ZERO).all() && (m + half).cmple(size).all(), "{x} {y}: {m}");
            if !card(spot.at, spot.at) {
                let clear = (m - spot.at).abs() - half;
                assert!(clear.max_element() > 8.0, "deckt den Pinsel: {x} {y}");
                assert!(!card(m - half, m + half), "unter der Karte: {x} {y}");
            }
        }
        // 38 px hoch, der Pinsel steht darunter.
        let (left, right) = (Vec2::new(290.0, 134.0), Vec2::new(760.0, 172.0));
        let bar = |low: Vec2, high: Vec2| low.cmplt(right).all() && high.cmpgt(left).all();
        for (x, y) in (0..=24).flat_map(|x| (0..60).map(move |y| (50.0 * x as f32, 180.0 + 5.0 * y as f32))) {
            let m = Spot { at: Vec2::new(x, y), rim: 8.0, taken: &bar }.plate(half, size, 1.0);
            assert!(!bar(m - half, m + half), "unter der Leiste: {x} {y}");
        }
        let above = Spot { at: Vec2::new(600.0, 400.0), rim: 8.0, taken: &card }.plate(half, size, 1.0);
        assert!(above.x == 600.0 && above.y < 400.0);
    }

    /// Die Farbe entsteht je Bildpunkt aus der Höhenänderung, mit der Grenze genau bei null: Kaum Bewegtes
    /// bleibt blank, 0,8 (`width`) färbt halb so stark wie `TINT`, das Doppelte zu zwei Dritteln.
    #[test]
    fn the_shader_colours_by_height() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let gpu = Gpu::headless().unwrap();
        let out = renderer::Offscreen::new(&gpu.device, [64, 4]);
        // Links 2 abgetragen, rechts 2 aufgefüllt.
        let at = |[x, y]: [f32; 2]| Vertex { ndc: [x, y], across: 2.0 * x, width: [-0.8, 0.0], color: [0.0; 4] };
        let area = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(at);
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        Brush::new(&gpu, renderer::Offscreen::FORMAT).submit(&gpu, &out.view, &area, clear, None);
        let image = out.read(&gpu);
        let linear = |v: u8| ((v as f32 / 255.0 + 0.055) / 1.055).powf(2.4).max(v as f32 / 255.0 / 12.92);
        let pixel = |x: usize| Vec3::from([0, 1, 2].map(|c| linear(image[4 * x + c])));
        let close = |x: usize, want: Vec3| {
            assert!((pixel(x) - want).abs().max_element() < 0.02, "{x}: {} statt {want}", pixel(x));
        };
        // Pixel 32 bewegt sich um 0,03, 33 um 0,09, 45 um 0,84 und 58 um 1,66; links dasselbe gespiegelt.
        assert_eq!(image[4 * 31..4 * 33], [0, 0, 0, 255, 0, 0, 0, 255], "unter der Schwelle");
        for (x, share) in [(33, 0.06), (45, 0.5), (58, 2.0 / 3.0)] {
            close(63 - x, outlook::CUT * TINT * share);
            close(x, outlook::FILL * TINT * share);
        }
        for k in 0..31 {
            for (x, inner, color) in [(30 - k, 31 - k, outlook::CUT), (33 + k, 32 + k, outlook::FILL)] {
                let much = pixel(x).max_element();
                close(x, color * much);
                assert!(much >= pixel(inner).max_element(), "{x}: {much}");
            }
        }
    }

    /// Alles im Profil liegt in seinem Rahmen, auch an einer Steilwand und beim stärksten Hieb.
    #[test]
    fn the_profile_stays_in_its_frame() {
        let mut wall = Ground::flat(0.0);
        wall.set_heights(&[0.0, 6000.0, 0.0, 6000.0], 1.0);
        for (ground, strength) in [(&plain(), 0.25), (&plain(), 3.0), (&wall, 3.0)] {
            let look = look(5, 0.45, 2.0, &|_| false);
            let at = Vec2::new(CENTER.x, CENTER.z);
            let strike = Strike::new(ground, &look.cells, (at, 0.45), &TOOLS[5], (strength, 24.0));
            let spot = Spot { at: Vec2::new(600.0, 400.0), rim: 8.0, taken: &|_, _| false };
            let mut out = Vec::new();
            profile(&mut out, &|reach| strike.section(at, Vec2::X, reach), 0.45, &spot, SIZE, 1.0);
            let m = spot.plate(PROFILE * 0.5, Vec2::new(1200.0, 800.0), 1.0);
            // Nach dem Stiel (sechs Ecken).
            for v in &out[6..] {
                let p = (Vec2::from(v.ndc) * Vec2::new(0.5, -0.5) + 0.5) * Vec2::new(1200.0, 800.0);
                assert!(((p - m).abs() - PROFILE * 0.5).max_element() < 2.0, "{strength}: {p} um {m}");
            }
            let ends = |line: &Line| out[6..].iter().filter(|v| v.color == line.color).count() / 6;
            assert_eq!(ends(&EDGE), 2, "der Hieb hat zwei Enden");
        }
    }

    /// Jedes Werkzeug sieht anders aus, und seine Zeichen bleiben im Pinsel.
    #[test]
    fn every_tool_has_its_own_mark() {
        let ground = Ground::flat(2.0);
        let lines = |tool: usize, level: f32| mark(&ground, &look(tool, 5.0, level, &|_| false));
        let heights = |tool: usize| {
            let ys: Vec<f32> = lines(tool, 3.5).iter().flat_map(|l| [l.0.y - 2.0, l.1.y - 2.0]).collect();
            (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max))
        };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(near(heights(0), (LIFT, 2.5 + LIFT)), "Anheben zeigt nach oben: {:?}", heights(0));
        assert!(near(heights(1), (LIFT - 2.5, LIFT)), "Absenken zeigt nach unten: {:?}", heights(1));
        assert!(near(heights(3), (LIFT, 1.5 + LIFT)), "Einebnen zeigt die Zielhöhe: {:?}", heights(3));
        for tool in 0..TOOLS.len() {
            for (a, b, _) in lines(tool, 2.0) {
                for p in [a, b] {
                    assert!(p.is_finite() && Vec2::new(p.x - 4.0, p.z + 3.0).length() < 5.001, "{tool}: {p}");
                }
            }
        }
        assert_eq!([2, 4].map(|t| lines(t, 2.0).len()), [64, 48]);
    }
}
