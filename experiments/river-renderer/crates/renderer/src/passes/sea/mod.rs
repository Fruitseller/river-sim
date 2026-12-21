//! Meeresfläche: ein Quadrat auf `sea_level × height_scale` um die Kamera,
//! größer als `far`, damit die ferne Clip-Ebene den Horizont schneidet wie in
//! Godot. Land darüber verdeckt sie über den Tiefentest.

use crate::frame::{FrameCtx, GeometryPipeline, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[Switch { name: "sea", default: 1.0, doc: "Meeresfläche zeichnen" }];

pub struct SeaPass {
    pipeline: wgpu::RenderPipeline,
}

impl SeaPass {
    pub fn new(init: &PassInit) -> anyhow::Result<SeaPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/sea/sea.wgsl")?;
        let pipeline = GeometryPipeline {
            label: "sea",
            module: &module,
            layout: &init.layouts.pipeline(device, "sea", &[]),
            buffers: &[],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        Ok(SeaPass { pipeline })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("sea") {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sea"),
            color_attachments: &ctx.gbuffer.geometry_attachments(),
            depth_stencil_attachment: Some(ctx.gbuffer.depth_attachment()),
            timestamp_writes: ctx.timestamps("sea"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_common(&mut pass);
        pass.draw(0..6, 0..1);
    }
}
