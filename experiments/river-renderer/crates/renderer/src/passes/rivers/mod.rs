//! Fluss-Bänder (`ribbon`) und Korridor (`corridor`) als Meshes aus dem
//! Export, Positionen schon in Weltkoordinaten. Schlicht: Korridor als
//! Ufer-Material, Band als Wasser-Material, beide in den G-Buffer.
//! Platzhalter für die Wasserfläche über dem eingeschnittenen Bett.

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "rivers", default: 1.0, doc: "Fluss-Bänder zeichnen" },
    Switch { name: "corridor", default: 1.0, doc: "Korridor (Ufer/Bett) zeichnen" },
];

struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

pub struct RiversPass {
    ribbon: Option<(Mesh, wgpu::RenderPipeline)>,
    corridor: Option<(Mesh, wgpu::RenderPipeline)>,
}

/// Mesh nach Name, sonst nach Positionspuffer `<name>_verts` (Frame-Schlüssel).
fn find_mesh<'a>(scene: &'a scene::Scene, name: &str) -> Option<&'a str> {
    let m = &scene.manifest.meshes;
    if m.contains_key(name) {
        return Some(m.get_key_value(name).unwrap().0);
    }
    let pos = format!("{name}_verts");
    m.iter().find(|(_, d)| d.attributes.get("position") == Some(&pos)).map(|(k, _)| k.as_str())
}

impl RiversPass {
    pub fn new(init: &PassInit) -> anyhow::Result<RiversPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/rivers/rivers.wgsl")?;
        let layout = init.layouts.pipeline(device, "rivers", &[]);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attrs,
        })];
        // Material-ID als Override-Konstante (`MATERIAL` in rivers.wgsl).
        let build = |label: &str, material: f64, bias: i32| {
            GeometryPipeline {
                label,
                module: &module,
                layout: &layout,
                buffers: &buffers,
                constants: &[("MATERIAL", material)],
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                bias: wgpu::DepthBiasState { constant: bias, slope_scale: 0.0, clamp: 0.0 },
            }
            .build(device)
        };
        let load = |name: &str, material: f64, bias: i32| -> anyhow::Result<Option<(Mesh, wgpu::RenderPipeline)>> {
            let Some(key) = find_mesh(init.scene, name) else { return Ok(None) };
            let (pos, idx) = init.scene.mesh(key)?;
            if idx.is_empty() {
                return Ok(None);
            }
            let mesh = Mesh {
                vertices: frame::vertex_buffer(device, name, bytemuck::cast_slice(&pos)),
                indices: frame::index_buffer(device, name, &idx),
                count: idx.len() as u32,
            };
            Ok(Some((mesh, build(name, material, bias))))
        };
        // MAT_BANK = 3, MAT_WATER = 2 (common/gbuffer.wgsl).
        Ok(RiversPass { corridor: load("corridor", 3.0, 2)?, ribbon: load("ribbon", 2.0, 8)? })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let draws: Vec<_> = [(&self.corridor, "corridor"), (&self.ribbon, "rivers")]
            .into_iter()
            .filter_map(|(m, sw)| m.as_ref().filter(|_| ctx.switches.on(sw)))
            .collect();
        if draws.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rivers"),
            color_attachments: &ctx.gbuffer.geometry_attachments(),
            depth_stencil_attachment: Some(ctx.gbuffer.depth_attachment()),
            timestamp_writes: ctx.timestamps("rivers"),
            ..Default::default()
        });
        ctx.bind_common(&mut pass);
        for (mesh, pipeline) in draws {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}
