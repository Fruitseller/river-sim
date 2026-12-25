//! Kronenfeld `crown` (Rgba16Float, Weltquadrat, Mips): r Kronenbasis und g
//! Kronendach über Grund (Welteinheiten), b Extinktion / 40 (1/Welteinheit),
//! a Deckung. Gerastert bei neuem Stand aus DENSELBEN Pflanzen wie das Bild, in echter Größe.
//! Verworfen (Godot-Stand): die Kronenhöhe ins Höhenfeld der Sonne rechnen. Ein Höhenfeld ist nie
//! halbdurchlässig, das gab harte, zu dunkle Waldränder und keine Einzelbaum-Schatten.

use wgpu::TextureFormat as F;
use wgpu::TextureUsages as T;

use super::bind::{Slot, group, world_texture};
use super::library::Library;
use super::plants::Plants;
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit};
use crate::programs::Reused;
use crate::targets::DEPTH_FORMAT;

/// Kantenlänge (~2,7 m je Texel).
const RES: u32 = 4096;
const MIPS: u32 = 7;

pub struct Crown {
    pub field: Field,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    target: wgpu::TextureView,
    depth: wgpu::TextureView,
    mip_pipeline: wgpu::ComputePipeline,
    mips: Vec<wgpu::BindGroup>,
}

impl Crown {
    pub fn new(init: &PassInit, plants: &Plants, library: &Library) -> anyhow::Result<Crown> {
        let device = init.device;
        let texture = world_texture(
            device,
            "crown",
            RES,
            MIPS,
            F::Rgba16Float,
            T::RENDER_ATTACHMENT | T::STORAGE_BINDING | T::COPY_SRC,
        );
        let level = |mip| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: mip,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let depth = world_texture(device, "crown depth", RES, 1, DEPTH_FORMAT, T::RENDER_ATTACHMENT)
            .create_view(&Default::default());
        let module = init.shaders.module(device, "passes/vegetation/crown.wgsl")?;
        let slots = [(0, Slot::Read(&plants.buffer)), (1, Slot::Read(&library.hulls))];
        let (layout, group) = group(device, "crown", &slots);
        let pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("crown"),
            layout: Some(&init.layouts.world(device, Some(&layout))),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(frame::depth_state(true, wgpu::CompareFunction::Greater, Default::default())),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(F::Rgba16Float.into())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let module = init.shaders.module(device, "passes/vegetation/crown_mip.wgsl")?;
        let mip_layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crown mip"),
            entries: &[
                frame::tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                frame::storage_entry(1, F::Rgba16Float),
            ],
        });
        let mips = (1..MIPS)
            .map(|m| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("crown mip"),
                    layout: &mip_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&level(m - 1)),
                        },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&level(m)) },
                    ],
                })
            })
            .collect();
        let mip_pipeline_layout = device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("crown mip"),
            bind_group_layouts: &[Some(&mip_layout)],
            immediate_size: 0,
        });
        let mip_pipeline = frame::compute_pipeline(device, &module, &mip_pipeline_layout, "cs_mip");
        let target = level(0);
        let field = Field::new(texture, world_rect(&init.scene.manifest.world));
        init.fields.register("crown", field.clone());
        Ok(Crown { field, pipeline, group, target, depth, mip_pipeline, mips })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, plants: &Plants) {
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("crown"),
                // Deckung 0 löschen: `color_attachment` löscht mit Alpha 1.
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: ctx.timestamps("fields/crown"),
                ..Default::default()
            });
            if ctx.switches.on("vegetation") {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, ctx.frame, &[]);
                pass.set_bind_group(1, ctx.surface, &[]);
                pass.set_bind_group(3, &self.group, &[]);
                pass.draw_indirect(&plants.counter, 32);
            }
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("crown mips"),
            timestamp_writes: ctx.timer.and_then(|t| t.compute_pass("fields/crown_mips")),
        });
        pass.set_pipeline(&self.mip_pipeline);
        for (k, g) in self.mips.iter().enumerate() {
            pass.set_bind_group(0, g, &[]);
            let n = (RES >> (k + 1)).div_ceil(8);
            pass.dispatch_workgroups(n, n, 1);
        }
    }
}
