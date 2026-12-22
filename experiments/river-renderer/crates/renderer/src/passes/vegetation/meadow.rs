//! Bodenbewuchs um die Kamera (`meadow.wgsl`): hängt je Bild Pflanzen hinter die
//! der Welt an; Auswahl und Zeichnen teilen sie mit den Bäumen (`view.rs`).

use super::bind::{Slot, group};
use super::plants::Plants;
use crate::frame::{self, FrameCtx, PassInit};

/// Ringe und Fenster 2 · RANGE0 / CELL0 in meadow.wgsl.
const LEVELS: u32 = 4;
const WINDOW: u32 = 304;

pub struct Meadow {
    pipelines: [wgpu::ComputePipeline; 3],
    group: wgpu::BindGroup,
}

impl Meadow {
    /// Braucht `veg_*` und `crown` im Register.
    pub fn new(init: &PassInit, plants: &Plants) -> anyhow::Result<Meadow> {
        let device = init.device;
        let fields = ["veg_site", "veg_ground", "crown", "surface_top", "veg_shore"].map(|n| init.fields.get(n));
        let fields = fields.into_iter().collect::<anyhow::Result<Vec<_>>>()?;
        let module = init.shaders.module(device, "passes/vegetation/meadow.wgsl")?;
        let mut slots: Vec<_> = fields.iter().zip([0, 1, 2, 3, 4]).map(|(f, k)| (k, Slot::Field(f))).collect();
        slots.extend([(5, Slot::Write(&plants.buffer)), (6, Slot::Write(&plants.counter))]);
        let (layout, group) = group(device, "meadow", &slots);
        let layout = init.layouts.world(device, Some(&layout));
        let pipelines =
            ["cs_begin", "cs_scatter", "cs_end"].map(|entry| frame::compute_pipeline(device, &module, &layout, entry));
        Ok(Meadow { pipelines, group })
    }

    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = ctx.compute(encoder, "vegetation/meadow");
        pass.set_bind_group(3, &self.group, &[]);
        for (pipeline, size) in self.pipelines.iter().zip([[1; 3], [WINDOW / 8, WINDOW / 8, LEVELS], [1; 3]]) {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(size[0], size[1], size[2]);
        }
    }
}
