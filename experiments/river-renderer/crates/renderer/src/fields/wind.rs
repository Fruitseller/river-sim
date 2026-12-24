//! Das Windfeld: EINE Richtung für Wolken, Schauer, Nebel, Böen, Bewuchs und Wasser,
//! und wie das Gelände sie lenkt. Gelesen über `common/wind.wgsl` (Gruppe 1,
//! Bindungen 8 und 9), dort steht der Vertrag.
//!
//! | Feld | Format | Inhalt |
//! | --- | --- | --- |
//! | `wind_flow` | Rgba16Float, rund 0,5 Einheiten je Texel | r Tempo relativ zum freien Meer · g Vorsprung der Böen (Einheiten) · b Ablenkung (rad) |
//! | `wind_shelter` | Rgba8Unorm, 2048² | Windschatten 0…1: r am Boden, g in Höhe b (Einheiten): Kronendach, sonst 0,25 |
//!
//! `wind_flow` rechnet die CPU einmal je Szene aus den Sim-Höhen: Tempo aus der Form
//! des Geländes, daraus die Ankunft einer Front, die am Westrand gerade losläuft
//! (Eikonalgleichung |∇T| = 1/Tempo). Darum eilen Fronten im Tal voraus und fächern
//! hinter Engen auf, ohne eigene Regeln. Das Ergebnis liegt in `wind_flow_next`; `wind_flow`
//! gleitet mit dem Gelände dorthin ([`Shelter::glide_flow`]), sonst stünden im Tausch-Bild alle
//! Böen bis zu 14 Einheiten woanders. `wind_shelter` rechnet die GPU bei neuem
//! Gelände oder Bestand (`fields/wind/shelter.wgsl`).

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::memory::Tracked;
use crate::programs::Reused;
use wgpu::TextureFormat as F;

use super::fade::Fade;
use super::{Dirty, Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch {
        name: "wind_gust",
        default: 1.0,
        doc: "Stärke der Böen für alle Verbraucher, 0…1,5; 0 = nur unruhiger Grundwind",
    },
    Switch {
        name: "wind_debug",
        default: 0.0,
        doc: "Falschfarben: Böe orange, vordere Hälfte weiß, Windschatten blau",
    },
];

/// Wohin der Wind weht (xz): der Westwind der Simulation, leicht nach Süden gedreht.
pub const DIR: [f32; 2] = [0.976_645, 0.214_862];
/// Mittlerer Zug der Böen, Einheiten je Sekunde, einzelne ±25 %. Echte 10 m/s wären 0,1:
/// gerafft wie der Zug der Wolken, damit man die Zugrichtung lesen kann.
pub const FRONT_SPEED: f32 = 2.4;
/// Mittlerer Abstand der Schübe, die Nebel und Dampf weitertragen (Einheiten).
pub const FRONT_GAP: f32 = 26.0;

const SHELTER_RES: u32 = 2048;
/// Bei der Übernahme eines Weltstands rechnet der Windschatten in so vielen Bildern (je
/// rund 0,75 ms), bis dahin gilt der geerbte.
const SHELTER_STRIPS: u32 = 4;
/// Größter Vorsprung oder Rückstand einer Front gegen die gerade Linie.
const MAX_LEAD: f32 = 14.0;

/// Konstanten für `generated/weather.wgsl`.
pub fn wgsl() -> String {
    format!(
        "const WIND_DIR = vec2<f32>({:?}, {:?});\nconst WIND_FRONT_SPEED: f32 = {FRONT_SPEED:?};\n\
         const WIND_FRONT_GAP: f32 = {FRONT_GAP:?};\n",
        DIR[0], DIR[1]
    )
}

/// Quadratisches Raster über der Sim-Fläche.
#[derive(Clone)]
struct Grid {
    n: usize,
    step: f32,
    v: Vec<f32>,
}

impl Grid {
    fn at(&self, i: f32, j: f32) -> f32 {
        let c = |x: f32| x.clamp(0.0, (self.n - 1) as f32);
        let (x, y) = (c(i), c(j));
        let (a, b) = ((x as usize).min(self.n.max(2) - 2), (y as usize).min(self.n.max(2) - 2));
        let (fx, fy) = (x - a as f32, y - b as f32);
        let g = |i: usize, j: usize| self.v[j * self.n + i];
        (g(a, b) * (1.0 - fx) + g(a + 1, b) * fx) * (1.0 - fy) + (g(a, b + 1) * (1.0 - fx) + g(a + 1, b + 1) * fx) * fy
    }

    /// Zweimal Kastenmittel mit Radius `r` (Einheiten), nah an einer Glocke.
    fn blur(&self, r: f32) -> Grid {
        let n = self.n as isize;
        let k = (r / self.step).round() as isize;
        let mut v = self.v.clone();
        for (along, across) in [(1, n), (n, 1), (1, n), (n, 1)] {
            let src = v.clone();
            for line in 0..n {
                let get = |i: isize| src[(line * across + i.clamp(0, n - 1) * along) as usize];
                let mut sum: f32 = (-k..=k).map(get).sum();
                for i in 0..n {
                    v[(line * across + i * along) as usize] = sum / (2 * k + 1) as f32;
                    sum += get(i + k + 1) - get(i - k);
                }
            }
        }
        Grid { v, ..*self }
    }

    fn map(&self, f: impl Fn(usize, usize) -> f32) -> Grid {
        Grid { v: (0..self.n * self.n).map(|k| f(k % self.n, k / self.n)).collect(), ..*self }
    }
}

/// `wind_flow`: je Texel [Tempo, Vorsprung, Ablenkung, 0].
pub struct Flow {
    pub n: usize,
    pub texels: Vec<[f32; 4]>,
}

/// Aus Höhen (Welt-Y, n×n) mit Zellgröße `cell` und Meeresspiegel `sea`.
pub fn flow(heights: &[f32], n: usize, cell: f32, sea: f32) -> Flow {
    let skip = ((0.5 / cell).round() as usize).max(1);
    let m = n / skip;
    let ground = Grid { n: m, step: skip as f32 * cell, v: vec![0.0; m * m] };
    let ground = ground.map(|i, j| {
        let block = (0..skip * skip).map(|k| heights[(j * skip + k / skip) * n + i * skip + k % skip].max(sea));
        block.sum::<f32>() / (skip * skip) as f32
    });
    let speed = speed(&ground.blur(1.0), &ground.blur(6.0));
    let arrival = arrival(&speed);
    let along = |i: usize, j: usize| (i as f32 * DIR[0] + j as f32 * DIR[1]) * speed.step;
    // Früher da als die gerade Front = Vorsprung.
    let lead = arrival.map(|i, j| (along(i, j) - arrival.v[j * m + i]).clamp(-MAX_LEAD, MAX_LEAD)).blur(speed.step);
    let turn = lead
        .map(|i, j| {
            let d = |a: f32, b: f32| (lead.at(i as f32 + a, j as f32 + b) - lead.at(i as f32 - a, j as f32 - b)) * 0.5;
            // Die Front zieht senkrecht zu sich selbst: entlang des Gradienten der Ankunft.
            let g = [DIR[0] - d(1.0, 0.0) / speed.step, DIR[1] - d(0.0, 1.0) / speed.step];
            (DIR[0] * g[1] - DIR[1] * g[0]).atan2(DIR[0] * g[0] + DIR[1] * g[1]).clamp(-0.8, 0.8)
        })
        .blur(2.0);
    Flow { n: m, texels: (0..m * m).map(|k| [speed.v[k], lead.v[k], turn.v[k], 0.0]).collect() }
}

/// Örtliches Tempo aus der Form: schnell über Kuppen und in Tälern längs zum Wind,
/// langsam hinter und vor Wänden, die quer stehen.
fn speed(fine: &Grid, broad: &Grid) -> Grid {
    let side = [-DIR[1], DIR[0]];
    fine.map(|i, j| {
        let h = fine.v[j * fine.n + i];
        let at = |d: [f32; 2], s: f32| fine.at(i as f32 + d[0] * s / fine.step, j as f32 + d[1] * s / fine.step) - h;
        let crest = ((h - broad.v[j * fine.n + i]) / 2.5).clamp(-1.0, 1.0);
        // Tal: beidseits quer zum Wind höher, längs offen.
        let walls = [3.0, 6.0].map(|s| at(side, s).min(at(side, -s)) / 3.0).into_iter().fold(0.0, f32::max);
        let ends = [3.0, 6.0].map(|s| at(DIR, s).max(at(DIR, -s)) / 3.0).into_iter().fold(0.0, f32::max);
        let channel = (walls - ends).clamp(0.0, 1.0);
        let block = [3.0, 6.0, 10.0].map(|s| at(DIR, -s).max(0.7 * at(DIR, s)) / (0.5 * s));
        let block = block.into_iter().fold(0.0, f32::max).clamp(0.0, 1.0);
        (1.0 + 0.5 * crest.max(0.0) + 0.15 * crest.min(0.0) + 0.5 * channel - 0.4 * block).clamp(0.55, 1.7)
    })
    .blur(fine.step)
}

/// Ankunft einer Front, die an den Rändern im Wind gerade steht: |∇T| = 1/Tempo, in
/// Einheiten Weg bei Tempo 1. Godunov-Schema, Gauß-Seidel in vier Richtungen.
fn arrival(speed: &Grid) -> Grid {
    let n = speed.n;
    let start = |i: usize, j: usize| (i as f32 * DIR[0] + j as f32 * DIR[1]) * speed.step;
    let fixed = |i: usize, j: usize| i == 0 || j == 0;
    let mut t = speed.map(|i, j| if fixed(i, j) { start(i, j) } else { f32::MAX });
    for sweep in 0..12 {
        for b in 0..n {
            for a in 0..n {
                let i = if sweep & 1 == 0 { a } else { n - 1 - a };
                let j = if sweep & 2 == 0 { b } else { n - 1 - b };
                if fixed(i, j) {
                    continue;
                }
                let get = |i: usize, j: usize| t.v[j * n + i];
                let x = get(i - 1, j).min(if i + 1 < n { get(i + 1, j) } else { f32::MAX });
                let y = get(i, j - 1).min(if j + 1 < n { get(i, j + 1) } else { f32::MAX });
                if x.min(y) == f32::MAX {
                    continue;
                }
                let f = speed.step / speed.v[j * n + i];
                let new = if (x - y).abs() >= f {
                    x.min(y) + f
                } else {
                    0.5 * (x + y + (2.0 * f * f - (x - y) * (x - y)).sqrt())
                };
                let old = &mut t.v[j * n + i];
                *old = old.min(new);
            }
        }
    }
    t
}

/// Legt die Felder an, vor der Gruppe 1. `wind_flow_next` ist damit fertig, `R` rechnet nicht neu.
pub fn register(init: &PassInit) -> anyhow::Result<()> {
    if init.fields.get("wind_flow").is_ok() {
        return Ok(());
    }
    let w = &init.scene.manifest.world;
    let heights: Vec<f32> = init.scene.buffer("heights")?.f32s()?.iter().map(|h| h * w.height_scale).collect();
    let f = flow(&heights, w.n, w.cell, w.sea_level * w.height_scale);
    let rect = world_rect(w);
    init.fields.create("wind_flow_next", [f.n; 2], 1, F::Rgba32Float, bytemuck::cast_slice(&f.texels), rect);
    let usage = wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::STORAGE_BINDING
        | wgpu::TextureUsages::COPY_DST
        | wgpu::TextureUsages::COPY_SRC;
    let flow = texture(init.device, "wind_flow", f.n as u32, F::Rgba16Float, usage);
    init.fields.register("wind_flow", Field::new(flow, rect));
    init.fields.register("wind_shelter", Field::new(shelter_texture(init.device, "wind_shelter", usage), rect));
    Ok(())
}

fn shelter_texture(device: &wgpu::Device, label: &str, usage: wgpu::TextureUsages) -> wgpu::Texture {
    texture(device, label, SHELTER_RES, F::Rgba8Unorm, usage)
}

fn texture(device: &wgpu::Device, label: &str, n: u32, format: F, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Bindungen 8 und 9 der Gruppe 1.
pub fn bindings(fields: &super::FieldStore) -> anyhow::Result<[Field; 2]> {
    Ok([fields.get("wind_flow")?, fields.get("wind_shelter")?])
}

/// Rechnet `wind_shelter`: die Gruppe 1 liest es überall, deshalb entsteht es daneben
/// und wird als Ganzes hineinkopiert.
pub struct Shelter {
    pipeline: wgpu::ComputePipeline,
    /// Je Streifen eine, sie unterscheiden sich in der ersten Zeile.
    own: Vec<wgpu::BindGroup>,
    work: wgpu::Texture,
    shown: wgpu::Texture,
    dirty: Dirty,
    /// Nächster Streifen in Arbeit, `SHELTER_STRIPS` = fertig.
    next: Cell<u32>,
    /// Trägt `shown` schon einen Inhalt, auch vom Vorgänger (`crate::pool`)?
    mark: Arc<AtomicU32>,
    /// Gleitet das Gelände, geht `shown` mit ihm von einem Stand in den nächsten über.
    fade: Fade,
    glide: Cell<bool>,
    /// Dasselbe für `wind_flow`: von dem, was der Vorgänger zeigte, nach `wind_flow_next`.
    flow: Fade,
    flow_mark: Arc<AtomicU32>,
}

impl Shelter {
    pub fn new(init: &PassInit) -> anyhow::Result<Shelter> {
        let device = init.device;
        let usage =
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let work = shelter_texture(device, "wind_shelter (in Arbeit)", usage);
        let crown = init.fields.get("crown")?;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let strip = wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wind shelter"),
            entries: &[storage_entry(0, F::Rgba8Unorm), tex_entry(1, float), strip, tex_entry(3, float)],
        });
        let view = work.create_view(&Default::default());
        let flow_next = init.fields.get("wind_flow_next")?;
        let own = (0..SHELTER_STRIPS).map(|k| {
            let row = device.buffer_with(&wgpu::util::BufferInitDescriptor {
                label: Some("wind shelter strip"),
                contents: bytemuck::bytes_of(&[k * SHELTER_RES / SHELTER_STRIPS, 0, 0, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("wind shelter"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    crown.entry(1),
                    wgpu::BindGroupEntry { binding: 2, resource: row.as_entire_binding() },
                    flow_next.entry(3),
                ],
            })
        });
        let own = own.collect();
        let module = init.shaders.module(device, "fields/wind/shelter.wgsl")?;
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&layout)), "cs_main");
        let shown = init.fields.get("wind_shelter")?.texture;
        // Dieselben Schalter, die den Bestand neu setzen (`passes/vegetation`).
        let dirty = Dirty::on(&["vegetation", "veg_size", "veg_aue"]);
        let mark = crate::pool::filled(&shown);
        let fade = Fade::new(init, "fields/wind-fade", &shown, Some(work.clone()), 4)?;
        let (next, glide) = (Cell::new(SHELTER_STRIPS), Cell::new(false));
        let flow_shown = init.fields.get("wind_flow")?.texture;
        let flow_mark = crate::pool::filled(&flow_shown);
        let flow = Fade::new(init, "fields/wind-flow", &flow_shown, Some(flow_next.texture), 1)?;
        Ok(Shelter { pipeline, own, work, shown, dirty, next, mark, fade, glide, flow, flow_mark })
    }

    /// Vor allen Lesern des Winds: `wind_flow` geht mit dem Gelände in den neuen Stand über.
    pub fn glide_flow(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if ctx.world_dirty {
            if self.flow_mark.swap(1, Ordering::Relaxed) != 0 && ctx.uniforms.settle.x < 1.0 {
                self.flow.keep(encoder);
                self.flow.begin(ctx);
            } else {
                self.flow.jump();
            }
        }
        self.flow.record(encoder, ctx);
    }

    /// Nach dem Kronenfeld der Vegetation; `height` = das Gelände ist eben neu gerechnet.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, height: bool) {
        let whole = ctx.world_dirty
            || ctx.accumulate
            || ctx.switches.get("light_budget") <= 0.0
            || self.mark.load(Ordering::Relaxed) == 0;
        self.fade.record(encoder, ctx);
        if self.dirty.check(ctx, height) {
            self.next.set(0);
            self.fade.stop();
            self.glide.set(!whole && ctx.uniforms.settle.x < 1.0);
            if self.glide.get() {
                self.fade.keep(encoder);
            }
            if !whole {
                // Nicht im Tausch-Bild, es ist auch so das längste.
                return;
            }
        }
        let first = self.next.get();
        if first == SHELTER_STRIPS {
            return;
        }
        let end = if whole { SHELTER_STRIPS } else { first + 1 };
        {
            let mut pass = ctx.compute(encoder, "fields/wind-shelter");
            pass.set_pipeline(&self.pipeline);
            for own in &self.own[first as usize..end as usize] {
                pass.set_bind_group(3, own, &[]);
                pass.dispatch_workgroups(SHELTER_RES.div_ceil(8), (SHELTER_RES / SHELTER_STRIPS).div_ceil(8), 1);
            }
        }
        self.next.set(end);
        if end == SHELTER_STRIPS && self.glide.take() {
            self.fade.begin(ctx);
        } else if end == SHELTER_STRIPS {
            encoder.copy_texture_to_texture(self.work.as_image_copy(), self.shown.as_image_copy(), self.shown.size());
            self.mark.store(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 200;
    const CELL: f32 = 0.5;

    /// Windsystem der Zelle: längs, quer (Einheiten, Mitte des Felds = 0).
    fn axes(i: usize, j: usize) -> [f32; 2] {
        let [x, z] = [i, j].map(|k| (k as f32 - 0.5 * N as f32) * CELL);
        [x * DIR[0] + z * DIR[1], z * DIR[0] - x * DIR[1]]
    }

    fn run(height: impl Fn([f32; 2]) -> f32) -> impl Fn(f32, f32) -> [f32; 4] {
        let h: Vec<f32> = (0..N * N).map(|k| height(axes(k % N, k / N))).collect();
        let f = flow(&h, N, CELL, 0.0);
        move |along, across| {
            let (x, z) = (along * DIR[0] - across * DIR[1], along * DIR[1] + across * DIR[0]);
            let [i, j] = [x, z].map(|v| (v / CELL + 0.5 * N as f32).round() as usize);
            f.texels[j * f.n + i]
        }
    }

    /// Über ebenem Land bleibt eine Front gerade und zieht mit Tempo 1.
    #[test]
    fn flat_ground_leaves_the_front_alone() {
        let f = run(|_| 1.0);
        for (a, c) in [(-20.0, 0.0), (0.0, 15.0), (30.0, -10.0)] {
            let [speed, lead, turn, _] = f(a, c);
            assert!((speed - 1.0).abs() < 1e-3 && lead.abs() < 0.3 && turn.abs() < 0.02, "{speed} {lead} {turn}");
        }
    }

    /// Ein Riegel quer zum Wind mit einer Lücke: in der Lücke ist der Wind schneller, die
    /// Front kommt dort zuerst an und fächert dahinter nach beiden Seiten auf.
    #[test]
    fn a_gap_leads_and_fans_out() {
        let f = run(|[a, c]| 8.0 * (-(a / 3.0).powi(2)).exp() * (1.0 - (-(c / 5.0).powi(2)).exp()));
        assert!(f(0.0, 0.0)[0] > 1.2, "Tempo in der Lücke {}", f(0.0, 0.0)[0]);
        assert!(f(-6.0, 18.0)[0] < 0.9, "Tempo vor der Wand {}", f(-6.0, 18.0)[0]);
        let (middle, side) = (f(9.0, 0.0), f(9.0, 12.0));
        assert!(middle[1] > side[1] + 1.0, "Vorsprung {} gegen {}", middle[1], side[1]);
        assert!(f(9.0, 6.0)[2] > 0.05 && f(9.0, -6.0)[2] < -0.05, "{} {}", f(9.0, 6.0)[2], f(9.0, -6.0)[2]);
    }
}
