//! Härtetest für TAAU und Flimmer-Messung, standardmäßig AUS, kein Bildinhalt:
//! dichter Bestand kleiner Kronen aus einzelnen Blatt-Dreiecken samt Stamm
//! (Klasse Vegetation, vieles unter Pixelgröße) und ungefiltertes,
//! kontrastreiches Rauschen auf dem Gelände.

use crate::frame::{FrameCtx, GeometryPipeline, PassInit};
use crate::programs::Reused;
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] =
    &[Switch { name: "stress", default: 0.0, doc: "Härtetest: 1 dünne Geometrie + Albedo-Rauschen, 2 mit Wind" }];

/// Kronen (Gegenstück `SIDE` in stress.wgsl: SIDE²) und Ecken je Krone.
const INSTANCES: u32 = 640 * 640;
const VERTICES: u32 = 3 * (14 + 2);

pub struct StressPass {
    crowns: wgpu::RenderPipeline,
    noise: wgpu::RenderPipeline,
}

impl StressPass {
    pub fn new(init: &PassInit) -> anyhow::Result<StressPass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/stress/stress.wgsl")?;
        let crowns = GeometryPipeline {
            label: "stress",
            module: &module,
            layout: &init.layouts.world(device, None),
            buffers: &[],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        let module = init.shaders.module(device, "passes/stress/noise.wgsl")?;
        let multiply = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Dst,
            dst_factor: wgpu::BlendFactor::Zero,
            operation: wgpu::BlendOperation::Add,
        };
        let noise = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stress noise"),
            layout: Some(&init.layouts.image(device, None)),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState { color: multiply, alpha: multiply }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(StressPass { crowns, noise })
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if ctx.switches.on("stress") {
            pass.set_pipeline(&self.crowns);
            pass.draw(0..VERTICES, 0..INSTANCES);
        }
    }

    /// Rauschen auf dem beleuchteten Gelände (nach `light`).
    pub fn record_noise(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("stress") || ctx.switches.on("debug_view") {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stress noise"),
            color_attachments: &[crate::frame::color_attachment(&ctx.targets.hdr, false)],
            timestamp_writes: ctx.timestamps("light/stress"),
            ..Default::default()
        });
        pass.set_pipeline(&self.noise);
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.draw(0..3, 0..1);
    }
}
