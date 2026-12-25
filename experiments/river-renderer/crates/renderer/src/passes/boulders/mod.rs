//! Blöcke an Halde, Wandfuß, Riffel und Felsküste (Stufe `geometry`, Klasse
//! `rock`). Gesetzt werden sie einmal je neuem Stand vom Relief
//! (`fields/relief/boulders.wgsl`, `Relief::boulders`), hier folgen je Bild
//! Auswahl samt LOD (`prepare`) und ein indirekter Aufruf je Mesh × Stufe (`draw`).

pub mod library;

use crate::memory::Tracked;
use crate::programs::Reused;
use wgpu::BufferUsages as U;

use crate::fields::relief::Relief;
use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};
use crate::fresh::Fresh;
use crate::switches::Switch;
use library::{BUCKETS, Library, VERTEX_LAYOUT};

pub const SWITCHES: &[Switch] = &[Switch { name: "boulders", default: 1.0, doc: "Blöcke als Instanzen zeichnen" }];

pub struct BoulderPass {
    library: Library,
    /// Zähler und indirekte Arbeitsgruppen aus der Platzierung.
    counter: wgpu::Buffer,
    args: wgpu::Buffer,
    cull: [wgpu::ComputePipeline; 4],
    cull_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    draw_group: wgpu::BindGroup,
    /// Was `prepare` je Bild auswählt: Nummer und V jedes Blocks.
    lists: [wgpu::Buffer; 2],
}

/// Gruppe 3 aus Speicher-Puffern, Bindung = Platz; `writable` ab diesem Platz. Dahinter `more`.
fn storage_group(
    device: &wgpu::Device,
    label: &str,
    buffers: &[&wgpu::Buffer],
    writable: usize,
    more: Vec<(wgpu::BindGroupLayoutEntry, wgpu::BindingResource)>,
) -> (wgpu::BindGroupLayout, wgpu::BindGroup) {
    let mut layout: Vec<_> = (0..buffers.len())
        .map(|k| wgpu::BindGroupLayoutEntry {
            binding: k as u32,
            visibility: if k < writable { frame::ALL } else { wgpu::ShaderStages::COMPUTE },
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: k < writable },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    layout.extend(more.iter().map(|m| m.0));
    let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &layout });
    let mut entries: Vec<_> = buffers
        .iter()
        .enumerate()
        .map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() })
        .collect();
    entries.extend(more.into_iter().map(|(l, resource)| wgpu::BindGroupEntry { binding: l.binding, resource }));
    let group =
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout: &layout, entries: &entries });
    (layout, group)
}

impl BoulderPass {
    pub fn new(init: &PassInit, relief: &Relief) -> anyhow::Result<BoulderPass> {
        let device = init.device;
        let library = Library::new(device);
        let [instances, was, counter] = relief.boulders();
        let buffer = |label, size, usage| {
            device.buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let counts = buffer("boulder counts", BUCKETS as u64 * 4, U::STORAGE);
        let visible = buffer("boulder visible", instances.size() / 8, U::STORAGE | U::COPY_DST);
        let lifts = buffer("boulder lifts", instances.size() / 4, U::STORAGE | U::COPY_DST);
        let args = buffer("boulder draw args", BUCKETS as u64 * 20, U::STORAGE | U::INDIRECT);

        let module = init.shaders.module(device, "passes/boulders/cull.wgsl")?;
        let buffers = [instances, counter, &library.templates, was, &counts, &visible, &args, &lifts];
        let (layout, cull_group) = storage_group(device, "boulder cull", &buffers, 4, Vec::new());
        let layout = init.layouts.world(device, Some(&layout));
        let cull = ["cs_clear", "cs_count", "cs_offsets", "cs_write"]
            .map(|entry| frame::compute_pipeline(device, &module, &layout, entry));

        let module = init.shaders.module(device, "passes/boulders/boulders.wgsl")?;
        let (layout, draw_group) = storage_group(
            device,
            "boulders",
            &[instances, &visible, &library.templates, &lifts, was],
            5,
            relief.fracture_entries(5),
        );
        let pipeline = GeometryPipeline {
            label: "boulders",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[Some(VERTEX_LAYOUT)],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        let (counter, lists) = (counter.clone(), [visible, lifts]);
        Ok(BoulderPass { library, counter, args, cull, cull_group, pipeline, draw_group, lists })
    }

    /// S. `crate::fresh`.
    pub fn fresh(&self) -> Vec<Fresh> {
        self.lists.iter().cloned().map(Fresh::Buffer).collect()
    }

    /// Nach den Feldern, vor `geometry`.
    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("boulders") {
            return;
        }
        let mut pass = ctx.compute(encoder, "boulders/cull");
        pass.set_bind_group(3, &self.cull_group, &[]);
        let [clear, count, offsets, write] = &self.cull;
        pass.set_pipeline(clear);
        pass.dispatch_workgroups((BUCKETS as u32).div_ceil(64), 1, 1);
        pass.set_pipeline(count);
        pass.dispatch_workgroups_indirect(&self.counter, 16);
        pass.set_pipeline(offsets);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(write);
        pass.dispatch_workgroups_indirect(&self.counter, 16);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, ctx: &FrameCtx) {
        if !ctx.switches.on("boulders") {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.draw_group, &[]);
        pass.set_vertex_buffer(0, self.library.vertices.slice(..));
        pass.set_index_buffer(self.library.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.multi_draw_indexed_indirect(&self.args, 0, BUCKETS as u32);
    }
}
