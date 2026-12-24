//! Belichtung und Tonemapping (Stufe `post`, letzter Pass): HDR → Ausgabeziel, samt
//! Schärfung, Tiefenschärfe und Bloom (`passes/compose`) in einem Vollbild. Das Ziel ist immer ein sRGB-Format, die Kodierung macht die Hardware.
//!
//! Belichtet wird zweimal: global nach dem einfallenden Licht (Graukarte) und lokal,
//! wo der Berg die Sonne nimmt (`local.wgsl`). Maß ist das Licht, nicht die
//! Helligkeit im Bild: tiefes Meer und dunkler Wald in der Sonne sind keine Schatten
//! und bleiben dunkel, Himmel und Lichter rührt nichts an. So darf die Kurve
//! kräftig sein, ohne dass Schattenhänge absaufen.

use crate::frame::{self, FrameCtx, ImageCompute, PassInit, post_texture, storage_entry, tex_entry};
use crate::memory::Tracked;
use crate::passes::compose::Inputs;
use crate::programs::Reused;
use crate::switches::Switch;
use crate::targets::Targets;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "exposure", default: 1.65, doc: "Belichtung (Faktor auf den Belichtungsmesser)" },
    Switch { name: "exposure_adapt", default: 0.75, doc: "Anpassung an das einfallende Licht: 0 fest, 1 voll" },
    Switch {
        name: "local_shadows",
        default: 0.65,
        doc: "Lokale Belichtung: Anteil des fehlenden Lichts, um den Bergschatten aufhellen",
    },
    Switch {
        name: "hold_lights",
        default: 3.0,
        doc: "Staucht die Lichter bei gleichem Farbton (Himmel um die Sonne, Glitzern), 0 = aus",
    },
    Switch { name: "gold_lights", default: 0.8, doc: "Gestauchte warme Lichter von Zitronengelb nach Gold (Faktor)" },
    Switch { name: "tonemap", default: 1.0, doc: "1 AgX, 2 ACES (Narkowicz), 0 nur Begrenzung" },
    Switch { name: "agx_contrast", default: 2.1, doc: "AgX-Look: Exponent" },
    Switch { name: "agx_toe", default: 0.1, doc: "Kontrast in den Schatten relativ zu den Lichtern" },
    Switch { name: "agx_hue", default: 0.7, doc: "Anteil des Kontrasts, der die Buntheit stehen lässt" },
    Switch { name: "agx_saturation", default: 1.68, doc: "AgX-Look: Sättigung" },
    Switch { name: "agx_lights", default: 0.6, doc: "Zusätzliche Sättigung in den Lichtern" },
];

const BASE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Verkleinerung der lokalen Belichtung gegen die Ausgabe.
const BASE_SCALE: u32 = 10;

pub struct TonemapPass {
    device: wgpu::Device,
    /// Quelle intern (hochgezogen), vom TAA (geschärft) und vom TAA, aber kleiner als das Ziel.
    pipelines: [wgpu::RenderPipeline; 3],
    layout: wgpu::BindGroupLayout,
    /// Platzhalter für Ebenen, die ein Bild nicht hat.
    black: wgpu::TextureView,
    /// Verkleinern, waagerecht mitteln, Koeffizienten, waagerecht, senkrecht.
    steps: [ImageCompute; 4],
    base: Base,
}

struct Base {
    size: [u32; 2],
    views: [wgpu::TextureView; 2],
}

impl Base {
    fn new(device: &wgpu::Device, targets: &Targets) -> Base {
        let size = targets.output.map(|v| v.div_ceil(BASE_SCALE));
        let views = [0, 1].map(|_| {
            device
                .texture(&wgpu::TextureDescriptor {
                    label: Some("local exposure"),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: BASE_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        });
        Base { size, views }
    }
}

impl TonemapPass {
    pub fn new(init: &PassInit) -> anyhow::Result<TonemapPass> {
        let device = init.device;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let types = [tex_entry(0, float), storage_entry(1, BASE_FORMAT)];
        let step = |entry| ImageCompute::new(init, "post/local-exposure", "passes/tonemap/local.wgsl", entry, &types);
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tonemap"),
            entries: &[0, 1, 2, 3, 4, 5].map(|k| tex_entry(k, float)),
        });
        let module = init.shaders.module(device, "passes/tonemap/tonemap.wgsl")?;
        let full = init.layouts.image(device, Some(&layout));
        Ok(TonemapPass {
            pipelines: ["fs_plain", "fs_resolved", "fs_scaled"].map(|entry| {
                frame::fullscreen_pipeline_at(device, "tonemap", &module, &full, init.output_format, None, entry)
            }),
            steps: [step("cs_down")?, step("cs_blur_x")?, step("cs_coefficients")?, step("cs_blur_y")?],
            base: Base::new(device, init.targets),
            layout,
            black: post_texture(device, "black", [1, 1], 1).create_view(&Default::default()),
            device: device.clone(),
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        self.base = Base::new(device, targets);
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, input: Inputs) {
        let read = &ctx.targets.read_hdr;
        if ctx.switches.on("local_shadows") && ctx.switches.on("tonemap") && !ctx.switches.on("debug_view") {
            let [down, blur_x, coefficients, blur_y] = &self.steps;
            let [a, b] = &self.base.views;
            for (step, from, to) in
                [(down, input.source, a), (blur_x, a, b), (coefficients, b, a), (blur_x, a, b), (blur_y, b, a)]
            {
                step.run(encoder, ctx, read, &[from, to], self.base.size);
            }
        }
        let [far, near] = input.blur.unwrap_or([&self.black; 2]);
        let [fine, coarse] = input.bloom.unwrap_or([&self.black; 2]);
        let views = [&self.base.views[0], input.source, far, near, fine, coarse];
        let mut binding = 0..;
        let entries = views.map(|v| wgpu::BindGroupEntry {
            binding: binding.next().expect("endlos"),
            resource: wgpu::BindingResource::TextureView(v),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tonemap"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("tonemap"),
            color_attachments: &[frame::color_attachment(ctx.output, true)],
            timestamp_writes: ctx.timestamps("post/tonemap"),
            ..Default::default()
        });
        let scaled = ctx.targets.view != ctx.targets.output;
        pass.set_pipeline(&self.pipelines[if input.resolved { 1 + scaled as usize } else { 0 }]);
        ctx.bind_image(&mut pass, read);
        pass.set_bind_group(3, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
