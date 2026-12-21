//! Das Lichtfeld: Himmels-Tabellen, Sonnenschatten, Himmelslicht nach
//! Verdeckung und farbiger Abpraller als Weltfelder. Alle Pässe lesen sie über
//! `common/light.wgsl` und `common/sky.wgsl` (Gruppe 4, `Layouts::light`).
//!
//! | Feld | Größe | Format | Inhalt |
//! | --- | --- | --- | --- |
//! | `sun_h` | 4096² Sonnenraum, 5 Mips | Rgba32Float | Schattenhöhe (Welt-Y) für vier Höhen auf der Sonnenscheibe |
//! | `horizon` | 2048² | Rgba32Uint | 16 Horizontwinkel à 8 Bit (unabhängig von der Sonne) |
//! | `irr_sky_*` | 2048² | 3 × Rgba16Float | SH L1 des sichtbaren Himmels je Farbkanal |
//! | `irr_gi_*` | 1024² | 3 × Rgba16Float | SH L1 der Abstrahlung sichtbarer Hänge |
//! | `rad` | 2048², Mips | Rgba16Float | Abstrahlung (Leuchtdichte), A = Wasser |
//! | `crown` | 4096², Mips | Rgba16Float | Kronenbasis, -dach, Dichte, Deckung (Erzeuger: `passes/vegetation`, je Bild) |
//! | `cloud_shape` | 768² × 48 | R32Float 3D | Kachel Kumuli als Abstandsfeld (384² × 12 Einheiten) |
//! | `cloud_od` | 640² × 40 | R32Float 3D | optische Tiefe der Kumuli zur Sonne, geschert |
//! | `cloud_bank` | 512² | Rgba16Float | Hangwolken: Kondensat, Niveau, Feuchte, Gelände |
//! | `air_scatter`, `air_transmit` | Bild/9 × 128 Scheiben | 2 × Rgba16Float 3D | Luft vor der Kamera, je Bild |
//!
//! Gerechnet wird einmal je Weltstand; bei einem Schalter nur, was daran hängt
//! (`STAGES`). Die Luft rechnet jedes Bild.
//! Ein Erzeuger schreibt Felder, die er über Gruppe 4 zugleich lesen könnte;
//! deshalb bindet jeder Schritt eine Gruppe 4, in der seine Ziele durch eine
//! 1×1-Textur ersetzt sind (`Bank::group`).

pub mod atmosphere;
mod tree_shadow;

use std::cell::Cell;

use glam::{Vec2, Vec3, Vec4};

use crate::fields::{Dirty, Field, world_rect};
use crate::frame::{self, ALL, FrameCtx, FrameUniforms, PassInit, storage_entry};
use crate::switches::{Switch, Switches};

pub const SWITCHES: &[Switch] = &[
    Switch { name: "sun_elevation", default: -1.0, doc: "Sonnenhöhe in Grad, -1 = Export" },
    Switch { name: "sun_azimuth", default: 0.0, doc: "Sonnenazimut, Grad zusätzlich zum Export" },
    Switch { name: "sun_radius", default: 0.35, doc: "Winkelradius der Sonne in Grad (physikalisch 0.267)" },
    Switch { name: "sun_penumbra", default: 1.0, doc: "Halbschatten über die Sonnenscheibe, 0 = harte Kante" },
    Switch { name: "sun_res", default: 4096.0, doc: "Kantenlänge der Schattenhöhen (1024…8192), wirkt nach R" },
    Switch { name: "air_haze", default: 0.15, doc: "Optische Dicke des Dunsts bei 550 nm (klar 0.05, dunstig 0.3)" },
    Switch { name: "air_ap", default: 0.19, doc: "Luft vor dem Gelände: Dichte relativ zum Himmel, 0 = aus" },
    Switch { name: "air_shafts", default: 1.0, doc: "Bergschatten in der Luft (Lichtschächte)" },
    Switch { name: "air_mist", default: 1.0, doc: "Bodennebel in schattigen Tälern (Dichte), 0 = aus" },
    Switch { name: "clouds", default: 1.0, doc: "Kumuli (Körper, Schatten, Schächte)" },
    Switch { name: "cloud_banks", default: 1.0, doc: "Hangwolken im Luv (Dichte), 0 = aus" },
    Switch { name: "cloud_shadow", default: 1.0, doc: "Wolkenschatten auf Land, Meer und Dunst (Stärke)" },
    Switch { name: "cloud_base", default: 15.0, doc: "Wolkenbasis (Welt-Y)" },
    Switch { name: "cloud_density", default: 5.0, doc: "Extinktion der Kumuli je Welteinheit" },
    Switch { name: "cloud_light", default: 1.2, doc: "Sonnenlicht in Wolken (Faktor)" },
    Switch { name: "cloud_grow", default: 0.0, doc: "Kumuli wachsen um so viele Einheiten (Bedeckung)" },
    Switch { name: "cloud_clear", default: 0.8, doc: "Über der Insel schrumpfen Kumuli um so viele Einheiten" },
    Switch { name: "cloud_wind", default: 0.35, doc: "Zug der Wolken, Einheiten je Sekunde" },
    Switch { name: "cloud_shift", default: 210.0, doc: "Wolkenzug vorspulen (Welteinheiten)" },
    Switch { name: "sky_sh", default: 1.0, doc: "Himmelslicht nach Verdeckung, 0 = freier Himmel überall" },
    Switch { name: "sky_contrast", default: 1.6, doc: "Exponent auf die Himmelssicht (1 = physikalisch)" },
    Switch { name: "gi_bounce", default: 3.0, doc: "Abpraller im Höhenfeld (Durchgänge), 0 = aus" },
    Switch { name: "gi_gain", default: 2.0, doc: "Stärke des Abprallers (1 = physikalisch)" },
    Switch { name: "gi_glint", default: 1.0, doc: "Wasser wirft gespiegelte Sonne an die Hänge" },
    Switch { name: "crown_shadow", default: 1.0, doc: "Schatten der Kronen, Faktor auf ihre Extinktion, 0 = aus" },
    Switch { name: "crown_self", default: 1.0, doc: "Selbstverschattung im Laub (Faktor)" },
    Switch { name: "tree_shadow", default: 1.0, doc: "Schattenkarte der Bäume im Bildausschnitt, 0 = nur Kronenfeld" },
    Switch { name: "tree_shadow_res", default: 4096.0, doc: "Kantenlänge der Baum-Schattenkarte, wirkt nach R" },
    Switch { name: "white_world", default: 0.0, doc: "Albedo überall = Wert (z. B. 0.4): nur das Licht beurteilen" },
];

const CLOUD_OD_SWITCHES: &[&str] = &[
    "clouds",
    "cloud_base",
    "cloud_density",
    "cloud_grow",
    "cloud_clear",
    "cloud_shift",
    "sun_elevation",
    "sun_azimuth",
];

/// Stufen der einmaligen Felder: Name in der Zeitmessung, Schalter, die sie
/// neu rechnen lassen, und Stufen, aus denen sie lesen (`height` = Gelände).
const STAGES: &[(&str, &[&str], &[&str])] = &[
    ("fields/sky-luts", &["sun_elevation", "sun_azimuth", "air_haze"], &[]),
    ("fields/noise", &[], &[]),
    ("fields/cloud-shape", &[], &[]),
    ("fields/cloud-bank", &[], &["height"]),
    ("fields/cloud-od", CLOUD_OD_SWITCHES, &["fields/cloud-shape"]),
    ("fields/sun_h", &["sun_elevation", "sun_azimuth", "sun_radius"], &["height"]),
    ("fields/horizon", &[], &["height"]),
    ("fields/irr_sky", &[], &["fields/sky-luts", "fields/horizon"]),
    (
        "fields/gi",
        &["gi_bounce", "gi_glint", "white_world", "sun", "sky_sh", "sky_contrast", "vegetation", "veg_size"],
        &["fields/irr_sky", "fields/sun_h"],
    ),
];

const SKY_RES: u32 = 2048;
const GI_RES: u32 = 1024;
const RAD_RES: u32 = 2048;
const SUN_MIPS: u32 = 5;
/// Lage der Klammer auf der Scheibe (× Winkelradius), wie `sun_horizon`.
const DISC_STEPS: [f32; 4] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];

/// Benannte Lichtstimmungen (`rr … --mood name`): Schaltersätze über den
/// Vorgaben, einzelne `--set` gelten danach. Ohne Stimmung scheint die Sonne
/// des Exports.
pub const MOODS: &[(&str, &[(&str, f32)])] = &[
    ("abend", &[("sun_elevation", 9.0), ("air_haze", 0.18)]),
    ("gegenlicht", &[("sun_elevation", 13.0), ("sun_azimuth", 160.0), ("air_ap", 0.3)]),
    (
        "morgendunst",
        &[
            ("sun_elevation", 11.0),
            ("sun_azimuth", 95.0),
            ("air_haze", 0.24),
            ("air_ap", 0.4),
            ("air_mist", 3.0),
            ("cloud_banks", 1.6),
        ],
    ),
];

/// Schreibt die Sonne (Export bzw. Schalter, Farbe aus der Atmosphäre) in die
/// Frame-Uniforms: `sun_color` = Bestrahlung / π auf Meereshöhe.
pub fn apply_sun(u: &mut FrameUniforms, switches: &Switches) {
    let d = u.sun_dir.truncate();
    let el = match switches.get("sun_elevation") {
        e if e >= 0.0 => e.clamp(0.5, 90.0).to_radians(),
        _ => d.y.clamp(-1.0, 1.0).asin().max(0.5f32.to_radians()),
    };
    let az = d.x.atan2(d.z) + switches.get("sun_azimuth").to_radians();
    let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
    u.sun_dir = dir.extend(0.0);
    let t = atmosphere::sun_transmittance(dir.y, switches.get("air_haze"));
    u.sun_color = (t * atmosphere::SUN_E).extend(0.0);
}

/// Spiegel von `LightInfo` in `common/light_fields.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LightUniforms {
    sun_axes: Vec4,
    sun_map: Vec4,
    sun_tan: Vec4,
    sun_disc: Vec4,
    /// xy Wolkenzug, mit dem `cloud_od` gerechnet ist.
    cloud: Vec4,
    /// Welt → Baum-Schattenkarte (`tree_shadow.rs`).
    tree_map: glam::Mat4,
    /// x Texelkante in Welteinheiten, y Tiefenbereich, z 1 = Karte gültig.
    tree_info: Vec4,
}

impl LightUniforms {
    fn new(sun: Vec3, radius: f32, rect: [f32; 4]) -> LightUniforms {
        let away = -Vec2::new(sun.x, sun.z).normalize_or(Vec2::X);
        // Kleinstes sonnenparalleles Quadrat um das Feld.
        let edge = rect[3] * (away.x.abs() + away.y.abs());
        let el = sun.y.asin();
        let tan = DISC_STEPS.map(|u| (el + u * radius).max(0.2f32.to_radians()).tan());
        LightUniforms {
            sun_axes: Vec4::new(away.x, away.y, -away.y, away.x),
            sun_map: Vec4::new(rect[0] + 0.5 * rect[3], rect[1] + 0.5 * rect[3], 1.0 / edge, edge),
            sun_tan: Vec4::from(tan),
            sun_disc: Vec4::new(radius, el.tan(), el.cos() * el.cos(), el.sin()),
            cloud: Vec4::ZERO,
            tree_map: glam::Mat4::IDENTITY,
            tree_info: Vec4::ZERO,
        }
    }
}

/// Bindungen 2… der Gruppe 4 in fester Reihenfolge (`light_fields.wgsl`).
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Transmittance,
    Multi,
    Sky,
    SunH,
    IrrSkyR,
    IrrSkyG,
    IrrSkyB,
    IrrGiR,
    IrrGiG,
    IrrGiB,
    Rad,
    /// Schreibt die Vegetation, kein Schritt hier.
    #[allow(dead_code)]
    Crown,
    CloudBank,
    AirScatter,
    AirTransmit,
    CloudShape,
    CloudOd,
    Noise,
}
/// Zuerst die 2D-Felder, dann die 3D-Texturen, zuletzt der kachelnde Sampler.
const SLOTS_2D: usize = 13;
const SLOTS_3D: usize = 5;
/// Eine Froxel-Säule je so viele Pixel, Scheiben in die Tiefe.
const AIR_TILE: u32 = 9;
const AIR_SLICES: u32 = 128;
const NOISE_RES: u32 = 128;
/// Kachel der Kumuli (384 × 384 × 12 Einheiten): Abstandsfeld, Tiefe zur Sonne.
const CLOUD_SHAPE: [u32; 3] = [768, 768, 48];
const CLOUD_OD: [u32; 3] = [640, 640, 40];
const BANK_RES: u32 = 512;

pub fn light_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let mut entries = vec![
        buffer(0, wgpu::BufferBindingType::Uniform),
        buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
    ];
    let float = wgpu::TextureSampleType::Float { filterable: true };
    entries.extend((0..SLOTS_2D as u32).map(|k| frame::tex_entry(2 + k, float)));
    entries.extend((SLOTS_2D as u32..(SLOTS_2D + SLOTS_3D) as u32).map(|k| wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: float,
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
        ..frame::tex_entry(2 + k, float)
    }));
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 2 + (SLOTS_2D + SLOTS_3D) as u32,
        visibility: ALL,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    });
    entries.push(frame::tex_entry(3 + (SLOTS_2D + SLOTS_3D) as u32, wgpu::TextureSampleType::Depth));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("light"), entries: &entries })
}

/// Alles, was hinter Gruppe 4 liegt.
struct Bank {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    info: wgpu::Buffer,
    globals: wgpu::Buffer,
    /// Ersatz, solange der Erzeuger `globals` schreibt.
    no_globals: wgpu::Buffer,
    views: Vec<wgpu::TextureView>,
    /// Ersatz für beschriebene Felder: 2D, 3D.
    dummy: [wgpu::TextureView; 2],
    wrap: wgpu::Sampler,
    tree_map: wgpu::TextureView,
}

impl Bank {
    /// Gruppe 4 ohne die Felder `written` (und ohne `globals`, falls `!globals`).
    fn group(&self, written: &[Slot], globals: bool) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: self.info.as_entire_binding() },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: if globals { &self.globals } else { &self.no_globals }.as_entire_binding(),
            },
        ];
        for (k, view) in self.views.iter().enumerate() {
            let view =
                if written.iter().any(|&s| s as usize == k) { &self.dummy[(k >= SLOTS_2D) as usize] } else { view };
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + k as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 2 + self.views.len() as u32,
            resource: wgpu::BindingResource::Sampler(&self.wrap),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 3 + self.views.len() as u32,
            resource: wgpu::BindingResource::TextureView(&self.tree_map),
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

struct Step {
    /// Name in `STAGES`; aufeinanderfolgende gleiche teilen einen Pass.
    pass: &'static str,
    pipeline: wgpu::ComputePipeline,
    own: wgpu::BindGroup,
    light: wgpu::BindGroup,
    groups: [u32; 3],
    /// Nur ab so vielen Abprallern (`gi_bounce`).
    min_bounce: u32,
}

pub struct LightField {
    queue: wgpu::Queue,
    bank: Bank,
    rect: [f32; 4],
    sun: Vec3,
    group: wgpu::BindGroup,
    steps: Vec<Step>,
    dirty: Vec<Dirty>,
    air: Step,
    /// Wolkenzug (Welteinheiten) des Stands in `cloud_od`.
    od_drift: Cell<f32>,
    trees: tree_shadow::TreeShadow,
}

/// Farbformat der meisten Licht-Felder.
const HALF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn volume(device: &wgpu::Device, label: &str, size: [u32; 3], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Luft vor der Kamera zu einer INTERNEN Bildgröße: Streulicht, Durchlass.
fn air_volumes(device: &wgpu::Device, image: [u32; 2]) -> [wgpu::TextureView; 2] {
    let [w, h] = image.map(|s| s.div_ceil(AIR_TILE));
    ["air_scatter", "air_transmit"]
        .map(|l| volume(device, l, [w, h, AIR_SLICES], HALF).create_view(&Default::default()))
}

impl LightField {
    pub fn new(init: &PassInit) -> anyhow::Result<LightField> {
        let device = init.device;
        let rect = world_rect(&init.scene.manifest.world);
        let tex = |label, size: [u32; 2], mips, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let half = HALF;
        let sun_res = (init.switches.get("sun_res").clamp(1024.0, 8192.0) as u32).next_power_of_two();
        let transmittance = tex("lut transmittance", [256, 64], 1, half);
        let multi = tex("lut multi", [32, 32], 1, half);
        let sky = tex("lut sky", [256, 256], 1, half);
        let sun_h = tex("sun_h", [sun_res; 2], SUN_MIPS, wgpu::TextureFormat::Rgba32Float);
        let irr_sky = [0, 1, 2].map(|_| tex("irr_sky", [SKY_RES; 2], 1, half));
        let irr_gi = [0, 1, 2].map(|_| tex("irr_gi", [GI_RES; 2], 1, half));
        let rad = tex("rad", [RAD_RES; 2], RAD_RES.ilog2() + 1, half);
        let horizon = tex("horizon", [SKY_RES; 2], 1, wgpu::TextureFormat::Rgba32Uint);
        let air = air_volumes(device, init.targets.size);
        let noise = volume(device, "noise", [NOISE_RES; 3], wgpu::TextureFormat::Rgba8Unorm);
        let single = wgpu::TextureFormat::R32Float;
        let cloud_shape = volume(device, "cloud_shape", CLOUD_SHAPE, single);
        let cloud_od = volume(device, "cloud_od", CLOUD_OD, single);
        let cloud_bank = tex("cloud_bank", [BANK_RES; 2], 1, half);
        let wrap = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Trägt die Vegetation vorher ein.
        let crown = init.fields.get("crown")?;

        let trees = tree_shadow::TreeShadow::new(init, rect)?;

        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        let globals_size = 4 * 16;
        let whole = |t: &wgpu::Texture| t.create_view(&Default::default());
        let bank = Bank {
            device: device.clone(),
            layout: init.layouts.light.clone(),
            info: buffer("light info", std::mem::size_of::<LightUniforms>() as u64, U::UNIFORM | U::COPY_DST),
            globals: buffer("light globals", globals_size, U::STORAGE),
            no_globals: buffer("light globals (leer)", globals_size, U::STORAGE),
            views: vec![
                whole(&transmittance),
                whole(&multi),
                whole(&sky),
                whole(&sun_h),
                whole(&irr_sky[0]),
                whole(&irr_sky[1]),
                whole(&irr_sky[2]),
                whole(&irr_gi[0]),
                whole(&irr_gi[1]),
                whole(&irr_gi[2]),
                whole(&rad),
                crown.view.clone(),
                whole(&cloud_bank),
                air[0].clone(),
                air[1].clone(),
                whole(&cloud_shape),
                whole(&cloud_od),
                whole(&noise),
            ],
            wrap,
            tree_map: trees.view.clone(),
            dummy: [whole(&tex("leer", [1, 1], 1, half)), whole(&volume(device, "leer 3D", [1, 1, 1], half))],
        };
        let table = buffer("sky table", 16 * 65 * 3 * 16, U::STORAGE);

        // Bindungen der Gruppe 3 je Schritt.
        enum Own<'a> {
            Write(u32, wgpu::TextureView, wgpu::TextureFormat),
            Read(u32, &'a wgpu::TextureView, wgpu::TextureSampleType),
            Buf(u32, &'a wgpu::Buffer, bool),
            Volume(u32, wgpu::TextureView, wgpu::TextureFormat),
        }
        use Own::*;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let mut steps = Vec::new();
        let luts = init.shaders.module(device, "fields/light/luts.wgsl")?;
        let sun = init.shaders.module(device, "fields/light/sun.wgsl")?;
        let horizon_mod = init.shaders.module(device, "fields/light/horizon.wgsl")?;
        let bounce = init.shaders.module(device, "fields/light/bounce.wgsl")?;
        let mut step = |pass: &'static str,
                        module: &wgpu::ShaderModule,
                        entry: &str,
                        own: Vec<Own>,
                        written: &[Slot],
                        groups: [u32; 3],
                        min_bounce: u32| {
            let globals = !own.iter().any(|o| matches!(o, Buf(_, b, false) if **b == bank.globals));
            let layout: Vec<_> = own
                .iter()
                .map(|o| match o {
                    Write(b, _, f) => storage_entry(*b, *f),
                    Volume(b, _, format) => wgpu::BindGroupLayoutEntry {
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: *format,
                            view_dimension: wgpu::TextureViewDimension::D3,
                        },
                        ..storage_entry(*b, half)
                    },
                    Read(b, _, t) => frame::tex_entry(*b, *t),
                    Buf(b, _, read_only) => wgpu::BindGroupLayoutEntry {
                        binding: *b,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: *read_only },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                })
                .collect();
            let layout = device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(entry), entries: &layout });
            let entries: Vec<_> = own
                .iter()
                .map(|o| match o {
                    Write(b, v, _) | Volume(b, v, _) => {
                        wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }
                    }
                    Read(b, v, _) => {
                        wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }
                    }
                    Buf(b, buf, _) => wgpu::BindGroupEntry { binding: *b, resource: buf.as_entire_binding() },
                })
                .collect();
            steps.push(Step {
                pass,
                pipeline: frame::compute_pipeline(device, module, &init.layouts.light_producer(device, &layout), entry),
                own: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(entry),
                    layout: &layout,
                    entries: &entries,
                }),
                // Die Luft liest kein Feld-Schritt: so hält auch keiner ein altes Volumen fest.
                light: bank.group(&[written, &[Slot::AirScatter, Slot::AirTransmit]].concat(), globals),
                groups,
                min_bounce,
            });
        };

        let sky_pass = "fields/sky-luts";
        let out = |t: &wgpu::Texture| Write(0, level(t, 0), t.format());
        step(sky_pass, &luts, "cs_transmittance", vec![out(&transmittance)], &[Slot::Transmittance], [32, 8, 1], 0);
        step(sky_pass, &luts, "cs_multi", vec![out(&multi)], &[Slot::Multi], [4, 4, 1], 0);
        step(sky_pass, &luts, "cs_sky", vec![out(&sky)], &[Slot::Sky], [32, 32, 1], 0);
        step(sky_pass, &luts, "cs_table", vec![Buf(1, &table, false)], &[], [16, 1, 1], 0);
        step(
            sky_pass,
            &luts,
            "cs_globals",
            vec![Buf(1, &table, false), Buf(2, &bank.globals, false)],
            &[],
            [1, 1, 1],
            0,
        );

        step("fields/sun_h", &sun, "cs_scan", vec![out(&sun_h)], &[Slot::SunH], [1, sun_res, 1], 0);
        for m in 1..SUN_MIPS {
            let src = level(&sun_h, m - 1);
            let own = vec![Write(0, level(&sun_h, m), sun_h.format()), Read(1, &src, float)];
            step("fields/sun_h", &sun, "cs_mip", own, &[Slot::SunH], square(sun_res >> m), 0);
        }

        step("fields/horizon", &horizon_mod, "cs_horizon", vec![out(&horizon)], &[], square(SKY_RES), 0);
        let sky_slots = [Slot::IrrSkyR, Slot::IrrSkyG, Slot::IrrSkyB];
        let horizon_view = whole(&horizon);
        let mut own = vec![Read(1, &horizon_view, wgpu::TextureSampleType::Uint), Buf(2, &table, true)];
        own.extend((0..3).map(|c| Write(3 + c as u32, level(&irr_sky[c], 0), half)));
        step("fields/irr_sky", &horizon_mod, "cs_sky_light", own, &sky_slots, square(SKY_RES), 0);

        // Abstrahlung → Einsammeln, je Abpraller einmal; zuletzt noch die
        // Abstrahlung des fertigen Lichts (für Spiegelungen).
        let color = init.fields.get("color")?;
        let surface = init.fields.get("surface")?;
        let gi_slots = [Slot::IrrGiR, Slot::IrrGiG, Slot::IrrGiB];
        let bounces = 4;
        for b in 0..=bounces {
            let entry = if b == 0 { "cs_rad_first" } else { "cs_rad" };
            let mut own = vec![out(&rad)];
            own.extend([&color, &surface].iter().zip(5..).map(|(f, b)| Read(b, &f.view, float)));
            step("fields/gi", &bounce, entry, own, &[Slot::Rad], square(RAD_RES), b);
            for m in 1..rad.mip_level_count() {
                let src = level(&rad, m - 1);
                let own = vec![Write(0, level(&rad, m), half), Read(1, &src, float)];
                step("fields/gi", &bounce, "cs_rad_mip", own, &[Slot::Rad], square(RAD_RES >> m), b);
            }
            if b < bounces {
                let own = (0..3).map(|c| Write(2 + c as u32, level(&irr_gi[c], 0), half)).collect();
                step("fields/gi", &bounce, "cs_gather", own, &gi_slots, square(GI_RES), b + 1);
            }
        }

        let noise_mod = init.shaders.module(device, "fields/light/noise.wgsl")?;
        let own = vec![Volume(0, whole(&noise), noise.format())];
        step("fields/noise", &noise_mod, "cs_main", own, &[Slot::Noise], [NOISE_RES / 4; 3], 0);

        let shape_mod = init.shaders.module(device, "fields/light/cloud_shape.wgsl")?;
        let own = vec![Volume(0, whole(&cloud_shape), single)];
        step("fields/cloud-shape", &shape_mod, "cs_main", own, &[Slot::CloudShape], CLOUD_SHAPE.map(|s| s / 4), 0);

        let bank_mod = init.shaders.module(device, "fields/light/cloud_bank.wgsl")?;
        let rain = init.fields.get("sim_rain").or_else(|_| init.fields.get("heights"))?;
        let own = vec![out(&cloud_bank), Read(1, &rain.view, float)];
        step("fields/cloud-bank", &bank_mod, "cs_main", own, &[Slot::CloudBank], square(BANK_RES), 0);

        let od_mod = init.shaders.module(device, "fields/light/cloud_od.wgsl")?;
        let own = vec![Volume(0, whole(&cloud_od), single)];
        step("fields/cloud-od", &od_mod, "cs_main", own, &[Slot::CloudOd], square(CLOUD_OD[0]), 0);

        let air_mod = init.shaders.module(device, "fields/light/air.wgsl")?;
        let own = vec![Volume(0, air[0].clone(), half), Volume(1, air[1].clone(), half)];
        step("air/volume", &air_mod, "cs_main", own, &[], air_groups(init.targets.size), 0);
        let air = steps.pop().expect("gerade angelegt");

        // `sun_h` liegt im Sonnenraum (`LightUniforms::sun_map`), nicht in `rect`.
        init.fields.register("sun_h", Field::new(sun_h, rect));
        init.fields.register("rad", Field::new(rad, rect));
        let m = &init.scene.manifest.light;
        Ok(LightField {
            queue: init.queue.clone(),
            group: bank.group(&[], true),
            bank,
            rect,
            sun: Vec3::from(m.sun_direction).normalize_or(Vec3::Y),
            steps,
            dirty: STAGES.iter().map(|s| Dirty::on(s.1)).collect(),
            air,
            od_drift: Cell::new(f32::NAN),
            trees,
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &crate::targets::Targets) {
        let air = air_volumes(device, targets.size);
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.air.own = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("air/volume"),
            layout: &self.air.pipeline.get_bind_group_layout(3),
            entries: &[
                bind(0, wgpu::BindingResource::TextureView(&air[0])),
                bind(1, wgpu::BindingResource::TextureView(&air[1])),
            ],
        });
        self.air.groups = air_groups(targets.size);
        for (slot, view) in [Slot::AirScatter, Slot::AirTransmit].into_iter().zip(air) {
            self.bank.views[slot as usize] = view;
        }
        self.group = self.bank.group(&[], true);
    }

    /// Gruppe 4 für alle beleuchtenden Stufen.
    pub fn group(&self) -> &wgpu::BindGroup {
        &self.group
    }

    /// Je Bild; `height` = das Gelände ist eben neu gerechnet, `trees` wirft
    /// die Baumschatten.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        height: bool,
        trees: &crate::passes::vegetation::VegetationPass,
    ) {
        let mut u: FrameUniforms = bytemuck::Zeroable::zeroed();
        u.sun_dir = self.sun.extend(0.0);
        apply_sun(&mut u, ctx.switches);
        let radius = ctx.switches.get("sun_radius").clamp(0.05, 3.0).to_radians();
        let mut info = LightUniforms::new(u.sun_dir.truncate(), radius, self.rect);

        let bounces = ctx.switches.get("gi_bounce") as u32;
        let mut fresh = Vec::new();
        for ((name, _, reads), dirty) in STAGES.iter().zip(&self.dirty) {
            // Die Lichtung über der Insel steht, die Wolken ziehen: nachrechnen, bevor es auffällt.
            let drift = ctx.time * ctx.switches.get("cloud_wind") + ctx.switches.get("cloud_shift");
            let moved = *name == "fields/cloud-od" && (drift - self.od_drift.get()).abs() > 1.0;
            let upstream = moved || reads.iter().any(|r| fresh.contains(r) || (*r == "height" && height));
            if !dirty.check(ctx, upstream) {
                continue;
            }
            fresh.push(*name);
            if *name == "fields/cloud-od" {
                self.od_drift.set(drift);
            }
            let steps: Vec<_> = self.steps.iter().filter(|s| s.pass == *name && s.min_bounce <= bounces).collect();
            run(encoder, ctx, name, &steps);
        }
        info.cloud = (cloud_drift(self.od_drift.get())).extend(0.0).extend(0.0);
        let [w, h] = ctx.targets.size;
        let cam = ctx.camera;
        let fit = self.trees.fit(cam.world_from_camera, cam.fov_y, w as f32 / h as f32, u.sun_dir.truncate());
        info.tree_map = fit.view_proj;
        let texel = 2.0 * fit.half / self.trees.view.texture().width() as f32;
        info.tree_info = Vec4::new(
            texel,
            tree_shadow::depth_range(),
            (ctx.switches.on("tree_shadow") && ctx.switches.on("vegetation")) as u32 as f32,
            0.0,
        );
        self.queue.write_buffer(&self.bank.info, 0, bytemuck::bytes_of(&info));
        self.trees.draw(encoder, ctx, trees, &fit);
        if ctx.switches.on("air_ap") {
            run(encoder, ctx, self.air.pass, &[&self.air]);
        }
    }
}

/// Zugrichtung wie `cloud_drift` in `common/clouds.wgsl`.
fn cloud_drift(way: f32) -> Vec2 {
    Vec2::new(1.0, 0.22) * way
}

fn run(encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, name: &'static str, steps: &[&Step]) {
    if steps.is_empty() {
        return;
    }
    let mut pass = ctx.compute(encoder, name);
    for s in steps {
        pass.set_pipeline(&s.pipeline);
        pass.set_bind_group(3, &s.own, &[]);
        pass.set_bind_group(4, &s.light, &[]);
        pass.dispatch_workgroups(s.groups[0], s.groups[1], s.groups[2]);
    }
}

/// Arbeitsgruppen des Luft-Volumens zu einer Bildgröße.
fn air_groups(image: [u32; 2]) -> [u32; 3] {
    let [w, h] = image.map(|s| s.div_ceil(AIR_TILE).div_ceil(8));
    [w, h, 1]
}

/// Arbeitsgruppen für ein Quadrat bei 8×8 Texeln je Gruppe.
fn square(res: u32) -> [u32; 3] {
    [res.div_ceil(8), res.div_ceil(8), 1]
}

fn level(t: &wgpu::Texture, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Das Quadrat des Sonnenraums enthält jede Ecke des Felds, und die
    /// Klammer steigt mit der Lage auf der Scheibe.
    #[test]
    fn sun_map_covers_the_field() {
        let rect = [-56.0, -56.0, 1.0 / 112.0, 112.0];
        for az in [0.0f32, 33.0, 90.0, 211.0, 310.0] {
            let (a, el) = (az.to_radians(), 26f32.to_radians());
            let sun = Vec3::new(el.cos() * a.sin(), el.sin(), el.cos() * a.cos());
            let u = LightUniforms::new(sun, 0.005, rect);
            for c in [[-56.0, -56.0], [56.0, -56.0], [-56.0, 56.0], [56.0, 56.0]] {
                let rel = Vec2::new(c[0] - u.sun_map.x, c[1] - u.sun_map.y);
                for axis in [Vec2::new(u.sun_axes.x, u.sun_axes.y), Vec2::new(u.sun_axes.z, u.sun_axes.w)] {
                    assert!((rel.dot(axis) * u.sun_map.z).abs() <= 0.5001, "Azimut {az}");
                }
            }
            // Zeilen laufen von der Sonne weg.
            assert!(Vec2::new(u.sun_axes.x, u.sun_axes.y).dot(Vec2::new(sun.x, sun.z)) < 0.0);
            assert!(u.sun_tan.x < u.sun_tan.y && u.sun_tan.z < u.sun_tan.w);
        }
    }
}
