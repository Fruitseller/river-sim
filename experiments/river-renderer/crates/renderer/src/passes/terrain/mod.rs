//! Gelände (Stufe `geometry`): Kacheln aus `lod.rs` (Halbierung der längsten
//! Kante, je Bild auf der CPU gewählt). Form, Normale, Verdeckung und Material
//! liest der Pass fertig gebacken aus `fields/relief`.

mod lod;

use crate::fields::relief::Relief;
use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::memory::Tracked;
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "terrain", default: 1.0, doc: "Gelände zeichnen" },
    Switch {
        name: "terrain_px",
        default: 7.0,
        doc: "Längste Kante der Gelände-Dreiecke in Pixeln (räumlich); Vertexabstand im Mittel das 0,6-fache",
    },
    Switch { name: "terrain_morph", default: 1.0, doc: "LOD-Morph (0 = Kacheln springen)" },
    Switch {
        name: "surface_detail",
        default: 1.0,
        doc: "Feinstruktur je Bildpunkt an Wänden: 0 aus, 1 Bruch aus dem Würfel, 2 Bruch im Raum gerechnet (teuer)",
    },
    Switch {
        name: "surface_space",
        default: 1.0,
        doc: "Wo die Aufsicht gestreckt oder zu grob ist, Feines je Bildpunkt aus dem Raum (0 = gebacken, mit Schlieren)",
    },
    Switch {
        name: "surface_gust",
        default: 1.0,
        doc: "Schimmern der fernen Wiese im Wind: Striche und Flecken, die mit der Böe anschwellen",
    },
    Switch { name: "surface_shade", default: 1.0, doc: "Verdeckung durch das eigene Relief an das Licht geben" },
    Switch {
        name: "surface_debug",
        default: 0.0,
        doc: "Albedo: 1 Fels, 2 Schutt/Abfluss, 3 Bank, 4 Schnee/Kies/Nässe, 5 LOD-Kacheln, 6 Relief-Stufe, 7 Verdeckung",
    },
];

/// Höchste Abweichung der gezeichneten Fläche von der Sim-Höhe (Welt-Y), ohne `lift`.
const MARGIN: f32 = 0.8;

pub struct TerrainPass {
    pipeline: wgpu::RenderPipeline,
    relief: wgpu::BindGroup,
    lod: lod::Lod,
    patch: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    leaves: wgpu::Buffer,
}

impl TerrainPass {
    pub fn new(init: &PassInit, relief: &Relief) -> anyhow::Result<TerrainPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/terrain/terrain.wgsl")?;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain"),
            entries: &relief.read_layout,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain"),
            layout: &layout,
            entries: &relief.read_entries(),
        });
        let corner = wgpu::vertex_attr_array![0 => Float32x2];
        let leaf = wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2];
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
            constants: &[("LOD_UNITS", lod::UNITS as f64), ("LOD_SEG", lod::SEG as f64)],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);

        let w = &init.scene.manifest.world;
        let heights: Vec<f32> = init.scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * w.height_scale).collect();
        let (verts, idx) = lod::patch();
        Ok(TerrainPass {
            pipeline,
            relief: group,
            lod: lod::Lod::new(w, &heights),
            patch: frame::vertex_buffer(device, "terrain patch", bytemuck::cast_slice(&verts)),
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "terrain indices", &idx),
            leaves: device.buffer(&wgpu::BufferDescriptor {
                label: Some("terrain leaves"),
                size: (lod::MAX_LEAVES * std::mem::size_of::<lod::Leaf>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("terrain") {
            return;
        }
        let u = ctx.uniforms;
        let px_angle = 2.0 * (u.camera.y * 0.5).tan() * u.viewport.w;
        let px = ctx.switches.get("terrain_px").max(0.5);
        let leaves = self.lod.select(u.camera_pos.truncate(), u.view_proj_stable, px, px_angle, MARGIN + u.sun_dir.w);
        ctx.queue.write_buffer(&self.leaves, 0, bytemuck::cast_slice(&leaves));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.relief, &[]);
        pass.set_vertex_buffer(0, self.patch.slice(..));
        pass.set_vertex_buffer(1, self.leaves.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..leaves.len() as u32);
    }
}
