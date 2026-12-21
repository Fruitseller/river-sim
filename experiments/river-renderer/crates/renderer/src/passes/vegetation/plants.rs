//! Standort und Bestand, gerechnet bei neuem Stand (`fields_dirty`):
//! Wasserabstand (`veg_shore`) → Standort-Felder (`veg_site`, `veg_ground`) →
//! Pflanzen-Puffer für die ganze Welt.

use wgpu::BufferUsages as U;
use wgpu::TextureFormat as F;
use wgpu::TextureUsages as T;
use wgpu::util::DeviceExt;

use super::bind::{Slot, group, world_texture};
use super::library::Library;
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit};

/// Kantenlänge der Standort-Felder (~5,5 m je Texel).
const SITE_RES: u32 = 2048;
/// Platz im Pflanzen-Puffer; Nummern haben 24 Bit.
const MAX_PLANTS: u64 = 1 << 21;
const PLANT_BYTES: u64 = 32;
const CANDIDATE_BYTES: u64 = 32;
/// Gegenstück `TREE_CELL`/`UNDER_CELL` in place.wgsl.
const TREE_CELL: f32 = 0.065;
const UNDER_CELL: f32 = 0.055;
/// Runden der Kronen-Konkurrenz; nach ~8 ist nichts mehr offen.
const COMPETE_ROUNDS: u32 = 14;

struct Step {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    groups: u32,
    rounds: u32,
}

struct MaskMesh {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

pub struct Plants {
    /// `Plant` je Eintrag, s. veg.wgsl.
    pub buffer: wgpu::Buffer,
    /// Zähler und indirekte Argumente, s. `cs_finish`.
    pub counter: wgpu::Buffer,
    mask: wgpu::TextureView,
    mask_meshes: Vec<MaskMesh>,
    steps: Vec<Step>,
}

impl Plants {
    pub fn new(init: &PassInit, library: &Library) -> anyhow::Result<Plants> {
        let device = init.device;
        let world = &init.scene.manifest.world;
        let rect = world_rect(world);
        let field =
            |label: &str, format, usage| Field::new(world_texture(device, label, SITE_RES, 1, format, usage), rect);
        let mask = field("veg shore mask", F::Rgba8Unorm, T::RENDER_ATTACHMENT);
        let shore = field("veg_shore", F::Rgba16Float, T::STORAGE_BINDING);
        let shore_tmp = field("veg shore tmp", F::Rgba16Float, T::STORAGE_BINDING);
        let site = field("veg_site", F::Rgba8Unorm, T::STORAGE_BINDING);
        let ground = field("veg_ground", F::Rgba8Unorm, T::STORAGE_BINDING);

        let storage = |label, size, extra| {
            device.create_buffer(&wgpu::BufferDescriptor {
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
        let bands = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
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
        step(
            SHORE,
            "cs_seed",
            texels,
            1,
            &[
                (0, Slot::Field(&mask)),
                (1, Slot::Field(&get("filled")?)),
                (2, Slot::Field(&get("water")?)),
                (4, Slot::Out(&shore.view)),
                (5, Slot::Field(&get("heights")?)),
            ],
        )?;
        step(SHORE, "cs_rows", texels, 1, &[(3, Slot::Field(&shore)), (4, Slot::Out(&shore_tmp.view))])?;
        step(SHORE, "cs_cols", texels, 1, &[(3, Slot::Field(&shore_tmp)), (4, Slot::Out(&shore.view))])?;
        let inputs = ["sim_veg", "sim_riparian", "sim_barAge", "sim_rain", "surface", "cover", "color", "flow"];
        let inputs = inputs.map(get).into_iter().collect::<anyhow::Result<Vec<_>>>()?;
        let mut slots = vec![(0, Slot::Uniform(&bands)), (1, Slot::Field(&shore))];
        slots.extend(inputs.iter().enumerate().map(|(k, f)| (k as u32 + 2, Slot::Field(f))));
        let filled = get("filled")?;
        slots.extend([(10, Slot::Out(&site.view)), (11, Slot::Out(&ground.view)), (12, Slot::Field(&filled))]);
        step("passes/vegetation/site.wgsl", "cs_site", texels, 1, &slots)?;

        const PLACE: &str = "passes/vegetation/place.wgsl";
        let (fs, fg, fw) = ((0, Slot::Field(&site)), (1, Slot::Field(&ground)), (2, Slot::Field(&shore)));
        let grid = |cell| cells(cell).div_ceil(8);
        let (hulls, cand) = ((3, Slot::Read(&library.hulls)), (4, Slot::Write(&candidates)));
        let (st, out, cnt) = ((5, Slot::Write(&state)), (6, Slot::Write(&buffer)), (7, Slot::Write(&counter)));
        let slots = [fs, fg, fw, hulls, cand, st, out, cnt];
        step(PLACE, "cs_candidates", grid(TREE_CELL), 1, &slots)?;
        step(PLACE, "cs_compete", grid(TREE_CELL), COMPETE_ROUNDS, &slots)?;
        step(PLACE, "cs_emit", grid(TREE_CELL), 1, &slots)?;
        step(PLACE, "cs_under", grid(UNDER_CELL), 1, &slots)?;
        step(PLACE, "cs_finish", 1, 1, &slots)?;

        let mut mask_meshes = Vec::new();
        for (name, channel) in [("corridor", 1.0), ("ribbon", 0.0)] {
            mask_meshes.extend(mask_mesh(init, name, channel)?);
        }
        for (name, f) in [("veg_shore", shore), ("veg_site", site), ("veg_ground", ground)] {
            init.fields.register(name, f);
        }
        Ok(Plants { buffer, counter, mask: mask.view, mask_meshes, steps })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        encoder.clear_buffer(&self.counter, 0, None);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("veg shore mask"),
                color_attachments: &[frame::color_attachment(&self.mask, true)],
                timestamp_writes: ctx.timestamps("fields/veg_mask"),
                ..Default::default()
            });
            pass.set_bind_group(0, ctx.frame, &[]);
            pass.set_bind_group(1, ctx.surface, &[]);
            for m in &self.mask_meshes {
                pass.set_pipeline(&m.pipeline);
                pass.set_vertex_buffer(0, m.vertices.slice(..));
                pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.count, 0, 0..1);
            }
        }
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

/// Mesh `ribbon`/`corridor` des Exports (Name oder Positionspuffer `<name>_verts`).
fn mask_mesh(init: &PassInit, name: &str, channel: f64) -> anyhow::Result<Option<MaskMesh>> {
    let meshes = &init.scene.manifest.meshes;
    let pos = format!("{name}_verts");
    let key = meshes
        .get_key_value(name)
        .or_else(|| meshes.iter().find(|(_, d)| d.attributes.get("position") == Some(&pos)))
        .map(|(k, _)| k.clone());
    let Some(key) = key else { return Ok(None) };
    let (mut positions, indices) = init.scene.mesh(&key)?;
    // Der Band-Typ (UV2.x) reist in der hier unnützen Höhe.
    let kinds = init.scene.buffer(&format!("{name}_uv2s")).ok().map(|b| b.f32s()).transpose()?;
    for (k, p) in positions.iter_mut().enumerate() {
        p[1] = kinds.as_ref().and_then(|v| v.get(2 * k)).copied().unwrap_or(0.0);
    }
    if indices.is_empty() {
        return Ok(None);
    }
    let device = init.device;
    let module = init.shaders.module(device, "passes/vegetation/shore_mask.wgsl")?;
    let options = wgpu::PipelineCompilationOptions { constants: &[("CHANNEL", channel)], ..Default::default() };
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("veg shore mask"),
        layout: Some(&init.layouts.world(device, None)),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: options.clone(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
            })],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: options,
            targets: &[Some(F::Rgba8Unorm.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    Ok(Some(MaskMesh {
        pipeline,
        vertices: frame::vertex_buffer(device, name, bytemuck::cast_slice(&positions)),
        count: indices.len() as u32,
        indices: frame::index_buffer(device, name, &indices),
    }))
}
