//! Vegetation: Bäume, Büsche, Schilf (Stufe `geometry`, Klasse `vegetation`)
//! samt ihrer Felder. Ablauf je Bild:
//!
//! 1. `prepare`, bei neuem Stand: Standort aus den Sim-Feldern, dann alle
//!    Pflanzen der Welt in EINEN Puffer (`plants.rs`, ortsfest, ohne Kamera).
//! 2. `prepare`, jedes Bild: Auswahl und LOD (`cull.wgsl`) in dicht gepackte
//!    Instanzlisten je Mesh × Stufe; Kronenfeld `crown` (`crown.rs`).
//!    Gras und Kraut um die Kamera (`meadow.rs`).
//! 3. `draw`: ein indirekter Aufruf je Mesh × Stufe, einer für die Wiese.
//! 4. `shade`: Vorschau der Baumschatten, bis `passes/light` `crown` liest.
//!
//! Meshes kommen nur aus `library.rs`.

mod bind;
mod crown;
pub mod library;
mod meadow;
mod plants;

use bind::{Slot, group};
use wgpu::BufferUsages as U;

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;
use library::Library;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "vegetation", default: 1.0, doc: "Bäume, Büsche, Schilf zeichnen (samt Kronenfeld)" },
    Switch { name: "veg_meadow", default: 1.0, doc: "Bodenbewuchs in der Nähe: Gras, Kraut, Blüten" },
    Switch { name: "veg_shade", default: 1.0, doc: "Vorschau: Baumschatten aus dem Kronenfeld (bis passes/light sie liefert)" },
    Switch { name: "veg_size", default: 1.0, doc: "Baumgröße, Faktor auf die Weltgröße" },
    Switch { name: "veg_symbol", default: 1.45, doc: "Kartensymbol: größter Faktor ferner Bäume (1 = aus)" },
    Switch { name: "veg_thin", default: 1.0, doc: "Ausdünnung mit dem Kartensymbol, Exponent (2 = Fläche bleibt)" },
    Switch { name: "veg_lod", default: 1.0, doc: "LOD-Qualität: Faktor auf die Pixelhöhe der Stufen" },
    Switch { name: "veg_wind", default: 1.0, doc: "Wind" },
    Switch { name: "veg_ao", default: 0.75, doc: "Kronen-Eigenverschattung in der Albedo" },
    Switch { name: "veg_debug", default: 0.0, doc: "Falschfarben mit debug_view=1: 1 Art, 2 Alter, 3 Rang" },
];

/// Einträge der Instanzlisten je Bild (Übergänge zählen doppelt).
const MAX_VISIBLE: u64 = 3 << 20;

pub struct VegetationPass {
    library: Library,
    plants: plants::Plants,
    crown: crown::Crown,
    meadow: meadow::Meadow,
    counts_clear: wgpu::ComputePipeline,
    counts: wgpu::ComputePipeline,
    offsets: wgpu::ComputePipeline,
    write: wgpu::ComputePipeline,
    cull_group: wgpu::BindGroup,
    args: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    draw_group: wgpu::BindGroup,
    shade: wgpu::RenderPipeline,
    shade_group: wgpu::BindGroup,
}

impl VegetationPass {
    pub fn new(init: &PassInit) -> anyhow::Result<VegetationPass> {
        let device = init.device;
        let library = Library::new(device);
        let plants = plants::Plants::new(init, &library)?;
        let crown = crown::Crown::new(init, &plants, &library)?;
        let meadow = meadow::Meadow::new(init)?;
        let storage = |label, size, extra| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: U::STORAGE | U::COPY_SRC | extra,
                mapped_at_creation: false,
            })
        };
        let buckets = library::buckets() as u64;
        let counts = storage("veg counts", buckets * 4, U::empty());
        let visible = storage("veg visible", MAX_VISIBLE * 4, U::empty());
        let args = storage("veg draw args", buckets * 20, U::INDIRECT);

        let module = init.shaders.module(device, "passes/vegetation/cull.wgsl")?;
        let slots = [
            (0, Slot::Read(&plants.buffer)),
            (1, Slot::Read(&library.hulls)),
            (2, Slot::Read(&library.templates)),
            (3, Slot::Read(&plants.counter)),
            (4, Slot::Write(&counts)),
            (5, Slot::Write(&visible)),
            (6, Slot::Write(&args)),
        ];
        let (layout, cull_group) = group(device, "veg cull", &slots);
        let layout = init.layouts.world(device, Some(&layout));
        let cull = |entry| frame::compute_pipeline(device, &module, &layout, entry);

        let module = init.shaders.module(device, "passes/vegetation/tree.wgsl")?;
        let slots = [(0, Slot::Read(&plants.buffer)), (1, Slot::Read(&visible)), (2, Slot::Read(&library.hulls))];
        let (layout, draw_group) = group(device, "veg draw", &slots);
        let pipeline = GeometryPipeline {
            label: "vegetation",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[Some(library::VERTEX_LAYOUT)],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        let (shade, shade_group) = shade_pipeline(init)?;
        Ok(VegetationPass {
            counts_clear: cull("cs_clear"),
            counts: cull("cs_count"),
            offsets: cull("cs_offsets"),
            write: cull("cs_write"),
            library,
            plants,
            crown,
            meadow,
            cull_group,
            args,
            pipeline,
            draw_group,
            shade,
            shade_group,
        })
    }

    /// Nach den Feldern, vor `geometry`.
    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if ctx.fields_dirty {
            self.plants.record(encoder, ctx);
        }
        self.crown.record(encoder, ctx, &self.plants);
        if !ctx.switches.on("vegetation") {
            return;
        }
        if ctx.switches.on("veg_meadow") {
            self.meadow.prepare(encoder, ctx);
        }
        let mut pass = ctx.compute(encoder, "vegetation/cull");
        pass.set_bind_group(3, &self.cull_group, &[]);
        pass.set_pipeline(&self.counts_clear);
        pass.dispatch_workgroups((library::buckets() as u32).div_ceil(64), 1, 1);
        pass.set_pipeline(&self.counts);
        pass.dispatch_workgroups_indirect(&self.plants.counter, 16);
        pass.set_pipeline(&self.offsets);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&self.write);
        pass.dispatch_workgroups_indirect(&self.plants.counter, 16);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("vegetation") {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.draw_group, &[]);
        pass.set_vertex_buffer(0, self.library.vertices.slice(..));
        pass.set_index_buffer(self.library.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.multi_draw_indexed_indirect(&self.args, 0, library::buckets() as u32);
        if ctx.switches.on("veg_meadow") {
            self.meadow.draw(pass);
        }
    }

    /// Nach `light`: s. shade.wgsl.
    pub fn shade(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("vegetation") || !ctx.switches.on("veg_shade") {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("veg shade"),
            color_attachments: &[frame::color_attachment(&ctx.targets.hdr, false)],
            timestamp_writes: ctx.timestamps("vegetation/shade"),
            ..Default::default()
        });
        pass.set_pipeline(&self.shade);
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.set_bind_group(3, &self.shade_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Zählt das letzte Bild aus den indirekten Argumenten.
    pub fn stats(&self, gpu: &crate::Gpu) -> Stats {
        let args = read_u32(gpu, &self.args);
        let mut s = Stats { plants: read_u32(gpu, &self.plants.counter)[0], tufts: read_u32(gpu, &self.meadow.args)[1], ..Default::default() };
        for (b, a) in args.chunks_exact(5).enumerate() {
            let lod = b % flora::LODS;
            s.instances[lod] += a[1] as u64;
            s.triangles[lod] += a[1] as u64 * a[0] as u64 / 3;
        }
        s
    }
}

/// Pflanzen der Welt sowie Instanzen und Dreiecke des Bilds je LOD-Stufe.
#[derive(Debug, Default)]
pub struct Stats {
    pub plants: u32,
    /// Büschel des Bodenbewuchses (je 6 Dreiecke).
    pub tufts: u32,
    pub instances: [u64; flora::LODS],
    pub triangles: [u64; flora::LODS],
}

fn read_u32(gpu: &crate::Gpu, buffer: &wgpu::Buffer) -> Vec<u32> {
    let copy = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("veg stats"),
        size: buffer.size(),
        usage: U::COPY_DST | U::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &copy, 0, buffer.size());
    gpu.queue.submit([encoder.finish()]);
    copy.map_async(wgpu::MapMode::Read, .., |r| r.expect("Rücklesen"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
    let data = copy.get_mapped_range(..).expect("gemappt");
    bytemuck::pod_collect_to_vec(&data)
}

fn shade_pipeline(init: &PassInit) -> anyhow::Result<(wgpu::RenderPipeline, wgpu::BindGroup)> {
    let device = init.device;
    let module = init.shaders.module(device, "passes/vegetation/shade.wgsl")?;
    let (layout, group) = init.fields.group(&["crown"])?;
    let multiply = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Dst,
        dst_factor: wgpu::BlendFactor::Zero,
        operation: wgpu::BlendOperation::Add,
    };
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("veg shade"),
        layout: Some(&init.layouts.image(device, Some(&layout))),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: crate::targets::HDR_FORMAT,
                blend: Some(wgpu::BlendState { color: multiply, alpha: wgpu::BlendComponent::REPLACE }),
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    Ok((pipeline, group))
}
