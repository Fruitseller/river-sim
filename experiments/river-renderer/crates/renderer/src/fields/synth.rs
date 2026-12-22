//! Höhen-Synthese (Stufe `fields`, vor `height`): aus dem Sim-Raster eine
//! Meso-Fläche in voller Feldauflösung. Verfahren und Herkunft im Kopf von
//! `shaders/fields/synth.wgsl`. Ergebnis: Textur `out` (R32F, Quelle von
//! `height`) und das Feld `terrain_maps` (RGBA8: Abfluss, Schutt, Abtrag, Korn).

use std::cell::RefCell;

use crate::memory::Tracked;
use scene::Scene;
use wgpu::TextureFormat as F;

use crate::fields::{Field, world_rect};
use crate::frame::{self, PassInit, storage_entry, tex_entry};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch {
        name: "surface_synth",
        default: 1.0,
        doc: "Höhen-Synthese (0 = Sim-Fläche bikubisch), Stärke des Abtrags",
    },
    Switch {
        name: "surface_route",
        default: 1.0,
        doc: "Rinnen folgen dem D8-Netz der Sim und mürbem Gestein, statt parallel zu laufen, Stärke",
    },
    Switch { name: "surface_talus", default: 1.0, doc: "Schuttkegel am Wandfuß, Höhe" },
    Switch {
        name: "synth_budget",
        default: 24.0,
        doc: "Synthese in Scheiben: Mio. Texel je Bild bei geändertem Stand (0 = alles in einem Bild)",
    },
];

/// Gröbste Stufe und Schritte je Stufe (Blöcke zu `BLOCK` Schritten).
const COARSE: u32 = 512;
const BLOCK: u32 = 8;
const BLOCKS: [u32; 4] = [12, 10, 7, 4];
/// Auflösung und Weite (σ in Welteinheiten) der Mittel-Bindung.
const BIND_RES: u32 = 512;
const BIND_SIGMA: f32 = 1.1;
/// Zwei Runden, in denen Hänge die Masse von Halden und Zacken hergeben: Weite (σ, Welt)
/// und kleinste Nachgiebigkeit. Erst aus der Nähe, den Rest aus der weiteren Umgebung.
const SETTLE: [[f32; 2]; 2] = [[0.6, 0.25], [1.5, 0.08]];
/// Wie weit ein Grat höchstens über die Sim-Fläche wächst (Welt-Y).
const RISE: f32 = 0.45;
/// Kegel: halbe Feldauflösung, größte Reichweite in Texeln (Zweierpotenz).
const TALUS_REACH: u32 = 64;
/// Texel-Schritte je Millisekunde GPU (M4 Max: 1,08 Mrd. in 183 ms).
pub const TEXELS_PER_MS: f32 = 5.9e6;
/// Welt-Gefälle, mit dem Schutt liegt (sechsfach überhöhte Welt).
const TALUS_SLOPE: f32 = 0.78;

struct Dispatch {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    size: u32,
}

impl Dispatch {
    fn texels(&self) -> u64 {
        u64::from(self.size).pow(2)
    }
}

/// Was über einen Weltstand hinaus bleibt: Eingänge im Raster der Sim, Pipelines und
/// `terrain_maps`. Die Zwischenstufen gehören dem Plan und leben nur, solange er läuft.
pub struct Synth {
    device: wgpu::Device,
    inputs: Inputs,
    pipelines: Vec<Pipeline>,
    plan: RefCell<Option<Plan>>,
}

struct Inputs {
    res: u32,
    /// Weltkante.
    edge: f32,
    /// Sim-Höhe gefiltert (Welt-Y) und roh, Masken, Leitnetz.
    sim: wgpu::TextureView,
    raw: wgpu::TextureView,
    mask: wgpu::TextureView,
    guide: wgpu::TextureView,
    area: wgpu::TextureView,
    bed: wgpu::TextureView,
    province: wgpu::TextureView,
    cover: wgpu::TextureView,
    surface: wgpu::TextureView,
    maps: wgpu::Texture,
}

/// Schritte über die Zwischenstufen; bei 4096² halten sie rund 1,3 GB.
struct Plan {
    out: wgpu::TextureView,
    steps: Vec<Dispatch>,
}

type Pipeline = (String, wgpu::ComputePipeline, wgpu::BindGroupLayout);

/// Baut Dispatches: Eingänge an 0…, Ausgänge an festen Plätzen je Format, Parameter an 14.
struct Builder<'a> {
    device: &'a wgpu::Device,
    /// Nur beim ersten Plan: danach gibt es jede Pipeline schon.
    make: Option<(&'a PassInit<'a>, wgpu::ShaderModule)>,
    pipelines: Vec<Pipeline>,
    steps: Vec<Dispatch>,
}

fn texture_desc(label: &str, size: u32, format: F) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

impl Builder<'_> {
    /// Eigene Textur: Was sich zwei Renderer teilen (`crate::pool`), gäbe `Synth::release` nie frei.
    fn texture(&self, label: &str, size: u32, format: F) -> wgpu::Texture {
        self.device.texture_own(&texture_desc(label, size, format))
    }

    fn run(&mut self, entry: &str, inputs: &[&wgpu::TextureView], outputs: &[&wgpu::Texture], params: [f32; 8]) {
        let device = self.device;
        let out_views: Vec<_> = outputs.iter().map(|t| crate::fields::height::level(t, 0)).collect();
        let slots: Vec<u32> = outputs
            .iter()
            .enumerate()
            .map(|(k, t)| match t.format() {
                F::R32Float => 8,
                F::Rg32Float => 9,
                F::Rgba16Float => 10 + (k > 0 && outputs[0].format() == F::Rgba16Float) as u32,
                F::Rgba32Float => 12,
                F::Rgba8Unorm => 13,
                f => unreachable!("{f:?}"),
            })
            .collect();
        if !self.pipelines.iter().any(|(n, ..)| n == entry) {
            let (init, module) = self.make.as_ref().expect("der erste Plan legt jede Pipeline an");
            let float = wgpu::TextureSampleType::Float { filterable: true };
            let mut entries: Vec<_> = (0..inputs.len()).map(|k| tex_entry(k as u32, float)).collect();
            entries.extend(outputs.iter().zip(&slots).map(|(t, s)| storage_entry(*s, t.format())));
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 14,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
            let layout = device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(entry), entries: &entries });
            let pipeline =
                frame::compute_pipeline(device, module, &init.layouts.height_producer(device, &layout), entry);
            self.pipelines.push((entry.into(), pipeline, layout));
        }
        let (_, pipeline, layout) = self.pipelines.iter().find(|(n, ..)| n == entry).expect("eben angelegt");
        let buffer = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some(entry),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut entries: Vec<_> = inputs
            .iter()
            .enumerate()
            .map(|(k, v)| wgpu::BindGroupEntry { binding: k as u32, resource: wgpu::BindingResource::TextureView(v) })
            .collect();
        entries.extend(
            out_views
                .iter()
                .zip(&slots)
                .map(|(v, s)| wgpu::BindGroupEntry { binding: *s, resource: wgpu::BindingResource::TextureView(v) }),
        );
        entries.push(wgpu::BindGroupEntry { binding: 14, resource: buffer.as_entire_binding() });
        let group =
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(entry), layout, entries: &entries });
        self.steps.push(Dispatch { pipeline: pipeline.clone(), group, size: outputs[0].width() });
    }
}

impl Synth {
    pub fn new(init: &PassInit, res: u32) -> anyhow::Result<Synth> {
        let module = init.shaders.module(init.device, "fields/synth.wgsl")?;
        let w = &init.scene.manifest.world;
        let input = Prepared::new(init.scene, init.switches.get("river_min_q"))?;
        let sim = upload(init, "synth sim", F::R32Float, bytemuck::cast_slice(&input.sim));
        let raw = upload(init, "synth raw", F::R32Float, bytemuck::cast_slice(&input.raw));
        let mask = upload(init, "synth mask", F::Rg8Unorm, bytemuck::cast_slice(&input.mask));
        let guide = upload(init, "synth guide", F::Rg8Unorm, bytemuck::cast_slice(&input.guide));
        let maps = init.device.texture(&texture_desc("terrain_maps", res, F::Rgba8Unorm));
        init.fields.register("terrain_maps", Field::new(maps.clone(), world_rect(w)));
        let inputs = Inputs {
            res,
            edge: w.n as f32 * w.cell,
            sim,
            raw,
            mask,
            guide,
            area: init.fields.get("sim_area")?.view,
            bed: init.fields.get("sim_lithBed")?.view,
            province: init.fields.get("sim_lithProvince")?.view,
            cover: init.fields.get("cover")?.view,
            surface: init.fields.get("surface")?.view,
            maps,
        };
        let b = Builder { device: init.device, make: Some((init, module)), pipelines: Vec::new(), steps: Vec::new() };
        let (plan, pipelines) = plan(b, &inputs);
        Ok(Synth { device: init.device.clone(), inputs, pipelines, plan: RefCell::new(Some(plan)) })
    }

    /// Rechnet ab Schritt `from`, bis `texels` verbraucht sind (mindestens einen
    /// Schritt), und liefert den nächsten; `None` = fertig, das Ergebnis steht in `out`.
    pub fn record(&self, pass: &mut wgpu::ComputePass<'_>, from: usize, texels: u64) -> Option<usize> {
        let mut held = self.plan.borrow_mut();
        let plan = held.get_or_insert_with(|| {
            let b = Builder { device: &self.device, make: None, pipelines: self.pipelines.clone(), steps: Vec::new() };
            plan(b, &self.inputs).0
        });
        let mut spent = 0;
        for (k, s) in plan.steps.iter().enumerate().skip(from) {
            if spent > 0 && spent + s.texels() > texels {
                return Some(k);
            }
            spent += s.texels();
            pass.set_pipeline(&s.pipeline);
            pass.set_bind_group(3, &s.group, &[]);
            pass.dispatch_workgroups(s.size.div_ceil(8), s.size.div_ceil(8), 1);
        }
        None
    }

    /// Ergebnis des fertigen Plans, bis `release`.
    pub fn out(&self) -> wgpu::TextureView {
        self.plan.borrow().as_ref().expect("nach dem letzten Schritt").out.clone()
    }

    /// Gibt die Zwischenstufen frei. Die GPU hält sie, bis das Bild gerechnet ist; der
    /// nächste Weltstand legt sie neu an.
    pub fn release(&self) {
        *self.plan.borrow_mut() = None;
    }
}

fn plan(mut b: Builder, i: &Inputs) -> (Plan, Vec<Pipeline>) {
    let view = |t: &wgpu::Texture| t.create_view(&Default::default());
    let none = [0.0f32; 8];
    let Inputs { res, edge, .. } = *i;
    let Inputs { sim, raw, mask, guide, area, bed, province, cover, surface, maps, .. } = i;
    let levels = (res / COARSE.min(res)).ilog2() + 1;
    let first = res >> (levels - 1);
    let bind = [0, 1].map(|_| view(&b.texture("synth bind", BIND_RES.min(first), F::Rgba16Float)));
    let mut prev: Option<(wgpu::TextureView, wgpu::TextureView, wgpu::TextureView)> = None;
    let mut fixed_view = None;
    for level in 0..levels {
        let size = first << level;
        let base = b.texture("synth base", size, F::R32Float);
        let fixed = b.texture("synth fixed", size, F::Rgba16Float);
        b.run("cs_base", &[sim, raw, mask], &[&base], none);
        b.run("cs_static", &[&view(&base), mask, surface], &[&fixed], none);
        let h = [0, 1].map(|_| b.texture("synth height", size, F::Rg32Float));
        let f = [0, 1].map(|_| b.texture("synth flow", size, F::Rgba16Float));
        // Abfluss-Deckel: Hauptflüsse schneidet nicht die Synthese ein.
        let cap = 3.0f32;
        match &prev {
            None => b.run(
                "cs_ingest",
                &[&view(&base), area, &view(&fixed), guide],
                &[&h[0], &f[0]],
                [0.0, 0.0, 0.0, cap, 0.0, 0.0, 0.0, 0.0],
            ),
            Some((ph, pf, pb)) => {
                b.run("cs_refine", &[ph, pf, pb, &view(&base), &view(&fixed), guide], &[&h[0], &f[0]], none);
            }
        }
        // Lese-Seite von Höhe und Fluss (die Bindung schreibt nur die Höhe).
        let (mut a, mut c) = (0, 0);
        let texel = edge / size as f32;
        // Abtrag je Schritt ∝ Texelweite: jede Stufe schneidet Formen ihrer Größe.
        let rate = 0.020 * texel / 0.11;
        let creep = (0.006 * 0.11 / texel).min(0.3);
        for _ in 0..BLOCKS[(level as usize).min(BLOCKS.len() - 1)] {
            for _ in 0..BLOCK {
                b.run(
                    "cs_step",
                    &[&view(&h[a]), &view(&f[c]), &view(&fixed), bed, province],
                    &[&h[1 - a], &f[1 - c]],
                    [rate, 0.5, 1.3, cap, creep, 1.35, 1.6, 0.9],
                );
                (a, c) = (1 - a, 1 - c);
            }
            let sigma = BIND_SIGMA / (edge / BIND_RES.min(first) as f32);
            b.run("cs_offset", &[&view(&h[a]), &view(&base)], &[bind[0].texture()], none);
            b.run("cs_blur", &[&bind[0]], &[bind[1].texture()], [1.0, 0.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
            b.run("cs_blur", &[&bind[1]], &[bind[0].texture()], [0.0, 1.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
            b.run(
                "cs_bind",
                &[&view(&h[a]), &bind[0], &view(&base), &view(&fixed)],
                &[&h[1 - a]],
                [RISE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            );
            a = 1 - a;
        }
        prev = Some((view(&h[a]), view(&f[c]), view(&base)));
        fixed_view = Some(view(&fixed));
    }
    let (h, f, base) = prev.expect("mindestens eine Stufe");
    let fixed = fixed_view.expect("mindestens eine Stufe");

    let half = res / 2;
    let cone = [0, 1].map(|_| b.texture("synth talus", half, F::Rgba32Float));
    b.run(
        "cs_talus_seed",
        &[&h, &base, &f, cover, &fixed, mask],
        &[&cone[0]],
        [1.35, 0.95, 1.05, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    let (mut cur, mut jump) = (0, TALUS_REACH * half / 2048);
    while jump > 0 {
        b.run(
            "cs_talus_flood",
            &[&view(&cone[cur]), &h],
            &[&cone[1 - cur]],
            [jump as f32, TALUS_SLOPE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        );
        cur = 1 - cur;
        jump /= 2;
    }
    let out = b.texture("synth out", res, F::R32Float);
    let heaped = [0, 1].map(|_| b.texture("synth heaped", res, F::R32Float));
    b.run(
        "cs_final",
        &[&h, &f, &view(&cone[cur]), &base, mask],
        &[&heaped[0], maps],
        [0.0, TALUS_SLOPE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    for ([sigma, least], (from, to)) in SETTLE.into_iter().zip([(&heaped[0], &heaped[1]), (&heaped[1], &out)]) {
        let sigma = sigma / (edge / BIND_RES.min(first) as f32);
        b.run("cs_excess", &[&view(from), &base, &fixed], &[bind[0].texture()], none);
        b.run("cs_blur", &[&bind[0]], &[bind[1].texture()], [1.0, 0.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
        b.run("cs_blur", &[&bind[1]], &[bind[0].texture()], [0.0, 1.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
        b.run("cs_settle", &[&view(from), &bind[0], &fixed, &base], &[to], [least, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }
    (Plan { out: view(&out), steps: b.steps }, b.pipelines)
}

fn upload(init: &PassInit, label: &str, format: F, data: &[u8]) -> wgpu::TextureView {
    let n = init.scene.manifest.world.n as u32;
    init.device
        .texture_with(
            init.queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            data,
        )
        .create_view(&Default::default())
}

/// Der CPU-Teil der Synthese: ihre vier Eingaben auf dem Sim-Raster.
pub struct Prepared {
    /// `filtered_heights`, Welt-Y.
    pub sim: Vec<f32>,
    /// `prepared_heights` als Sim-Höhe (vor `height_scale`), so liest sie `cs_base`.
    pub raw: Vec<f32>,
    pub mask: Vec<[u8; 2]>,
    pub guide: Vec<[u8; 2]>,
}

impl Prepared {
    pub fn new(scene: &Scene, min_discharge: f32) -> anyhow::Result<Prepared> {
        let w = &scene.manifest.world;
        let prepared = prepared_heights(scene, min_discharge)?;
        Ok(Prepared {
            sim: filtered_heights(w, &prepared),
            raw: prepared.iter().map(|h| h / w.height_scale).collect(),
            mask: masks(scene)?,
            guide: route_guide(scene)?,
        })
    }
}

/// 3×3-Binomialfilter über ein n×n-Raster; löscht das Schachbrett genau.
fn binomial(src: &[f32], n: usize) -> Vec<f32> {
    let at = |i: isize, j: isize| src[j.clamp(0, n as isize - 1) as usize * n + i.clamp(0, n as isize - 1) as usize];
    (0..n * n)
        .map(|k| {
            let (i, j) = ((k % n) as isize, (k / n) as isize);
            let row = |j: isize| 0.25 * at(i - 1, j) + 0.5 * at(i, j) + 0.25 * at(i + 1, j);
            0.25 * row(j - 1) + 0.5 * row(j) + 0.25 * row(j + 1)
        })
        .collect()
}

/// Sim-Höhe in Welt-Y, zwei Eigenheiten des Rasters bereinigt:
/// - Meeresgrund: die Küstenerosion der Sim zieht je Zelle eine Bahn seewärts,
///   im klaren Flachwasser stünden Streifen im Zellmaß. Abseits der Küste wird
///   der Grund weich, die Küstenlinie bleibt.
/// - Doppelrinne: neben dem Lauf, den das Gerinne einschneidet, liegt die alte
///   D8-Rinne der Sim, oft eine Zelle daneben, als dunkler Graben. Im flachen Land
///   wird sie zugeschüttet (Schließung über 0,6 Einheiten); das Bett schneidet
///   `channel_carve` danach selbst.
fn prepared_heights(scene: &Scene, min_discharge: f32) -> anyhow::Result<Vec<f32>> {
    let w = &scene.manifest.world;
    let n = w.n;
    let raw: Vec<f32> = scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * w.height_scale).collect();
    let sea = w.sea_level * w.height_scale;

    // Nur Meereszellen mitteln: Land zöge den Grund an der Küste hoch.
    let wet: Vec<f32> = raw.iter().map(|&h| f32::from(h < sea)).collect();
    let (mut floor, mut weight) = (raw.iter().zip(&wet).map(|(h, m)| h * m).collect::<Vec<_>>(), wet.clone());
    // Weiten in Welteinheiten: σ ≈ 0,38 für den Grund, Radius 0,31 für die Schließung. Weiter
    // geglättet verschöbe der Grund ganze Blöcke (0,54: 0,14 an der Schelfkante, jetzt 0,08).
    let passes = (12.0 * (0.156 / w.cell).powi(2)).round() as usize;
    let radius = (0.31 / w.cell).round() as usize;
    for _ in 0..passes {
        (floor, weight) = (binomial(&floor, n), binomial(&weight, n));
        for k in 0..n * n {
            floor[k] *= wet[k];
            weight[k] *= wet[k];
        }
    }

    // Schließung: erst Maximum, dann Minimum.
    let filter = |src: &[f32], pick: fn(f32, f32) -> f32| -> Vec<f32> {
        let axis = |src: &[f32], step: usize| -> Vec<f32> {
            (0..n * n)
                .map(|k| {
                    let at = if step == 1 { k % n } else { k / n };
                    let mut v = src[k];
                    for d in 1..=radius {
                        if at >= d {
                            v = pick(v, src[k - d * step]);
                        }
                        if at + d < n {
                            v = pick(v, src[k + d * step]);
                        }
                    }
                    v
                })
                .collect()
        };
        axis(&axis(src, 1), n)
    };
    let closed = filter(&filter(&raw, f32::max), f32::min);
    let area = scene.buffer("sim_area")?.f32s()?;
    let mut near: Vec<f32> = area.iter().map(|a| f32::from(a / (w.cell * w.cell) >= min_discharge)).collect();
    near = filter(&near, f32::max);
    let (near, slope) = (binomial(&near, n), slope(&binomial(&binomial(&closed, n), n), n, w.cell));

    Ok((0..n * n)
        .map(|k| {
            let h = raw[k];
            if wet[k] > 0.0 {
                let t = smoothstep(0.05, 0.6, sea - h);
                return h + (floor[k] / weight[k].max(1e-6) - h).min(sea - 0.01 - h) * t;
            }
            // Auch ohne Lauf: ein schmales Loch in der Wiese ist nur Raster-Rest.
            let hole = closed[k] - h;
            let fill = near[k].max(smoothstep(0.12, 0.35, hole));
            h + hole.min(1.2) * fill * (1.0 - smoothstep(0.3, 0.8, slope[k]))
        })
        .collect())
}

/// Die vorbereitete Höhe ohne Gitter-Reste: D8-Rinnen sind eine Zelle breit und
/// laufen in Treppen, an wandernden Ufern wechselt die Höhe von Zelle zu Zelle.
/// Ein Durchgang überall (das Schachbrett ist die höchste Frequenz des
/// Rasters), zwei weitere im flachen Land, wo keine Wand weich werden kann.
fn filtered_heights(w: &scene::World, raw: &[f32]) -> Vec<f32> {
    let once = binomial(raw, w.n);
    let flat = binomial(&binomial(&once, w.n), w.n);
    let slope = slope(&flat, w.n, w.cell);
    (0..raw.len())
        .map(|k| {
            let t = smoothstep(0.35, 0.9, slope[k]);
            flat[k] + (once[k] - flat[k]) * t
        })
        .collect()
}

/// Je Zelle zwei Masken (0…255):
/// - R, wo die Synthese abtragen darf: Land, abseits von Wasser und Aue
///   (`protect`: Rasterwasser, Bänder, Saum). Wasserläufe bleiben, wo sie sind.
/// - G, wo die Fläche der ungefilterten Sim folgt: um Küste und Seeufer, damit
///   Küstenlinie und Uferlinie exakt die der Sim sind.
fn masks(scene: &Scene) -> anyhow::Result<Vec<[u8; 2]>> {
    let w = &scene.manifest.world;
    let n = w.n;
    let heights = scene.buffer("heights")?.f32s()?;
    let filled = scene.buffer("filled")?.f32s()?;
    let protect = scene.buffer("protect")?.u8s()?;
    let water = scene.buffer("water")?.u8s()?;
    let wet = |k: usize| filled[k] > heights[k] + 1e-4 && filled[k] > w.sea_level + 1e-4;
    // Nur echte Seen (See-Gate im G-Kanal), nicht die Tümpel hinter wandernden Ufern.
    let lake = |k: usize| wet(k) && water[4 * k + 1] > 90;
    let above = |k: usize| (heights[k] - w.sea_level) * w.height_scale;
    let free: Vec<f32> = (0..n * n)
        .map(|k| {
            let dry = if wet(k) { 0.0 } else { 1.0 };
            smoothstep(0.02, 0.35, above(k)) * dry * (1.0 - protect[k] as f32 / 255.0)
        })
        .collect();
    let exact: Vec<f32> = (0..n * n)
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let near = |r: usize, f: &dyn Fn(usize) -> bool| {
                (j.saturating_sub(r)..(j + r + 1).min(n))
                    .any(|b| (i.saturating_sub(r)..(i + r + 1).min(n)).any(|a| f(b * n + a)))
            };
            let land = above(k) > 0.0;
            f32::from(near(2, &lake) || near(2, &|q| (above(q) > 0.0) != land))
        })
        .collect();
    let (free, exact) = (binomial(&free, n), binomial(&exact, n));
    let byte = |v: f32| (v * 255.0).round() as u8;
    Ok((0..n * n).map(|k| [byte(free[k]), byte(smoothstep(0.0, 0.8, exact[k]))]).collect())
}

/// Ab so vielen Zellen Einzugsgebiet zählt ein D8-Weg der Sim als Rinne.
pub const STREAM_CELLS: f32 = 48.0;
/// Zelle ohne Rinne: Meer, Senke ohne Abfluss.
pub const NO_LINK: u32 = u32::MAX;

/// Einzugsgebiete der Sim: je Zelle die Rinne, in die ihr D8-Weg mündet, benannt nach
/// deren letzter Zelle vor dem nächsten Zusammenfluss.
pub fn catchments(scene: &Scene) -> anyhow::Result<Vec<u32>> {
    let w = &scene.manifest.world;
    let receiver = scene.buffer("sim_receiver")?;
    anyhow::ensure!(receiver.dtype == scene::DType::I32, "sim_receiver: erwartet i32");
    let receiver: Vec<i32> = bytemuck::pod_collect_to_vec(&receiver.bytes);
    let area = scene.buffer("sim_area")?.f32s()?;
    let next = |k: usize| usize::try_from(receiver[k]).ok().filter(|&r| r != k);
    let stream = |k: usize| area[k] >= STREAM_CELLS * w.cell * w.cell;
    let mut joins = vec![0u8; area.len()];
    for r in (0..area.len()).filter(|&k| stream(k)).filter_map(next) {
        joins[r] = joins[r].saturating_add(1);
    }
    const UNKNOWN: u32 = u32::MAX - 1;
    let mut link = vec![UNKNOWN; area.len()];
    let mut path = Vec::new();
    for start in 0..area.len() {
        let mut k = start;
        let id = loop {
            if link[k] != UNKNOWN {
                break link[k];
            }
            link[k] = NO_LINK; // Kreise enden hier
            path.push(k);
            match next(k) {
                Some(r) if !stream(k) || (stream(r) && joins[r] < 2) => k = r,
                _ if stream(k) => break k as u32,
                _ => break NO_LINK,
            }
        };
        path.drain(..).for_each(|p| link[p] = id);
    }
    Ok(link)
}

/// Leitfeld für `route` (synth.wgsl) aus dem Entwässerungsnetz der Sim: R 0 auf ihren
/// Wasserscheiden … 1 ab drei Zellen Abstand, G ihr D8-Weg.
fn route_guide(scene: &Scene) -> anyhow::Result<Vec<[u8; 2]>> {
    let w = &scene.manifest.world;
    let n = w.n;
    let link = catchments(scene)?;
    let area = scene.buffer("sim_area")?.f32s()?;
    let near = |k: usize| {
        let (i, j) = (k % n, k / n);
        [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)]
            .into_iter()
            .filter(|q| q.0)
            .map(|q| q.1)
    };
    let flow: Vec<f32> = area.iter().map(|a| a / (STREAM_CELLS * w.cell * w.cell)).collect();
    // Wo zwei Rinnen zusammenfließen, wechselt der Name auch IM Lauf: keine Scheide.
    let mut from: Vec<f32> = (0..n * n)
        .map(|k| {
            let divide = flow[k] < 1.0 && near(k).any(|q| flow[q] < 1.0 && link[q] != link[k]);
            if divide || link[k] == NO_LINK { 0.0 } else { 3.0 }
        })
        .collect();
    for _ in 0..3 {
        from = (0..n * n).map(|k| near(k).map(|q| from[q] + 1.0).fold(from[k], f32::min)).collect();
    }
    let free: Vec<f32> = from.iter().map(|d| smoothstep(0.0, 3.0, *d)).collect();
    let net: Vec<f32> = flow.iter().map(|&q| smoothstep(0.25, 1.0, q)).collect();
    let (free, net) = (binomial(&free, n), binomial(&net, n));
    let byte = |v: f32| (v * 255.0).round() as u8;
    Ok((0..n * n).map(|k| [byte(free[k]), byte(net[k])]).collect())
}

fn slope(h: &[f32], n: usize, cell: f32) -> Vec<f32> {
    (0..n * n)
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let dx = h[j * n + (i + 1).min(n - 1)] - h[j * n + i.saturating_sub(1)];
            let dz = h[(j + 1).min(n - 1) * n + i] - h[j.saturating_sub(1) * n + i];
            (dx * dx + dz * dz).sqrt() / (2.0 * cell)
        })
        .collect()
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
