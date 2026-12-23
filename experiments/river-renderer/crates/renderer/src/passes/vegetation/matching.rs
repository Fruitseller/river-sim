//! Abgleich von altem und neuem Bestand über den Platz der Pflanzen (`match.wgsl`): Beim
//! Ausgleiten nach einem neuen Stand wachsen neue, schrumpfen wegfallende, stehen bleibende still.

use wgpu::BufferUsages as U;

use super::bind::{Slot, group};
use super::plants::FloraCarry;
use crate::fields::Field;
use crate::frame::{self, FrameCtx, PassInit};
use crate::memory::Tracked;

/// Fächer der Hash-Tabelle; zu voll wird sie erst bei weit über einer Million Pflanzen.
const SLOTS: u64 = 1 << 21;
/// `counter[4..7]`: Dispatch über alle Pflanzen (cs_finish in place.wgsl).
const GROUPS_AT: u64 = 16;
/// `Memory::left`.
const LEFT_AT: u64 = 12;

pub struct Matching {
    table: wgpu::Buffer,
    /// `Memory` (memory.wgsl).
    info: wgpu::Buffer,
    /// `cs_old`, `cs_new`, `cs_gone`, je mit dem Zähler, der ihre Gruppen vorgibt.
    steps: [(wgpu::ComputePipeline, wgpu::BindGroup, wgpu::Buffer); 3],
}

impl Matching {
    /// `plants` und `counter`: der neue Bestand; `memory`: Slots zu memory.wgsl.
    pub fn new(
        init: &PassInit,
        old: &FloraCarry,
        plants: &wgpu::Buffer,
        counter: &wgpu::Buffer,
        top: &Field,
        memory: &[(u32, Slot)],
        info: wgpu::Buffer,
    ) -> anyhow::Result<Matching> {
        let device = init.device;
        let table = device.buffer(&wgpu::BufferDescriptor {
            label: Some("veg match"),
            size: SLOTS * 4,
            usage: U::STORAGE | U::COPY_DST,
            mapped_at_creation: false,
        });
        let module = init.shaders.module(device, "passes/vegetation/match.wgsl")?;
        let step = |entry: &str, slots: &[(u32, Slot)], groups: &wgpu::Buffer| {
            let (layout, group) = group(device, entry, slots);
            let layout = init.layouts.world(device, Some(&layout));
            (frame::compute_pipeline(device, &module, &layout, entry), group, groups.clone())
        };
        let (new, count) = ((0, Slot::Write(plants)), (1, Slot::Write(counter)));
        let (was, was_count) = ((2, Slot::Read(&old.plants)), (3, Slot::Read(&old.counter)));
        let (slots, counted) = ((4, Slot::Write(&table)), (5, Slot::Read(counter)));
        let [lift, level] = old.dug.each_ref();
        let (lift, level, before) = ((7, Slot::Field(lift)), (8, Slot::Field(level)), (9, Slot::Field(&old.before)));
        let steps = [
            step("cs_old", &[was, was_count, slots], &old.counter),
            step("cs_new", &[&[new, was, slots, counted, lift, level, before], memory].concat(), counter),
            step(
                "cs_gone",
                &[&[new, count, was, was_count, slots, (6, Slot::Field(top)), lift, level, before], memory].concat(),
                &old.counter,
            ),
        ];
        Ok(Matching { table, steps, info })
    }

    /// `left`: so viel vom Übergang des Vorgängers steht noch aus.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, left: f32) {
        ctx.queue.write_buffer(&self.info, LEFT_AT, bytemuck::bytes_of(&left));
        encoder.clear_buffer(&self.table, 0, None);
        let mut pass = ctx.compute(encoder, "fields/veg_match");
        for (pipeline, group, groups) in &self.steps {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(3, group, &[]);
            pass.dispatch_workgroups_indirect(groups, GROUPS_AT);
        }
    }
}
