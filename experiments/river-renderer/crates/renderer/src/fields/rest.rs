//! Rest `rest`: worin sich die feine Form des vorigen Stands von der des neuen unterscheidet,
//! ohne die Sim-Höhe selbst (die gleicht `V` aus, `lift.rs`):
//!
//! ```text
//! rest = (Höhe_alt − Bezug_alt) − (Höhe_neu − Bezug_neu)
//! ```
//!
//! Damit beginnt der neue Stand mit der alten Form und gleitet in seine eigene, s.
//! `Renderer::continue_from`. Die Höhe jetzt kommt nicht vor: Gerechnet wird vor dem Tausch,
//! gültig bleibt er danach.
//!
//! Daneben steht die ganze Differenz `Höhe_alt − Höhe_neu`, für Abfragen im Bezugsraum des vorigen Stands.
//!
//! Textur Rgba16Float, halbe Auflösung der Höhe: R rest (Welt-Y, begrenzt auf ±`MOST`) ·
//! GB Gefälle · A ganze Differenz. Gelesen über `common/lift.wgsl` (Gruppe 1, Bindung 13).

use std::cell::RefCell;
use std::sync::{Arc, Weak};

use super::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit, storage_entry};
use crate::memory::Tracked;
use crate::programs::Reused;

/// Größter Rest (Welteinheiten). Mehr springt; die Schranke hält `frame.sun_dir.w` ehrlich.
pub const MOST: f32 = 4.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const PASS: &str = "fields/rest";

/// Boden des gezeigten Stands (`Carry`).
#[derive(Clone)]
pub struct GroundCarry {
    pub(super) height: wgpu::TextureView,
    heights: wgpu::TextureView,
    /// Dieselben Sim-Höhen auf der CPU (`Lift::base`).
    base: Arc<Vec<f32>>,
    /// Für den Bergschatten, den er zeigte (`fields::light`): oberste Fläche samt Fels,
    /// Schattenhöhen und die Sonne, für die sie gelten.
    pub(super) top: wgpu::TextureView,
    pub(super) sun_h: wgpu::TextureView,
    pub(super) sun: glam::Vec3,
}

impl GroundCarry {
    pub fn of(fields: &super::FieldStore, base: &Arc<Vec<f32>>, sun: glam::Vec3) -> anyhow::Result<GroundCarry> {
        let view = |name| fields.get(name).map(|f| f.view);
        Ok(GroundCarry {
            height: view("height")?,
            heights: view("heights")?,
            base: base.clone(),
            top: view("surface_top")?,
            sun_h: view("sun_h")?,
            sun,
        })
    }

    pub fn height(&self) -> &wgpu::TextureView {
        &self.height
    }

    /// Sim-Höhe von `scene` minus die dieses Vorgängers (Welt-Y, n²): So viel liegt sein `V` über dem eigenen.
    pub fn step(&self, scene: &scene::Scene) -> anyhow::Result<Vec<f32>> {
        let (new, scale) = (scene.buffer("heights")?.f32s()?, scene.manifest.world.height_scale);
        Ok(new.iter().zip(&*self.base).map(|(new, old)| (new - old) * scale).collect())
    }
}

/// `generated/rest.wgsl`
pub fn wgsl() -> String {
    format!("const REST_MOST: f32 = {MOST:?};\n")
}

/// Legt die Textur an und trägt sie ein, vor allen, die Gruppe 1 binden, dazu `sim_step`
/// (`PassInit::step`, R32Float) für das Licht. Ohne Vorgänger je ein Texel, das niemand liest.
pub fn register(init: &PassInit) -> anyhow::Result<()> {
    if init.fields.registered("rest") {
        return Ok(());
    }
    let rect = world_rect(&init.scene.manifest.world);
    let (n, step) = init.step.as_ref().map_or((1, &[0.0][..]), |step| (init.scene.manifest.world.n, step));
    init.fields.create("sim_step", [n; 2], 1, wgpu::TextureFormat::R32Float, bytemuck::cast_slice(step), rect);
    let height = (init.switches.get("height_res").clamp(256.0, 8192.0) as u32).next_power_of_two();
    let size = if init.carry.is_some_and(|c| c.ground.is_some()) { (height / 2).min(2048) } else { 1 };
    // Nie geteilt: Der Vorgänger gleitet vielleicht noch, während hier schon gerechnet wird.
    let texture = init.device.texture_own(&wgpu::TextureDescriptor {
        label: Some("rest"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    init.fields.register("rest", Field::new(texture, rect));
    Ok(())
}

pub struct Rest {
    /// Offen, bis gerechnet; hält so lange die Höhe des Vorgängers.
    step: RefCell<Option<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>>,
    /// Bezugshöhe des Vorgängers, nur um ihn wiederzuerkennen.
    from: Option<Weak<Vec<f32>>>,
}

impl Rest {
    /// Nach `height`.
    pub fn new(init: &PassInit) -> anyhow::Result<Rest> {
        let Some(old) = init.carry.and_then(|c| c.ground.as_ref()) else {
            return Ok(Rest { step: None.into(), from: None });
        };
        let (height, heights, rest) =
            (init.fields.get("height")?, init.fields.get("heights")?, init.fields.get("rest")?);
        let views = [&old.height, &old.heights, &height.view, &heights.view];
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let mut layout: Vec<_> = (0..4).map(|k| frame::tex_entry(k, float)).collect();
        layout.push(storage_entry(4, FORMAT));
        let layout = init.device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(PASS), entries: &layout });
        let entries: Vec<_> = views
            .into_iter()
            .chain([&rest.view])
            .zip(0..)
            .map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) })
            .collect();
        let group = init.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &layout,
            entries: &entries,
        });
        let module = init.shaders.module(init.device, "fields/rest.wgsl")?;
        // Gruppe 1 bleibt draußen: Dort liegt `rest` selbst zum Lesen.
        let layout = init.device.pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[Some(&init.layouts.frame), None, None, Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = frame::compute_pipeline(init.device, &module, &layout, "cs_rest");
        let from = Some(Arc::downgrade(&old.base));
        Ok(Rest { step: Some((pipeline, group, rest.texture.width())).into(), from })
    }

    /// Einmal je Stand, sobald seine Höhe steht; danach ist die alte frei.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let Some((pipeline, group, size)) = self.step.take() else { return };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(PASS),
            timestamp_writes: ctx.timer.and_then(|t| t.compute_pass(PASS)),
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, ctx.frame, &[]);
        pass.set_bind_group(3, &group, &[]);
        pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), 1);
    }

    /// Mit dem Stand zur Bezugshöhe `base` als Vorgänger gebaut? Spätestens das erste Bild rechnet den
    /// Unterschied, bevor es zeichnet.
    pub fn follows(&self, base: &Arc<Vec<f32>>) -> bool {
        self.from.as_ref().is_some_and(|from| std::ptr::eq(from.as_ptr(), Arc::as_ptr(base)))
    }
}
