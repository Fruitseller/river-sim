//! Eigener Interpolator: aus zwei fertigen Bildern das zu jeder Phase dazwischen, in reinem WGSL, also auf
//! jeder Plattform. MetalFX kann allein die Mitte, und die passt nur, wenn der Schirm doppelt so oft wechselt,
//! wie echte Bilder kommen. Bei 40 echten auf 120 Hz braucht es ein und zwei Drittel.
//!
//! Je Paar einmal [`Own::prepare`], dann [`Own::phase`] für jedes Zwischenbild, beides in Befehlspuffer des
//! Aufrufers. Verfahren: `shaders/between/own.wgsl`. Solange niemand ein [`Own`] baut, kostet es nichts.

use wgpu::util::BufferInitDescriptor;
use wgpu::{BindingResource as R, BufferBindingType as B, ShaderStages, TextureFormat, TextureUsages as U};

use crate::frame::{
    Layouts, color_attachment, compute_pipeline, fullscreen_pipeline_at, storage_buffer_entry, storage_entry, tex_entry,
};
use crate::memory::Tracked;
use crate::passes::taa::water_entry;
use crate::programs::Reused;
use crate::targets::HDR_FORMAT;
use crate::timer::GpuTimer;
use crate::{Gpu, Renderer, default_switches, resources, shader_lib};

pub struct Own {
    device: wgpu::Device,
    output: [u32; 2],
    gather: Step,
    splat: Step,
    trace: Step,
    layout: wgpu::BindGroupLayout,
    picture: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    /// Bewegung und Nähe von jetzt, ein Texel je 2×2 Ausgabepixel.
    field: wgpu::TextureView,
    /// Bewegung zur Phase, gleiche Größe.
    flow: wgpu::TextureView,
    /// Woher die vorderste Fläche je 2×2 Texel kam: im vorigen Bild und zur Phase.
    cells: [wgpu::Buffer; 2],
    /// Je Phase ihr Uniform, einmal gefüllt.
    phases: [(f32, wgpu::Buffer); 4],
    /// Das vorige und das jetzige Bild seit [`Own::prepare`].
    pair: Option<[wgpu::TextureView; 2]>,
    /// Misst, wenn der Aufrufer ihn setzt und seine Befehlspuffer mit `begin` und `submitted` einklammert.
    pub timer: Option<GpuTimer>,
}

/// Das vorige Bild und die Phasen bei einem und bei zwei Zwischenbildern je Paar.
const PHASES: [f32; 4] = [0.0, 1.0 / 2.0, 1.0 / 3.0, 2.0 / 3.0];

/// Ein Rechenschritt über das Feld.
struct Step {
    name: &'static str,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

/// Woraus das TAAU die Bewegung liest, zum zuletzt gezeichneten Bild.
struct Drawn<'a> {
    frame: &'a wgpu::BindGroup,
    image: &'a wgpu::BindGroup,
    /// Tiefe vor `forward`.
    opaque: &'a wgpu::TextureView,
    water: &'a wgpu::TextureView,
}

impl Own {
    /// `output`: Größe der Bilder (`Renderer::size`), `format`: das des Ziels von [`Own::phase`].
    pub fn new(gpu: &Gpu, output: [u32; 2], format: TextureFormat) -> anyhow::Result<Own> {
        let programs = gpu.programs.enter();
        let own = gpu.validated(|| Own::build(gpu, output, format))?;
        programs.keep();
        Ok(own)
    }

    fn build(gpu: &Gpu, output: [u32; 2], format: TextureFormat) -> anyhow::Result<Own> {
        let device = &gpu.device;
        let shaders = shader_lib(&resources::shaders(), &default_switches());
        let shared = Layouts::new(device);
        let [field, own] = ["between/field.wgsl", "between/own.wgsl"].map(|path| shaders.module(device, path));
        let (field, own) = (field?, own?);
        let layouts = |name, [frame, image]: [Option<&wgpu::BindGroupLayout>; 2], entries: &[_]| {
            let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(name), entries });
            let full = device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: &[frame, None, image, Some(&layout)],
                immediate_size: 0,
            });
            (layout, full)
        };
        let step = |name, module, entry, shared, entries: &[_]| {
            let (layout, full) = layouts(name, shared, entries);
            Step { name, pipeline: compute_pipeline(device, module, &full, entry), layout }
        };
        let exact = wgpu::TextureSampleType::Float { filterable: false };
        let image = wgpu::TextureSampleType::Float { filterable: true };
        let read = B::Storage { read_only: true };
        let (layout, full) = layouts(
            "between/picture",
            [None; 2],
            &[
                buffer_entry(0, B::Uniform),
                tex_entry(6, exact),
                tex_entry(7, image),
                tex_entry(8, image),
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        );
        let half = output.map(|v| v.div_ceil(2).max(1));
        let texture = |label| {
            device
                .texture_own(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: half[0], height: half[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: U::TEXTURE_BINDING | U::STORAGE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let cells = |label| {
            device.buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: half.iter().map(|v| v.div_ceil(2) as u64).product::<u64>() * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Ok(Own {
            gather: step(
                "between/field",
                &field,
                "cs_field",
                [Some(&shared.frame), Some(&shared.image)],
                &[tex_entry(0, wgpu::TextureSampleType::Depth), water_entry(1), storage_entry(2, HDR_FORMAT)],
            ),
            splat: step(
                "between/splat",
                &own,
                "cs_splat",
                [None; 2],
                &[buffer_entry(0, B::Uniform), tex_entry(1, exact), storage_buffer_entry(2)],
            ),
            trace: step(
                "between/flow",
                &own,
                "cs_flow",
                [None; 2],
                &[
                    buffer_entry(0, B::Uniform),
                    tex_entry(1, exact),
                    buffer_entry(3, read),
                    buffer_entry(4, read),
                    storage_entry(5, HDR_FORMAT),
                ],
            ),
            picture: fullscreen_pipeline_at(device, "between/picture", &own, &full, format, None, "fs_picture"),
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("between"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            field: texture("between field"),
            flow: texture("between flow"),
            cells: [cells("between cells before"), cells("between cells")],
            phases: PHASES.map(|t| (t, phase_uniform(device, t))),
            pair: None,
            timer: None,
            device: device.clone(),
            output,
        })
    }

    /// Vorarbeit für alle Zwischenbilder zwischen `before` und `now`, zwei fertig belichteten Bildern in
    /// Ausgabegröße ohne Oberfläche. `drawn` hat gerade `now` gezeichnet und danach nichts geändert; der
    /// Befehlspuffer muss vor seinem nächsten Bild eingereicht sein. `false`: `now` schließt an kein Bild an,
    /// dazwischen gibt es nichts.
    pub fn prepare(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        before: &wgpu::Texture,
        now: &wgpu::Texture,
        drawn: &Renderer,
    ) -> bool {
        self.pair = None;
        if drawn.uniforms.jitter.w == 0.0 {
            return false;
        }
        let from = Drawn {
            frame: &drawn.frame.bind_group,
            image: &drawn.targets.read_hdr,
            opaque: &drawn.targets.scene_depth,
            water: drawn.passes.water.surface_out(),
        };
        self.prepare_from(encoder, before, now, &from);
        true
    }

    fn prepare_from(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        before: &wgpu::Texture,
        now: &wgpu::Texture,
        drawn: &Drawn,
    ) {
        let pair = [before, now];
        assert_eq!(pair.map(|t| [t.width(), t.height()]), [self.output; 2], "Bilder in fremder Größe");
        let views = [drawn.opaque, drawn.water, &self.field].map(R::TextureView);
        let group = self.group(self.gather.name, &self.gather.layout, (0..).zip(views));
        self.run(encoder, &self.gather, &group, Some(drawn));
        self.splat(encoder, &self.at_phase(0.0), &self.cells[0]);
        self.pair = Some(pair.map(|t| t.create_view(&Default::default())));
    }

    /// Zeichnet das Bild zur Phase `t` (0 = `before`, 1 = `now`) nach `target` in Ausgabegröße. Nur nach
    /// einem gelungenen [`Own::prepare`], dann beliebig oft und in beliebiger Folge.
    pub fn phase(&self, encoder: &mut wgpu::CommandEncoder, t: f32, target: &wgpu::TextureView) {
        let [before, now] = self.pair.as_ref().expect("`prepare` vor `phase`");
        let phase = self.at_phase(t);
        let [cells_before, cells] = &self.cells;
        self.splat(encoder, &phase, cells);
        let trace = [
            (0, phase.as_entire_binding()),
            (1, R::TextureView(&self.field)),
            (3, cells.as_entire_binding()),
            (4, cells_before.as_entire_binding()),
            (5, R::TextureView(&self.flow)),
        ];
        self.run(encoder, &self.trace, &self.group(self.trace.name, &self.trace.layout, trace), None);
        let picture = [
            (0, phase.as_entire_binding()),
            (6, R::TextureView(&self.flow)),
            (7, R::TextureView(before)),
            (8, R::TextureView(now)),
            (9, R::Sampler(&self.sampler)),
        ];
        let name = "between/picture";
        let group = self.group(name, &self.layout, picture);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            color_attachments: &[color_attachment(target, true)],
            timestamp_writes: self.timer.as_ref().and_then(|t| t.pass(name)),
            ..Default::default()
        });
        pass.set_pipeline(&self.picture);
        pass.set_bind_group(3, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Im Spiel kommen nur [`PHASES`] vor: Ein neuer Puffer je Zwischenbild ließe das Speicherregister außerhalb
    /// von macOS endlos wachsen.
    fn at_phase(&self, t: f32) -> wgpu::Buffer {
        let ready = self.phases.iter().find(|(phase, _)| *phase == t);
        ready.map_or_else(|| phase_uniform(&self.device, t), |(_, buffer)| buffer.clone())
    }

    fn splat(&self, encoder: &mut wgpu::CommandEncoder, phase: &wgpu::Buffer, cells: &wgpu::Buffer) {
        encoder.clear_buffer(cells, 0, None);
        let own = [(0, phase.as_entire_binding()), (1, R::TextureView(&self.field)), (2, cells.as_entire_binding())];
        self.run(encoder, &self.splat, &self.group(self.splat.name, &self.splat.layout, own), None);
    }

    fn group<'a>(
        &self,
        name: &str,
        layout: &wgpu::BindGroupLayout,
        own: impl IntoIterator<Item = (u32, R<'a>)>,
    ) -> wgpu::BindGroup {
        let entries: Vec<_> =
            own.into_iter().map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }).collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(name), layout, entries: &entries })
    }

    fn run(&self, encoder: &mut wgpu::CommandEncoder, step: &Step, own: &wgpu::BindGroup, drawn: Option<&Drawn>) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(step.name),
            timestamp_writes: self.timer.as_ref().and_then(|t| t.compute_pass(step.name)),
        });
        pass.set_pipeline(&step.pipeline);
        if let Some(d) = drawn {
            pass.set_bind_group(0, d.frame, &[]);
            pass.set_bind_group(2, d.image, &[]);
        }
        pass.set_bind_group(3, own, &[]);
        let field = self.field.texture();
        pass.dispatch_workgroups(field.width().div_ceil(8), field.height().div_ceil(8), 1);
    }
}

fn phase_uniform(device: &wgpu::Device, t: f32) -> wgpu::Buffer {
    device.buffer_with(&BufferInitDescriptor {
        label: Some("between phase"),
        contents: bytemuck::bytes_of(&t),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

/// Nur zum Lesen. Schreibbar auch für `FRAGMENT` verlangte `FRAGMENT_WRITABLE_STORAGE`.
fn buffer_entry(binding: u32, ty: B) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE | ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

#[cfg(test)]
#[path = "own_tests.rs"]
mod tests;
