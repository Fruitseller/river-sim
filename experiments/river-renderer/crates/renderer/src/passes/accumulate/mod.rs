//! Referenzbild ohne Aliasing (`rr shot --accumulate N`): summiert gejitterte
//! Bilder linear in einem f32-Puffer und legt das laufende Mittel in eine
//! eigene Textur, die `compose` statt des HDR liest. Gerechnet wird immer in
//! Ausgabegröße (`Renderer::start_accumulation` setzt `render_scale` auf 1).

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::OnceCell;

use crate::frame::{self, FrameCtx, PassInit, post_texture, storage_entry};
use crate::targets::HDR_FORMAT;

pub struct AccumulatePass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    device: wgpu::Device,
    /// Erst beim ersten Gebrauch angelegt (24 Byte je Pixel).
    sized: OnceCell<(wgpu::BindGroup, wgpu::TextureView)>,
}

impl AccumulatePass {
    pub fn new(init: &PassInit) -> anyhow::Result<AccumulatePass> {
        let device = init.device;
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("accumulate"),
            entries: &[frame::storage_buffer_entry(0), storage_entry(1, HDR_FORMAT)],
        });
        let module = init.shaders.module(device, "passes/accumulate/accumulate.wgsl")?;
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(&layout)), "cs_main");
        Ok(AccumulatePass { pipeline, layout, device: device.clone(), sized: OnceCell::new() })
    }

    pub fn resize(&mut self) {
        self.sized = OnceCell::new();
    }

    /// Das Mittel bis hierher.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) -> &wgpu::TextureView {
        let [w, h] = ctx.targets.size;
        let (group, mean) = self.sized.get_or_init(|| {
            let sum = self.device.buffer(&wgpu::BufferDescriptor {
                label: Some("accumulate sum"),
                size: w as u64 * h as u64 * 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            let mean = post_texture(&self.device, "accumulate mean", [w, h], 1).create_view(&Default::default());
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("accumulate"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: sum.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&mean) },
                ],
            });
            (group, mean)
        });
        let mut pass = ctx.compute(encoder, "post/accumulate");
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(2, &ctx.targets.read_hdr, &[]);
        pass.set_bind_group(3, group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        mean
    }
}
