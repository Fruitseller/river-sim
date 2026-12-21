//! Gelände (Stufe `geometry`): Kacheln aus `lod.rs` (Halbierung der längsten
//! Kante, je Bild auf der CPU gewählt), Höhe aus `common/surface.wgsl`.

mod lod;

use std::cell::Cell;

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" },
    Switch { name: "terrain_px", default: 5.0, doc: "Zielabstand der Gelände-Vertices in Pixeln (räumlich)" },
];

/// Höchste Abweichung der gezeichneten Fläche von der Sim-Höhe (Welt-Y).
const MARGIN: f32 = 0.8;

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    fields: wgpu::BindGroup,
    lod: lod::Lod,
    patch: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    leaves: wgpu::Buffer,
    /// Zuletzt gemeldete Blattzahl (Diagnose bei Überlauf).
    overflow: Cell<bool>,
}

impl TerrainPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let (layout, fields) = init.fields.group(&["color"])?;
        let corner = wgpu::vertex_attr_array![0 => Float32x2];
        let leaf = wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x2];
        let pipeline = GeometryPipeline {
            label: "terrain",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &corner,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<lod::Leaf>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &leaf,
                }),
            ],
            constants: &[("LOD_UNITS", lod::UNITS as f64)],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        let w = &init.scene.manifest.world;
        let heights: Vec<f32> =
            init.scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * w.height_scale).collect();
        let (verts, idx) = lod::patch();
        Ok(TerrainPass {
            pipeline,
            fields,
            lod: lod::Lod::new(w, &heights, MARGIN),
            patch: frame::vertex_buffer(device, "terrain patch", bytemuck::cast_slice(&verts)),
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
            leaves: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrain leaves"),
                size: (lod::MAX_LEAVES * std::mem::size_of::<lod::Leaf>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            overflow: Cell::new(false),
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let u = ctx.uniforms;
        let px_angle = 2.0 * (u.camera.y * 0.5).tan() * u.viewport.w;
        let px = ctx.switches.get("terrain_px").max(0.5);
        let leaves = self.lod.select(u.camera_pos.truncate(), u.view_proj_stable, px, px_angle);
        if leaves.len() == lod::MAX_LEAVES && !self.overflow.replace(true) {
            eprintln!("Gelände: Blattgrenze {} erreicht, Löcher möglich (terrain_px erhöhen)", lod::MAX_LEAVES);
        }
        ctx.queue.write_buffer(&self.leaves, 0, bytemuck::cast_slice(&leaves));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.fields, &[]);
        pass.set_vertex_buffer(0, self.patch.slice(..));
        pass.set_vertex_buffer(1, self.leaves.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..leaves.len() as u32);
    }
}
