//! Das Wasser: Fluss, See und Meer als EINE Fläche über dem gezeichneten Bett
//! (`shaders/passes/water/water.wgsl`, eigener Render-Pass nach dem Licht).
//! Liest die Kopien `scene_color`/`scene_depth`, schreibt HDR, die Tiefe der
//! Oberfläche und `surface_out` für zeitliche Filter. Davor rechnet ein kleiner
//! Rechen-Pass die Wellenkacheln des Bilds.

use wgpu::util::DeviceExt;

use crate::fields::Field;
use crate::frame::{self, FrameCtx, PassInit, tex_entry};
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
    Switch { name: "water_rapids", default: 1.0, doc: "stehende Wellen und Weißwasser an Riffeln" },
    Switch { name: "water_foam", default: 1.0, doc: "Schaumstärke" },
    Switch { name: "water_min_px", default: 1.6, doc: "Mindestbreite eines Laufs in der Totale (Pixel)" },
    Switch { name: "water_debug", default: 0.0, doc: "1 W − Bett, 2 Strömung, 3 Normale" },
];

/// Wie `TILE`, `LAYERS`, `WAVES` in waves.wgsl.
const TILE: u32 = 256;
const LAYERS: u32 = 3;
const WAVES: usize = 56;
/// Kachelkanten der Stufen in Welteinheiten, ohne gemeinsames Vielfaches.
const TILE_SIZE: [f32; LAYERS as usize] = [11.3, 2.7, 0.61];
const NOISE: u32 = 512;

pub struct WaterPass {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    /// Je Dispatch: Pipeline, Bindung, Kantenlänge des Ziels.
    waves: Vec<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>,
    surface_out: wgpu::TextureView,
    bed: BedPass,
}

impl WaterPass {
    pub fn new(init: &PassInit) -> anyhow::Result<WaterPass> {
        let device = init.device;
        let storage = |label, data: &[[f32; 4]]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &[
                array_entry(0),
                sampler_entry(1),
                coast.layout_entry(2),
                plume.layout_entry(3),
                tex_entry(4, float),
                storage_buffer_entry(5),
            ],
        });
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(&tiles)) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                coast.entry(2),
                plume.entry(3),
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&view(&noise)) },
                wgpu::BindGroupEntry { binding: 5, resource: sizes.as_entire_binding() },
            ],
        });
        let bed = bed_pass(init, &view(&noise), &sampler, &coast)?;
        let module = init.shaders.module(device, "passes/water/water.wgsl")?;
        let target = |format: wgpu::TextureFormat| Some(wgpu::ColorTargetState::from(format));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let surface_out = surface_target(device, init.targets.size);
        Ok(WaterPass { pipeline, group, waves, surface_out, bed })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &Targets) {
        self.surface_out = surface_target(device, targets.size);
        self.bed.group = self.bed.bind(device, targets);
    }

    /// Für zeitliche Filter: xy Bewegung der Wasseroberfläche (uv, samt Strömung),
    /// z reaktiv 0…1, w Deckung (0 = kein Wasser, dann gilt `gb_motion`).
    pub fn surface_out(&self) -> &wgpu::TextureView {
        &self.surface_out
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

    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let on = ctx.switches.on("water");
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
            pass.set_bind_group(3, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// `surface_out` in interner Auflösung.
fn surface_target(device: &wgpu::Device, [width, height]: [u32; 2]) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("water surface"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    texture.create_view(&Default::default())
}

struct BedPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    noise: wgpu::TextureView,
    sampler: wgpu::Sampler,
    coast: Field,
    color: Field,
}

impl BedPass {
    /// Hängt an Tiefe, Klasse und Normale, also an der Bildgröße.
    fn bind(&self, device: &wgpu::Device, targets: &Targets) -> wgpu::BindGroup {
        bed_group(device, &self.layout, targets, &self.noise, &self.sampler, &self.coast, &self.color)
    }
}

fn bed_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    targets: &Targets,
    noise: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    coast: &Field,
    color: &Field,
) -> wgpu::BindGroup {
    let texture = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bed"),
        layout,
        entries: &[
            texture(0, &targets.depth),
            texture(1, &targets.id),
            texture(2, &targets.normal),
            texture(3, noise),
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(sampler) },
            coast.entry(5),
            color.entry(6),
        ],
    })
}

/// Abziehbild: liest Tiefe, Klasse und Normale, mischt nur die Farbe der Albedo
/// (die Rauheit im Alphakanal bleibt, wie das Gelände sie schrieb).
fn bed_pass(
    init: &PassInit,
    noise: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    coast: &Field,
) -> anyhow::Result<BedPass> {
    let device = init.device;
    let color = init.fields.get("color")?;
    let float = wgpu::TextureSampleType::Float { filterable: true };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
    let group = bed_group(device, &layout, init.targets, noise, sampler, coast, &color);
    let (noise, sampler, coast) = (noise.clone(), sampler.clone(), coast.clone());
    Ok(BedPass { pipeline, layout, group, noise, sampler, coast, color })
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
/// Wind gestreut (cos²), Steigung je Welle gleich verteilt über die Oktaven.
fn spectrum() -> Vec<[f32; 4]> {
    let mut seed = 7;
    let mut out = Vec::with_capacity(WAVES * LAYERS as usize);
    // Effektivwert der Steigung je Stufe: Dünung, Windsee, Kräuselung.
    for (size, rms) in TILE_SIZE.into_iter().zip([0.050f32, 0.075, 0.085]) {
        let slope = rms * (2.0 / WAVES as f32).sqrt();
        for _ in 0..WAVES {
            // 3 … 24 Wellen je Kachel, logarithmisch verteilt.
            let m = 3.0 * 8.0f32.powf(random(&mut seed));
            let spread = (random(&mut seed) + random(&mut seed) - 1.0) * 1.9;
            // Die Kacheln sind gedreht (`wave_layer`), hier zählt nur die Streuung.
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
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        .create_texture(&wgpu::TextureDescriptor {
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
    init.device.create_texture_with_data(
        init.queue,
        &wgpu::TextureDescriptor {
            label: Some("water noise"),
            size: wgpu::Extent3d { width: NOISE, height: NOISE, depth_or_array_layers: 1 },
            mip_level_count: NOISE.ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &bytes,
    )
}
