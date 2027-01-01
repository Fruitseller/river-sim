//! Eine Ansicht auf den Bestand: Auswahl (`cull.wgsl`) und Instanzlisten für
//! EINE Matrix. Das Bild ist eine Ansicht, eine Schattenkarte eine zweite;
//! beide teilen Pflanzen, Meshes und den Vertex-Shader.

use crate::memory::Tracked;
use wgpu::BufferUsages as U;

use super::bind::{Slot, group, rebind};
use super::library::{self, Library};
use super::plants::{self, Plants};
use crate::frame::{self, FrameCtx, PassInit};

/// Einträge der Instanzlisten je Bild (Übergänge zählen doppelt).
const MAX_VISIBLE: u64 = 3 << 18;
/// `Instance` in veg_view.wgsl.
const INSTANCE_BYTES: u64 = 48;

/// Spiegel von `struct View` in veg_view.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewUniform {
    view_proj: glam::Mat4,
    /// x 1 = eigene Matrix (sonst die des Bilds), y Pixel je Welteinheit für die LOD-Wahl,
    /// z Anteil der Bestands-Körper.
    params: glam::Vec4,
}

/// Zwischenspeicher der Auswahl. Jede füllt ihn neu und liest ihn danach nicht mehr, darum teilen ihn alle
/// Ansichten.
pub struct Scratch {
    counts: wgpu::Buffer,
    pub picks: wgpu::Buffer,
}

impl Scratch {
    pub fn new(device: &wgpu::Device) -> Scratch {
        Scratch {
            counts: device.buffer("veg counts", library::buckets() as u64 * 4, U::STORAGE),
            picks: device.buffer_refilled("veg picks", plants::MAX_PLANTS * 8, U::STORAGE | U::COPY_DST),
        }
    }
}

pub struct View {
    uniform: wgpu::Buffer,
    pub args: wgpu::Buffer,
    pipelines: [wgpu::ComputePipeline; 4],
    /// Nach dem Übergang, mit dem eigenen Lauf statt dem des Vorgängers.
    own_group: Option<wgpu::BindGroup>,
    cull_group: wgpu::BindGroup,
    pub draw_layout: wgpu::BindGroupLayout,
    draw_group: wgpu::BindGroup,
    pub visible: wgpu::Buffer,
}

impl View {
    /// `each`: Füllt die Auswahl jedes Bild neu? Dann teilen sich alle Stände den Puffer. Die Schattenkarte zeichnet bei
    /// Wind auch aus der vorigen Auswahl, die darf der nächste Stand nicht leeren.
    pub fn new(
        init: &PassInit,
        world: &Plants,
        library: &Library,
        scratch: &Scratch,
        each: bool,
    ) -> anyhow::Result<View> {
        let device = init.device;
        let uniform = device.buffer("veg view", size_of::<ViewUniform>() as u64, U::UNIFORM | U::COPY_DST);
        let (bytes, usage) = (MAX_VISIBLE * INSTANCE_BYTES, U::STORAGE | U::COPY_SRC | U::COPY_DST);
        let visible = if each {
            device.buffer_refilled("veg visible", bytes, usage)
        } else {
            device.buffer("veg visible", bytes, usage)
        };
        let args =
            device.buffer("veg draw args", library::buckets() as u64 * 20, U::STORAGE | U::INDIRECT | U::COPY_SRC);
        // Ohne Vorgänger die eigenen: Dann steht die Uhr auf 1, und niemand liest sie.
        let own = init.fields.get("flow_velocity")?;
        let old = init.carry.and_then(|c| c.flora.as_ref()).map(|f| &f.flow);
        let shore = init.fields.get("past_shore")?;
        let module = init.shaders.module(device, "passes/vegetation/cull.wgsl")?;
        let [now, then] = world.heights();
        let slots = [
            (0, Slot::Read(&world.buffer)),
            (1, Slot::Read(&library.hulls)),
            (2, Slot::Read(&library.templates)),
            (3, Slot::Read(&world.counter)),
            (4, Slot::Write(&scratch.counts)),
            (5, Slot::Write(&visible)),
            (6, Slot::Write(&args)),
            (7, Slot::Uniform(&uniform)),
            (8, Slot::Write(&scratch.picks)),
            (9, Slot::Field(old.unwrap_or(&own))),
            (10, Slot::Field(&shore)),
            (11, Slot::Field(now)),
            (12, Slot::Field(then)),
        ];
        let (layout, cull_group) = group(device, "veg cull", &slots);
        let own = [(9, Slot::Field(&own)), (12, Slot::Field(now))];
        let own_group = old.map(|_| rebind(device, &layout, &slots, &own));
        let layout = init.layouts.world(device, Some(&layout));
        let pipelines = ["cs_clear", "cs_count", "cs_offsets", "cs_write"]
            .map(|entry| frame::compute_pipeline(device, &module, &layout, entry));
        let slots = [(1, Slot::Read(&visible)), (2, Slot::Read(&library.hulls)), (7, Slot::Uniform(&uniform))];
        let (draw_layout, draw_group) = group(device, "veg draw", &slots);
        Ok(View { uniform, args, pipelines, own_group, cull_group, draw_layout, draw_group, visible })
    }

    /// Nach dem Übergang liest niemand mehr den Lauf des Vorgängers.
    pub fn release_then(&mut self, old: &mut Vec<wgpu::BindGroup>) {
        if let Some(own) = self.own_group.take() {
            old.push(std::mem::replace(&mut self.cull_group, own));
        }
    }

    /// Eigene Matrix setzen, `aggregate` = Anteil der Bestands-Körper 0…1; ohne Aufruf gilt die Kamera des Bilds.
    pub fn set(&self, queue: &wgpu::Queue, view_proj: glam::Mat4, pixels_per_unit: f32, aggregate: f32) {
        let u = ViewUniform { view_proj, params: glam::Vec4::new(1.0, pixels_per_unit, aggregate, 0.0) };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    pub fn cull(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, plants: &Plants, name: &'static str) {
        let mut pass = ctx.compute(encoder, name);
        pass.set_bind_group(3, &self.cull_group, &[]);
        let [clear, count, offsets, write] = &self.pipelines;
        pass.set_pipeline(clear);
        pass.dispatch_workgroups((library::buckets() as u32).div_ceil(64), 1, 1);
        pass.set_pipeline(count);
        pass.dispatch_workgroups_indirect(&plants.counter, 16);
        pass.set_pipeline(offsets);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(write);
        pass.dispatch_workgroups_indirect(&plants.counter, 16);
    }

    /// Ein indirekter Aufruf je Mesh × Zeichen-Schritt (Instanzzahl 0 = leer).
    /// `part`: der wievielte von wie vielen Teilen. Mesh und Zeichen-Schritt zählen zusammen,
    /// so verteilt sich beides bei jeder Teilezahl gleichmäßig.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, library: &Library, (part, parts): (usize, usize)) {
        pass.set_bind_group(3, &self.draw_group, &[]);
        pass.set_vertex_buffer(0, library.vertices.slice(..));
        pass.set_index_buffer(library.indices.slice(..), wgpu::IndexFormat::Uint16);
        if parts == 1 {
            return pass.multi_draw_indexed_indirect(&self.args, 0, library::buckets() as u32);
        }
        let turn = |k: usize| (k / library::STEPS + k % library::STEPS) % parts;
        for k in (0..library::buckets()).filter(|&k| turn(k) == part) {
            pass.draw_indexed_indirect(&self.args, 20 * k as u64);
        }
    }
}
