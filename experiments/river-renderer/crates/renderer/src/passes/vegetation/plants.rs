//! Standort und Bestand, gerechnet bei neuem Stand:
//! Wasserabstand (`veg_shore`) → Standort-Felder (`veg_site`, `veg_ground`) →
//! Pflanzen-Puffer für die ganze Welt.

use std::cell::{Cell, RefCell};

use crate::memory::Tracked;
use wgpu::BufferUsages as U;
use wgpu::TextureFormat as F;
use wgpu::TextureUsages as T;

use super::bind::{Kept, Recipe, Slot, group, world_texture};
use super::library::Library;
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit};

/// Kantenlänge der Standort-Felder (~5,5 m je Texel).
const SITE_RES: u32 = 2048;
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
    spare: u32,
}

/// Der Bestand des Vorgängers, bis ihn das erste Setzen übernommen hat.
struct Legacy {
    candidates: wgpu::Buffer,
    state: wgpu::Buffer,
    /// Je Rezept die Gruppe 3 mit den Feldern des Vorgängers.
    groups: Vec<wgpu::BindGroup>,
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
    candidates: wgpu::Buffer,
    state: wgpu::Buffer,
    /// Waldmaske, Sim-Höhe, Standort und Boden: das braucht der Nachfolger.
    past: [Field; 4],
    /// Schritte, die den Vorgänger lesen.
    recipes: Vec<(usize, Recipe)>,
    legacy: RefCell<Option<Legacy>>,
    /// Der Bestand steht (mindestens einmal gesetzt).
    placed: Cell<bool>,
}

impl Plants {
    pub fn new(init: &PassInit, library: &Library) -> anyhow::Result<Plants> {
        let device = init.device;
        let world = &init.scene.manifest.world;
        let rect = world_rect(world);
        let field =
            |label: &str, format, usage| Field::new(world_texture(device, label, SITE_RES, 1, format, usage), rect);
        let shore = field("veg_shore", F::Rgba16Float, T::STORAGE_BINDING);
        let shore_tmp = field("veg shore tmp", F::Rgba16Float, T::STORAGE_BINDING);
        let site = field("veg_site", F::Rgba8Unorm, T::STORAGE_BINDING | T::COPY_SRC);
        let ground = field("veg_ground", F::Rgba8Unorm, T::STORAGE_BINDING | T::COPY_SRC);

        let storage = |label, size, extra| {
            device.buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: U::STORAGE | U::COPY_DST | U::COPY_SRC | extra,
                mapped_at_creation: false,
            })
        };
        let buffer = storage("plants", MAX_PLANTS * PLANT_BYTES, U::empty());
        let counter = storage("plant counter", 64, U::INDIRECT);
        let cells = |cell: f32| (rect[3] / cell).ceil() as u32;
        let trees = cells(TREE_CELL) as u64 * cells(TREE_CELL) as u64;
        let candidates = storage("tree candidates", trees * CANDIDATE_BYTES, U::empty());
        let state = storage("tree state", trees * 4, U::empty());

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

        // Ohne Vorgänger: `on` = 0, die alten Felder sind die neuen und werden nicht gelesen.
        let memory = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("veg memory"),
            contents: bytemuck::bytes_of(&Memory { years: 0.0, on: 0.0, salt: 0, spare: 0 }),
            usage: U::UNIFORM,
        });
        let forest = init.fields.get("forest")?;
        let heights = init.fields.get("heights")?;
        let blank = Field::new(world_texture(device, "veg blank", 1, 1, F::Rgba8Unorm, T::empty()), rect);
        let past = [
            (16, Slot::Field(&forest)),
            (17, Slot::Field(&forest)),
            (18, Slot::Field(&heights)),
            (19, Slot::Field(&heights)),
            (MEMORY, Slot::Uniform(&memory)),
        ];

        let mut recipes = Vec::new();
        let mut steps = Vec::new();
        let mut step = |file: &str, entry: &str, groups: u32, rounds: u32, slots: &[(u32, Slot)]| {
            let module = init.shaders.module(device, file)?;
            let (layout, group) = group(device, entry, slots);
            let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&layout)), entry);
            if slots.iter().any(|(k, _)| *k == MEMORY) {
                recipes.push((steps.len(), Recipe::new(layout, slots)));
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

        let past = [forest.clone(), heights.clone(), site.clone(), ground.clone()];
        for (name, f) in [("veg_shore", shore), ("veg_site", site), ("veg_ground", ground)] {
            init.fields.register(name, f);
        }
        Ok(Plants {
            buffer,
            counter,
            steps,
            candidates,
            state,
            past,
            recipes,
            legacy: RefCell::new(None),
            placed: Cell::new(false),
        })
    }

    /// Das nächste Setzen führt den Bestand von `old` weiter, der `years` Jahre älter ist
    /// (memory.wgsl). Beide Stände gehören zur selben Welt.
    pub fn inherit(&self, device: &wgpu::Device, old: &Plants, years: f32, salt: u32) {
        if !old.placed.get() || old.state.size() != self.state.size() {
            return;
        }
        let memory = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("veg memory"),
            contents: bytemuck::bytes_of(&Memory { years, on: 1.0, salt, spare: 0 }),
            usage: U::UNIFORM,
        });
        let [forest, heights, site, ground] = old.past.each_ref().map(|f| Kept::View(f.view.clone()));
        let then = [(17, forest), (19, heights), (MEMORY, Kept::Buffer(memory)), (21, site), (22, ground)];
        *self.legacy.borrow_mut() = Some(Legacy {
            candidates: old.candidates.clone(),
            state: old.state.clone(),
            groups: self.recipes.iter().map(|(_, r)| r.with(device, &then)).collect(),
        });
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        encoder.clear_buffer(&self.counter, 0, None);
        let legacy = self.legacy.take();
        if let Some(old) = &legacy {
            encoder.copy_buffer_to_buffer(&old.candidates, 0, &self.candidates, 0, None);
            encoder.copy_buffer_to_buffer(&old.state, 0, &self.state, 0, None);
        }
        self.placed.set(true);
        let mut pass = ctx.compute(encoder, "fields/veg_plants");
        for (k, s) in self.steps.iter().enumerate() {
            let recipe = self.recipes.iter().position(|(step, _)| *step == k);
            let group = legacy.as_ref().zip(recipe).map_or(&s.group, |(old, r)| &old.groups[r]);
            pass.set_pipeline(&s.pipeline);
            pass.set_bind_group(3, group, &[]);
            for _ in 0..s.rounds {
                pass.dispatch_workgroups(s.groups, s.groups, 1);
            }
        }
    }
}
