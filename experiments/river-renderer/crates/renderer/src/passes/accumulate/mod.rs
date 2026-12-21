//! Referenzbild ohne Aliasing (`rr shot --accumulate N`): summiert gejitterte
//! Bilder linear in einem f32-Puffer und schreibt das laufende Mittel zurück
//! nach HDR, vor allem Übrigen in `post`.

use std::cell::OnceCell;

use crate::frame::{self, FrameCtx, PassInit, storage_entry};
use crate::targets::HDR_FORMAT;

pub struct AccumulatePass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    device: wgpu::Device,
    /// Erst beim ersten Gebrauch angelegt (16 Byte je Pixel).
    group: OnceCell<wgpu::BindGroup>,
}

impl AccumulatePass {
    pub fn new(init: &PassInit) -> anyhow::Result<AccumulatePass> {
        let device = init.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("accumulate"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1, HDR_FORMAT),
            ],
        });
        let module = init.shaders.module(device, "passes/accumulate/accumulate.wgsl")?;
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(&layout)), "cs_main");
        Ok(AccumulatePass { pipeline, layout, device: device.clone(), group: OnceCell::new() })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let [w, h] = ctx.targets.size;
        let group = self.group.get_or_init(|| {
            let sum = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("accumulate sum"),
                size: w as u64 * h as u64 * 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("accumulate"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: sum.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&ctx.targets.hdr) },
                ],
            })
        });
        let mut pass = ctx.compute(encoder, "post/accumulate");
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(2, &ctx.targets.read_scene, &[]);
        pass.set_bind_group(3, group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
    }
}
