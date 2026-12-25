//! Zeichnet die Dreiecke von egui über das fertige Bild. Eigener kleiner Pass, weil
//! `egui-wgpu` eine andere wgpu-Version verlangt als der Renderer.

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, ImageData, Primitive, Vertex};
use egui::{TextureId, TexturesDelta};
use renderer::Gpu;
use renderer::memory::Tracked;
use renderer::timer::GpuTimer;

use crate::refill::Refill;

pub struct Paint {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    screen: wgpu::Buffer,
    vertices: Refill,
    indices: Refill,
    textures: HashMap<TextureId, (wgpu::Texture, wgpu::BindGroup)>,
}

impl Paint {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Paint {
        assert!(format.has_srgb_suffix(), "Der Shader gibt lineare Farben aus: {format:?}");
        let module = gpu.device.create_shader_module(wgpu::include_wgsl!("ui.wgsl"));
        let one = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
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
                    blend: Some(wgpu::BlendState { color: one, alpha: one }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let screen = gpu.device.buffer(&wgpu::BufferDescriptor {
            label: Some("ui"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let [vertices, indices] =
            [wgpu::BufferUsages::VERTEX, wgpu::BufferUsages::INDEX].map(|usage| Refill::new("ui", usage));
        Paint { pipeline, sampler, screen, vertices, indices, textures: HashMap::new() }
    }

    /// Geänderte Texturen (die Schrift) übernehmen. Muss für jedes Ergebnis von egui laufen,
    /// auch wenn kein Bild gezeichnet wird: Es schickt jede Änderung nur einmal.
    pub fn update(&mut self, gpu: &Gpu, delta: &mut TexturesDelta) {
        for (id, part) in delta.set.drain().flat_map(|(id, parts)| parts.into_iter().map(move |p| (id, p))) {
            let ImageData::Color(image) = &part.image;
            let [width, height] = image.resolution().map(|v| v as u32);
            let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
            if part.pos.is_none() {
                let texture = self.texture(gpu, size);
                self.textures.insert(id, texture);
            }
            let Some((texture, _)) = self.textures.get(&id) else { continue };
            let [x, y] = part.pos.unwrap_or_default().map(|v| v as u32);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x, y, z: 0 }, ..texture.as_image_copy() },
                bytemuck::cast_slice(image.pixels()),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None },
                size,
            );
        }
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    fn texture(&self, gpu: &Gpu, size: wgpu::Extent3d) -> (wgpu::Texture, wgpu::BindGroup) {
        let texture = gpu.device.texture_own(&wgpu::TextureDescriptor {
            label: Some("ui"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.screen.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        (texture, group)
    }

    /// `size` in Bildschirm-Pixeln, `scale` davon je logischem Pixel.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        size: [u32; 2],
        scale: f32,
        parts: &[ClippedPrimitive],
        timer: Option<&GpuTimer>,
    ) {
        let meshes = || {
            parts.iter().filter_map(|p| match &p.primitive {
                Primitive::Mesh(m) if !m.indices.is_empty() => Some((p.clip_rect, m)),
                _ => None,
            })
        };
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for (_, m) in meshes() {
            vertices.extend_from_slice(&m.vertices);
            indices.extend_from_slice(&m.indices);
        }
        if indices.is_empty() {
            return;
        }
        let [w, h] = size.map(|v| v as f32);
        gpu.queue.write_buffer(&self.screen, 0, bytemuck::bytes_of(&[w / scale, h / scale, 0.0, 0.0]));
        let vertices = self.vertices.fill(gpu, bytemuck::cast_slice(&vertices));
        let indices = self.indices.fill(gpu, bytemuck::cast_slice(&indices));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                timestamp_writes: timer.and_then(|t| t.pass("Oberfläche")),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            let (mut index, mut base) = (0, 0);
            for (clip, m) in meshes() {
                let count = m.indices.len() as u32;
                let x = [clip.min.x, clip.max.x].map(|v| (v * scale).round().clamp(0.0, w) as u32);
                let y = [clip.min.y, clip.max.y].map(|v| (v * scale).round().clamp(0.0, h) as u32);
                if let (Some((_, group)), true) = (self.textures.get(&m.texture_id), x[0] < x[1] && y[0] < y[1]) {
                    pass.set_scissor_rect(x[0], y[0], x[1] - x[0], y[1] - y[0]);
                    pass.set_bind_group(0, group, &[]);
                    pass.draw_indexed(index..index + count, base, 0..1);
                }
                (index, base) = (index + count, base + m.vertices.len() as i32);
            }
        }
        gpu.queue.submit([encoder.finish()]);
    }
}
