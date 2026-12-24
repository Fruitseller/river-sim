//! Leben (Stufe `forward`, nach der Gischt im selben Pass): Vögel, Pollen, Blätter und
//! Glühwürmchen als ein paar hundert Instanzen ohne Puffer und ohne Zustand, s.
//! `passes/life/life.wgsl`. Ein Bild hängt nur von seiner Zeit ab.

use crate::frame::{self, FrameCtx, PassInit};
use crate::programs::Reused;
use crate::switches::Switch;
use crate::targets::HDR_FORMAT;

pub const SWITCHES: &[Switch] = &[
    Switch { name: "life", default: 1.0, doc: "Vögel, Pollen, Blätter, Glühwürmchen, 0 = aus" },
    Switch { name: "life_birds", default: 1.0, doc: "Möwen und Schwarm (Deckkraft)" },
    Switch { name: "life_pollen", default: 1.0, doc: "Pollen im Gegenlicht nah der Kamera (Deckkraft)" },
    Switch { name: "life_leaves", default: 1.0, doc: "Treibende Blätter am Wald (Deckkraft)" },
    Switch { name: "life_flies", default: 1.0, doc: "Glühwürmchen im Schatten, nur bei tiefer Sonne (Deckkraft)" },
];

const GULLS: u32 = 16;
const SWARM: u32 = 90;
const POLLEN: u32 = 260;
const LEAVES: u32 = 34;
const FLIES: u32 = 60;

/// `generated/life.wgsl`
pub fn wgsl() -> String {
    format!(
        "const LIFE_GULLS: u32 = {GULLS}u;\nconst LIFE_POLLEN: u32 = {POLLEN}u;\nconst LIFE_LEAVES: u32 = {LEAVES}u;\n"
    )
}

pub struct LifePass {
    birds: wgpu::RenderPipeline,
    motes: wgpu::RenderPipeline,
}

impl LifePass {
    pub fn new(init: &PassInit) -> anyhow::Result<LifePass> {
        let device = init.device;
        let module = init.shaders.module(device, "passes/life/life.wgsl")?;
        let layout = init.layouts.image(device, None);
        // Farbe vormultipliziert; Alpha (zeitliche Verlässlichkeit) sinkt mit der Deckung.
        let over = |src_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let blend = wgpu::BlendState { color: over(wgpu::BlendFactor::One), alpha: over(wgpu::BlendFactor::Zero) };
        let pipeline = |vertex, fragment| {
            device.render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: Some(frame::depth_state(false, wgpu::CompareFunction::Greater, Default::default())),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Ok(LifePass { birds: pipeline("vs_bird", "fs_bird"), motes: pipeline("vs_mote", "fs_mote") })
    }

    pub fn on(&self, ctx: &FrameCtx) -> bool {
        ctx.switches.on("life")
    }

    /// Im gemeinsamen Forward-Pass (`FrameCtx::forward`).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !self.on(ctx) {
            return;
        }
        if ctx.switches.on("life_birds") {
            pass.set_pipeline(&self.birds);
            pass.draw(0..12, 0..GULLS + SWARM);
        }
        pass.set_pipeline(&self.motes);
        pass.draw(0..6, 0..POLLEN + LEAVES + FLIES);
    }
}
