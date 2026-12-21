//! Himmel (Vollbild) nur dort, wo keine Geometrie liegt: Tiefentest `Equal`
//! gegen die gelöschte Tiefe 0 (Reverse-Z: fern). Himmelsmodell in
//! `common/sky.wgsl`, damit das Himmelslicht im Licht-Pass dasselbe sieht.

use crate::frame::{self, FrameCtx, HDR_FORMAT, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[Switch { name: "sun_disk", default: 1.0, doc: "Sonnenscheibe am Himmel" }];

pub struct SkyPass {
    pipeline: wgpu::RenderPipeline,
}

impl SkyPass {
    pub fn new(init: &PassInit) -> anyhow::Result<SkyPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/sky/sky.wgsl")?;
        let layout = init.layouts.pipeline(device, "sky", &[]);
        let depth = frame::depth_state(false, wgpu::CompareFunction::Equal, Default::default());
        Ok(SkyPass { pipeline: frame::fullscreen_pipeline(device, "sky", &module, &layout, HDR_FORMAT, Some(depth)) })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sky"),
            color_attachments: &[frame::color_attachment(&ctx.gbuffer.hdr, false)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &ctx.gbuffer.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: ctx.timestamps("sky"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_common(&mut pass);
        pass.draw(0..3, 0..1);
    }
}
