//! Stehendes Wasser (Stufe `forward`): Meer als Quadrat auf Meeresspiegel um
//! die Kamera, größer als `far` (die ferne Clip-Ebene schneidet den Horizont
//! wie in Godot), und Seen als Dreiecke auf `filled`, wo `filled` > `heights`.
//! Beide lesen den Grund aus `scene_color`/`scene_depth`.

use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "sea", default: 1.0, doc: "Meeresfläche zeichnen" },
    Switch { name: "lakes", default: 1.0, doc: "Seen (filled > heights) zeichnen" },
];

pub struct SeaPass {
    pipeline: wgpu::RenderPipeline,
    sea: wgpu::Buffer,
    lakes: Option<(wgpu::Buffer, u32)>,
}

impl SeaPass {
    pub fn new(init: &PassInit) -> anyhow::Result<SeaPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/sea/sea.wgsl")?;
        let attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let pipeline = GeometryPipeline {
            label: "sea",
            module: &module,
            layout: &init.layouts.image(device, None),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attrs,
            })],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build_forward(device);
        let w = &init.scene.manifest.world;
        let (r, y) = (init.scene.manifest.camera.far * 2.0, w.sea_level * w.height_scale);
        let sea = [[-r, y, -r], [r, y, -r], [r, y, r], [-r, y, -r], [r, y, r], [-r, y, r]];
        let lakes = lake_triangles(init.scene)?;
        Ok(SeaPass {
            pipeline,
            sea: frame::vertex_buffer(device, "sea", bytemuck::cast_slice(&sea)),
            lakes: (!lakes.is_empty())
                .then(|| (frame::vertex_buffer(device, "lakes", bytemuck::cast_slice(&lakes)), lakes.len() as u32)),
        })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        pass.set_pipeline(&self.pipeline);
        if ctx.switches.on("sea") {
            pass.set_vertex_buffer(0, self.sea.slice(..));
            pass.draw(0..6, 0..1);
        }
        if let Some((buffer, count)) = self.lakes.as_ref().filter(|_| ctx.switches.on("lakes")) {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

/// Seefläche als Dreiecksliste in Welt. Trockene Zellen neben einem See tragen
/// den Spiegel des Sees, damit die Fläche ins Ufer läuft und das Gelände die
/// Uferlinie schneidet.
fn lake_triangles(scene: &scene::Scene) -> anyhow::Result<Vec<[f32; 3]>> {
    let Some(filled) = scene.buffers.get("filled") else { return Ok(Vec::new()) };
    let (filled, h) = (filled.f32s()?, scene.buffer("heights")?.f32s()?);
    let w = &scene.manifest.world;
    let n = w.n;
    // Unter dieser Säule malt Godot Fluss-Bänder statt See (`water_lake_depth_lo`).
    let min_depth = scene.manifest.calibration["water"]["water_lake_depth_lo"].as_f64().unwrap_or(0.004) as f32;
    let wet = |k: usize| filled[k] - h[k] > min_depth && filled[k] > w.sea_level + 1e-4;
    let around = |i: usize, j: usize| {
        (j.saturating_sub(1)..(j + 2).min(n))
            .flat_map(move |b| (i.saturating_sub(1)..(i + 2).min(n)).map(move |a| b * n + a))
    };
    let level = |i: usize, j: usize| -> Option<f32> {
        let k = j * n + i;
        if wet(k) {
            return Some(filled[k]);
        }
        around(i, j).filter(|&k| wet(k)).map(|k| filled[k]).reduce(f32::min)
    };
    let vertex = |i: usize, j: usize| {
        level(i, j)
            .map(|y| [w.grid_origin[0] + i as f32 * w.cell, y * w.height_scale, w.grid_origin[1] + j as f32 * w.cell])
    };
    let mut out = Vec::new();
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            if let (Some(a), Some(b), Some(c), Some(d)) =
                (vertex(i, j), vertex(i + 1, j), vertex(i, j + 1), vertex(i + 1, j + 1))
            {
                out.extend([a, c, b, b, c, d]);
            }
        }
    }
    Ok(out)
}
