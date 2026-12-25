//! Das Wasser: Fluss, See und Meer als EINE Fläche über dem gezeichneten Bett
//! (`shaders/passes/water/water.wgsl`, eigener Render-Pass nach dem Licht).
//! Liest die Kopien `scene_color`/`scene_depth`, schreibt HDR, die Tiefe der
//! Oberfläche und `surface_out` für zeitliche Filter. Davor rechnet ein kleiner
//! Rechen-Pass die Wellenkacheln des Bilds.

pub mod sim;
mod spray;

use std::cell::RefCell;

use crate::fields::{Dirty, Field};
use crate::frame::{self, FrameCtx, PassInit, tex_entry};
use crate::fresh::Fresh;
use crate::memory::Tracked;
use crate::programs::Reused;
use crate::switches::Switch;
use crate::targets::{ALBEDO_FORMAT, HDR_FORMAT, Targets};

pub const SWITCHES: &[Switch] = &[
    Switch { name: "water", default: 1.0, doc: "Wasserfläche (Fluss, See, Meer)" },
    Switch {
        name: "water_bed",
        default: 0.0,
        doc: "Vergleich: Kies, Sand und Nässe als Abziehbild über dem Material des Geländes",
    },
    Switch { name: "water_refraction", default: 1.0, doc: "Brechung des Betts" },
    Switch { name: "water_absorb", default: 1.0, doc: "Tiefenfarbe und Trübung (Beer-Lambert)" },
    Switch { name: "water_reflect", default: 1.0, doc: "Himmelsspiegelung und Sonnenglanz" },
    Switch {
        name: "water_terrain_reflection", default: 1.0, doc: "Gelände spiegelt sich (Strahl über das Höhenfeld)"
    },
    Switch { name: "water_caustics", default: 1.0, doc: "Lichtnetz auf dem Grund" },
    Switch { name: "water_surf", default: 1.0, doc: "Brandung und Wellenauflauf an der Küste" },
    Switch { name: "water_waves", default: 1.0, doc: "Wellen auf See und Meer" },
    Switch { name: "water_flow", default: 1.0, doc: "Strömung: transportierte Kräuselung und Fäden" },
    Switch {
        name: "water_lean",
        default: 1.0,
        doc: "Fern billiger: ein Spiegelstrahl, weniger Wellen und Wolkenabgriffe",
    },
    Switch { name: "water_still", default: 1.0, doc: "Altarme als Spiegel statt gekräuselt" },
    Switch { name: "water_wind", default: 1.0, doc: "Kräuselung durch Böen (an/aus; die Stärke regelt wind_gust)" },
    Switch { name: "water_rapids", default: 1.0, doc: "stehende Wellen und Weißwasser an Riffeln" },
    Switch { name: "water_foam", default: 1.0, doc: "Schaumstärke" },
    Switch {
        name: "water_leave",
        default: 1.0,
        doc: "ein verlassener Arm steht erst still, sinkt dann und lässt nassen Grund",
    },
    Switch {
        // Aus: Am Unterrand einer frischen Grube steht mit der Front kurz (0,4 s) ein zackiger
        // heller Saum, das fiel in zwei Blindurteilen auf.
        name: "water_front",
        default: 0.0,
        doc: "1 = nach einem Pinselstrich läuft das Wasser den neuen Weg entlang ein, 0 = überall zugleich",
    },
    Switch { name: "water_min_px", default: 2.4, doc: "Mindestbreite eines Laufs in der Totale (Pixel)" },
    Switch { name: "water_quality", default: 1.0, doc: "Wasserfarbe aus Fracht, Gletschermilch, Huminstoffen" },
    Switch {
        name: "water_sim",
        default: 1.0,
        doc: "Strömungssimulation (Flachwasser) statt nur analytischer Strömung",
    },
    Switch { name: "water_sim_bind", default: 0.10, doc: "Bindung der freien Strömung an das analytische Feld (1/s)" },
    Switch {
        name: "water_sim_budget",
        default: 27_000.0,
        doc: "Deckel der Simulation: Schritte × Kacheln je Bild (rund 3 ms auf dem M4 Max), 0 = ohne",
    },
    Switch {
        name: "water_sim_px",
        default: 1.0,
        doc: "Reichweite der Simulation: kleinste Zelle im Bild (Ausgabepixel), 0 = alles im Bild",
    },
    Switch {
        name: "water_sim_warmup",
        default: 8.0,
        doc: "Einlauf vor dem ersten Bild (s), nur ohne Deckel (Standbild, Film)",
    },
    Switch {
        name: "water_rainbow",
        default: 1.0,
        doc: "Regenbogen in besonnter Gischt, 42° um den Gegenpunkt der Sonne (Stärke)",
    },
    Switch { name: "water_splash", default: 1.0, doc: "Nasser, dunkler Fels um Fälle und Schnellen (Stärke)" },
    Switch { name: "water_spray", default: 1.0, doc: "Gischt an Fällen, Aufschlägen und Felsküsten (Stärke)" },
    Switch { name: "water_veil", default: 1.0, doc: "Fetzen fallenden Wassers vor dem Fels (Deckung)" },
    Switch { name: "water_veil_count", default: 1.0, doc: "Menge der Fetzen am Fall (Filmstufe 3), wirkt nach R" },
    Switch { name: "water_foam_life", default: 2.6, doc: "Lebensdauer des Schaums im Fluss (s)" },
    Switch { name: "water_swell", default: 1.0, doc: "Höhe der Dünung vor der Küste" },
    Switch {
        name: "water_debug",
        default: 0.0,
        doc: "1 W − Bett, 2 Strömung, 3 Normale, 4 Schaum, 5 Farbstoffe, 6 Spiegel gegen analytisch",
    },
];

/// Wie `TILE`, `LAYERS`, `WAVES` in waves.wgsl.
const TILE: u32 = 256;
const LAYERS: u32 = 4;
const WAVES: usize = 40;
/// Kachelkanten der Stufen in Welteinheiten, ohne gemeinsames Vielfaches.
const TILE_SIZE: [f32; LAYERS as usize] = [18.7, 4.43, 1.03, 71.0];
/// Effektivwert der Steigung und Streuung der Richtung (rad) je Stufe: Windsee, kurze Windsee,
/// Kräuselung, lange See. Je länger die Welle, desto enger läuft sie mit dem Wind.
const SEA: [(f32, f32); LAYERS as usize] = [(0.072, 1.35), (0.075, 1.7), (0.085, 1.9), (0.046, 1.45)];
const NOISE: u32 = 512;

pub struct WaterPass {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    inputs: Inputs,
    /// Je Stand der Farbstoffe (`Sim::carried`) eine Gruppe. Statt eines alten Stands steht dort
    /// noch einmal der eigene.
    groups: [wgpu::BindGroup; 2],
    /// Solange `frame.settle` läuft: dasselbe mit den Feldern des abgelösten Stands, die nur diese
    /// Gruppen halten.
    glide: RefCell<Option<[wgpu::BindGroup; 2]>>,
    sim: Option<sim::Sim>,
    spray: Option<spray::Spray>,
    /// Was die Simulation neu einlaufen lässt.
    sim_dirty: Dirty,
    /// Je Dispatch: Pipeline, Bindung, Kantenlänge des Ziels.
    waves: Vec<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>,
    surface_out: wgpu::TextureView,
    bed: Bed,
}

impl WaterPass {
    pub fn new(init: &PassInit) -> anyhow::Result<WaterPass> {
        let device = init.device;
        let storage = |label, data: &[[f32; 4]]| {
            device.buffer_with(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(data),
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let sizes = storage("wave tile sizes", &TILE_SIZE.map(|s| [s, 0.0, 0.0, 0.0]));
        let spectrum = storage("wave spectrum", &spectrum());
        let (waves, tiles) = wave_tiles(init, &spectrum, &sizes)?;
        let noise = noise_tile(init);
        let coast = init.fields.get("coast")?;
        let plume = init.fields.get("plume")?;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let get = |name| init.fields.get(name);
        let shown = Shown([
            coast.clone(),
            plume.clone(),
            get("water_quality")?,
            get("flow_velocity")?,
            get("height")?,
            get("height_minmax")?,
        ]);
        let mut entries = vec![
            array_entry(0),
            sampler_entry(1),
            coast.layout_entry(2),
            plume.layout_entry(3),
            tex_entry(4, float),
            storage_buffer_entry(5),
            tex_entry(6, float),
            tex_entry(7, float),
            tex_entry(8, float),
            tex_entry(9, float),
            tex_entry(10, float),
            tex_entry(11, wgpu::TextureSampleType::Uint),
        ];
        entries.extend(shown.0.iter().zip(PAST..).map(|(f, binding)| f.layout_entry(binding)));
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("water"), entries: &entries });
        let sim = sim::Sim::new(init)?;
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        // Ohne Kacheln liest der Shader eine leere Textur (Anteil 0 der Simulation).
        let none = view(&texture(device, "no sim", [1, 1], wgpu::TextureUsages::TEXTURE_BINDING));
        let (wave_view, noise_view) = (view(&tiles), view(&noise));
        let empty = sim::index(init, &[], 1);
        let index = sim.as_ref().map_or(&empty, |s| &s.index);
        let inputs = Inputs {
            waves: wave_view,
            sampler: sampler.clone(),
            noise: noise_view.clone(),
            foam: view(&foam_tile(init)),
            sizes,
            flow: sim.as_ref().map_or(&none, |s| &s.flow).clone(),
            tracers: sim.as_ref().map_or([none.clone(), none.clone()], |s| s.tracers.clone()),
            share: sim.as_ref().map_or(&none, |s| &s.share).clone(),
            index: index.clone(),
            shown,
        };
        let groups = inputs.groups(device, &layout, &inputs.shown);
        let stained = sim.as_ref().map_or([&none, &none], |s| [&s.tracers[0], &s.tracers[1]]);
        let spray = spray::Spray::new(init, stained, index, &noise_view, &sampler)?;
        let bed = bed_pass(init, &view(&noise), &sampler, &coast)?;
        let module = init.shaders.module(device, "passes/water/water.wgsl")?;
        let target = |format: wgpu::TextureFormat| Some(wgpu::ColorTargetState::from(format));
        let pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water"),
            layout: Some(&init.layouts.image(device, Some(&layout))),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(frame::depth_state(true, wgpu::CompareFunction::Always, Default::default())),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[target(HDR_FORMAT), target(HDR_FORMAT)],
            }),
            multiview_mask: None,
            cache: None,
        });
        // Bett und eigene Regler; alles andere lässt den Zustand weiterlaufen.
        let watched = [
            crate::fields::height::DEPENDS,
            &["water_sim", "water_sim_bind", "water_sim_budget", "water_sim_warmup", "water_foam_life", "water_swell"],
        ]
        .concat();
        let surface_out = surface_target(device, init.targets);
        Ok(WaterPass {
            device: device.clone(),
            pipeline,
            layout,
            inputs,
            groups,
            glide: RefCell::default(),
            sim,
            spray,
            sim_dirty: Dirty::on(&watched),
            waves,
            surface_out,
            bed,
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        self.surface_out = surface_target(device, targets);
        self.bed.resize(device, targets);
    }

    /// Für zeitliche Filter: xy Bewegung der Wasseroberfläche (uv, samt Strömung),
    /// z reaktiv 0…1, w Deckung (0 = kein Wasser, dann gilt `gb_motion`).
    pub fn surface_out(&self) -> &wgpu::TextureView {
        &self.surface_out
    }

    /// Die Strömung läuft weiter, wo `old` sie zuletzt hatte, und was der Shader sonst an Feldern
    /// liest, gleitet mit `frame.settle` von dessen Stand in den eigenen.
    pub fn continue_from(&self, old: &WaterPass) {
        *self.glide.borrow_mut() = Some(self.inputs.groups(&self.device, &self.layout, &old.inputs.shown));
        if let (Some(sim), Some(old)) = (&self.sim, &old.sim) {
            sim.continue_from(old);
        }
    }

    /// Atlanten der Strömungssimulation, s. `crate::fresh`.
    pub fn fresh(&self) -> Vec<Fresh> {
        self.sim.as_ref().map_or(Vec::new(), |s| s.fresh())
    }

    /// Ihre Zellen: Boden und Zustand.
    pub fn fresh_cells(&self) -> Vec<Fresh> {
        self.sim.as_ref().map_or(Vec::new(), |s| s.fresh_cells())
    }

    /// Was die Strömungssimulation im letzten Bild gerechnet hat.
    pub fn sim_work(&self) -> sim::SimWork {
        self.sim.as_ref().map(|s| s.work()).unwrap_or_default()
    }

    /// Zwischen `geometry` und `light`: malt Kies, Sand und Nässe in `gb_albedo`.
    pub fn record_bed(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        if !ctx.switches.on("water_bed") {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bed"),
            color_attachments: &[frame::color_attachment(&ctx.targets.albedo, false)],
            timestamp_writes: ctx.timestamps("geometry/bed"),
            ..Default::default()
        });
        pass.set_pipeline(&self.bed.pipeline);
        pass.set_bind_group(0, ctx.frame, &[]);
        pass.set_bind_group(1, ctx.surface, &[]);
        pass.set_bind_group(3, &self.bed.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// `life` teilt sich den Pass mit der Gischt: ein eigener lüde und schriebe das ganze Bild noch einmal.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, life: &super::life::LifePass) {
        let on = ctx.switches.on("water");
        if let Some(sim) = self.sim.as_ref().filter(|_| on && ctx.switches.on("water_sim")) {
            sim.record(encoder, ctx, self.sim_dirty.check(ctx, false));
        }
        if on {
            let mut pass = ctx.compute(encoder, "forward/water_waves");
            for (pipeline, group, size) in &self.waves {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(3, group, &[]);
                pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), LAYERS);
            }
        }
        let t = ctx.targets;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("water"),
            color_attachments: &[
                frame::color_attachment(&t.hdr, false),
                Some(wgpu::RenderPassColorAttachment {
                    view: &self.surface_out,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: ctx.timestamps("forward/water"),
            ..Default::default()
        });
        if on {
            ctx.bind_image(&mut pass, &t.read_scene);
            pass.set_pipeline(&self.pipeline);
            let mut glide = self.glide.borrow_mut();
            if ctx.uniforms.settle.y >= 1.0 {
                *glide = None;
            }
            let groups = glide.as_ref().unwrap_or(&self.groups);
            pass.set_bind_group(3, &groups[self.sim.as_ref().map_or(0, |s| s.carried())], &[]);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        let spray = self.spray.as_ref().filter(|_| on);
        if spray.is_some() || life.on(ctx) {
            let mut pass = ctx.forward(encoder);
            if let Some(spray) = spray {
                spray.draw(&mut pass, ctx, self.sim.as_ref().map_or(0, |s| s.carried()));
            }
            life.draw(&mut pass, ctx);
        }
    }
}

/// Felder des Stands, die das Wasser beim Übergang auch vom vorigen liest: `coast`, `plume`,
/// `water_quality`, `flow_velocity`, und für das Spiegelbild `height`, `height_minmax`.
struct Shown([Field; 6]);

/// Erste Bindung der Felder des vorigen Stands, in der Reihenfolge von `Shown`.
const PAST: u32 = 12;

/// Was Gruppe 3 bindet, für beide Stände der Farbstoffe.
struct Inputs {
    waves: wgpu::TextureView,
    sampler: wgpu::Sampler,
    noise: wgpu::TextureView,
    foam: wgpu::TextureView,
    sizes: wgpu::Buffer,
    flow: wgpu::TextureView,
    tracers: [wgpu::TextureView; 2],
    share: wgpu::TextureView,
    index: wgpu::TextureView,
    shown: Shown,
}

impl Inputs {
    fn groups(&self, device: &wgpu::Device, layout: &wgpu::BindGroupLayout, past: &Shown) -> [wgpu::BindGroup; 2] {
        let Shown([coast, plume, quality, ..]) = &self.shown;
        [0, 1].map(|k| {
            let bind = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
            let mut entries = vec![
                bind(0, &self.waves),
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                coast.entry(2),
                plume.entry(3),
                bind(4, &self.noise),
                wgpu::BindGroupEntry { binding: 5, resource: self.sizes.as_entire_binding() },
                bind(6, &self.flow),
                bind(7, &self.tracers[k]),
                quality.entry(8),
                bind(9, &self.foam),
                bind(10, &self.share),
                bind(11, &self.index),
            ];
            entries.extend(past.0.iter().zip(PAST..).map(|(f, binding)| f.entry(binding)));
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("water"), layout, entries: &entries })
        })
    }
}

fn surface_target(device: &wgpu::Device, targets: &Targets) -> wgpu::TextureView {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    texture(device, "water surface", targets.size, usage).create_view(&Default::default())
}

/// Abziehbild: liest Tiefe, Klasse und Normale, mischt nur die Farbe der Albedo
/// (die Rauheit im Alphakanal bleibt, wie das Gelände sie schrieb).
fn bed_pass(
    init: &PassInit,
    noise: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    coast: &crate::fields::Field,
) -> anyhow::Result<Bed> {
    let device = init.device;
    let color = init.fields.get("color")?;
    let float = wgpu::TextureSampleType::Float { filterable: true };
    let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bed"),
        entries: &[
            tex_entry(0, wgpu::TextureSampleType::Depth),
            tex_entry(1, wgpu::TextureSampleType::Uint),
            tex_entry(2, float),
            tex_entry(3, float),
            sampler_entry(4),
            coast.layout_entry(5),
            color.layout_entry(6),
        ],
    });
    let module = init.shaders.module(device, "passes/water/bed.wgsl")?;
    let pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bed"),
        layout: Some(&init.layouts.world(device, Some(&layout))),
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
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: ALBEDO_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let mut bed = Bed {
        pipeline,
        group: None,
        layout,
        noise: noise.clone(),
        sampler: sampler.clone(),
        coast: coast.clone(),
        color,
    };
    bed.resize(device, init.targets);
    Ok(bed)
}

/// Kies, Sand und Nässe als Abziehbild; liest Bildziele, hängt also an der Auflösung.
struct Bed {
    pipeline: wgpu::RenderPipeline,
    group: Option<wgpu::BindGroup>,
    layout: wgpu::BindGroupLayout,
    noise: wgpu::TextureView,
    sampler: wgpu::Sampler,
    coast: crate::fields::Field,
    color: crate::fields::Field,
}

impl Bed {
    fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        let texture =
            |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
        self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bed"),
            layout: &self.layout,
            entries: &[
                texture(0, &targets.depth),
                texture(1, &targets.id),
                texture(2, &targets.normal),
                texture(3, &self.noise),
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                self.coast.entry(5),
                self.color.entry(6),
            ],
        }));
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: frame::ALL,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn array_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: frame::ALL,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}

fn texture(device: &wgpu::Device, label: &str, size: [u32; 2], usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn storage_buffer_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Einfacher, plattformgleicher Zufall (0…1).
fn random(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(0x915F_77F5).wrapping_add(0x3C6E_F35F);
    let mut x = *state;
    x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x as f32 / u32::MAX as f32
}

/// Wellen je Stufe: ganzzahlige Wellenvektoren auf der Kachel, Richtungen um den
/// Wind (`wind::DIR`) gestreut, Steigung je Welle gleich verteilt über die Oktaven.
fn spectrum() -> Vec<[f32; 4]> {
    let mut seed = 7;
    let mut out = Vec::with_capacity(WAVES * LAYERS as usize);
    let wind = crate::fields::wind::DIR;
    for (layer, (size, (rms, turn))) in TILE_SIZE.into_iter().zip(SEA).enumerate() {
        // `wave_layer` dreht die Stufen gegeneinander; hier vorgehalten, damit in der
        // Welt alle Windsee mit dem Wind läuft.
        let heading = wind[1].atan2(wind[0]) + layer as f32 * 0.9 + 0.3;
        let slope = rms * (2.0 / WAVES as f32).sqrt();
        for i in 0..WAVES {
            // 5 … 40 Wellen je Kachel, logarithmisch verteilt: Je mehr, desto weniger sieht man, dass
            // sie sich wiederholt.
            let m = 5.0 * 8.0f32.powf(random(&mut seed));
            // In Windsee und langer See (Streuung unter 1,5) kommt jede vierte Welle schräg: erst sich
            // kreuzende Züge zerlegen die Kämme in kurze Stücke, sonst stünde Wellblech.
            let cross = if turn < 1.5 && i % 4 == 0 { 1.0 } else { 0.0 };
            let spread = heading + cross + (random(&mut seed) + random(&mut seed) - 1.0) * turn;
            let k = [(m * spread.cos()).round(), (m * spread.sin()).round()].map(|v| v * std::f32::consts::TAU / size);
            let len = k[0].hypot(k[1]).max(1e-3);
            out.push([k[0], k[1], slope / len, random(&mut seed) * std::f32::consts::TAU]);
        }
    }
    out
}

type Steps = Vec<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>;

fn wave_tiles(
    init: &PassInit,
    spectrum: &wgpu::Buffer,
    sizes: &wgpu::Buffer,
) -> anyhow::Result<(Steps, wgpu::Texture)> {
    let device = init.device;
    let mips = TILE.ilog2() + 1;
    let texture = device.texture(&wgpu::TextureDescriptor {
        label: Some("wave tiles"),
        size: wgpu::Extent3d { width: TILE, height: TILE, depth_or_array_layers: LAYERS },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("waves"),
        entries: &[
            storage_buffer_entry(0),
            array_entry(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: HDR_FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                },
                count: None,
            },
            storage_buffer_entry(3),
        ],
    });
    // Stufe 0 liest nichts; gebunden wird dort ein leerer Platzhalter.
    let empty = device
        .texture(&wgpu::TextureDescriptor {
            label: Some("waves empty"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: LAYERS },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
    let level = |mip: u32| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level: mip,
            mip_level_count: Some(1),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    };
    let module = init.shaders.module(device, "passes/water/waves.wgsl")?;
    let pipeline_layout = init.layouts.world(device, Some(&layout));
    let steps = (0..mips)
        .map(|mip| {
            let entry = if mip == 0 { "cs_waves" } else { "cs_mip" };
            let src = if mip == 0 { empty.clone() } else { level(mip - 1) };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: spectrum.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&src) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&level(mip)) },
                    wgpu::BindGroupEntry { binding: 3, resource: sizes.as_entire_binding() },
                ],
            });
            (frame::compute_pipeline(device, &module, &pipeline_layout, entry), group, TILE >> mip)
        })
        .collect();
    Ok((steps, texture))
}

/// Kachelbares Rauschen (512², Rgba8Unorm mit Mips): R grob und G fein
/// (Gradienten-artig, Mittel ½), B Zellen, A feine Zellen (Worley F1).
fn noise_tile(init: &PassInit) -> wgpu::Texture {
    let n = NOISE as usize;
    let hash = |x: i32, y: i32, m: i32, s: u32| -> f32 {
        let (x, y) = (x.rem_euclid(m) as u32, y.rem_euclid(m) as u32);
        let mut state = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0xC2B2_AE3D);
        random(&mut state)
    };
    let value = |u: f32, v: f32, m: i32, s: u32| {
        let (x, y) = (u * m as f32, v * m as f32);
        let (i, j) = (x.floor(), y.floor());
        let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let (a, b, i, j) = (ease(x - i), ease(y - j), i as i32, j as i32);
        let row = |j: i32| hash(i, j, m, s) * (1.0 - a) + hash(i + 1, j, m, s) * a;
        row(j) * (1.0 - b) + row(j + 1) * b
    };
    let fbm = |u: f32, v: f32, m: i32, s: u32| {
        let sum: f32 = (0..4).map(|o| (value(u, v, m << o, s + o) - 0.5) * 0.5f32.powi(o as i32)).sum();
        0.5 + sum * 0.95
    };
    let cells = |u: f32, v: f32, m: i32, s: u32| {
        let (x, y) = (u * m as f32, v * m as f32);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let mut best = f32::MAX;
        for b in j - 1..=j + 1 {
            for a in i - 1..=i + 1 {
                let p = [a as f32 + hash(a, b, m, s), b as f32 + hash(a, b, m, s + 9)];
                best = best.min((p[0] - x).hypot(p[1] - y));
            }
        }
        best.min(1.0)
    };
    let mut level: Vec<[f32; 4]> = (0..n * n)
        .map(|k| {
            let (u, v) = (((k % n) as f32 + 0.5) / n as f32, ((k / n) as f32 + 0.5) / n as f32);
            [fbm(u, v, 6, 1), fbm(u, v, 22, 40), cells(u, v, 26, 70), cells(u, v, 61, 90)]
        })
        .collect();
    let (mut bytes, mut size) = (Vec::new(), n);
    loop {
        bytes.extend(level.iter().flat_map(|c| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)));
        if size == 1 {
            break;
        }
        let h = size / 2;
        level = (0..h * h)
            .map(|k| {
                let (i, j) = (2 * (k % h), 2 * (k / h));
                std::array::from_fn(|c| {
                    0.25 * (level[j * size + i][c]
                        + level[j * size + i + 1][c]
                        + level[(j + 1) * size + i][c]
                        + level[(j + 1) * size + i + 1][c])
                })
            })
            .collect();
        size = h;
    }
    tile_texture(init, "water noise", &bytes)
}

/// Kachel (`NOISE`²) mit fertiger Mip-Kette.
fn tile_texture(init: &PassInit, label: &str, bytes: &[u8]) -> wgpu::Texture {
    init.device.texture_with(
        init.queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: NOISE, height: NOISE, depth_or_array_layers: 1 },
            mip_level_count: NOISE.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        bytes,
    )
}

/// Schaum (512², Rgba8Unorm mit Mips): R Gewebe, G Höhe der Ballen, BA deren Gefälle
/// (0,5 + ½ · Neigung). Das Gewebe sind die Wände von Blasenzellen in drei Größen: hell an der
/// Wand, dunkel in der Mitte, wo zuerst Wasser durchscheint. Seine Werte sind gleich verteilt,
/// die Schwelle 1 − d deckt also genau den Anteil d, bei jeder Dichte.
/// Idee: Ultra-Water (Zellwände statt Rauschen) und swash (Schaum reißt aus der Mitte auf).
fn foam_tile(init: &PassInit) -> wgpu::Texture {
    // Bei jedem neuen Weltstand entsteht der Pass neu, die Kachel bleibt dieselbe.
    static BYTES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    tile_texture(init, "water foam", BYTES.get_or_init(foam_bytes))
}

fn foam_bytes() -> Vec<u8> {
    let n = NOISE as usize;
    // Abstand zur nächsten Zellwand (F2 − F1), 0 an der Wand; `m` Zellen je Kachel.
    let wall = |u: f32, v: f32, m: i32, salt: u32| {
        let (x, y) = (u * m as f32, v * m as f32);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (mut first, mut second) = (f32::MAX, f32::MAX);
        for b in j - 1..=j + 1 {
            for a in i - 1..=i + 1 {
                let mut seed = (a.rem_euclid(m) as u32).wrapping_mul(0x9E37_79B1)
                    ^ (b.rem_euclid(m) as u32).wrapping_mul(0x85EB_CA77)
                    ^ salt.wrapping_mul(0xC2B2_AE3D);
                let d = (a as f32 + random(&mut seed) - x).hypot(b as f32 + random(&mut seed) - y);
                (first, second) = if d < first { (d, first) } else { (first, second.min(d)) };
            }
        }
        (second - first).min(1.0)
    };
    let at = |k: usize| (((k % n) as f32 + 0.5) / n as f32, ((k / n) as f32 + 0.5) / n as f32);
    let cells: Vec<[f32; 3]> = (0..n * n)
        .map(|k| {
            let (u, v) = at(k);
            // Zellen wären sonst Vielecke mit geraden Wänden.
            let bend = |p: f32, q: f32| 0.012 * (std::f32::consts::TAU * (3.0 * p + q)).sin();
            let (u, v) = (u + bend(v, u), v + bend(u, 2.0 * v));
            [wall(u, v, 9, 11), wall(u, v, 23, 12), wall(u, v, 57, 13)]
        })
        .collect();
    let lace: Vec<f32> = cells.iter().map(|c| -(0.55 * c[0] + 0.30 * c[1] + 0.15 * c[2])).collect();
    let mut order: Vec<usize> = (0..n * n).collect();
    order.sort_unstable_by(|&a, &b| lace[a].total_cmp(&lace[b]));
    let mut level = vec![[0.0f32; 4]; n * n];
    for (rank, &k) in order.iter().enumerate() {
        level[k][0] = rank as f32 / (n * n - 1) as f32;
    }
    let puff = |k: usize| {
        let [a, b, c] = cells[k].map(|w| (1.8 * w).min(1.0).sqrt());
        0.50 * a + 0.32 * b + 0.18 * c
    };
    let height: Vec<f32> = (0..n * n).map(puff).collect();
    for (k, t) in level.iter_mut().enumerate() {
        let (i, j) = (k % n, k / n);
        let h = |i: usize, j: usize| height[(j % n) * n + i % n];
        // Neigung über zwei Texel, in Kachelkanten / 24.
        let slope = |d: f32| 0.5 + 0.5 * (d * n as f32 / 2.0 / 24.0).clamp(-1.0, 1.0);
        t[1] = h(i, j);
        t[2] = slope(h(i + 1, j) - h(i + n - 1, j));
        t[3] = slope(h(i, j + 1) - h(i, j + n - 1));
    }
    let (mut bytes, mut size) = (Vec::with_capacity(n * n * 16 / 3 + 16), n);
    loop {
        bytes.extend(level.iter().flat_map(|c| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)));
        if size == 1 {
            return bytes;
        }
        let half = size / 2;
        level = (0..half * half)
            .map(|k| {
                let (i, j) = (2 * (k % half), 2 * (k / half));
                let four = [j * size + i, j * size + i + 1, (j + 1) * size + i, (j + 1) * size + i + 1];
                std::array::from_fn(|c| four.iter().map(|&q| level[q][c]).sum::<f32>() * 0.25)
            })
            .collect();
        size = half;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Schwelle 1 − d deckt den Anteil d: So bleibt die Menge Schaum im Bild dieselbe, ob der
    /// Shader sein Gewebe auflöst oder in der Ferne nur noch die Dichte nimmt.
    #[test]
    fn foam_threshold_covers_its_share() {
        let bytes = foam_bytes();
        let n = (NOISE * NOISE) as usize;
        for d in [0.1f32, 0.35, 0.8] {
            let hit = (0..n).filter(|k| bytes[4 * k] as f32 / 255.0 > 1.0 - d).count();
            assert!((hit as f32 / n as f32 - d).abs() < 0.01, "{d}: {hit}");
        }
        // Volle Mip-Kette, und das Mittel der letzten Stufe ist ½.
        assert_eq!(bytes.len(), 4 * (0..10).map(|m| (512usize >> m).pow(2)).sum::<usize>());
        assert!(bytes[bytes.len() - 4].abs_diff(128) <= 2);
    }

    /// Die Wellen gehen auf ihrer Kachel auf, und jede Stufe hat ihre Steilheit.
    #[test]
    fn waves_fit_their_tiles() {
        let waves = spectrum();
        assert_eq!(waves.len(), WAVES * LAYERS as usize);
        for ((size, (rms, _)), layer) in TILE_SIZE.into_iter().zip(SEA).zip(waves.chunks(WAVES)) {
            let turns = |k: f32| k * size / std::f32::consts::TAU;
            assert!(layer.iter().all(|w| (turns(w[0]) - turns(w[0]).round()).abs() < 1e-3));
            let slope2: f32 = layer.iter().map(|w| 0.5 * (w[0].hypot(w[1]) * w[2]).powi(2)).sum();
            assert!((slope2.sqrt() / rms - 1.0).abs() < 0.01, "{} statt {rms}", slope2.sqrt());
        }
    }
}
