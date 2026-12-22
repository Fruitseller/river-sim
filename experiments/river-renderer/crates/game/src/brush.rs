//! Pinselkuppel wie `Main.brush_dome`: Breitenkreise und Meridiane auf der gezeigten
//! Fläche, angehoben um das Gewicht des Pinsels. Gezeichnet NACH dem Tonemapping in
//! voller Auflösung, sonst verschmiert das TAA die Linien. Sie liegt damit immer vorn,
//! auch wo ein Berg davorsteht.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use renderer::{Camera, Gpu};
use wgpu::util::DeviceExt;

const HEIGHT: f32 = 0.5;
const LIFT: f32 = 0.08;
const RINGS: usize = 5;
const MERIDIANS: usize = 12;
const SEGMENTS: usize = 96;

/// Farbe (linear), Kern und Halo je Seite in logischen Pixeln.
struct Line {
    color: [f32; 4],
    core: f32,
    halo: f32,
}
const RIM: Line = Line { color: [0.69, 0.93, 1.0, 1.0], core: 3.0, halo: 1.5 };
const GRID: Line = Line { color: [0.57, 0.87, 1.0, 0.6], core: 1.5, halo: 0.75 };

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    ndc: [f32; 2],
    across: f32,
    width: [f32; 2],
    color: [f32; 4],
}

pub struct Dome {
    pipeline: wgpu::RenderPipeline,
}

impl Dome {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Dome {
        let module = gpu.device.create_shader_module(wgpu::include_wgsl!("brush.wgsl"));
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("brush dome"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Float32x2, 3 => Float32x4],
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Dome { pipeline }
    }

    /// `scale` = Bildschirm-Pixel je logischem Pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        camera: &Camera,
        size: [u32; 2],
        scale: f32,
        ground: &Ground,
        center: Vec3,
        radius: f32,
    ) {
        let project = |p: Vec3| camera.project(p, size).map(|(x, y, _)| Vec2::new(x, y));
        let mut vertices = Vec::new();
        for (a, b, line) in lines(ground, center, radius) {
            if let (Some(a), Some(b)) = (project(a), project(b)) {
                band(&mut vertices, a, b, line, size, scale);
            }
        }
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Load);
    }

    /// Ladezustand: dunkle Fläche mit einem umlaufenden Bogen, `t` in Sekunden.
    pub fn loading(&self, gpu: &Gpu, view: &wgpu::TextureView, size: [u32; 2], scale: f32, t: f32) {
        let middle = Vec2::new(size[0] as f32, size[1] as f32) * 0.5;
        let at = |k: usize| middle + Vec2::from_angle(t * 3.0 + k as f32 * 0.1) * 28.0 * scale;
        let mut vertices = Vec::new();
        for k in 0..40 {
            band(&mut vertices, at(k), at(k + 1), &RIM, size, scale);
        }
        let dark = wgpu::Color { r: 0.01, g: 0.02, b: 0.03, a: 1.0 };
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Clear(dark));
    }

    fn submit(&self, gpu: &Gpu, view: &wgpu::TextureView, vertices: &[Vertex], load: wgpu::LoadOp<wgpu::Color>) {
        if vertices.is_empty() {
            return;
        }
        let buffer = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("brush dome"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("brush dome"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

/// Punkt der Kuppel beim Anteil `d` des Radius und Winkel `a`; Gewicht (1 − d²)².
fn point(ground: &Ground, center: Vec3, radius: f32, d: f32, a: f32) -> Vec3 {
    let xz = Vec2::new(center.x, center.z) + Vec2::from_angle(a) * d * radius;
    let w = (1.0 - d * d).max(0.0).powi(2);
    Vec3::new(xz.x, ground.at(xz) + LIFT + radius * HEIGHT * w, xz.y)
}

fn lines(ground: &Ground, center: Vec3, radius: f32) -> Vec<(Vec3, Vec3, &'static Line)> {
    let mut out = Vec::with_capacity(RINGS * SEGMENTS + MERIDIANS * RINGS * 2);
    let mut chain = |points: Vec<Vec3>, line| out.extend(points.windows(2).map(|p| (p[0], p[1], line)));
    for k in 1..=RINGS {
        let d = k as f32 / RINGS as f32;
        let ring = (0..=SEGMENTS).map(|s| point(ground, center, radius, d, TAU * s as f32 / SEGMENTS as f32));
        chain(ring.collect(), if k == RINGS { &RIM } else { &GRID });
    }
    let steps = RINGS * 2;
    for m in 0..MERIDIANS {
        let a = TAU * m as f32 / MERIDIANS as f32;
        chain((0..=steps).map(|s| point(ground, center, radius, s as f32 / steps as f32, a)).collect(), &GRID);
    }
    out
}

fn band(out: &mut Vec<Vertex>, a: Vec2, b: Vec2, line: &Line, size: [u32; 2], scale: f32) {
    let width = [line.core * 0.5 * scale, line.halo * scale];
    let half = width[0] + width[1] + 0.5;
    let across = (b - a).normalize_or(Vec2::X).perp() * half;
    let size = Vec2::new(size[0] as f32, size[1] as f32);
    let corner = |p: Vec2, side: f32| {
        let ndc = (p + across * side) / size * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0);
        Vertex { ndc: ndc.into(), across: side * half, width, color: line.color }
    };
    let [a0, a1, b0, b1] = [corner(a, -1.0), corner(a, 1.0), corner(b, -1.0), corner(b, 1.0)];
    out.extend([a0, a1, b0, b0, a1, b1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dome_rests_on_the_ground_and_peaks_at_the_pointer() {
        let g = Ground::flat(2.0);
        let c = Vec3::new(4.0, 2.0, -3.0);
        assert!((point(&g, c, 10.0, 1.0, 0.3).y - 2.0 - LIFT).abs() < 1e-5);
        assert!((point(&g, c, 10.0, 0.0, 0.0) - Vec3::new(4.0, 7.0 + LIFT, -3.0)).length() < 1e-5);
        assert!(lines(&g, c, 10.0).iter().all(|l| l.0.is_finite() && l.1.is_finite()));
    }
}
