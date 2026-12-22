//! Standort und Bestand, gerechnet bei neuem Stand:
//! Wasserabstand (`veg_shore`) → Standort-Felder (`veg_site`, `veg_ground`) →
//! Pflanzen-Puffer für die ganze Welt.

use crate::memory::Tracked;
use wgpu::BufferUsages as U;
use wgpu::TextureFormat as F;
use wgpu::TextureUsages as T;

use super::bind::{Slot, group, world_texture};
use super::library::Library;
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit};

/// Kantenlänge der Standort-Felder (~5,5 m je Texel).
const SITE_RES: u32 = 2048;
/// Platz im Pflanzen-Puffer (Welt + Bodenbewuchs eines Bilds).
pub const MAX_PLANTS: u64 = 1 << 21;
const PLANT_BYTES: u64 = 32;
const CANDIDATE_BYTES: u64 = 32;
/// Gegenstücke in place.wgsl.
const TREE_CELL: f32 = 0.075;
const UNDER_CELL: f32 = 0.042;
const CLUMP_CELL: f32 = 0.30;
const THICKET_CELL: f32 = 0.18;
/// Runden der Kronen-Konkurrenz; nach ~8 ist nichts mehr offen.
const COMPETE_ROUNDS: u32 = 14;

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

        let mut steps = Vec::new();
        let mut step = |file: &str, entry: &str, groups: u32, rounds: u32, slots: &[(u32, Slot)]| {
            let module = init.shaders.module(device, file)?;
            let (layout, group) = group(device, entry, slots);
            let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&layout)), entry);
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
        let forest = get("forest")?;
        slots.push((13, Slot::Field(&forest)));
        // Sichtbare Fläche und was daliegt (fields/relief), vor dem Bewuchs gerechnet.
        let (top, weights) = (get("surface_top")?, get("relief_weights")?);
        slots.extend([(14, Slot::Field(&top)), (15, Slot::Field(&weights))]);
        slots.extend(inputs.iter().enumerate().map(|(k, f)| (k as u32 + 2, Slot::Field(f))));
        slots.extend([(10, Slot::Out(&site.view)), (11, Slot::Out(&ground.view))]);
        step("passes/vegetation/site.wgsl", "cs_site", texels, 1, &slots)?;

        const PLACE: &str = "passes/vegetation/place.wgsl";
        let (fs, fg, fw) = ((0, Slot::Field(&site)), (1, Slot::Field(&ground)), (2, Slot::Field(&shore)));
        let grid = |cell| cells(cell).div_ceil(8);
        let (hulls, cand) = ((3, Slot::Read(&library.hulls)), (4, Slot::Write(&candidates)));
        let (st, out, cnt) = ((5, Slot::Write(&state)), (6, Slot::Write(&buffer)), (7, Slot::Write(&counter)));
        let slots = [fs, fg, fw, hulls, cand, st, out, cnt, (8, Slot::Field(&top))];
        step(PLACE, "cs_candidates", grid(TREE_CELL), 1, &slots)?;
        step(PLACE, "cs_compete", grid(TREE_CELL), COMPETE_ROUNDS, &slots)?;
        step(PLACE, "cs_emit", grid(TREE_CELL), 1, &slots)?;
        step(PLACE, "cs_under", grid(UNDER_CELL), 1, &slots)?;
        step(PLACE, "cs_clumps", grid(CLUMP_CELL), 1, &slots)?;
        step(PLACE, "cs_thickets", grid(THICKET_CELL), 1, &slots)?;
        step(PLACE, "cs_finish", 1, 1, &slots)?;

        for (name, f) in [("veg_shore", shore), ("veg_site", site), ("veg_ground", ground)] {
            init.fields.register(name, f);
        }
        Ok(Plants { buffer, counter, steps })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        encoder.clear_buffer(&self.counter, 0, None);
        let mut pass = ctx.compute(encoder, "fields/veg_plants");
        for s in &self.steps {
            pass.set_pipeline(&s.pipeline);
            pass.set_bind_group(3, &s.group, &[]);
            for _ in 0..s.rounds {
                pass.dispatch_workgroups(s.groups, s.groups, 1);
            }
        }
    }
}
