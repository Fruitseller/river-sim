//! Licht-Pass (Vollbild): liest den G-Buffer, Sonne mit Lambert plus
//! Himmelslicht (`common/sky.wgsl`), schreibt linear in den HDR-Puffer.
//! Himmelspixel (Tiefe 0) lässt er aus; die zeichnet `sky`.

use crate::frame::{self, FrameCtx, HDR_FORMAT, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "sun", default: 1.0, doc: "Sonnenlicht (Lambert)" },
    Switch { name: "sky_light", default: 1.0, doc: "Himmelslicht (Hemisphäre)" },
    Switch { name: "debug_view", default: 0.0, doc: "0 Bild, 1 Albedo, 2 Normale, 3 Tiefe, 4 Material" },
];

pub struct LightingPass {
    pipeline: wgpu::RenderPipeline,
}

impl LightingPass {
    pub fn new(init: &PassInit) -> anyhow::Result<LightingPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/lighting/lighting.wgsl")?;
        let layout = init.layouts.pipeline(device, "lighting", &[&init.layouts.gbuffer]);
        Ok(LightingPass {
            pipeline: frame::fullscreen_pipeline(device, "lighting", &module, &layout, HDR_FORMAT, None),
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lighting"),
            color_attachments: &[frame::color_attachment(&ctx.gbuffer.hdr, true)],
            timestamp_writes: ctx.timestamps("lighting"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_common(&mut pass);
        pass.set_bind_group(2, &ctx.gbuffer.read, &[]);
        pass.draw(0..3, 0..1);
    }
}
