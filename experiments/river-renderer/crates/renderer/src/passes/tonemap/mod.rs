//! Belichtung und Tonemapping (Stufe `post`, Vollbild, letzter Pass): HDR → Ausgabeziel. Das Ziel ist
//! immer ein sRGB-Format, die Kodierung macht die Hardware.

use crate::frame::{self, FrameCtx, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "exposure", default: 0.65, doc: "Belichtung (Faktor)" },
    Switch { name: "tonemap", default: 1.0, doc: "1 ACES (Narkowicz), 0 nur Begrenzung" },
];

pub struct TonemapPass {
    pipeline: wgpu::RenderPipeline,
}

impl TonemapPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TonemapPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/tonemap/tonemap.wgsl")?;
        let layout = init.layouts.image(device, None);
        Ok(TonemapPass {
            pipeline: frame::fullscreen_pipeline(device, "tonemap", &module, &layout, init.output_format, None),
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("tonemap"),
            color_attachments: &[frame::color_attachment(ctx.output, true)],
            timestamp_writes: ctx.timestamps("post/tonemap"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_image(&mut pass, &ctx.targets.read_post);
        pass.draw(0..3, 0..1);
    }
}
