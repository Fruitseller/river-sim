//! Gelände (Stufe `geometry`): gleichmäßiges Gitter über die Sim-Fläche, Höhe
//! und Normale aus dem Feld `height` (`common/surface.wgsl`), Farbe aus
//! `color`. Gezeichnet als Instanzen einer Kachel mit `PATCH`² Quads.
//! Platzhalter für die Quadtree-Kacheln.

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" },
    Switch { name: "terrain_grid", default: 2048.0, doc: "Quads je Kante (Vielfaches von 64)" },
];

/// Quads je Kachelkante, Gegenstück `PATCH` in terrain.wgsl.
const PATCH: u32 = 64;

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    fields: wgpu::BindGroup,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl TerrainPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let (layout, fields) = init.fields.group(&["color"])?;
        let pipeline = GeometryPipeline {
            label: "terrain",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        let mut idx = Vec::with_capacity((PATCH * PATCH * 6) as usize);
        for j in 0..PATCH {
            for i in 0..PATCH {
                let a = j * (PATCH + 1) + i;
                let (b, c, d) = (a + 1, a + PATCH + 1, a + PATCH + 2);
                idx.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        Ok(TerrainPass {
            pipeline,
            fields,
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let patches = (ctx.switches.get("terrain_grid") as u32 / PATCH).max(1);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.fields, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..patches * patches);
    }
}
