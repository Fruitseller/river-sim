//! Standort und Bestand, gerechnet bei neuem Stand:
//! Wasserabstand (`veg_shore`) → Standort-Felder (`veg_site`, `veg_ground`) →
//! Pflanzen-Puffer für die ganze Welt.

use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::memory::Tracked;
use wgpu::BufferUsages as U;
use wgpu::TextureFormat as F;
use wgpu::TextureUsages as T;

use super::bind::{Slot, group, rebind, world_texture};
use super::library::Library;
use super::matching::Matching;
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit, texture_2d};

/// Kantenlänge der Standort-Felder (~5,5 m je Texel).
const SITE_RES: u32 = 2048;
/// Die ersten Schritte rechnen Karten (`cs_seed` … `cs_site`), die übrigen Pflanzen.
const SITE_STEPS: usize = 4;
/// Platz im Pflanzen-Puffer (Welt + Bodenbewuchs eines Bilds).
pub const MAX_PLANTS: u64 = 1 << 21;
const PLANT_BYTES: u64 = 32;
const CANDIDATE_BYTES: u64 = 32;
/// Bindung des Uniforms in memory.wgsl.
const MEMORY: u32 = 20;
/// Gegenstücke in place.wgsl.
const TREE_CELL: f32 = 0.075;
const UNDER_CELL: f32 = 0.042;
const CLUMP_CELL: f32 = 0.30;
const THICKET_CELL: f32 = 0.18;
/// Runden der Kronen-Konkurrenz; nach ~8 ist nichts mehr offen.
const COMPETE_ROUNDS: u32 = 14;

/// Uniform in memory.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Memory {
    /// Jahre seit dem Vorgänger.
    years: f32,
    on: f32,
    salt: u32,
    /// Ausstehender Übergang des Vorgängers beim Abgleich; schreibt `settle`.
    left: f32,
}

/// Der Bestand eines Stands, wie ihn der nächste weiterführt (memory.wgsl).
#[derive(Clone)]
pub struct FloraCarry {
    /// Der gesetzte Bestand und sein Zähler: der Nachfolger gleicht seinen damit ab.
    pub(super) plants: wgpu::Buffer,
    pub(super) counter: wgpu::Buffer,
    candidates: wgpu::Buffer,
    state: wgpu::Buffer,
    /// Aus welchem Jahr (`f64`) der Bestand in diesen beiden ist. Teilen sich Stände die Puffer (`pool`), teilen sie auch
    /// das: Gesetzt hat ihn womöglich ein Nachfolger, der nie zu sehen war.
    stock: Arc<AtomicU64>,
    /// Waldmaske, Sim-Höhe, Standort und Boden.
    pub(super) fields: [Field; 4],
    /// Strömung: welche Bäume den Blick auf einen Lauf freigeben (`river_sight`). Die Ufer dazu stehen in `past_shore`.
    pub(super) flow: Field,
    /// Verschiebung V und Wasserspiegel: was ein Strich schon geräumt hat.
    pub(super) dug: [Field; 2],
    /// Sim-Höhe SEINES Vorgängers (ohne: die eigene) und wie viel vom Übergang daraus noch aussteht.
    pub(super) before: Field,
    pub(super) left: Arc<AtomicU32>,
    /// Wasserabstand und Kronenfeld: Wiese und Licht mischen sie mit den neuen.
    pub shore: Field,
    pub crown: Option<Field>,
    /// Der Bestand steht: ein Stand, der nie ein Bild zeigte, hat keinen.
    placed: Arc<AtomicBool>,
}

/// Der Vorgänger, bis das erste Setzen ihn übernommen und abgeglichen hat.
struct Legacy {
    from: FloraCarry,
    matching: Matching,
    /// Statt der eigenen Gruppe 3: Schritt und Gruppe mit den Feldern des Vorgängers.
    groups: Vec<(usize, wgpu::BindGroup)>,
    /// `Memory` beim Setzen: zählt die Jahre seit `FloraCarry::stock`.
    since: wgpu::Buffer,
}

impl Legacy {
    fn stands(&self) -> bool {
        self.from.placed.load(Ordering::Relaxed)
    }
}

struct Step {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    groups: u32,
    rounds: u32,
}

pub struct Plants {
    /// `Plant` je Eintrag, s. veg.wgsl.
    pub buffer: wgpu::Buffer,
    /// Zähler und indirekte Argumente, s. `cs_finish`.
    pub counter: wgpu::Buffer,
    steps: Vec<Step>,
    own: FloraCarry,
    year: f64,
    legacy: RefCell<Option<Legacy>>,
}

impl Plants {
    pub fn new(init: &PassInit, library: &Library) -> anyhow::Result<Plants> {
        let device = init.device;
        let world = &init.scene.manifest.world;
        let rect = world_rect(world);
        let field =
            |label: &str, format, usage| Field::new(world_texture(device, label, SITE_RES, 1, format, usage), rect);
        let shore = field("veg_shore", F::Rgba16Float, T::STORAGE_BINDING);
        // Füllt und liest `sites` in einem Zug, der Nachfolger darf dieselbe nehmen.
        let usage = T::STORAGE_BINDING | T::TEXTURE_BINDING;
        let shore_tmp = device.texture(&texture_2d("veg shore tmp", [SITE_RES; 2], F::Rgba16Float, usage));
        let shore_tmp = Field::new(shore_tmp, rect);
        // Diese liest auch der nächste Stand (`FloraCarry`).
        let kept = |label: &str| field(label, F::Rgba8Unorm, T::STORAGE_BINDING | T::COPY_SRC);
        let (site, ground) = (kept("veg_site"), kept("veg_ground"));

        let storage = |label, size, extra| device.buffer(label, size, U::STORAGE | U::COPY_DST | U::COPY_SRC | extra);
        let buffer = storage("plants", MAX_PLANTS * PLANT_BYTES, U::empty());
        let counter = storage("plant counter", 64, U::INDIRECT);
        let cells = |cell: f32| (rect[3] / cell).ceil() as u32;
        let trees = cells(TREE_CELL) as u64 * cells(TREE_CELL) as u64;
        // Der Nachfolger führt den Bestand in denselben Puffern weiter: Gelesen werden sie nur beim Setzen.
        let handed = |label, size| device.buffer_refilled(label, size, U::STORAGE | U::COPY_DST | U::COPY_SRC);
        let (candidates, state) = (handed("tree candidates", trees * CANDIDATE_BYTES), handed("tree state", trees * 4));

        let hs = world.height_scale;
        let bands = match init.scene.buffer("bands") {
            Ok(b) => b.f32s()?.iter().map(|h| h * hs).collect(),
            // Ohne Höhenbänder (Synth-Szene): Mittelgebirge ohne Waldgrenze.
            Err(_) => [0.55, 0.8, 0.6, 0.8, 0.7, 0.9, 0.2, 0.5].map(|h| h * hs).to_vec(),
        };
        anyhow::ensure!(bands.len() == 8, "`bands`: 8 Werte erwartet, {} gefunden", bands.len());
        let bands = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("height bands"),
            contents: bytemuck::cast_slice(&bands),
            usage: U::UNIFORM,
        });

        let memory = |m: Memory| {
            device.buffer_with(&wgpu::util::BufferInitDescriptor {
                label: Some("veg memory"),
                contents: bytemuck::bytes_of(&m),
                usage: U::UNIFORM | U::COPY_DST,
            })
        };
        // Ohne Vorgänger: `on` = 0, seine Felder werden nicht gelesen.
        let none = memory(Memory { years: 0.0, on: 0.0, salt: 0, left: 0.0 });
        let forest = init.fields.get("forest")?;
        let heights = init.fields.get("heights")?;
        let blank = Field::new(world_texture(device, "veg blank", 1, 1, F::Rgba8Unorm, T::empty()), rect);
        let past = [
            (16, Slot::Field(&forest)),
            (17, Slot::Field(&forest)),
            (18, Slot::Field(&heights)),
            (19, Slot::Field(&heights)),
            (MEMORY, Slot::Uniform(&none)),
        ];

        // Der Vorgänger, und was die Schritte mit `MEMORY` von ihm binden, solange er noch steht.
        let old = init.carry.and_then(|c| {
            let from = c.flora.clone()?;
            let m = Memory { years: c.years(world), on: 1.0, salt: world.year as u32, left: 0.0 };
            Some((from, [memory(m), memory(m)]))
        });
        let then = old.as_ref().map(|(from, memories)| {
            let [forest, heights, site, ground] = from.fields.each_ref().map(Slot::Field);
            memories
                .each_ref()
                .map(|memory| [(17, forest), (19, heights), (MEMORY, Slot::Uniform(memory)), (21, site), (22, ground)])
        });

        let mut rebound = Vec::new();
        let mut steps = Vec::new();
        let mut step = |file: &str, entry: &str, groups: u32, rounds: u32, slots: &[(u32, Slot)]| {
            let module = init.shaders.module(device, file)?;
            let (layout, group) = group(device, entry, slots);
            let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&layout)), entry);
            if let Some([then, placing]) = &then
                && slots.iter().any(|(k, _)| *k == MEMORY)
            {
                let then = if entry == "cs_candidates" { placing } else { then };
                rebound.push((steps.len(), rebind(device, &layout, slots, then)));
            }
            steps.push(Step { pipeline, group, groups, rounds });
            anyhow::Ok(())
        };
        let get = |name| init.fields.get(name);
        let texels = SITE_RES / 8;
        const SHORE: &str = "passes/vegetation/shore.wgsl";
        step(SHORE, "cs_seed", texels, 1, &[(4, Slot::Out(&shore.view))])?;
        step(SHORE, "cs_rows", texels, 1, &[(3, Slot::Field(&shore)), (4, Slot::Out(&shore_tmp.view))])?;
        step(SHORE, "cs_cols", texels, 1, &[(3, Slot::Field(&shore_tmp)), (4, Slot::Out(&shore.view))])?;
        let inputs = ["sim_veg", "sim_riparian", "sim_barAge", "sim_rain", "surface", "cover", "color", "flow"];
        let inputs = inputs.map(get).into_iter().collect::<anyhow::Result<Vec<_>>>()?;
        let mut slots = vec![(0, Slot::Uniform(&bands)), (1, Slot::Field(&shore))];
        // Sichtbare Fläche und was daliegt (fields/relief), vor dem Bewuchs gerechnet.
        let (top, weights) = (get("surface_top")?, get("relief_weights")?);
        slots.extend([(14, Slot::Field(&top)), (15, Slot::Field(&weights))]);
        slots.extend(inputs.iter().enumerate().map(|(k, f)| (k as u32 + 2, Slot::Field(f))));
        slots.extend([(10, Slot::Out(&site.view)), (11, Slot::Out(&ground.view))]);
        slots.extend(past);
        slots.extend([(21, Slot::Field(&blank)), (22, Slot::Field(&blank))]);
        step("passes/vegetation/site.wgsl", "cs_site", texels, 1, &slots)?;

        const PLACE: &str = "passes/vegetation/place.wgsl";
        let (fs, fg, fw) = ((0, Slot::Field(&site)), (1, Slot::Field(&ground)), (2, Slot::Field(&shore)));
        let grid = |cell| cells(cell).div_ceil(8);
        let (hulls, cand) = ((3, Slot::Read(&library.hulls)), (4, Slot::Write(&candidates)));
        let (st, out, cnt) = ((5, Slot::Write(&state)), (6, Slot::Write(&buffer)), (7, Slot::Write(&counter)));
        let slots = [fs, fg, fw, hulls, cand, st, out, cnt, (8, Slot::Field(&top))];
        step(PLACE, "cs_candidates", grid(TREE_CELL), 1, &[&slots[..], &past[..]].concat())?;
        step(PLACE, "cs_compete", grid(TREE_CELL), COMPETE_ROUNDS, &slots)?;
        step(PLACE, "cs_emit", grid(TREE_CELL), 1, &slots)?;
        step(PLACE, "cs_under", grid(UNDER_CELL), 1, &slots)?;
        step(PLACE, "cs_clumps", grid(CLUMP_CELL), 1, &slots)?;
        step(PLACE, "cs_thickets", grid(THICKET_CELL), 1, &slots)?;
        step(PLACE, "cs_finish", 1, 1, &slots)?;

        let own = FloraCarry {
            shore: shore.clone(),
            crown: None,
            flow: get("flow_velocity")?,
            dug: [get("lift")?, get("water_level")?],
            before: old.as_ref().map_or(&heights, |(from, _)| &from.fields[1]).clone(),
            left: Default::default(),
            plants: buffer.clone(),
            counter: counter.clone(),
            stock: match &old {
                Some((from, _)) if from.state == state => from.stock.clone(),
                _ => Default::default(),
            },
            fields: [forest.clone(), heights.clone(), site.clone(), ground.clone()],
            candidates,
            state,
            placed: Default::default(),
        };
        for (name, f) in [("veg_shore", shore), ("veg_site", site), ("veg_ground", ground)] {
            init.fields.register(name, f);
        }
        let legacy = old.map(|(from, [memory, since])| {
            let changes = [
                (16, Slot::Field(&forest)),
                (17, Slot::Field(&from.fields[0])),
                (18, Slot::Field(&heights)),
                (19, Slot::Field(&from.fields[1])),
                (MEMORY, Slot::Uniform(&memory)),
            ];
            let matching = Matching::new(init, &from, &buffer, &counter, &top, &changes, memory.clone())?;
            anyhow::Ok(Legacy { from, matching, groups: rebound, since })
        });
        let legacy = legacy.transpose()?;
        Ok(Plants { buffer, counter, steps, own, year: world.year, legacy: RefCell::new(legacy) })
    }

    pub fn carry(&self) -> FloraCarry {
        self.own.clone()
    }

    /// Je Bild: wie viel vom Übergang noch aussteht, für den Abgleich des Nachfolgers.
    pub fn gliding(&self, left: f32) {
        self.own.left.store(left.to_bits(), Ordering::Relaxed);
    }

    /// Sim-Höhen dieses und des vorigen Stands.
    pub fn heights(&self) -> [&Field; 2] {
        [&self.own.fields[1], &self.own.before]
    }

    /// Ufer, Standort und Boden; danach setzt `place` die Pflanzen darauf.
    pub fn sites(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        self.run(encoder, ctx, 0..SITE_STEPS, self.legacy.borrow().as_ref());
    }

    pub fn place(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        encoder.clear_buffer(&self.counter, 0, None);
        let legacy = self.legacy.borrow();
        let first = !self.own.placed.swap(true, Ordering::Relaxed);
        if let Some(Legacy { from, since, .. }) = legacy.as_ref().filter(|old| old.stands()) {
            let years = (self.year - f64::from_bits(from.stock.load(Ordering::Relaxed))).max(0.0) as f32;
            ctx.queue.write_buffer(since, 0, bytemuck::bytes_of(&years));
            for (from, to) in [(&from.candidates, &self.own.candidates), (&from.state, &self.own.state)] {
                if from != to {
                    encoder.copy_buffer_to_buffer(from, 0, to, 0, None);
                }
            }
        } else if first {
            // Aus dem Vorrat (`pool`) kann noch der Bestand einer anderen Welt darin liegen.
            encoder.clear_buffer(&self.own.candidates, 0, None);
            encoder.clear_buffer(&self.own.state, 0, None);
        }
        self.own.stock.store(self.year.to_bits(), Ordering::Relaxed);
        self.run(encoder, ctx, SITE_STEPS..self.steps.len(), legacy.as_ref());
    }

    /// Nach `place`: gleicht den Bestand mit dem Vorgänger ab und lässt diesen los.
    pub fn settle(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let legacy = self.legacy.take();
        if let Some(old) = legacy.filter(|old| old.stands() && ctx.switches.on("veg_settle")) {
            let left = f32::from_bits(old.from.left.load(Ordering::Relaxed));
            old.matching.record(encoder, ctx, left);
            // Wegfallende sind dazugekommen: `cs_finish` zählt noch einmal.
            self.run(encoder, ctx, self.steps.len() - 1..self.steps.len(), None);
        }
    }

    fn run(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, steps: Range<usize>, legacy: Option<&Legacy>) {
        let legacy = legacy.filter(|old| old.stands());
        let mut pass = ctx.compute(encoder, "fields/veg_plants");
        for k in steps {
            let s = &self.steps[k];
            let old = legacy.iter().flat_map(|old| &old.groups).find(|(step, _)| *step == k);
            pass.set_pipeline(&s.pipeline);
            pass.set_bind_group(3, old.map_or(&s.group, |(_, group)| group), &[]);
            for _ in 0..s.rounds {
                pass.dispatch_workgroups(s.groups, s.groups, 1);
            }
        }
    }
}
