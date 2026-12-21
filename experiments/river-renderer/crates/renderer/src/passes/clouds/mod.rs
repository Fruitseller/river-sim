//! Wolken (Stufe `air`): Kumuli und Hangwolken je Pixel durch die Dichte aus
//! `common/clouds.wgsl` (Compute, halbe oder volle Auflösung), dann kantentreu
//! über das Bild gelegt. Ihre Schatten liest die Sonne aus `cloud_od`
//! (`fields::light`), nicht aus diesem Pass.

use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] = &[Switch {
    name: "cloud_quality",
    default: 0.0,
    doc: "Wolken: 0 halbe Auflösung, 1 volle, wirkt beim Start und nach R",
}];

pub struct CloudPass {
    march: wgpu::ComputePipeline,
    march_group: wgpu::BindGroup,
    composite: wgpu::RenderPipeline,
    composite_group: wgpu::BindGroup,
    size: [u32; 2],
}

impl CloudPass {
    pub fn new(init: &PassInit) -> anyhow::Result<CloudPass> {
        let device = init.device;
        let scale = if init.switches.on("cloud_quality") { 1 } else { 2 };
        let size = init.targets.size.map(|s| s.div_ceil(scale));
        let texture = |label, format| {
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
        let color = texture("clouds", HDR_FORMAT);
        let dist = texture("cloud_dist", wgpu::TextureFormat::R32Float);
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            let layout =
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&color) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&dist) },
                ],
            });
            (layout, group)
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let (march_layout, march_group) =
            group("cloud march", &[storage_entry(0, HDR_FORMAT), storage_entry(1, wgpu::TextureFormat::R32Float)]);
        let (read_layout, composite_group) = group("cloud composite", &[tex_entry(0, float), tex_entry(1, float)]);
        let module = init.shaders.module(device, "passes/clouds/march.wgsl")?;
        let march =
            frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(&march_layout)), "cs_main");
        let module = init.shaders.module(device, "passes/clouds/composite.wgsl")?;
        let layout = init.layouts.image(device, Some(&read_layout));
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::SrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let composite =
            frame::blended_fullscreen_pipeline(device, "cloud composite", &module, &layout, HDR_FORMAT, over);
        Ok(CloudPass { march, march_group, composite, composite_group, size })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("clouds") && !ctx.switches.on("cloud_banks") {
            return;
        }
        {
            let mut pass = ctx.compute(encoder, "air/clouds");
            pass.set_pipeline(&self.march);
            pass.set_bind_group(2, &ctx.targets.read_opaque, &[]);
            pass.set_bind_group(3, &self.march_group, &[]);
            pass.dispatch_workgroups(self.size[0].div_ceil(8), self.size[1].div_ceil(8), 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cloud composite"),
            color_attachments: &[frame::color_attachment(&ctx.targets.hdr, false)],
            timestamp_writes: ctx.timestamps("air/cloud-composite"),
            ..Default::default()
        });
        pass.set_pipeline(&self.composite);
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.set_bind_group(3, &self.composite_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
