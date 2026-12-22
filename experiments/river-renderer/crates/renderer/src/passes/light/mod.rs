//! Stufe `light` (Vollbild): G-Buffer → HDR, linear. Sonne, Himmel und
//! Abpraller aus `common/light.wgsl`, Lambert plus GGX. Himmelspixel bekommen den
//! Himmel, alles die Luft davor (`common/air.wgsl`).

use crate::frame::{self, FrameCtx, PassInit};
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "sun", default: 1.0, doc: "Sonnenlicht" },
    Switch { name: "sun_contact", default: 1.0, doc: "Kontaktschatten im Tiefenbild (nur nah)" },
    Switch { name: "sky_light", default: 1.0, doc: "Himmelslicht samt Abpraller" },
    Switch { name: "sun_disk", default: 1.0, doc: "Sonnenscheibe am Himmel" },
    Switch {
        name: "debug_view",
        default: 0.0,
        doc: "0 Bild, 1 Albedo, 2 Normale, 3 Tiefe, 4 Klasse, 5 Rauheit, 6 Bewegung, 7 Sonne, 8 Himmel, 9 Abpraller, 10 Offenheit, 11 Aue, 12 Verlässlichkeit",
    },
];

pub struct LightPass {
    pipeline: wgpu::RenderPipeline,
}

impl LightPass {
    pub fn new(init: &PassInit) -> anyhow::Result<LightPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/light/light.wgsl")?;
        let layout = init.layouts.image(device, None);
        Ok(LightPass { pipeline: frame::fullscreen_pipeline(device, "light", &module, &layout, HDR_FORMAT, None) })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("light"),
            color_attachments: &[frame::color_attachment(&ctx.targets.hdr, true)],
            timestamp_writes: ctx.timestamps("light"),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.draw(0..3, 0..1);
    }
}
