//! Kleine Felder gleiten in ihren neuen Weltstand, statt in einem Bild zu wechseln: Je Bild
//! mischt ein Rechenpass `shown = mix(prev, next, k)`, `k` folgt `frame.settle`. Die Leser
//! merken davon nichts, sie lesen `shown` wie immer.
//!
//! Ablauf nach dem Tausch: `keep` (Tausch-Bild, `shown` trägt noch den alten Stand), der
//! Erzeuger füllt `next`, `begin`, danach je Bild `record`.

use std::cell::Cell;

use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::memory::Tracked;
use crate::programs::Reused;

pub struct Fade {
    name: &'static str,
    pipeline: wgpu::ComputePipeline,
    /// Je Streifen eine, ein Bild rechnet einen.
    groups: Vec<wgpu::BindGroup>,
    params: Vec<wgpu::Buffer>,
    queue: wgpu::Queue,
    shown: wgpu::Texture,
    prev: wgpu::Texture,
    /// Hierhin schreibt der Erzeuger.
    pub next: wgpu::Texture,
    /// Fortschritt des Weltstands, bei dem die Blende begann; None = `shown` steht.
    from: Cell<Option<f32>>,
    strip: Cell<usize>,
}

impl Fade {
    /// `shown` braucht `STORAGE_BINDING`, `COPY_SRC`, Format Rgba16Float oder Rgba8Unorm.
    pub fn new(
        init: &PassInit,
        name: &'static str,
        shown: &wgpu::Texture,
        next: Option<wgpu::Texture>,
        strips: u32,
    ) -> anyhow::Result<Fade> {
        use wgpu::TextureUsages as U;
        let device = init.device;
        let like = |label: &str, usage| {
            device.texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: shown.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: shown.format(),
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let prev = like(&format!("{name} (voriger)"), U::TEXTURE_BINDING | U::COPY_DST);
        let next = next.unwrap_or_else(|| like(&format!("{name} (nächster)"), U::TEXTURE_BINDING | U::STORAGE_BINDING));
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let (binding, entry) = match shown.format() {
            wgpu::TextureFormat::Rgba8Unorm => (4, "cs_unorm"),
            _ => (3, "cs_half"),
        };
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fade"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1, float),
                tex_entry(2, float),
                storage_entry(binding, shown.format()),
            ],
        });
        let views = [&prev, &next, shown].map(|t| t.create_view(&Default::default()));
        let params: Vec<_> = (0..strips)
            .map(|_| {
                device.buffer(&wgpu::BufferDescriptor {
                    label: Some("fade"),
                    size: 16,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        let groups = params.iter().map(|p| {
            let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fade"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: p.as_entire_binding() },
                    view(1, &views[0]),
                    view(2, &views[1]),
                    view(binding, &views[2]),
                ],
            })
        });
        let groups = groups.collect();
        // Gruppen 1 und 4 bleiben draußen: Dort liegt `shown` zum Lesen.
        let layout = device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fade"),
            bind_group_layouts: &[Some(&init.layouts.frame), None, None, Some(&layout)],
            immediate_size: 0,
        });
        let module = init.shaders.module(device, "fields/fade.wgsl")?;
        Ok(Fade {
            name,
            pipeline: frame::compute_pipeline(device, &module, &layout, entry),
            groups,
            params,
            queue: init.queue.clone(),
            shown: shown.clone(),
            prev,
            next,
            from: Cell::new(None),
            strip: Cell::new(0),
        })
    }

    /// Hält fest, was gerade zu sehen ist.
    pub fn keep(&self, encoder: &mut wgpu::CommandEncoder) {
        self.from.set(None);
        encoder.copy_texture_to_texture(self.shown.as_image_copy(), self.prev.as_image_copy(), self.shown.size());
    }

    /// `next` steht, ab jetzt geht es dorthin.
    pub fn begin(&self, ctx: &FrameCtx) {
        self.from.set(Some(ctx.uniforms.settle.x));
        self.strip.set(0);
    }

    /// `next` steht und gilt ganz ab dem nächsten `record`.
    pub fn jump(&self) {
        self.from.set(Some(1.0));
    }

    /// `shown` ist auf anderem Weg neu.
    pub fn stop(&self) {
        self.from.set(None);
    }

    pub fn active(&self) -> bool {
        self.from.get().is_some()
    }

    /// Je Bild ein Streifen, am Ende des Übergangs alle.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let Some(from) = self.from.get() else { return };
        let settle = ctx.uniforms.settle.x;
        // Beginnt die Blende spät, bliebe von ihr ein Sprung: dann wenigstens bis ans Ende.
        let k = if settle >= 1.0 || from >= 1.0 { 1.0 } else { ((settle - from) / (1.0 - from)).clamp(0.0, 1.0) };
        let strips = self.groups.len();
        let now = if k >= 1.0 { 0..strips } else { self.strip.get()..self.strip.get() + 1 };
        let [w, h] = [self.shown.width(), self.shown.height() / strips as u32];
        for s in now.clone() {
            self.queue.write_buffer(&self.params[s], 0, bytemuck::bytes_of(&[k.to_bits(), s as u32 * h, 0, 0]));
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(self.name),
            timestamp_writes: ctx.timer.and_then(|t| t.compute_pass(self.name)),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, ctx.frame, &[]);
        for s in now {
            pass.set_bind_group(3, &self.groups[s], &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        self.strip.set((self.strip.get() + 1) % strips);
        if k >= 1.0 {
            self.from.set(None);
        }
    }
}
