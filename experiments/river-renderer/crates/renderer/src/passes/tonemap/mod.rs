//! Belichtung und Tonemapping (Stufe `post`, Vollbild, letzter Pass): HDR → Ausgabeziel. Das Ziel ist
//! immer ein sRGB-Format, die Kodierung macht die Hardware.

use crate::frame::{self, FrameCtx, PassInit};
use crate::switches::Switch;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "exposure", default: 2.0, doc: "Belichtung (Faktor auf den Belichtungsmesser)" },
    Switch { name: "exposure_adapt", default: 0.75, doc: "Anpassung an das einfallende Licht: 0 fest, 1 voll" },
    Switch { name: "tonemap", default: 1.0, doc: "1 AgX, 2 ACES (Narkowicz), 0 nur Begrenzung" },
    Switch { name: "white_balance", default: 0.6, doc: "Weißabgleich: + warm, - kühl (Drittelblenden)" },
    Switch { name: "agx_contrast", default: 1.75, doc: "AgX-Look: Exponent" },
    Switch { name: "agx_toe", default: 0.6, doc: "Kontrast in den Schatten relativ zu den Lichtern" },
    Switch { name: "agx_hue", default: 0.7, doc: "Anteil des Kontrasts, der die Buntheit stehen lässt" },
    Switch { name: "agx_saturation", default: 1.45, doc: "AgX-Look: Sättigung" },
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
