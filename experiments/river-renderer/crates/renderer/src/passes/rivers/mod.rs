//! Fluss-Bänder (`ribbon`) und Korridor (`corridor`) als Meshes aus dem
//! Export (Stufe `geometry`), Positionen schon in Weltkoordinaten: Korridor als
//! Klasse `bed`, Band als `water`. Platzhalter für die Wasserfläche über dem
//! eingeschnittenen Bett.

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;
use crate::targets::class_id;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "rivers", default: 1.0, doc: "Fluss-Bänder zeichnen" },
    Switch { name: "corridor", default: 1.0, doc: "Korridor (Ufer/Bett) zeichnen" },
];

struct Mesh {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

pub struct RiversPass {
    corridor: Option<Mesh>,
    ribbon: Option<Mesh>,
}

/// Mesh nach Name, sonst nach Positionspuffer `<name>_verts` (Frame-Schlüssel).
fn find_mesh<'a>(scene: &'a scene::Scene, name: &str) -> Option<(&'a String, &'a scene::MeshDesc)> {
    let m = &scene.manifest.meshes;
    let pos = format!("{name}_verts");
    m.get_key_value(name).or_else(|| m.iter().find(|(_, d)| d.attributes.get("position") == Some(&pos)))
}

impl RiversPass {
    pub fn new(init: &PassInit) -> anyhow::Result<RiversPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/rivers/rivers.wgsl")?;
        let layout = init.layouts.world(device, None);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let load = |name: &str, class: &str, bias: i32| -> anyhow::Result<Option<Mesh>> {
            let Some((key, desc)) = find_mesh(init.scene, name) else { return Ok(None) };
            let (pos, idx) = init.scene.mesh(key)?;
            if idx.is_empty() {
                return Ok(None);
            }
            // Position, Normale; ohne Normalen-Puffer (Band) nach oben.
            let normals = desc.attributes.get("normal").map(|b| init.scene.buffer(b)?.f32s()).transpose()?;
            let vertices: Vec<[[f32; 3]; 2]> = pos
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    [*p, normals.as_ref().map_or([0.0, 1.0, 0.0], |n| [n[3 * k], n[3 * k + 1], n[3 * k + 2]])]
                })
                .collect();
            let pipeline = GeometryPipeline {
                label: name,
                module: &module,
                layout: &layout,
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
                constants: &[("CLASS_ID", class_id(class) as f64)],
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                bias: wgpu::DepthBiasState { constant: bias, slope_scale: 0.0, clamp: 0.0 },
            }
            .build(device);
            Ok(Some(Mesh {
                pipeline,
                vertices: frame::vertex_buffer(device, name, bytemuck::cast_slice(&vertices)),
                indices: frame::index_buffer(device, name, &idx),
                count: idx.len() as u32,
            }))
        };
        Ok(RiversPass { corridor: load("corridor", "bed", 2)?, ribbon: load("ribbon", "water", 8)? })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        for (mesh, switch) in [(&self.corridor, "corridor"), (&self.ribbon, "rivers")] {
            let Some(mesh) = mesh.as_ref().filter(|_| ctx.switches.on(switch)) else { continue };
            pass.set_pipeline(&mesh.pipeline);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}
