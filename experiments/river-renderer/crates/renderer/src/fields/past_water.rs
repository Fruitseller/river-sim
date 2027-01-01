//! Wasser des vorigen Stands `past_water`: Der neue zeigt es im ersten Bild und gleitet mit der
//! Uhr `frame.settle` in sein eigenes, zugleich mit dem Gelände. Gelesen über
//! `common/live.wgsl` (Gruppe 1, Bindung 14).
//!
//! Textur Rgba32Uint, halbe Auflösung der Gerinnefelder. Ein Texel fasst die vier Spiegel darunter
//! einzeln und GBA von `channel` gemittelt (Abstand zur Uferlinie, Seite, Riffel und Becken),
//! gepackt nach `common/past_water.wgsl`. Der Abstand zur Uferlinie steht noch einmal allein und
//! filterbar in `past_shore` (R32Float): Der Bewuchs fragt ihn je Pflanze mehrmals und hielte sonst
//! `channel` des Vorgängers fest (128 MiB). Ohne Vorgänger beide 1×1.
//!
//! Gerechnet wird im ersten eigenen Bild: So darf der Nachfolger dieselben Texturen nehmen (`pool`).

use std::cell::RefCell;

use super::{Field, world_rect};
use crate::frame::{self, FLOAT, FrameCtx, PassInit, storage_entry, texture_2d};
use crate::memory::Tracked;
use crate::programs::Reused;

const PASS: &str = "fields/past_water";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
const SHORE: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// Wasserfelder des gezeigten Stands (`Carry`): `water_level`, `channel`.
#[derive(Clone)]
pub struct WaterCarry([wgpu::TextureView; 2]);

impl WaterCarry {
    pub fn of(fields: &super::FieldStore) -> anyhow::Result<WaterCarry> {
        Ok(WaterCarry([fields.get("water_level")?.view, fields.get("channel")?.view]))
    }
}

/// Legt die Texturen an und trägt sie ein; einmal je Szene, nach den Wasserfeldern.
pub fn register(init: &PassInit) -> anyhow::Result<()> {
    if init.fields.registered("past_water") {
        return Ok(());
    }
    let size = if init.carry.is_some_and(|c| c.water.is_some()) {
        (init.fields.get("water_level")?.texture.width() / 2).max(1)
    } else {
        1
    };
    let usage =
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC;
    for (name, format) in [("past_water", FORMAT), ("past_shore", SHORE)] {
        let texture = init.device.texture(&texture_2d(name, [size; 2], format, usage));
        init.fields.register(name, Field::new(texture, world_rect(&init.scene.manifest.world)));
    }
    Ok(())
}

pub struct PastWater {
    /// Offen, bis gerechnet; hält so lange die Felder des Vorgängers.
    step: RefCell<Option<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>>,
}

impl PastWater {
    pub fn new(init: &PassInit) -> anyhow::Result<PastWater> {
        let Some(WaterCarry(old)) = init.carry.and_then(|c| c.water.as_ref()) else {
            return Ok(PastWater { step: None.into() });
        };
        let (past, shore) = (init.fields.get("past_water")?, init.fields.get("past_shore")?);
        let mut layout: Vec<_> = (0..2).map(|k| frame::tex_entry(k, FLOAT)).collect();
        layout.extend([storage_entry(2, FORMAT), storage_entry(3, SHORE)]);
        let layout = init.device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(PASS), entries: &layout });
        let entries: Vec<_> = (old.iter().chain([&past.view, &shore.view]).zip(0..))
            .map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) })
            .collect();
        let group = init.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &layout,
            entries: &entries,
        });
        let module = init.shaders.module(init.device, "fields/past_water.wgsl")?;
        // Gruppe 1 bleibt draußen: Dort liegt `past_water` selbst zum Lesen.
        let layout = init.device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[Some(&init.layouts.frame), None, None, Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = frame::compute_pipeline(init.device, &module, &layout, "cs_past_water");
        Ok(PastWater { step: Some((pipeline, group, past.texture.width())).into() })
    }

    /// Einmal je Stand; danach sind die Felder des alten frei.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let Some((pipeline, group, size)) = self.step.take() else { return };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(PASS),
            timestamp_writes: ctx.timer.and_then(|t| t.compute_pass(PASS)),
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, ctx.frame, &[]);
        pass.set_bind_group(3, &group, &[]);
        pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), 1);
    }
}
