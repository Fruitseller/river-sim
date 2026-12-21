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
mod view;

use wgpu::BufferUsages as U;

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;
use library::Library;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "vegetation", default: 1.0, doc: "Bäume, Büsche, Schilf zeichnen (samt Kronenfeld)" },
    Switch { name: "veg_meadow", default: 1.0, doc: "Bodenbewuchs in der Nähe: Gras, Kraut, Blüten" },
    Switch {
        name: "veg_shade",
        default: 1.0,
        doc: "Vorschau: Baumschatten aus dem Kronenfeld (bis passes/light sie liefert)",
    },
    Switch { name: "veg_size", default: 1.0, doc: "Baumgröße, Faktor auf die Weltgröße" },
    Switch { name: "veg_symbol", default: 1.45, doc: "Kartensymbol: größter Faktor ferner Bäume (1 = aus)" },
    Switch { name: "veg_thin", default: 1.0, doc: "Ausdünnung mit dem Kartensymbol, Exponent (2 = Fläche bleibt)" },
    Switch { name: "veg_lod", default: 1.0, doc: "LOD-Qualität: Faktor auf die Pixelhöhe der Stufen" },
    Switch { name: "veg_fade", default: 1.0, doc: "LOD-Übergang: 1 Laub schrumpft/wächst stetig, 0 harter Wechsel" },
    Switch { name: "veg_wind", default: 1.0, doc: "Wind" },
    Switch { name: "veg_ao", default: 0.75, doc: "Kronen-Eigenverschattung in der Albedo" },
    Switch { name: "veg_debug", default: 0.0, doc: "Falschfarben mit debug_view=1: 1 Art, 2 Alter, 3 Rang" },
];

pub struct VegetationPass {
    queue: wgpu::Queue,
    library: Library,
    plants: plants::Plants,
    crown: crown::Crown,
    meadow: meadow::Meadow,
    camera: view::View,
    pipeline: wgpu::RenderPipeline,
    /// Zweite Ansicht (Schattenkarte), nur Tiefe.
    depth_view: view::View,
    depth_pipeline: wgpu::RenderPipeline,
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
        let camera = view::View::new(init, &plants, &library)?;
        let depth_view = view::View::new(init, &plants, &library)?;
        let module = init.shaders.module(device, "passes/vegetation/tree.wgsl")?;
        let layout = init.layouts.world(device, Some(&camera.draw_layout));
        let pipeline = GeometryPipeline {
            label: "vegetation",
            module: &module,
            layout: &layout,
            buffers: &[Some(library::VERTEX_LAYOUT)],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        let depth_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vegetation depth"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(library::VERTEX_LAYOUT)],
            },
            primitive: Default::default(),
            depth_stencil: Some(frame::depth_state(true, wgpu::CompareFunction::Greater, Default::default())),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        let (shade, shade_group) = shade_pipeline(init)?;
        Ok(VegetationPass {
            queue: init.queue.clone(),
            library,
            plants,
            crown,
            meadow,
            camera,
            pipeline,
            depth_view,
            depth_pipeline,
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
        self.camera.cull(encoder, ctx, &self.plants, "vegetation/cull");
    }

    /// Für eine Schattenkarte, vor ihrem Pass: Auswahl für `view_proj`
    /// (Reverse-Z), LOD nach `pixels_per_unit` der Karte. Eine Ansicht je Bild.
    pub fn cull_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        view_proj: glam::Mat4,
        pixels_per_unit: f32,
    ) {
        self.depth_view.set(&self.queue, view_proj, pixels_per_unit);
        self.depth_view.cull(encoder, ctx, &self.plants, "vegetation/cull_depth");
    }

    /// Bäume aus der Ansicht von `cull_depth` in einen reinen Tiefenpass
    /// (`DEPTH_FORMAT`, größer = näher); Gruppen 0 und 1 bindet der Aufrufer.
    pub fn draw_depth_only(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if ctx.switches.on("vegetation") {
            pass.set_pipeline(&self.depth_pipeline);
            self.depth_view.draw(pass, &self.library);
        }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("vegetation") {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        self.camera.draw(pass, &self.library);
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
        let args = read_u32(gpu, &self.camera.args);
        let mut s = Stats {
            plants: read_u32(gpu, &self.plants.counter)[0],
            tufts: read_u32(gpu, &self.meadow.args)[1],
            ..Default::default()
        };
        for (b, a) in args.as_chunks::<5>().0.iter().enumerate() {
            let lod = b % flora::LODS;
            s.instances[lod] += a[1] as u64;
            s.triangles[lod] += a[1] as u64 * a[0] as u64 / 3;
        }
        s
    }
}

impl VegetationPass {
    /// Fuß (xyz) und Skala aller Pflanzen, für Tests.
    pub fn read_plants(&self, gpu: &crate::Gpu) -> Vec<[f32; 4]> {
        let n = read_u32(gpu, &self.plants.counter)[0] as usize;
        let raw = read_u32(gpu, &self.plants.buffer);
        raw.as_chunks::<8>().0.iter().take(n).map(|p| [p[0], p[1], p[2], p[3]].map(f32::from_bits)).collect()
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
