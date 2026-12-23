//! Pinselanzeige: der Rand des Wirkbereichs als dünne Linie auf der gezeigten Fläche,
//! innen fast frei, damit man die Stelle sieht. Was hinter einem Berg liegt, ist nur
//! angedeutet. Wenige feine Linien sagen dazu, was das Werkzeug tut (`mark`), und Farbe
//! zeigt vorab, was Einebnen und Spitzhacke bewegen (`outlook`). Gezeichnet
//! NACH dem Tonemapping in voller Auflösung, sonst verschmiert das TAA die Linie.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use renderer::{Camera, Gpu};
use sim::Tool;

use crate::outlook;
use crate::refill::Refill;
use crate::tools::TOOLS;

const LIFT: f32 = 0.05;
const SEGMENTS: usize = 128;

/// Farbe (linear), Kern und Halo je Seite in logischen Pixeln.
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
/// Deckkraft des Ausblicks, wo sich am meisten bewegt.
const TINT: f32 = 0.6;
const ARC: Line = Line { color: [0.69, 0.93, 1.0, 1.0], core: 3.0, halo: 1.5 };

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    ndc: [f32; 2],
    across: f32,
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
    /// Hier wirkt kein Werkzeug.
    pub still: &'a dyn Fn(Vec2) -> bool,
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
        let module = gpu.device.create_shader_module(wgpu::include_wgsl!("brush.wgsl"));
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
    ) {
        let project = |p: Vec3| camera.project(p, size).map(|(x, y, _)| Vec2::new(x, y));
        let mut vertices = Vec::new();
        // So groß (Welteinheiten) ist ein logischer Pixel am Pinsel.
        let far = (look.center - camera.position()).dot(camera.forward()).max(0.1);
        let pixel = 2.0 * far * (0.5 * camera.fov_y).tan() / size[1] as f32 * scale;
        let effect = (look.level, look.strength, look.height_scale);
        let place = (Vec2::new(look.center.x, look.center.z), look.radius);
        let outlook = outlook::triangles(ground, camera.position(), place, &TOOLS[look.tool], effect, look.still);
        for t in outlook.iter().flatten().filter(|t| t.iter().any(|p| p.cover > 0.0)) {
            tint(&mut vertices, t.map(|p| (project(p.at), p)), size);
        }
        let lines = rim(ground, camera.position(), look.center, look.radius);
        for (a, b, line) in lines.into_iter().chain(mark(ground, look, pixel)) {
            if let (Some(a), Some(b)) = (project(a), project(b)) {
                band(&mut vertices, a, b, line, size, scale);
            }
        }
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Load);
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
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Clear(dark));
    }

    fn submit(&mut self, gpu: &Gpu, view: &wgpu::TextureView, vertices: &[Vertex], load: wgpu::LoadOp<wgpu::Color>) {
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
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

/// Rand des Pinsels auf der Fläche, geschlossen, je Strecke mit ihrer Sichtbarkeit.
fn rim(ground: &Ground, eye: Vec3, center: Vec3, radius: f32) -> Vec<Stroke> {
    let point = |k: usize| {
        let xz = Vec2::new(center.x, center.z) + Vec2::from_angle(TAU * k as f32 / SEGMENTS as f32) * radius;
        Vec3::new(xz.x, ground.at(xz) + LIFT, xz.y)
    };
    let raw: Vec<_> = (0..SEGMENTS).map(point).collect();
    // Über fünf Punkte gemittelt: An einer Kante stünde sonst eine Spitze wie ein Pfeil.
    let smooth = |k: usize| {
        let y = (0..5).map(|d| raw[(k + SEGMENTS + d - 2) % SEGMENTS].y).sum::<f32>() / 5.0;
        raw[k % SEGMENTS].with_y(y)
    };
    let points: Vec<_> = (0..=SEGMENTS).map(smooth).collect();
    let line = |p: Vec3| if outlook::open(ground, p, eye) { &RIM } else { &HIDDEN };
    points.windows(2).map(|p| (p[0], p[1], line((p[0] + p[1]) * 0.5))).collect()
}

/// Zeichen je Werkzeug: Anheben und Absenken zeigen ihre Kuppel als zwei gekreuzte Bögen nach
/// oben bzw. unten, Glätten einen zweiten Ring, Einebnen die Zielhöhe als waagerechten Ring mit
/// Stützen, Aufrauen einen gezackten Ring, die Spitzhacke ihre Kerbe und einen Stiel, damit man
/// sie auch aus der Ferne findet. Was im Berg läge, ist blasser. `pixel` = Welteinheiten je logischem Pixel.
fn mark(ground: &Ground, look: &Preview, pixel: f32) -> Vec<Stroke> {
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
        Tool::Pickaxe => {
            // Die Kerbe so tief, wie sie der Hieb schlägt.
            let deep = |p: Vec3, d: f32| {
                let y = spec.after(p.y, look.level, look.strength, d, look.height_scale).unwrap_or(p.y);
                p.with_y(y.max(ground.sea()))
            };
            let side = |turn: f32| chain((0..=8).map(|k| k as f32 / 8.0).map(|d| deep(on(turn, d), d)).collect());
            let handle = (c + Vec3::Y * LIFT, c + Vec3::Y * (26.0 * pixel).max(2.0 * r), &RIM);
            (0..4).flat_map(|k| side(k as f32 / 4.0)).chain([handle]).collect()
        }
    }
}

/// Farbige Fläche ohne Rand.
fn tint(out: &mut Vec<Vertex>, corners: [(Option<Vec2>, outlook::Point); 3], size: [u32; 2]) {
    let [(Some(a), p), (Some(b), q), (Some(c), r)] = corners else { return };
    let size = Vec2::new(size[0] as f32, size[1] as f32);
    out.extend([(a, p), (b, q), (c, r)].map(|(at, p)| {
        let ndc = at / size * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0);
        let color = if p.by < 0.0 { outlook::CUT } else { outlook::FILL };
        Vertex { ndc: ndc.into(), across: 0.0, width: [1.0, 0.0], color: color.extend(TINT * p.cover).into() }
    }));
}

fn band(out: &mut Vec<Vertex>, a: Vec2, b: Vec2, line: &Line, size: [u32; 2], scale: f32) {
    let width = [line.core * 0.5 * scale, line.halo * scale];
    let half = width[0] + width[1] + 0.5;
    let across = (b - a).normalize_or(Vec2::X).perp() * half;
    let size = Vec2::new(size[0] as f32, size[1] as f32);
    let corner = |p: Vec2, side: f32| {
        let ndc = (p + across * side) / size * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0);
        Vertex { ndc: ndc.into(), across: side * half, width, color: line.color }
    };
    let [a0, a1, b0, b1] = [corner(a, -1.0), corner(a, 1.0), corner(b, -1.0), corner(b, 1.0)];
    out.extend([a0, a1, b0, b0, a1, b1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rim_rests_on_the_ground() {
        let c = Vec3::new(4.0, 2.0, -3.0);
        let line = rim(&Ground::flat(2.0), Vec3::new(0.0, 30.0, 20.0), c, 10.0);
        assert_eq!((line.len(), line[0].0), (SEGMENTS, line[SEGMENTS - 1].1));
        for (p, _, style) in line {
            assert!((p.y - 2.0 - LIFT).abs() < 1e-5 && (p.with_y(c.y).distance(c) - 10.0).abs() < 1e-3);
            assert_eq!(style.color, RIM.color, "freie Sicht");
        }
    }

    /// Jedes Werkzeug sieht anders aus, und seine Zeichen bleiben im Pinsel.
    #[test]
    fn every_tool_has_its_own_mark() {
        let ground = Ground::flat(2.0);
        let lines = |tool: usize, radius: f32, level: f32| {
            let center = Vec3::new(4.0, 2.0, -3.0);
            let look = Preview { tool, strength: 1.0, height_scale: 24.0, still: &|_| false, center, radius, level };
            mark(&ground, &look, 0.05)
        };
        let heights = |tool: usize| {
            let ys: Vec<f32> = lines(tool, 5.0, 3.5).iter().flat_map(|l| [l.0.y - 2.0, l.1.y - 2.0]).collect();
            (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max))
        };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(near(heights(0), (LIFT, 2.5 + LIFT)), "Anheben zeigt nach oben: {:?}", heights(0));
        assert!(near(heights(1), (LIFT - 2.5, LIFT)), "Absenken zeigt nach unten: {:?}", heights(1));
        assert!(near(heights(3), (LIFT, 1.5 + LIFT)), "Einebnen zeigt die Zielhöhe: {:?}", heights(3));
        for tool in 0..TOOLS.len() {
            for (a, b, _) in lines(tool, 5.0, 2.0) {
                for p in [a, b] {
                    assert!(p.is_finite() && Vec2::new(p.x - 4.0, p.z + 3.0).length() < 5.001, "{tool}: {p}");
                }
            }
        }
        let counts: Vec<usize> = [2, 4].map(|t| lines(t, 5.0, 2.0).len()).into();
        assert_eq!(counts, [64, 48]);
        // Der Stiel der Spitzhacke ist auch bei kleinem Radius zu sehen.
        let handle = lines(5, 0.4, 2.0).pop().unwrap();
        assert!((handle.1.y - handle.0.y) > 1.2);
    }
}
