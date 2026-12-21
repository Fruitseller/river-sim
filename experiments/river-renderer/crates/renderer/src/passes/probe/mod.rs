//! Prüfwerte des zuletzt gerenderten Bilds zurücklesen (`Renderer::probe`):
//! Bewegung, Abstand, Klasse je Pixel. Nicht Teil der Bildkette, nur für die
//! Flimmer-Messung und Tests.

use crate::frame::{self, PassInit, tex_entry};
use crate::targets::Targets;

/// Klasse der Forward-Flächen (Meer, Wasser), hinter den 16 G-Buffer-Klassen.
pub const FORWARD: u32 = 16;

pub struct ProbePass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl ProbePass {
    pub fn new(init: &PassInit) -> anyhow::Result<ProbePass> {
        let device = init.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("probe"),
            entries: &[
                frame::storage_buffer_entry(0),
                tex_entry(1, wgpu::TextureSampleType::Depth),
                tex_entry(2, wgpu::TextureSampleType::Float { filterable: true }),
            ],
        });
        let module = init.shaders.module(device, "passes/probe/probe.wgsl")?;
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(&layout)), "cs_main");
        Ok(ProbePass { pipeline, layout })
    }

    /// Je Pixel `[Bewegung u, Bewegung v, Abstand, Klasse]`, wartet auf die GPU.
    pub fn read(
        &self,
        gpu: &crate::Gpu,
        frame: &wgpu::BindGroup,
        surface: &wgpu::BindGroup,
        light: &wgpu::BindGroup,
        t: &Targets,
        water: &wgpu::TextureView,
    ) -> Vec<[f32; 4]> {
        let bytes = t.size[0] as u64 * t.size[1] as u64 * 16;
        let buffer = |usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("probe"),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let data = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let readback = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("probe"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: data.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&t.scene_depth) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(water) },
            ],
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            for (k, g) in [frame, surface, &t.read_hdr, &group].into_iter().enumerate() {
                pass.set_bind_group(k as u32, g, &[]);
            }
            pass.set_bind_group(4, light, &[]);
            pass.dispatch_workgroups(t.size[0].div_ceil(8), t.size[1].div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&data, 0, &readback, 0, bytes);
        gpu.queue.submit([encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("Prüfwerte lesbar"));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU antwortet");
        bytemuck::pod_collect_to_vec(&readback.get_mapped_range(..).expect("gemappt"))
    }
}
