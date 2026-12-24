//! Gischt (Stufe `forward`, nach dem Wasser): weiche, beleuchtete Partikel an den
//! Quellen aus `scene::channel::spray`. Der Alphakanal des Bilds (zeitliche
//! Verlässlichkeit) sinkt mit der Deckung.

use crate::memory::Tracked;
use crate::programs::Reused;
use scene::channel::Emitter;

use crate::frame::{self, FrameCtx, PassInit, tex_entry};
use crate::targets::HDR_FORMAT;

/// Partikel je Quelle bei voller Stärke: Fall, Aufschlag, Felsküste.
const COUNT: [f32; 3] = [110.0, 860.0, 40.0];
/// Fetzen je Quelle eines Falls und je Welteinheit Breite; `water_veil_count` vervielfacht sie.
const COMETS: f32 = 480.0;
/// Marke in der Teilchennummer, Gegenstück `COMET` in spray.wgsl.
const COMET: u32 = 0x8000_0000;

pub struct Spray {
    pipeline: wgpu::RenderPipeline,
    /// Je Stand der Farbstoffe (`Sim::carried`) eine Gruppe.
    groups: [wgpu::BindGroup; 2],
    /// Teilchen dieses Stands, und samt denen des vorigen dahinter.
    count: [u32; 2],
}

impl Spray {
    pub fn new(
        init: &PassInit,
        tracers: [&wgpu::TextureView; 2],
        index: &wgpu::TextureView,
        noise: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> anyhow::Result<Option<Spray>> {
        let device = init.device;
        let mut emitters: Vec<Emitter> = init.fields.list("spray_emitters");
        let own = emitters.len();
        // Die Quellen des vorigen Stands klingen beim Übergang aus: negative Stärke.
        let past = init.carry.iter().flat_map(|c| &c.spray);
        emitters.extend(past.map(|e| Emitter { strength: -e.strength, ..*e }));
        let particles: Vec<[u32; 2]> = emitters
            .iter()
            .enumerate()
            .flat_map(|(k, e)| {
                let n = (COUNT[e.kind as usize] * e.strength.abs()).ceil() as u32;
                let falls = e.kind == 0.0;
                let veil = if falls { init.switches.get("water_veil_count") * COMETS * e.width.min(1.5) } else { 0.0 };
                let comets = (veil * e.strength.abs()).ceil() as u32;
                (0..n).map(move |i| [k as u32, i]).chain((0..comets.min(0xffff)).map(move |i| [k as u32, COMET | i]))
            })
            .collect();
        if particles.is_empty() {
            return Ok(None);
        }
        let storage = |label, contents: &[u8]| {
            device.buffer_with(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let emitters = storage("spray emitters", bytemuck::cast_slice(&emitters));
        let count = [particles.iter().filter(|p| p[0] < own as u32).count(), particles.len()].map(|n| n as u32);
        let particles = storage("spray particles", bytemuck::cast_slice(&particles));
        let buffer = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("spray"),
            entries: &[
                buffer(0),
                buffer(1),
                tex_entry(2, float),
                tex_entry(3, float),
                super::sampler_entry(4),
                tex_entry(5, wgpu::TextureSampleType::Uint),
            ],
        });
        let groups = tracers.map(|t| {
            let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("spray"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: emitters.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: particles.as_entire_binding() },
                    view(2, t),
                    view(3, noise),
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(sampler) },
                    view(5, index),
                ],
            })
        });
        let module = init.shaders.module(device, "passes/water/spray.wgsl")?;
        let over = |src_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let blend = wgpu::BlendState { color: over(wgpu::BlendFactor::One), alpha: over(wgpu::BlendFactor::Zero) };
        let pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("spray"),
            layout: Some(&init.layouts.image(device, Some(&layout))),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: Some(frame::depth_state(false, wgpu::CompareFunction::Greater, Default::default())),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Some(Spray { pipeline, groups, count }))
    }

    /// Im gemeinsamen Forward-Pass (`FrameCtx::forward`).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx, carried: usize) {
        if ctx.switches.on("water_spray") {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(3, &self.groups[carried], &[]);
            pass.draw(0..4, 0..self.count[(ctx.uniforms.settle.y < 1.0) as usize]);
        }
    }
}
