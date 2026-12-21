//! Gelände als Höhenfeld-Gitter: ein Vertex je Sim-Zelle (i, j), Position aus
//! dem Manifest (`grid_origin + (i, j)·cell`, Y = Höhe × height_scale),
//! Normale aus dem Höhenfeld, Farbe aus `color`. Schreibt in den G-Buffer.
//! Platzhalter für die Quadtree-Kacheln mit Verschiebung.

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" }];

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl TerrainPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let pipeline = GeometryPipeline {
            label: "terrain",
            module: &module,
            layout: &init.layouts.pipeline(device, "terrain", &[]),
            buffers: &[],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        // Zwei Dreiecke je Gitterzelle; Vertex k = j·n + i (wie die Sim-Felder).
        let n = init.scene.manifest.world.n as u32;
        let mut idx = Vec::with_capacity(((n - 1) * (n - 1) * 6) as usize);
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let a = j * n + i;
                let (b, c, d) = (a + 1, a + n, a + n + 1);
                idx.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        Ok(TerrainPass {
            pipeline,
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("terrain"),
            color_attachments: &ctx.gbuffer.geometry_attachments(),
            depth_stencil_attachment: Some(ctx.gbuffer.depth_attachment()),
            timestamp_writes: ctx.timestamps("terrain"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_common(&mut pass);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}
