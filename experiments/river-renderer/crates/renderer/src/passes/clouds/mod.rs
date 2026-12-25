//! Wolken (Stufe `air`): Kumuli und Hangwolken je Pixel durch die Dichte aus
//! `common/clouds.wgsl` (Compute, halbe oder volle Auflösung), über die Bilder auf
//! volle Auflösung gebracht (`resolve.wgsl`) und über das Bild gelegt. Ihre
//! Schatten liest die Sonne aus `cloud_od` (`fields::light`), nicht von hier.

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::{Cell, RefCell};

use wgpu::TextureFormat as F;

use crate::frame::{self, FrameCtx, PassInit, storage_entry, tex_entry};
use crate::switches::Switch;
use crate::targets::{HDR_FORMAT, Targets};

pub const SWITCHES: &[Switch] = &[
    // Volle Auflösung kostete im Marsch 16 ms, halbe 1,9 / 5,1 / 3,2 (nah / tal / diorama; M4 Max,
    // 3456×2104, 2026-12-21, zeitweise unter Fremdlast).
    Switch {
        name: "cloud_quality",
        default: 0.0,
        doc: "Wolken: 0 halbe Auflösung, 1 volle, wirkt beim Start und nach R",
    },
    Switch { name: "cloud_steps", default: 0.7, doc: "Schrittdichte des Wolken-Marschs (Film: 2), 0.5…4" },
    Switch { name: "cloud_temporal", default: 1.0, doc: "Wolken in halber Auflösung über vier Bilder schärfen" },
];

/// Zeitliche Verlässlichkeit deckender Wolken (`HDR.a`): sie quellen und ziehen,
/// haben aber schon einen eigenen Verlauf.
const TRUST: f64 = 0.5;

/// Rechen-Schritt mit eigenem Layout der Gruppe 3.
struct Step {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

pub struct CloudPass {
    device: wgpu::Device,
    march: Step,
    resolve: Step,
    /// Legt die Farbe auf, dann (`motion`) die Bewegung der Wolke.
    composite: wgpu::RenderPipeline,
    motion: wgpu::RenderPipeline,
    shown: wgpu::BindGroupLayout,
    scale: u32,
    sized: Sized,
    flip: Cell<usize>,
    /// Statt `Sized::resolve` fürs erste Bild nach einem Wechsel der internen Auflösung:
    /// liest den Verlauf noch in der alten Größe.
    carry: RefCell<Option<wgpu::BindGroup>>,
}

/// Was an der internen Bildgröße hängt; die Gruppen mit Verlauf im Wechsel.
struct Sized {
    size: [u32; 2],
    now: [wgpu::TextureView; 2],
    history: [[wgpu::TextureView; 2]; 2],
    march: wgpu::BindGroup,
    resolve: [wgpu::BindGroup; 2],
    shown: [wgpu::BindGroup; 2],
}

/// Gruppe 3 aus gelesenen, dann geschriebenen Texturen.
fn layout(device: &wgpu::Device, label: &str, read: u32, write: &[F]) -> wgpu::BindGroupLayout {
    let float = wgpu::TextureSampleType::Float { filterable: true };
    let mut entries: Vec<_> = (0..read).map(|k| tex_entry(k, float)).collect();
    entries.extend(write.iter().zip(read..).map(|(f, k)| storage_entry(k, *f)));
    device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &entries })
}

fn group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, views: &[&wgpu::TextureView]) -> wgpu::BindGroup {
    let entries: Vec<_> = views
        .iter()
        .enumerate()
        .map(|(k, v)| wgpu::BindGroupEntry { binding: k as u32, resource: wgpu::BindingResource::TextureView(v) })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("clouds"), layout, entries: &entries })
}

impl Sized {
    fn new(
        device: &wgpu::Device,
        full: [u32; 2],
        scale: u32,
        [march, resolve, shown]: [&wgpu::BindGroupLayout; 3],
    ) -> Sized {
        let size = full.map(|s| s.div_ceil(scale));
        let texture = |label, [width, height]: [u32; 2], format| {
            device
                .texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let color = texture("clouds", size, HDR_FORMAT);
        let dist = texture("cloud_dist", size, F::Rg32Float);
        // Je Seite Farbe und Entfernung.
        let history = [0, 1]
            .map(|_| [texture("cloud_history", full, HDR_FORMAT), texture("cloud_history_dist", full, F::Rg32Float)]);
        let now = [color, dist];
        Sized {
            size,
            march: group(device, march, &[&now[0], &now[1]]),
            resolve: [0, 1].map(|k| resolve_group(device, resolve, &now, &history[1 - k], &history[k])),
            shown: [0, 1].map(|k: usize| group(device, shown, &[&history[k][0], &history[k][1]])),
            now,
            history,
        }
    }
}

/// Neues Bild und Vorbild → nächster Verlauf.
fn resolve_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    now: &[wgpu::TextureView; 2],
    before: &[wgpu::TextureView; 2],
    after: &[wgpu::TextureView; 2],
) -> wgpu::BindGroup {
    group(device, layout, &[&now[0], &now[1], &before[0], &before[1], &after[0], &after[1]])
}

impl CloudPass {
    pub fn new(init: &PassInit) -> anyhow::Result<CloudPass> {
        let device = init.device;
        let step = |label, path, read, write: &[F]| -> anyhow::Result<Step> {
            let layout = layout(device, label, read, write);
            let module = init.shaders.module(device, path)?;
            let pipeline =
                frame::compute_pipeline(device, &module, &init.layouts.image(device, Some(&layout)), "cs_main");
            Ok(Step { pipeline, layout })
        };
        let march = step("cloud march", "passes/clouds/march.wgsl", 0, &[HDR_FORMAT, F::Rg32Float])?;
        let resolve = step("cloud resolve", "passes/clouds/resolve.wgsl", 4, &[HDR_FORMAT, F::Rg32Float])?;
        let shown = layout(device, "cloud composite", 2, &[]);
        let module = init.shaders.module(device, "passes/clouds/composite.wgsl")?;
        let image = init.layouts.image(device, Some(&shown));
        let over = |src_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let blend = wgpu::BlendState { color: over(wgpu::BlendFactor::One), alpha: over(wgpu::BlendFactor::Constant) };
        // Ziele: HDR, Bewegung der Oberfläche. Jede Pipeline schreibt nur eins davon.
        let pipeline = |entry, blend, masks: [wgpu::ColorWrites; 2]| {
            let target =
                |k: usize, blend| Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend, write_mask: masks[k] });
            device.render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&image),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[target(0, blend), target(1, None)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (all, none) = (wgpu::ColorWrites::ALL, wgpu::ColorWrites::empty());
        let composite = pipeline("fs_main", Some(blend), [all, none]);
        let motion = pipeline("fs_motion", None, [none, all]);
        let scale = if init.switches.on("cloud_quality") { 1 } else { 2 };
        let sized = Sized::new(device, init.targets.size, scale, [&march.layout, &resolve.layout, &shown]);
        Ok(CloudPass {
            device: device.clone(),
            march,
            resolve,
            composite,
            motion,
            shown,
            scale,
            sized,
            flip: Cell::new(0),
            carry: RefCell::new(None),
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets, keep: bool) {
        let layouts = [&self.march.layout, &self.resolve.layout, &self.shown];
        let old = std::mem::replace(&mut self.sized, Sized::new(device, targets.size, self.scale, layouts));
        self.carry = RefCell::new(keep.then(|| self.carry_from(&old.history[self.flip.get()])));
    }

    /// Verlauf eines anderen Renderers, auch in anderer interner Auflösung.
    pub fn continue_from(&mut self, old: &CloudPass) {
        self.flip = old.flip.clone();
        self.carry = RefCell::new(Some(self.carry_from(&old.sized.history[old.flip.get()])));
    }

    /// Gruppe fürs nächste Bild mit fremdem Vorbild.
    fn carry_from(&self, before: &[wgpu::TextureView; 2]) -> wgpu::BindGroup {
        let new = &self.sized;
        resolve_group(&self.device, &self.resolve.layout, &new.now, before, &new.history[1 - self.flip.get()])
    }

    /// `surface` ist `WaterPass::surface_out`: wo eine Wolke deckt, gilt fürs TAAU
    /// deren Bewegung, nicht die des Grunds dahinter.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, surface: &wgpu::TextureView) {
        if !["clouds", "cloud_banks", "cloud_deck"].iter().any(|s| ctx.switches.on(s)) {
            return;
        }
        let k = 1 - self.flip.get();
        self.flip.set(k);
        let carry = self.carry.take();
        for (name, step, group, [w, h]) in [
            ("air/clouds", &self.march, &self.sized.march, self.sized.size),
            ("air/cloud-resolve", &self.resolve, carry.as_ref().unwrap_or(&self.sized.resolve[k]), ctx.targets.size),
        ] {
            let mut pass = ctx.compute(encoder, name);
            pass.set_pipeline(&step.pipeline);
            pass.set_bind_group(2, &ctx.targets.read_opaque, &[]);
            pass.set_bind_group(3, group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cloud composite"),
            color_attachments: &[
                frame::color_attachment(&ctx.targets.hdr, false),
                frame::color_attachment(surface, false),
            ],
            timestamp_writes: ctx.timestamps("air/cloud-composite"),
            ..Default::default()
        });
        ctx.bind_image(&mut pass, &ctx.targets.read_opaque);
        pass.set_bind_group(3, &self.sized.shown[k], &[]);
        pass.set_blend_constant(wgpu::Color { r: TRUST, g: TRUST, b: TRUST, a: TRUST });
        for pipeline in [&self.composite, &self.motion] {
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        }
    }
}
