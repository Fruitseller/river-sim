//! Wolken (Stufe `air`): Kumuli und Hangwolken je Pixel durch die Dichte aus
//! `common/clouds.wgsl` (Compute, halbe oder volle Auflösung), über die Bilder auf
//! volle Auflösung gebracht (`resolve.wgsl`) und über das Bild gelegt. Ihre
//! Schatten liest die Sonne aus `cloud_od` (`fields::light`), nicht von hier.

use std::cell::Cell;

use wgpu::TextureFormat as F;

use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] = &[
    Switch {
        name: "cloud_quality",
        default: 0.0,
        doc: "Wolken: 0 halbe Auflösung, 1 volle, wirkt beim Start und nach R",
    },
    Switch { name: "cloud_temporal", default: 1.0, doc: "Wolken in halber Auflösung über vier Bilder schärfen" },
];

pub struct CloudPass {
    march: wgpu::ComputePipeline,
    march_group: wgpu::BindGroup,
    resolve: wgpu::ComputePipeline,
    /// Je Ziel im Wechsel: liest den anderen Verlauf.
    resolve_groups: [wgpu::BindGroup; 2],
    composite: wgpu::RenderPipeline,
    composite_groups: [wgpu::BindGroup; 2],
    size: [u32; 2],
    flip: Cell<usize>,
}

impl CloudPass {
    pub fn new(init: &PassInit) -> anyhow::Result<CloudPass> {
        let device = init.device;
        let full = init.targets.size;
        let scale = if init.switches.on("cloud_quality") { 1 } else { 2 };
        let size = full.map(|s| s.div_ceil(scale));
        let texture = |label, size: [u32; 2], format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let color = texture("clouds", size, HDR_FORMAT);
        let dist = texture("cloud_dist", size, F::Rg32Float);
        let history = [0, 1].map(|_| texture("cloud_history", full, HDR_FORMAT));
        let history_dist = [0, 1].map(|_| texture("cloud_history_dist", full, F::R32Float));

        // Gruppe 3 aus gelesenen, dann geschriebenen Texturen.
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let group = |label, read: &[&wgpu::TextureView], write: &[&wgpu::TextureView]| {
            let first = read.len() as u32;
            let mut layout: Vec<_> = (0..first).map(|k| tex_entry(k, float)).collect();
            layout.extend(write.iter().zip(first..).map(|(v, k)| storage_entry(k, v.texture().format())));
            let layout = device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &layout });
            let entries: Vec<_> = read
                .iter()
                .chain(write)
                .enumerate()
                .map(|(k, v)| wgpu::BindGroupEntry {
                    binding: k as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &entries,
            });
            (layout, group)
        };
        let pipeline = |path, layout: &wgpu::BindGroupLayout| -> anyhow::Result<_> {
            let module = init.shaders.module(device, path)?;
            Ok(frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(layout)), "cs_main"))
        };
        let (layout, march_group) = group("cloud march", &[], &[&color, &dist]);
        let march = pipeline("passes/clouds/march.wgsl", &layout)?;
        let resolved = [0, 1].map(|k: usize| {
            let read = [&color, &dist, &history[1 - k], &history_dist[1 - k]];
            group("cloud resolve", &read, &[&history[k], &history_dist[k]])
        });
        let resolve = pipeline("passes/clouds/resolve.wgsl", &resolved[0].0)?;
        let shown = [0, 1].map(|k: usize| group("cloud composite", &[&history[k]], &[]));
        let module = init.shaders.module(device, "passes/clouds/composite.wgsl")?;
        let layout = init.layouts.image(device, Some(&shown[0].0));
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::SrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let composite =
            frame::blended_fullscreen_pipeline(device, "cloud composite", &module, &layout, HDR_FORMAT, over);
        Ok(CloudPass {
            march,
            march_group,
            resolve,
            resolve_groups: resolved.map(|g| g.1),
            composite,
            composite_groups: shown.map(|g| g.1),
            size,
            flip: Cell::new(0),
        })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("clouds") && !ctx.switches.on("cloud_banks") {
            return;
        }
        let k = 1 - self.flip.get();
        self.flip.set(k);
        let [w, h] = ctx.targets.size;
        for (name, pipeline, group, size) in [
            ("air/clouds", &self.march, &self.march_group, self.size),
            ("air/cloud-resolve", &self.resolve, &self.resolve_groups[k], [w, h]),
        ] {
            let mut pass = ctx.compute(encoder, name);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(2, &ctx.targets.read_opaque, &[]);
            pass.set_bind_group(3, group, &[]);
            pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cloud composite"),
            color_attachments: &[frame::color_attachment(&ctx.targets.hdr, false)],
            timestamp_writes: ctx.timestamps("air/cloud-composite"),
            ..Default::default()
        });
        pass.set_pipeline(&self.composite);
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.set_bind_group(3, &self.composite_groups[k], &[]);
        pass.draw(0..3, 0..1);
    }
}
