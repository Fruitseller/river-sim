//! Bodenbewuchs um die Kamera (`meadow.wgsl`): Auswahl je Bild im
//! Compute-Shader, ein indirekter Aufruf ohne Vertex-Puffer.

use wgpu::BufferUsages as U;

use super::bind::{Slot, group};
use crate::frame::{self, FrameCtx, GeometryPipeline, PassInit};

const MAX_TUFTS: u64 = 1 << 20;
const TUFT_BYTES: u64 = 24;
/// Gegenstück `MEADOW_LEVELS` und Fenster 2 · RANGE0 / CELL0 in meadow.wgsl.
const LEVELS: u32 = 3;
const WINDOW: u32 = 672;

pub struct Meadow {
    begin: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    end: wgpu::ComputePipeline,
    scatter_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    draw_group: wgpu::BindGroup,
    pub args: wgpu::Buffer,
}

impl Meadow {
    /// Braucht `veg_site`, `veg_ground`, `crown` im Register.
    pub fn new(init: &PassInit) -> anyhow::Result<Meadow> {
        let device = init.device;
        let storage = |label, size, extra| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: U::STORAGE | U::COPY_SRC | extra,
                mapped_at_creation: false,
            })
        };
        let tufts = storage("meadow tufts", MAX_TUFTS * TUFT_BYTES, U::empty());
        let args = storage("meadow args", 16, U::INDIRECT);
        let fields = ["veg_site", "veg_ground", "crown", "color"].map(|n| init.fields.get(n));
        let fields = fields.into_iter().collect::<anyhow::Result<Vec<_>>>()?;
        let module = init.shaders.module(device, "passes/vegetation/meadow.wgsl")?;
        let mut slots: Vec<_> = fields.iter().enumerate().map(|(k, f)| (k as u32, Slot::Field(f))).collect();
        slots.extend([(4, Slot::Write(&tufts)), (5, Slot::Write(&args))]);
        let (layout, scatter_group) = group(device, "meadow scatter", &slots);
        let layout = init.layouts.world(device, Some(&layout));
        let compute = |entry| frame::compute_pipeline(device, &module, &layout, entry);
        let (begin, scatter, end) = (compute("cs_begin"), compute("cs_scatter"), compute("cs_end"));
        let (layout, draw_group) = group(device, "meadow draw", &[(6, Slot::Read(&tufts))]);
        let pipeline = GeometryPipeline {
            label: "meadow",
            module: &module,
            layout: &init.layouts.world(device, Some(&layout)),
            buffers: &[],
            constants: &[],
            depth_compare: wgpu::CompareFunction::Greater,
            bias: Default::default(),
        }
        .build(device);
        Ok(Meadow { begin, scatter, end, scatter_group, pipeline, draw_group, args })
    }

    pub fn prepare(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = ctx.compute(encoder, "vegetation/meadow");
        pass.set_bind_group(3, &self.scatter_group, &[]);
        pass.set_pipeline(&self.begin);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&self.scatter);
        pass.dispatch_workgroups(WINDOW / 8, WINDOW / 8, LEVELS);
        pass.set_pipeline(&self.end);
        pass.dispatch_workgroups(1, 1, 1);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.draw_group, &[]);
        pass.draw_indirect(&self.args, 0);
    }
}
