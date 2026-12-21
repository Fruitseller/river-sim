//! Das zentrale Feld `height` (sichtbare Geländehöhe, Welt-Y, R32Float, volle
//! Mip-Kette als Mittel) und `height_minmax` (Rg32Float). Stufe 0 ist die
//! Catmull-Rom-Hochskalierung von `heights`. Alle lesen es über
//! `common/surface.wgsl`; wer die Höhe verfeinert, ersetzt nur `cs_base` in
//! `shaders/fields/height.wgsl`, Mips und Min/Max folgen daraus.
//!
//! `height_minmax`, Stufe m, Texel t: Schranken von `height` Stufe 0 über
//! den Texelblock t·2^(m+1) … (t+1)·2^(m+1), je Seite um einen Texel
//! erweitert. Damit gilt die Schranke auch für bilinear gelesene Höhen.

use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit, storage_entry};
use crate::switches::Switch;

pub const PASS: &str = "fields/height";

pub const SWITCHES: &[Switch] = &[Switch {
    name: "height_res",
    default: 4096.0,
    doc: "Kantenlänge des Höhenfelds (Zweierpotenz), wirkt beim Start und nach R",
}];

pub struct HeightField {
    /// Gruppe 1: `height`, `height_minmax`.
    pub surface: wgpu::BindGroup,
    /// Je Dispatch: Pipeline, Bindung, Kantenlänge des Ziels.
    steps: Vec<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>,
}

impl HeightField {
    pub fn new(init: &PassInit) -> anyhow::Result<HeightField> {
        let device = init.device;
        let res = (init.switches.get("height_res").clamp(256.0, 8192.0) as u32).next_power_of_two();
        let texture = |label, size: u32, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: size.ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let rect = world_rect(&init.scene.manifest.world);
        let height = Field::new(texture("height", res, wgpu::TextureFormat::R32Float), rect);
        let minmax = Field::new(texture("height_minmax", res / 2, wgpu::TextureFormat::Rg32Float), rect);
        let surface = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surface"),
            layout: &init.layouts.surface,
            entries: &[height.entry(0), minmax.entry(1)],
        });

        let module = init.shaders.module(device, "fields/height.wgsl")?;
        let mut steps = Vec::new();
        let mut step = |entry: &str, src: &wgpu::TextureView, dst: &wgpu::Texture, mip: u32| {
            // Bindung 1 = R32-Ziel, 2 = Rg32-Ziel (s. height.wgsl).
            let binding = if dst.format() == wgpu::TextureFormat::R32Float { 1 } else { 2 };
            let float = wgpu::TextureSampleType::Float { filterable: true };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(entry),
                entries: &[frame::tex_entry(0, float), storage_entry(binding, dst.format())],
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&level(dst, mip)) },
                ],
            });
            let pipeline =
                frame::compute_pipeline(device, &module, &init.layouts.height_producer(device, &layout), entry);
            steps.push((pipeline, group, dst.width() >> mip));
        };
        step("cs_base", &init.fields.get("heights")?.view, &height.texture, 0);
        for mip in 1..height.texture.mip_level_count() {
            step("cs_mip", &level(&height.texture, mip - 1), &height.texture, mip);
        }
        step("cs_minmax_base", &level(&height.texture, 0), &minmax.texture, 0);
        for mip in 1..minmax.texture.mip_level_count() {
            step("cs_minmax_mip", &level(&minmax.texture, mip - 1), &minmax.texture, mip);
        }
        init.fields.register("height", height);
        init.fields.register("height_minmax", minmax);
        Ok(HeightField { surface, steps })
    }

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = ctx.compute(encoder, PASS);
        for (pipeline, group, size) in &self.steps {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(3, group, &[]);
            pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), 1);
        }
    }
}

/// Eine einzelne Mip-Stufe.
fn level(t: &wgpu::Texture, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() })
}
