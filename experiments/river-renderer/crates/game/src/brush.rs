//! Pinselanzeige: der Rand des Wirkbereichs als dünne Linie auf der gezeigten Fläche,
//! innen frei, damit man die Stelle sieht. Was hinter einem Berg liegt, ist nur
//! angedeutet. Gezeichnet NACH dem Tonemapping in voller Auflösung, sonst verschmiert
//! das TAA die Linie.

use renderer::memory::Tracked;
use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use renderer::{Camera, Gpu};

const LIFT: f32 = 0.05;
const SEGMENTS: usize = 128;

/// Farbe (linear), Kern und Halo je Seite in logischen Pixeln.
struct Line {
    color: [f32; 4],
    core: f32,
    halo: f32,
}
const RIM: Line = Line { color: [0.85, 0.97, 1.0, 0.8], core: 1.5, halo: 1.0 };
const HIDDEN: Line = Line { color: [0.85, 0.97, 1.0, 0.15], core: 1.5, halo: 0.0 };
const ARC: Line = Line { color: [0.69, 0.93, 1.0, 1.0], core: 3.0, halo: 1.5 };

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    ndc: [f32; 2],
    across: f32,
    width: [f32; 2],
    color: [f32; 4],
}

pub struct Brush {
    pipeline: wgpu::RenderPipeline,
}

impl Brush {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Brush {
        let module = gpu.device.create_shader_module(wgpu::include_wgsl!("brush.wgsl"));
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("brush"),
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
        Brush { pipeline }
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
        for (a, b, line) in rim(ground, camera.position(), center, radius) {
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
            band(&mut vertices, at(k), at(k + 1), &ARC, size, scale);
        }
        let dark = wgpu::Color { r: 0.01, g: 0.02, b: 0.03, a: 1.0 };
        self.submit(gpu, view, &vertices, wgpu::LoadOp::Clear(dark));
    }

    fn submit(&self, gpu: &Gpu, view: &wgpu::TextureView, vertices: &[Vertex], load: wgpu::LoadOp<wgpu::Color>) {
        if vertices.is_empty() {
            return;
        }
        let buffer = gpu.device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("brush"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("brush"),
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

/// Rand des Pinsels auf der Fläche, geschlossen, je Strecke mit ihrer Sichtbarkeit.
fn rim(ground: &Ground, eye: Vec3, center: Vec3, radius: f32) -> Vec<(Vec3, Vec3, &'static Line)> {
    let point = |k: usize| {
        let xz = Vec2::new(center.x, center.z) + Vec2::from_angle(TAU * k as f32 / SEGMENTS as f32) * radius;
        Vec3::new(xz.x, ground.at(xz) + LIFT, xz.y)
    };
    let raw: Vec<_> = (0..SEGMENTS).map(point).collect();
    // Über fünf Punkte gemittelt: An einer Kante stünde sonst eine Spitze wie ein Pfeil.
    let smooth = |k: usize| {
        let y = (0..5).map(|d| raw[(k + SEGMENTS + d - 2) % SEGMENTS].y).sum::<f32>() / 5.0;
        raw[k % SEGMENTS].with_y(y)
    };
    let points: Vec<_> = (0..=SEGMENTS).map(smooth).collect();
    let line = |p: Vec3| {
        let way = p - eye;
        // Der eigene Boden zählt nicht als Hindernis.
        let free = ground.trace(eye, way.normalize_or(Vec3::NEG_Y), way.length() - 0.6).is_none();
        if free { &RIM } else { &HIDDEN }
    };
    points.windows(2).map(|p| (p[0], p[1], line((p[0] + p[1]) * 0.5))).collect()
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
    fn the_rim_rests_on_the_ground() {
        let c = Vec3::new(4.0, 2.0, -3.0);
        let line = rim(&Ground::flat(2.0), Vec3::new(0.0, 30.0, 20.0), c, 10.0);
        assert_eq!((line.len(), line[0].0), (SEGMENTS, line[SEGMENTS - 1].1));
        for (p, _, style) in line {
            assert!((p.y - 2.0 - LIFT).abs() < 1e-5 && (p.with_y(c.y).distance(c) - 10.0).abs() < 1e-3);
            assert_eq!(style.color, RIM.color, "freie Sicht");
        }
    }
}
