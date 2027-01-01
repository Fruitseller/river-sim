//! Höhen-Synthese (Stufe `fields`, vor `height`): aus dem Sim-Raster eine
//! Meso-Fläche in voller Feldauflösung. Verfahren und Herkunft im Kopf von
//! `shaders/fields/synth.wgsl`. Ergebnis: Textur `out` (R32F, Quelle von
//! `height`) und das Feld `terrain_maps` (RGBA8: Abfluss, Schutt, Abtrag, Korn).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use scene::Scene;
use wgpu::TextureFormat as F;

use crate::fields::{Field, world_rect};
use crate::frame::{self, FLOAT, PassInit, Turns, buffer_entry, storage_entry, tex_entry, texture_2d};
use crate::memory::Tracked;
use crate::programs::Reused;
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
        name: "surface_crag",
        default: 1.0,
        doc: "Kantiger Fels: ebene Bruchflächen je Kluftblock und Schichtterrassen in der Höhe, je Felskörper eigene \
              Richtung und Größe (0 = runde Formen der Erosion)",
    },
    Switch {
        name: "surface_keep",
        default: 1.0,
        doc: "Rinnen und Grate bleiben über Weltstände stehen, wo die Sim stillstand (0 = jeder Stand formt sie neu), \
              wirkt ab dem nächsten Stand",
    },
    Switch {
        name: "surface_local",
        default: 1.0,
        doc: "Die feinen Stufen rechnen nur, wo sich nach `surface_keep` etwas neu formt (0 = überall, mehr GPU, \
              nahezu gleiches Bild, s. `AROUND`), wirkt ab dem nächsten Stand",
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
/// Ab diesem Weg der Sim-Fläche (Welteinheiten, senkrecht zu ihr) formt sich eine Stelle neu.
const MOVED: f32 = 0.06;
/// Ganz neu bis zu diesem Abstand (Sim-Zellen) von so einer Stelle, ganz alt ab dem zweiten.
const FEATHER: [f32; 2] = [1.0, 4.0];
/// Kosten nach `PASSES` je Millisekunde GPU (M4 Max: 1,59 Mrd. in 183 ms).
const TEXELS_PER_MS: f32 = 8.7e6;
/// Welt-Gefälle, mit dem Schutt liegt (sechsfach überhöhte Welt).
const TALUS_SLOPE: f32 = 0.78;

pub const PASS_SYNTH: &str = "fields/height_synth";

/// Pässe von `synth.wgsl`: Zahl der Eingänge (Bindungen ab 0), Formate der Ausgänge und Kosten
/// je Texel, gemessen am Erosionsschritt. Bei `cs_base` zählt das Nullen der neuen Stufe mit.
const PASSES: &[(&str, u32, &[F], u64)] = &[
    ("cs_base", 3, &[F::R32Float], 4),
    ("cs_static", 3, &[F::Rgba16Float], 4),
    ("cs_ingest", 4, &[F::Rg32Float, F::Rgba16Float], 2),
    ("cs_refine", 6, &[F::Rg32Float, F::Rgba16Float], 3),
    ("cs_step", 5, &[F::Rg32Float, F::Rgba16Float], 1),
    ("cs_offset", 2, &[F::Rgba16Float], 1),
    ("cs_blur", 1, &[F::Rgba16Float], 1),
    ("cs_bind", 4, &[F::Rg32Float], 1),
    ("cs_talus_seed", 6, &[F::Rgba32Float], 1),
    ("cs_talus_flood", 2, &[F::Rgba32Float], 1),
    ("cs_final", 7, &[F::Rg32Float, F::Rgba8Unorm], 9),
    ("cs_excess", 3, &[F::Rgba16Float], 1),
    ("cs_settle", 4, &[F::Rg32Float], 2),
    ("cs_keep", 6, &[F::Rg32Float, F::Rgba8Unorm, F::R32Float], 3),
    // Dieselben, nur in den Blöcken einer Liste.
    ("cs_step_some", 5, &[F::Rg32Float, F::Rgba16Float], 1),
    ("cs_bind_some", 4, &[F::Rg32Float], 1),
    ("cs_final_some", 7, &[F::Rg32Float, F::Rgba8Unorm], 9),
    ("cs_settle_some", 4, &[F::Rg32Float], 2),
];
/// Diese laufen in Streifen, wenn sie mehr kosten als `BAND`: Ein unteilbarer Durchgang über die feinste Stufe hielte
/// das Bild auf, neben dem er rechnet. Ihr letzter Parameter ist die erste Zeile.
const BANDED: [&str; 4] = ["cs_base", "cs_static", "cs_refine", "cs_keep"];
const BAND: u64 = 1 << 24;
/// Kante eines Blocks (Texel) und Arbeitsgruppen je Zeile, wie in `synth.wgsl`.
const BLOCK_TEXELS: u32 = 8;
const BLOCKS_WIDE: u32 = 256;
/// Die feinen Stufen rechnen nur, wo sich etwas neu formt, und so weit (Sim-Zellen) um diese Stellen: Aus der Nähe
/// kommt, was dort zu- und abfließt. Je Stufe von der feinsten an, die gröberen rechnen überall.
/// Bindung und Massenbilanz mitteln weiter als der Saum. Was sie von draußen lesen, ist aber schon in den gröberen Stufen
/// gebunden, ihm fehlen nur die feinsten Formen. An zwei echten Ständen (240 Jahre, 4096²) wichen 0,09 % der Texel um mehr
/// als 0,01 Welt von der ganzen Rechnung ab, zwei Zellen enger 0,20 %, zwei weiter 0,05 %.
/// An fünf Paaren (170 bis 2000 Jahre Abstand) bewegten sich 1,5 bis 6,4 % der Zellen, die Synthese kostete 90 statt
/// 215 ms GPU.
const AROUND: [f32; 2] = [4.0, 6.0];

/// Bindung eines Ausgangs in `synth.wgsl`; die Parameter liegen an 14.
fn slot(format: F) -> u32 {
    match format {
        F::Rg32Float => 9,
        F::Rgba16Float => 10,
        F::Rgba32Float => 12,
        F::Rgba8Unorm => 13,
        _ => 8,
    }
}

struct Pipeline {
    entry: &'static str,
    cost: u64,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

/// Blöcke einer Stufe, in denen gerechnet wird.
struct Blocks {
    list: wgpu::Buffer,
    count: u32,
}

impl Blocks {
    fn new(device: &wgpu::Device, list: &[u32]) -> Blocks {
        // Ein leerer Puffer ist nicht erlaubt.
        let contents = bytemuck::cast_slice(if list.is_empty() { &[0] } else { list });
        let usage = wgpu::BufferUsages::STORAGE;
        let desc = wgpu::util::BufferInitDescriptor { label: Some("synth blocks"), contents, usage };
        Blocks { list: device.buffer_with(&desc), count: list.len() as u32 }
    }
}

#[derive(Clone)]
struct Dispatch {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    /// Arbeitsgruppen.
    groups: [u32; 2],
    /// In Texeln eines Erosionsschritts.
    cost: u64,
}

/// Dauerhaft: Eingänge im Raster der Sim, Pipelines und `terrain_maps`. Die Zwischenstufen
/// gehören dem laufenden Auftrag.
pub struct Synth {
    device: wgpu::Device,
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
    /// Höhe des Ergebnisses über der Sim-Fläche, bleibt für den nächsten Stand.
    detail: wgpu::TextureView,
    formed: Arc<Formed>,
    /// Anteil neue Form (`renew`) und die Texturen des Vorgängers, bis der Auftrag sie bindet.
    renewed: wgpu::TextureView,
    old: RefCell<Option<ShapeCarry>>,
    /// Je Stufe von der feinsten an, wie `AROUND`.
    blocks: Vec<Blocks>,
    /// Gruppe 1: nur der Spiegel (`water_level`), die übrigen Felder gibt es noch nicht (`water::compute`).
    water: wgpu::BindGroup,
    pipelines: Vec<Pipeline>,
    job: RefCell<Option<Job>>,
}

/// Die Form des gezeigten Stands (`Carry`).
#[derive(Clone)]
pub struct ShapeCarry {
    detail: wgpu::TextureView,
    maps: wgpu::TextureView,
    formed: Arc<Formed>,
}

/// Aus welchen Eingängen (`Prepared`) die Form einer Sim-Zelle stammt.
#[derive(Clone, PartialEq, Debug)]
pub struct Formed {
    pub sim: Vec<f32>,
    /// `Prepared::mask`, G: Küste und Seen.
    pub exact: Vec<u8>,
}

/// Eine laufende Rechnung. Jede Stufe legt ihre Texturen erst an, wenn sie dran ist, und jeder
/// Schritt gibt seine frei, sobald er aufgezeichnet ist: die Stufen liegen nie alle
/// gleichzeitig da (bei 4096² rund 0,8 statt 1,3 GB, danach nichts).
#[derive(Default)]
struct Job {
    steps: VecDeque<Dispatch>,
    /// Nächste Stufe; nach der letzten folgen Halden und Massenbilanz.
    level: u32,
    prev: Option<Level>,
    out: Option<wgpu::TextureView>,
}

/// Ergebnis einer Stufe. `spare`: die andere Höhentextur, ihr Inhalt ist verbraucht.
struct Level {
    height: wgpu::TextureView,
    spare: wgpu::TextureView,
    flow: wgpu::TextureView,
    base: wgpu::TextureView,
    fixed: wgpu::TextureView,
}

impl Synth {
    /// `water_level` steht schon.
    pub fn new(init: &PassInit, input: Prepared) -> anyhow::Result<Synth> {
        let device = init.device;
        let res = (init.switches.get("height_res").clamp(256.0, 8192.0) as u32).next_power_of_two();
        let module = init.shaders.module(device, "fields/synth.wgsl")?;
        let w = &init.scene.manifest.world;
        let old = init.carry.and_then(|c| c.shape.clone()).filter(|old| {
            init.switches.on("surface_keep")
                && old.detail.texture().width() == res
                && old.formed.sim.len() == input.sim.len()
        });
        let now = Formed { sim: input.sim.clone(), exact: input.mask.iter().map(|m| m[1]).collect() };
        let mut lists = Vec::new();
        let (renewed, formed) = match &old {
            Some(old) => {
                let (renewed, formed, far) = renew(w.n, w.cell, &old.formed, now);
                let reach = AROUND.iter().filter(|_| init.switches.on("surface_local"));
                let list = |(k, around)| Blocks::new(device, &blocks(&far, w.n, res >> k, FEATHER[1] + around));
                lists.extend(reach.enumerate().map(list));
                (renewed, formed)
            }
            None => (vec![255; w.n * w.n], now),
        };
        let water_layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("synth water"),
            entries: &[tex_entry(2, FLOAT)],
        });
        let water = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("synth water"),
            layout: &water_layout,
            entries: &[init.fields.get("water_level")?.entry(2)],
        });
        let pipelines = PASSES
            .iter()
            .map(|&(entry, inputs, outputs, cost)| {
                let mut entries: Vec<_> = (0..inputs).map(|k| tex_entry(k, FLOAT)).collect();
                entries.extend(outputs.iter().map(|&f| storage_entry(slot(f), f)));
                let buffer = |binding, ty| buffer_entry(binding, wgpu::ShaderStages::COMPUTE, ty);
                entries.push(buffer(14, wgpu::BufferBindingType::Uniform));
                if entry.ends_with("_some") {
                    entries.push(buffer(15, wgpu::BufferBindingType::Storage { read_only: true }));
                }
                let layout =
                    device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(entry), entries: &entries });
                let groups = device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(PASS_SYNTH),
                    bind_group_layouts: &[Some(&init.layouts.frame), Some(&water_layout), None, Some(&layout)],
                    immediate_size: 0,
                });
                Pipeline { entry, cost, pipeline: frame::compute_pipeline(device, &module, &groups, entry), layout }
            })
            .collect();
        let maps = texture(device, "terrain_maps", res, F::Rgba8Unorm);
        init.fields.register("terrain_maps", Field::new(maps.clone(), world_rect(w)));
        Ok(Synth {
            device: device.clone(),
            res,
            edge: w.n as f32 * w.cell,
            sim: upload(init, "synth sim", F::R32Float, bytemuck::cast_slice(&input.sim)),
            raw: upload(init, "synth raw", F::R32Float, bytemuck::cast_slice(&input.raw)),
            mask: upload(init, "synth mask", F::Rg8Unorm, bytemuck::cast_slice(&input.mask)),
            guide: upload(init, "synth guide", F::Rg8Unorm, bytemuck::cast_slice(&input.guide)),
            area: init.fields.get("sim_area")?.view,
            bed: init.fields.get("sim_lithBed")?.view,
            province: init.fields.get("sim_lithProvince")?.view,
            cover: init.fields.get("cover")?.view,
            surface: init.fields.get("surface")?.view,
            maps,
            detail: texture(device, "synth detail", res, F::R32Float).create_view(&Default::default()),
            formed: formed.into(),
            renewed: upload(init, "synth renewed", F::R8Unorm, &renewed),
            old: old.into(),
            blocks: lists,
            water,
            pipelines,
            job: RefCell::default(),
        })
    }

    pub fn carry(&self) -> ShapeCarry {
        ShapeCarry {
            detail: self.detail.clone(),
            maps: self.maps.create_view(&Default::default()),
            formed: self.formed.clone(),
        }
    }

    /// Kantenlänge der Höhe.
    pub fn res(&self) -> u32 {
        self.res
    }

    /// Rechnet schon beim Bau, Scheibe für Scheibe im Takt von `turns`. Die Zwischenstufen belegen bis zu 1,1 GiB:
    /// Hier liegt der Rest des Renderers noch nicht daneben.
    pub fn compute(&self, init: &PassInit, turns: &Turns) -> anyhow::Result<()> {
        if !init.switches.on("surface_synth") {
            return Ok(());
        }
        self.start();
        let mut done = false;
        while !done {
            turns.slice(init, PASS_SYNTH, |pass, ms| {
                let spent;
                (done, spent) = self.record(pass, ms);
                spent
            })?;
        }
        Ok(())
    }

    /// Beginnt von vorn.
    pub fn start(&self) {
        *self.job.borrow_mut() = Some(Job::default());
    }

    /// Rechnet am Auftrag weiter, bis geschätzt `ms` verbraucht sind, mindestens einen Schritt.
    /// `true`: fertig, das Ergebnis steht in `out`. Dazu, was es geschätzt kostete (ms).
    pub fn record(&self, pass: &mut wgpu::ComputePass<'_>, ms: f32) -> (bool, f32) {
        let texels = (ms * TEXELS_PER_MS) as u64;
        let mut held = self.job.borrow_mut();
        let job = held.get_or_insert_default();
        pass.set_bind_group(1, &self.water, &[]);
        let mut spent = 0;
        loop {
            while job.steps.is_empty() {
                if job.out.is_some() {
                    return (true, spent as f32 / TEXELS_PER_MS);
                }
                self.stage(job);
            }
            let next = job.steps[0].cost;
            if spent > 0 && spent + next > texels {
                return (false, spent as f32 / TEXELS_PER_MS);
            }
            spent += next;
            let s = job.steps.pop_front().expect("eben gezählt");
            pass.set_pipeline(&s.pipeline);
            pass.set_bind_group(3, &s.group, &[]);
            pass.dispatch_workgroups(s.groups[0], s.groups[1], 1);
        }
    }

    /// Höhe (r) des fertigen Auftrags; er endet damit, seine Texturen gehören dem Aufrufer.
    pub fn take(&self) -> wgpu::TextureView {
        self.job.take().and_then(|j| j.out).expect("nach dem letzten Schritt")
    }

    /// Gröbste Stufe und Zahl der Stufen.
    fn levels(&self) -> (u32, u32) {
        let count = (self.res / COARSE.min(self.res)).ilog2() + 1;
        (self.res >> (count - 1), count)
    }

    /// Wo auf der Stufe mit `size` Texeln gerechnet wird, `None` = überall.
    fn blocks(&self, size: u32) -> Option<&Blocks> {
        // Ohne Vorgänger behält nichts seine Form, auch wenn ein Schalter die Rechnung wiederholt.
        self.old.borrow().as_ref()?;
        self.blocks.get((self.res / size).ilog2() as usize)
    }

    fn run(
        &self,
        job: &mut Job,
        entry: &str,
        inputs: &[&wgpu::TextureView],
        outputs: &[&wgpu::TextureView],
        params: [f32; 8],
    ) {
        self.run_in(job, None, entry, inputs, outputs, params);
    }

    /// Nur in `some`, sonst überall. Außerhalb bleibt im Ziel stehen, was dort stand.
    fn run_in(
        &self,
        job: &mut Job,
        some: Option<&Blocks>,
        entry: &str,
        inputs: &[&wgpu::TextureView],
        outputs: &[&wgpu::TextureView],
        params: [f32; 8],
    ) {
        if BANDED.contains(&entry) {
            let size = outputs[0].texture().size();
            let cost = PASSES.iter().find(|p| p.0 == entry).expect("in PASSES").3;
            let bands = (u64::from(size.width * size.height) * cost).div_ceil(BAND) as u32;
            let rows = size.height.div_ceil(bands).next_multiple_of(BLOCK_TEXELS);
            for from in (0..size.height).step_by(rows as usize) {
                let mut params = params;
                params[7] = from as f32;
                self.bind(job, None, entry, inputs, outputs, params, Some(rows.min(size.height - from)));
            }
            return;
        }
        self.bind(job, some, entry, inputs, outputs, params, None);
    }

    /// Ein Durchgang, `rows` hoch, sonst über das ganze Ziel.
    #[allow(clippy::too_many_arguments)]
    fn bind(
        &self,
        job: &mut Job,
        some: Option<&Blocks>,
        entry: &str,
        inputs: &[&wgpu::TextureView],
        outputs: &[&wgpu::TextureView],
        params: [f32; 8],
        rows: Option<u32>,
    ) {
        let entry = &if some.is_some() { format!("{entry}_some") } else { entry.into() };
        let p = self.pipelines.iter().find(|p| p.entry == *entry).expect("in PASSES");
        let buffer = self.device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some(entry),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        let mut entries: Vec<_> = inputs.iter().zip(0..).map(|(v, k)| view(k, *v)).collect();
        entries.extend(outputs.iter().map(|v| view(slot(v.texture().format()), *v)));
        entries.push(wgpu::BindGroupEntry { binding: 14, resource: buffer.as_entire_binding() });
        entries.extend(some.map(|b| wgpu::BindGroupEntry { binding: 15, resource: b.list.as_entire_binding() }));
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(entry),
            layout: &p.layout,
            entries: &entries,
        });
        // Wer mittelt, liest mehr Texel, als er schreibt.
        let [size, read] = [outputs[0], inputs[0]].map(|v| v.texture().size());
        let height = rows.unwrap_or(size.height);
        let texels = match rows {
            Some(rows) => u64::from(size.width * rows),
            None => u64::from(size.width * size.height).max(u64::from(read.width * read.height)),
        };
        let (groups, texels) = match some {
            Some(b) => {
                ([BLOCKS_WIDE, b.count.div_ceil(BLOCKS_WIDE)], u64::from(b.count) * u64::from(BLOCK_TEXELS.pow(2)))
            }
            None => ([size.width, height].map(|v| v.div_ceil(BLOCK_TEXELS)), texels),
        };
        job.steps.push_back(Dispatch { pipeline: p.pipeline.clone(), group, groups, cost: texels * p.cost });
    }

    fn view(&self, label: &str, size: u32, format: F) -> wgpu::TextureView {
        texture(&self.device, label, size, format).create_view(&Default::default())
    }

    /// Weichzeichner über `bind[0]`, `sigma` in Welteinheiten.
    fn blur(&self, job: &mut Job, bind: &[wgpu::TextureView; 2], sigma: f32) {
        let sigma = sigma / (self.edge / BIND_RES.min(self.levels().0) as f32);
        self.run(job, "cs_blur", &[&bind[0]], &[&bind[1]], [1.0, 0.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
        self.run(job, "cs_blur", &[&bind[1]], &[&bind[0]], [0.0, 1.0, sigma, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    /// Reiht die Schritte der nächsten Stufe ein.
    fn stage(&self, job: &mut Job) {
        let none = [0.0f32; 8];
        let (first, levels) = self.levels();
        let bind = [0, 1].map(|_| self.view("synth bind", BIND_RES.min(first), F::Rgba16Float));
        let level = job.level;
        job.level += 1;
        if level == levels {
            let last = job.prev.take().expect("mindestens eine Stufe");
            return self.finish(job, last, &bind);
        }
        let size = first << level;
        let base = self.view("synth base", size, F::R32Float);
        let fixed = self.view("synth fixed", size, F::Rgba16Float);
        self.run(job, "cs_base", &[&self.sim, &self.raw, &self.mask], &[&base], none);
        self.run(job, "cs_static", &[&base, &self.mask, &self.surface], &[&fixed], none);
        let [mut h, mut h2] = [0, 1].map(|_| self.view("synth height", size, F::Rg32Float));
        let [mut f, mut f2] = [0, 1].map(|_| self.view("synth flow", size, F::Rgba16Float));
        // Abfluss-Deckel: Hauptflüsse schneidet nicht die Synthese ein.
        let cap = 3.0f32;
        match job.prev.take() {
            None => {
                let params = [0.0, 0.0, 0.0, cap, 0.0, 0.0, 0.0, 0.0];
                self.run(job, "cs_ingest", &[&base, &self.area, &fixed, &self.guide], &[&h, &f], params);
            }
            Some(p) => {
                let inputs = [&p.height, &p.flow, &p.base, &base, &fixed, &self.guide];
                self.run(job, "cs_refine", &inputs, &[&h, &f], none);
            }
        }
        let texel = self.edge / size as f32;
        let head = std::mem::take(&mut job.steps);
        // Abtrag je Schritt ∝ Texelweite: jede Stufe schneidet Formen ihrer Größe.
        let rate = 0.020 * texel / 0.11;
        let creep = (0.006 * 0.11 / texel).min(0.3);
        // Ein Block lässt die Höhe in der anderen Textur zurück, den Fluss in derselben: nach
        // zweien wiederholt sich alles, auch die Bindungen.
        let some = self.blocks(size);
        let params = [rate, 0.5, 1.3, cap, creep, 1.35, 1.6, 0.9];
        // Der erste Schritt läuft überall: Danach steht auch außerhalb der Blöcke in beiden Texturen eine Höhe.
        self.run(job, "cs_step", &[&h, &f, &fixed, &self.bed, &self.province], &[&h2, &f2], params);
        let whole = job.steps.pop_back();
        let mut pair = Vec::new();
        for _ in 0..2 {
            for _ in 0..BLOCK {
                let inputs = [&h, &f, &fixed, &self.bed, &self.province];
                self.run_in(job, some, "cs_step", &inputs, &[&h2, &f2], params);
                std::mem::swap(&mut h, &mut h2);
                std::mem::swap(&mut f, &mut f2);
            }
            self.run(job, "cs_offset", &[&h, &base], &[&bind[0]], none);
            self.blur(job, &bind, BIND_SIGMA);
            let params = [RISE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.run_in(job, some, "cs_bind", &[&h, &bind[0], &base, &fixed], &[&h2], params);
            std::mem::swap(&mut h, &mut h2);
            pair.push(std::mem::take(&mut job.steps));
        }
        job.steps = head;
        job.steps.extend(whole);
        let blocks = BLOCKS[(level as usize).min(BLOCKS.len() - 1)];
        for block in 0..blocks {
            job.steps.extend(pair[block as usize % 2].iter().skip((block == 0) as usize).cloned());
        }
        if blocks % 2 == 1 {
            std::mem::swap(&mut h, &mut h2);
        }
        job.prev = Some(Level { height: h, spare: h2, flow: f, base, fixed });
    }

    /// Halden am Wandfuß, Karten, Massenbilanz.
    fn finish(&self, job: &mut Job, last: Level, bind: &[wgpu::TextureView; 2]) {
        let none = [0.0f32; 8];
        let Level { height, spare, flow, base, fixed } = last;
        let half = self.res / 2;
        let [mut cone, mut other] = [0, 1].map(|_| self.view("synth talus", half, F::Rgba32Float));
        let params = [1.35, 0.95, 1.05, 0.0, 0.0, 0.0, 0.0, 0.0];
        self.run(job, "cs_talus_seed", &[&height, &base, &flow, &self.cover, &fixed, &self.mask], &[&cone], params);
        let mut jump = TALUS_REACH * half / 2048;
        while jump > 0 {
            let params = [jump as f32, TALUS_SLOPE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.run(job, "cs_talus_flood", &[&cone, &height], &[&other], params);
            std::mem::swap(&mut cone, &mut other);
            jump /= 2;
        }
        let maps = self.view("synth maps", self.res, F::Rgba8Unorm);
        let params = [0.0, TALUS_SLOPE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let some = self.blocks(self.res);
        self.run_in(
            job,
            some,
            "cs_final",
            &[&height, &flow, &cone, &base, &self.mask, &self.bed, &self.province],
            &[&spare, &maps],
            params,
        );
        // Ab hier ist die Höhe der letzten Stufe verbraucht, ihr Platz nimmt das Ergebnis auf.
        for ([sigma, least], (from, to)) in SETTLE.into_iter().zip([(&spare, &height), (&height, &spare)]) {
            self.run(job, "cs_excess", &[from, &base, &fixed], &[&bind[0]], none);
            self.blur(job, bind, sigma);
            let params = [least, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.run_in(job, some, "cs_settle", &[from, &bind[0], &fixed, &base], &[to], params);
        }
        let kept = self.maps.create_view(&Default::default());
        // Ohne Vorgänger (auch wenn ein Schalter die Rechnung wiederholt) ist alles neu.
        let (was, was_maps, renewed) = match self.old.take() {
            Some(old) => (old.detail, old.maps, self.renewed.clone()),
            None => (base.clone(), maps.clone(), base.clone()),
        };
        let params = [f32::from(was != base), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let inputs = [&spare, &base, &was, &maps, &was_maps, &renewed];
        self.run(job, "cs_keep", &inputs, &[&height, &kept, &self.detail], params);
        job.out = Some(height);
    }
}

/// Nie geteilt: der gezeigte Renderer zeichnet noch, während der nächste entsteht
/// (`Synth::compute`), und ein Vorrat hielte die Zwischenstufen für immer.
fn texture(device: &wgpu::Device, label: &str, size: u32, format: F) -> wgpu::Texture {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING
        | wgpu::TextureUsages::STORAGE_BINDING
        | wgpu::TextureUsages::COPY_SRC
        // wgpu nullt jede neue Textur vor dem ersten Schreiben: ein Bildziel im
        // Render-Pass, alles andere über Kopien aus einem kleinen Puffer.
        | wgpu::TextureUsages::RENDER_ATTACHMENT;
    device.texture_own(&texture_2d(label, [size; 2], format, usage))
}

fn upload(init: &PassInit, label: &str, format: F, data: &[u8]) -> wgpu::TextureView {
    let n = init.scene.manifest.world.n as u32;
    init.device
        .texture_with(
            init.queue,
            &texture_2d(label, [n; 2], format, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST),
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

/// Welche Sim-Zellen sich neu formen (0…255) und woher danach ihre Form stammt.
///
/// Die Synthese verteilt Wasser: Ein Hang, der sich um Millimeter hebt, lenkt eine Rinne um, und
/// der Fels daneben sieht anders aus. Im Zeitraffer baute sich so jede Wand alle paar Sekunden um.
/// Deshalb behält eine Stelle ihre Form, bis die Sim-Fläche sich seit deren Entstehen um `MOVED`
/// bewegt hat oder Küste und Seeufer kamen oder gingen. Die Sim-Höhe selbst folgt immer. Bäche und
/// Pfützen zählen nicht: Sie flackern von Stand zu Stand, und ihr Bett schneidet `channel_carve`.
///
/// Dazu der Abstand jeder Zelle von der nächsten, die sich bewegt hat.
pub fn renew(n: usize, cell: f32, old: &Formed, now: Formed) -> (Vec<u8>, Formed, Vec<f32>) {
    let slope = slope(&now.sim, n, cell);
    let moved = |k: usize| {
        (now.sim[k] - old.sim[k]).abs() > MOVED * slope[k].hypot(1.0) || now.exact[k].abs_diff(old.exact[k]) > 64
    };
    let mut far: Vec<f32> = (0..n * n).map(|k| if moved(k) { 0.0 } else { f32::MAX }).collect();
    // Abstand in zwei Durchgängen (Chamfer).
    let diagonal = std::f32::consts::SQRT_2;
    for k in 0..n * n {
        let (i, j) = (k % n, k / n);
        let from = |ok: bool, back: usize, d: f32| if ok { far[k - back] + d } else { f32::MAX };
        far[k] = far[k]
            .min(from(i > 0, 1, 1.0))
            .min(from(j > 0, n, 1.0))
            .min(from(i > 0 && j > 0, n + 1, diagonal))
            .min(from(i + 1 < n && j > 0, n - 1, diagonal));
    }
    for k in (0..n * n).rev() {
        let (i, j) = (k % n, k / n);
        let from = |ok: bool, on: usize, d: f32| if ok { far[k + on] + d } else { f32::MAX };
        far[k] = far[k]
            .min(from(i + 1 < n, 1, 1.0))
            .min(from(j + 1 < n, n, 1.0))
            .min(from(i + 1 < n && j + 1 < n, n + 1, diagonal))
            .min(from(i > 0 && j + 1 < n, n - 1, diagonal));
    }
    let share: Vec<u8> =
        far.iter().map(|&d| (255.0 * (1.0 - smoothstep(FEATHER[0], FEATHER[1], d))).round() as u8).collect();
    let mix = |a: f32, b: f32, k: usize| a + (b - a) * f32::from(share[k]) / 255.0;
    let formed = Formed {
        sim: (0..n * n).map(|k| mix(old.sim[k], now.sim[k], k)).collect(),
        exact: (0..n * n).map(|k| mix(old.exact[k].into(), now.exact[k].into(), k).round() as u8).collect(),
    };
    (share, formed, far)
}

/// Blöcke einer Stufe mit `size` Texeln Kante, die näher als `reach` (Sim-Zellen) an einer bewegten Zelle liegen.
fn blocks(far: &[f32], n: usize, size: u32, reach: f32) -> Vec<u32> {
    let side = size.div_ceil(BLOCK_TEXELS);
    let cells = |b: u32| {
        let at = |b: u32| b as usize * n / side as usize;
        at(b)..(at(b + 1) + 1).min(n)
    };
    let all = (0..side).flat_map(|y| (0..side).map(move |x| [x, y]));
    let near = |&[x, y]: &[u32; 2]| cells(y).any(|j| far[j * n..][cells(x)].iter().any(|&d| d <= reach));
    all.filter(near).map(|[x, y]| x | y << 16).collect()
}

/// 3×3-Binomialfilter über ein n×n-Raster; löscht das Schachbrett genau.
fn binomial(src: &[f32], n: usize) -> Vec<f32> {
    let mut sums: Vec<f32> = Vec::with_capacity(n * n);
    for row in src.chunks_exact(n) {
        sums.extend((0..n).map(|i| 0.25 * row[i.saturating_sub(1)] + 0.5 * row[i] + 0.25 * row[(i + 1).min(n - 1)]));
    }
    let row = |j: usize| &sums[j * n..][..n];
    let mut out: Vec<f32> = Vec::with_capacity(n * n);
    for j in 0..n {
        let (above, here, below) = (row(j.saturating_sub(1)), row(j), row((j + 1).min(n - 1)));
        out.extend((0..n).map(|i| 0.25 * above[i] + 0.5 * here[i] + 0.25 * below[i]));
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Wichen sie ab, rechneten die `_some`-Durchgänge stumm in falschen Blöcken.
    #[test]
    fn blocks_match_the_shader_constants() {
        let shader = std::fs::read_to_string(crate::resources::shaders().join("fields/synth.wgsl")).unwrap();
        for (name, value) in [("BLOCK_TEXELS", BLOCK_TEXELS), ("BLOCKS_WIDE", BLOCKS_WIDE)] {
            assert!(shader.contains(&format!("const {name}: u32 = {value}u;")), "{name}");
        }
        let groups = shader.matches("@workgroup_size(").count();
        assert_eq!(shader.matches("@workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)").count(), groups);
    }

    /// Die Summe je Zeile entsteht nur einmal, jedes Bit bleibt wie bei neun Werten je Zelle, auch am Rand.
    #[test]
    fn binomial_matches_nine_samples_per_cell() {
        for n in [1usize, 2, 7, 8, 33] {
            let src: Vec<f32> = (0..n * n).map(|k| (k as f32 * 12.9898).sin() * 43.7585).collect();
            let last = n as isize - 1;
            let at = |i: isize, j: isize| src[j.clamp(0, last) as usize * n + i.clamp(0, last) as usize];
            let whole = (0..n * n).map(|k| {
                let (i, j) = ((k % n) as isize, (k / n) as isize);
                let row = |j: isize| 0.25 * at(i - 1, j) + 0.5 * at(i, j) + 0.25 * at(i + 1, j);
                0.25 * row(j - 1) + 0.5 * row(j) + 0.25 * row(j + 1)
            });
            let whole: Vec<u32> = whole.map(f32::to_bits).collect();
            let fast: Vec<u32> = binomial(&src, n).into_iter().map(f32::to_bits).collect();
            assert_eq!(fast, whole, "n = {n}");
        }
    }

    #[test]
    fn form_stays_until_the_sim_moved() {
        let n = 32;
        let still = Formed { sim: vec![5.0; n * n], exact: vec![0; n * n] };
        let (share, formed, _) = renew(n, 1.0, &still, still.clone());
        assert!(share.iter().all(|&s| s == 0) && formed == still);

        // Langsames Heben: Lange bleibt alles, dann wechselt die Stelle samt Saum auf einmal.
        let at = 16 * n + 16;
        let (mut formed, mut changes) = (still.clone(), Vec::new());
        for step in 1..=10 {
            let mut now = still.clone();
            now.sim[at] += 0.35 * MOVED * step as f32;
            let (share, next, _) = renew(n, 1.0, &formed, now.clone());
            if share[at] > 0 {
                assert_eq!((share[at], share[at + 1], share[at + 4], share[0]), (255, 255, 0, 0));
                assert!((1..255).contains(&share[at + 2]) && next.sim[at] == now.sim[at]);
                changes.push(step);
            } else {
                assert!(next == formed);
            }
            formed = next;
        }
        assert_eq!(changes, [3, 6, 9]);

        // Ein See steigt bis hierher: neu, auch ohne Höhe.
        let mut now = still.clone();
        now.exact[at] = 255;
        assert_eq!(renew(n, 1.0, &still, now).0[at], 255);
    }

    /// Gerechnet wird um jede Zelle, die sich bewegt hat, und nur dort.
    #[test]
    fn blocks_lie_around_what_moved() {
        let (n, size) = (64, 512);
        let moved = [40usize, 20];
        let far: Vec<f32> = (0..n * n).map(|k| ((k % n) as f32 - 40.0).hypot((k / n) as f32 - 20.0)).collect();
        let list = blocks(&far, n, size, 6.0);
        let has = |cell: [usize; 2]| {
            let b = cell.map(|c| (c * size as usize / n) as u32 / BLOCK_TEXELS);
            list.contains(&(b[0] | b[1] << 16))
        };
        assert!(has(moved) && has([46, 20]) && has([40, 14]), "der Umkreis fehlt");
        assert!(!has([48, 20]) && !has([40, 30]) && !has([0, 0]), "auch Stillstehendes");
        let share = list.len() as f32 / (size / BLOCK_TEXELS).pow(2) as f32;
        assert!(share < 0.05, "{share}");
        assert!(blocks(&vec![f32::MAX; n * n], n, size, 6.0).is_empty());
        assert_eq!(blocks(&vec![0.0; n * n], n, size, 6.0).len() as u32, (size / BLOCK_TEXELS).pow(2));
    }
}
