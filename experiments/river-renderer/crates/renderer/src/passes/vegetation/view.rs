//! Eine Ansicht auf den Bestand: Auswahl (`cull.wgsl`) und Instanzlisten für
//! EINE Matrix. Das Bild ist eine Ansicht, eine Schattenkarte eine zweite;
//! beide teilen Pflanzen, Meshes und den Vertex-Shader.

use wgpu::BufferUsages as U;

use super::bind::{Slot, group};
use super::library::{self, Library};
use super::plants::Plants;
use crate::frame::{self, FrameCtx, PassInit};

/// Einträge der Instanzlisten je Bild (Übergänge zählen doppelt).
const MAX_VISIBLE: u64 = 3 << 20;

/// Spiegel von `struct View` in veg_view.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewUniform {
    view_proj: glam::Mat4,
    /// x 1 = eigene Matrix (sonst die des Bilds), y Pixel je Welteinheit für die LOD-Wahl.
    params: glam::Vec4,
}

pub struct View {
    uniform: wgpu::Buffer,
    pub args: wgpu::Buffer,
    pipelines: [wgpu::ComputePipeline; 4],
    cull_group: wgpu::BindGroup,
    pub draw_layout: wgpu::BindGroupLayout,
    draw_group: wgpu::BindGroup,
}

impl View {
    pub fn new(init: &PassInit, plants: &Plants, library: &Library) -> anyhow::Result<View> {
        let device = init.device;
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let buckets = library::buckets() as u64;
        let uniform = buffer("veg view", size_of::<ViewUniform>() as u64, U::UNIFORM | U::COPY_DST);
        let counts = buffer("veg counts", buckets * 4, U::STORAGE);
        let visible = buffer("veg visible", MAX_VISIBLE * 4, U::STORAGE);
        let args = buffer("veg draw args", buckets * 20, U::STORAGE | U::INDIRECT | U::COPY_SRC);
        let module = init.shaders.module(device, "passes/vegetation/cull.wgsl")?;
        let slots = [
            (0, Slot::Read(&plants.buffer)),
            (1, Slot::Read(&library.hulls)),
            (2, Slot::Read(&library.templates)),
            (3, Slot::Read(&plants.counter)),
            (4, Slot::Write(&counts)),
            (5, Slot::Write(&visible)),
            (6, Slot::Write(&args)),
            (7, Slot::Uniform(&uniform)),
        ];
        let (layout, cull_group) = group(device, "veg cull", &slots);
        let layout = init.layouts.world(device, Some(&layout));
        let pipelines = ["cs_clear", "cs_count", "cs_offsets", "cs_write"]
            .map(|entry| frame::compute_pipeline(device, &module, &layout, entry));
        let slots = [
            (0, Slot::Read(&plants.buffer)),
            (1, Slot::Read(&visible)),
            (2, Slot::Read(&library.hulls)),
            (7, Slot::Uniform(&uniform)),
        ];
        let (draw_layout, draw_group) = group(device, "veg draw", &slots);
        Ok(View { uniform, args, pipelines, cull_group, draw_layout, draw_group })
    }

    /// Eigene Matrix setzen; ohne Aufruf gilt die Kamera des Bilds.
    pub fn set(&self, queue: &wgpu::Queue, view_proj: glam::Mat4, pixels_per_unit: f32) {
        let u = ViewUniform { view_proj, params: glam::Vec4::new(1.0, pixels_per_unit, 0.0, 0.0) };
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

    /// Ein indirekter Aufruf je Mesh × Stufe (Instanzzahl 0 = leer).
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, library: &Library) {
        pass.set_bind_group(3, &self.draw_group, &[]);
        pass.set_vertex_buffer(0, library.vertices.slice(..));
        pass.set_index_buffer(library.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.multi_draw_indexed_indirect(&self.args, 0, library::buckets() as u32);
    }
}
