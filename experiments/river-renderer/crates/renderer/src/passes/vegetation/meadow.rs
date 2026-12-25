//! Bodenbewuchs um die Kamera (`meadow.wgsl`): hängt je Bild Pflanzen hinter die
//! der Welt an; Auswahl und Zeichnen teilen sie mit den Bäumen (`view.rs`).

use std::cell::RefCell;

use wgpu::{TextureFormat as F, TextureUsages as T};

use super::bind::{Slot, group, rebind, world_texture};
use super::plants::Plants;
use crate::fields::Field;
use crate::frame::{self, FrameCtx, PassInit};

/// Ringe und Fenster 2 · RANGE0 / CELL0 in meadow.wgsl.
const LEVELS: u32 = 4;
const WINDOW: u32 = 304;

pub struct Meadow {
    pipelines: [wgpu::ComputePipeline; 3],
    group: wgpu::BindGroup,
    /// Dieselbe Gruppe mit dem Standort des vorigen Stands, bis das Ausgleiten fertig ist.
    then: RefCell<Option<wgpu::BindGroup>>,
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
        let blank = Field::new(world_texture(device, "meadow blank", 1, 1, F::Rgba8Unorm, T::empty()), fields[0].rect);
        slots.extend([7, 8, 9, 10].map(|k| (k, Slot::Field(&blank))));
        let (layout, group) = group(device, "meadow", &slots);
        let old = init.carry.and_then(|c| c.flora.as_ref());
        let then = old.map(|old| {
            let ([_, _, site, ground], crown) = (&old.fields, old.crown.as_ref().unwrap_or(&blank));
            let other = [(7, site), (8, ground), (9, &old.shore), (10, crown)].map(|(k, f)| (k, Slot::Field(f)));
            rebind(device, &layout, &slots, &other)
        });
        let layout = init.layouts.world(device, Some(&layout));
        let pipelines =
            ["cs_begin", "cs_scatter", "cs_end"].map(|entry| frame::compute_pipeline(device, &module, &layout, entry));
        Ok(Meadow { pipelines, group, then: RefCell::new(then) })
    }

    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if ctx.uniforms.settle.x >= 1.0 {
            self.then.take();
        }
        let then = self.then.borrow();
        let mut pass = ctx.compute(encoder, "vegetation/meadow");
        pass.set_bind_group(3, then.as_ref().unwrap_or(&self.group), &[]);
        for (pipeline, size) in self.pipelines.iter().zip([[1; 3], [WINDOW / 8, WINDOW / 8, LEVELS], [1; 3]]) {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(size[0], size[1], size[2]);
        }
    }
}
