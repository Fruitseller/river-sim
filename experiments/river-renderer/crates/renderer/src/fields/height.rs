//! Das zentrale Feld `height` (sichtbare Geländehöhe, Welt-Y, R32Float, volle
//! Mip-Kette als Mittel) und `height_minmax` (Rg32Float). Stufe 0 ist die
//! Synthese (`synth.rs`, Schalter `surface_synth`; aus: Catmull-Rom von `heights`),
//! zuletzt durch `channel_carve` (`common/channel.wgsl`) gelaufen. Alle lesen
//! es über `common/surface.wgsl`; Mips und Min/Max folgen daraus.
//!
//! `height_minmax`, Stufe m, Texel t: Schranken von `height` Stufe 0 über
//! den Texelblock t·2^(m+1) … (t+1)·2^(m+1), je Seite um einen Texel
//! erweitert. Damit gilt die Schranke auch für bilinear gelesene Höhen.

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::Cell;

use crate::fields::synth::{Prepared, Synth};
use crate::fields::{Field, world_rect};
use crate::frame::{self, FrameCtx, PassInit, storage_entry};
use crate::switches::Switch;

pub const PASS: &str = "fields/height";
const PASS_SYNTH: &str = "fields/height_synth";

pub const SWITCHES: &[Switch] = &[Switch {
    name: "height_res",
    default: 4096.0,
    doc: "Kantenlänge des Höhenfelds (Zweierpotenz), wirkt beim Start und nach R",
}];

/// Schalter, von denen Höhe, Min/Max und `terrain_maps` zur Laufzeit abhängen;
/// alle anderen lassen diese Felder unverändert (`height_res` wirkt nur in `new`).
pub const DEPENDS: &[&str] =
    &["surface_synth", "surface_talus", "surface_route", "surface_crag", "channel_carve", "aue_relief", "delta_relief"];

pub struct HeightField {
    /// Gruppe 1: `height`, `height_minmax`, Wasser-, Aue- und Windfelder, `lift`, `rest`.
    pub surface: wgpu::BindGroup,
    pub height: Field,
    /// Gruppe 1 im eigenen Pass: nur Wasser- und Aue-Felder.
    channel: wgpu::BindGroup,
    synth: Synth,
    /// Stufe 0 aus der Synthese: deren Ergebnis gibt es nur, bis es hier steht.
    copy: FromSynth,
    /// Stufe 0 ohne sie: das Sim-Raster.
    base: Dispatch,
    /// Mips und Min/Max.
    steps: Vec<Dispatch>,
    pending: Cell<Pending>,
}

/// Was an einem neuen Stand noch fehlt.
#[derive(Clone, Copy, PartialEq, Default)]
enum Pending {
    #[default]
    Nothing,
    Synth,
    /// Die Synthese steht, ihr Ergebnis muss noch nach `height`.
    Copy,
}

struct FromSynth {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    target: wgpu::TextureView,
    size: u32,
}

impl FromSynth {
    fn step(&self, out: &wgpu::TextureView) -> Dispatch {
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cs_copy"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(out) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.target) },
            ],
        });
        (self.pipeline.clone(), group, self.size)
    }
}

/// Pipeline, Bindung, Kantenlänge des Ziels.
type Dispatch = (wgpu::ComputePipeline, wgpu::BindGroup, u32);

impl HeightField {
    pub fn new(init: &PassInit, prepared: Prepared) -> anyhow::Result<HeightField> {
        let device = init.device;
        let res = (init.switches.get("height_res").clamp(256.0, 8192.0) as u32).next_power_of_two();
        let texture = |label, size: u32, format| {
            // Nie geteilt, s. `Renderer::advance`.
            device.texture_own(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
                mip_level_count: size.ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT, // zum Nullen, s. synth.rs
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let rect = world_rect(&init.scene.manifest.world);
        let height = Field::new(texture("height", res, wgpu::TextureFormat::R32Float), rect);
        let minmax = Field::new(texture("height_minmax", res / 2, wgpu::TextureFormat::Rg32Float), rect);
        let [water, bed, flow] = super::water::bindings(init.fields)?;
        let [time, form, chron] = super::aue::bindings(init.fields)?;
        let [wind_flow, wind_shelter] = super::wind::bindings(init.fields)?;
        let surface = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surface"),
            layout: &init.layouts.surface,
            entries: &[
                height.entry(0),
                minmax.entry(1),
                water.entry(2),
                bed.entry(3),
                flow.entry(4),
                time.entry(5),
                form.entry(6),
                chron.entry(7),
                wind_flow.entry(8),
                wind_shelter.entry(9),
                init.fields.get("lift")?.entry(11),
                init.fields.get("live")?.entry(12),
                init.fields.get("rest")?.entry(13),
                init.fields.get("past_water")?.entry(14),
                init.fields.get("opening")?.entry(15),
                init.fields.get("drift")?.entry(17),
                init.fields.get("stroke")?.entry(16),
                init.fields.get("swap")?.entry(19),
            ],
        });
        let channel = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("channel"),
            layout: &init.layouts.channel,
            entries: &[
                water.entry(2),
                bed.entry(3),
                flow.entry(4),
                time.entry(5),
                form.entry(6),
                chron.entry(7),
                init.fields.get("delta")?.entry(18),
            ],
        });

        let module = init.shaders.module(device, "fields/height.wgsl")?;
        let step = |entry: &str, src: &wgpu::TextureView, dst: &wgpu::Texture, mip: u32| -> Dispatch {
            // Bindung 1 = R32-Ziel, 2 = Rg32-Ziel (s. height.wgsl).
            let binding = if dst.format() == wgpu::TextureFormat::R32Float { 1 } else { 2 };
            let float = wgpu::TextureSampleType::Float { filterable: true };
            let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(entry),
                entries: &[frame::tex_entry(0, float), storage_entry(binding, dst.format())],
            });
            let target = level(dst, mip);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(&target) },
                ],
            });
            let pipeline =
                frame::compute_pipeline(device, &module, &init.layouts.height_producer(device, &layout), entry);
            (pipeline, group, dst.width() >> mip)
        };
        let synth = Synth::new(init, res, prepared)?;
        let sim = init.fields.get("heights")?.view;
        let base = step("cs_base", &sim, &height.texture, 0);
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cs_copy"),
            entries: &[
                frame::tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                storage_entry(1, height.texture.format()),
            ],
        });
        let copy = FromSynth {
            pipeline: frame::compute_pipeline(
                device,
                &module,
                &init.layouts.height_producer(device, &layout),
                "cs_copy",
            ),
            device: device.clone(),
            layout,
            target: level(&height.texture, 0),
            size: res,
        };
        let mut steps = Vec::new();
        for mip in 1..height.texture.mip_level_count() {
            steps.push(step("cs_mip", &level(&height.texture, mip - 1), &height.texture, mip));
        }
        steps.push(step("cs_minmax_base", &level(&height.texture, 0), &minmax.texture, 0));
        for mip in 1..minmax.texture.mip_level_count() {
            steps.push(step("cs_minmax_mip", &level(&minmax.texture, mip - 1), &minmax.texture, mip));
        }
        init.fields.register("height", height.clone());
        init.fields.register("height_minmax", minmax);
        Ok(HeightField { surface, height, channel, synth, copy, base, steps, pending: Cell::default() })
    }

    pub fn shape(&self) -> super::synth::ShapeCarry {
        self.synth.carry()
    }

    /// Läuft jedes Bild. `dirty`: Eingang neu, die Synthese beginnt von vorn. Beim
    /// ersten Bild eines Stands und im Referenzbild rechnet sie am Stück, sonst in
    /// Scheiben von `texels` (`FieldStage::advance`) bzw. `synth_budget`. Liefert, ob
    /// `height` in diesem Bild neu wurde.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, dirty: bool, texels: Option<u64>) -> bool {
        if dirty {
            self.pending.set(Pending::Synth);
            self.synth.start();
        }
        let pending = self.pending.take();
        if pending == Pending::Nothing {
            return false;
        }
        let synth = ctx.switches.on("surface_synth");
        if synth && pending == Pending::Synth {
            let budget = ctx.switches.get("synth_budget").max(0.0) as f64 * 1e6;
            let whole = texels.is_none() && (ctx.world_dirty || ctx.accumulate || budget == 0.0);
            let budget = if whole { u64::MAX } else { texels.unwrap_or(budget as u64) };
            let mut pass = ctx.compute(encoder, PASS_SYNTH);
            pass.set_bind_group(1, &self.channel, &[]);
            let done = self.synth.record(&mut pass, budget);
            if !whole {
                // Kopie, Mips und Schranken kosten selbst rund 2 ms: ein Bild für sich.
                ctx.trace.event("Synthese-Scheibe");
                self.pending.set(if done { Pending::Copy } else { Pending::Synth });
                return false;
            }
        }
        ctx.trace.event("Höhe fertig");
        let copied;
        let base = if synth {
            copied = self.copy.step(&self.synth.take());
            &copied
        } else {
            self.synth.start(); // falls ein Schalter sie mittendrin abgelöst hat
            &self.base
        };
        let mut pass = ctx.compute(encoder, PASS);
        pass.set_bind_group(1, &self.channel, &[]);
        for (pipeline, group, size) in std::iter::once(base).chain(&self.steps) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(3, group, &[]);
            pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), 1);
        }
        true
    }
}

/// Eine einzelne Mip-Stufe.
pub(super) fn level(t: &wgpu::Texture, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() })
}
