//! Relief: Felsform, Normale, Verdeckung und Material des Geländes, gebacken in
//! Weltfelder statt je Bildpunkt gerechnet (`shaders/fields/relief/bake.wgsl`).
//!
//! - Stufe 0 deckt die ganze Welt (`relief_res`², rund 5,5 m je Texel) mit Mips,
//!   gerechnet bei neuem Stand.
//! - Darüber `LEVELS` Fenster um die Kamera, jede Stufe doppelt so fein
//!   (`clip.rs`). Bewegt sich die Kamera, werden nur die neuen Streifen gebacken,
//!   höchstens `relief_budget` ms GPU je Bild (`Effort`); was fehlt, zeichnet die gröbere
//!   Stufe. Ein frischer Stand rechnet ohne Deckel (Standbilder sind vollständig).
//! - `surface_top` (R32F, Mips = Mittel): höchste Fläche über jedem Ort NACH der
//!   Fels-Verschiebung, dasselbe Raster wie `height`. DAS Feld für Schattenwerfer.
//!
//! Gelesen wird über `shaders/passes/terrain/relief.wgsl` (`Relief::read_layout`).

mod clip;
mod clouds;
mod fracture;
mod scans;

use crate::memory::Tracked;
use crate::programs::Reused;
use std::cell::{Cell, RefCell};

use wgpu::TextureFormat as F;

use crate::fields::{Dirty, Field, world_rect};
use crate::frame::{self, FLOAT, FrameCtx, PassInit, array_entry, sampler_entry, storage_entry, tex_entry, texture_2d};
use crate::switches::Switch;
pub(crate) use clip::{Rect, gather};

use clip::Window;

pub const SWITCHES: &[Switch] = &[
    Switch {
        name: "surface_rock",
        default: 1.0,
        doc: "Fels: Verschiebung im Raum (Bänke, Klüfte, Bruchflächen), Stärke",
    },
    Switch {
        name: "surface_ledges",
        default: 1.0,
        doc: "Wände in der mittleren Skala: Schichtstufen mit Schattenfuge, abgesetzte Pfeiler, dunkler Rinnengrund",
    },
    Switch {
        name: "surface_breach",
        default: 1.0,
        doc: "Rinnen durchbrechen die Schichtstufen: Kerbe, darunter Schuttfächer; Bänke versetzt und auskeilend",
    },
    Switch { name: "surface_material", default: 1.0, doc: "Material aus den Feldern (0 = Makrofarbe des Exports)" },
    Switch { name: "surface_micro", default: 1.0, doc: "Mikrostruktur aus Scans und Rauschen (gebacken)" },
    Switch {
        name: "surface_top",
        default: 1.0,
        doc: "Schattenwerfer und Horizont nach der Fels-Verschiebung (0 = `height`)",
    },
    Switch {
        name: "aue_ground",
        default: 1.0,
        doc: "Boden der Aue: Kies auf jungen Wällen, Auelehm in Senken, Torf in Altarmen, nach Alter",
    },
    Switch {
        name: "surface_raise",
        default: 1.0,
        doc: "Nach einem Strich backt das Relief dort sofort den Fels des neuen Bodens (0 = erst mit dem nächsten Stand)",
    },
    Switch { name: "relief_res", default: 2048.0, doc: "Fensterkante der Relief-Stufen in Texeln, gilt ab Start" },
    Switch { name: "relief_levels", default: 4.0, doc: "Relief-Stufen um die Kamera über der Weltstufe (0…4)" },
    Switch {
        name: "relief_budget",
        default: 4.0,
        doc: "GPU-Zeit je Bild für neues Relief bei Kamerafahrt (ms, geschätzt)",
    },
];

/// Schalter, die das Gebackene ändern (`surface_debug` malt teils beim Backen).
const DEPENDS: &[&str] = &[
    "surface_rock",
    "surface_ledges",
    "surface_breach",
    "surface_crag",
    "surface_loose",
    "surface_material",
    "surface_micro",
    "surface_debug",
    "surface_top",
    "aue_ground",
];
/// Dazu für die gebackene Verdeckung: mit der Sonne ändert sie sich, die Form nicht.
const SHADE_DEPENDS: &[&str] = &["sun_elevation", "sun_azimuth"];

/// Fenster-Stufen über der Weltstufe, höchstens (`Clips`).
const LEVELS: usize = 4;
/// So viele Bilder nach der Bestellung kommen neue Stufen dazu. Fest, damit eine Bildfolge nicht von der Uhr abhängt.
const GROW_FRAMES: u32 = 3;
/// So viele Bilder nach einem vollen Speicher der nächste Versuch: Nach dem Übergang ist der Vorgänger weg und wieder
/// Platz.
const FULL_FRAMES: u32 = 300;
/// Gewünschte Texel je Bildpunkt, bis zu der eine Stufe gebraucht wird.
const TEXEL_PER_PIXEL: f32 = 0.9;
/// GPU-Zeit je Mio. Texel (Form und Schattierung) für flaches Land und Fels. Auf dem M4 Max allein
/// gemessen 2,3 und 3,7 (`relief_cost_by_ground`), hier mit einem Drittel Reserve für volle Bilder.
const MS_PER_MILLION: [f32; 2] = [3.0, 5.0];
const PASS: &str = "fields/relief";
/// Bildweite von `surface_top`, wie `height`.
const TOP_FORMAT: F = F::R32Float;

/// Felder, die das Material liest, in Bindungs-Reihenfolge (fields/relief/fields.wgsl).
const FIELDS: &[&str] = &[
    "color",
    "surface",
    "cover",
    "sim_lithBed",
    "sim_lithProvince",
    "sim_barAge",
    "terrain_maps",
    "sim_rain",
    "sim_veg",
    "forest",
    "sim_ice",
    "delta",
];

/// Formate der vier gelesenen Texturen: Versatz, Licht, Albedo, Gewichte.
const READ: [F; 4] = [F::Rgba16Float, F::Rgba8Snorm, F::Rgba8Unorm, F::Rgba8Unorm];

/// Spiegel von `ReliefInfo` in passes/terrain/relief.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Info {
    grid: [f32; 4],
    rect: [[f32; 4]; 8],
    hole: [[f32; 4]; 8],
}

/// Kein Loch: von überall weit weg.
const NO_HOLE: [f32; 4] = [1e9, 1e9, -1e9, -1e9];

/// Spiegel von `Params` in fields/relief/bake.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    base: [i32; 2],
    size: [u32; 2],
    texel: f32,
    n: i32,
    level: i32,
    side: i32,
    raised: u32,
    pad: [u32; 3],
}

/// Plätze im Parameter-Puffer (je Rechteck einer) und ihr Abstand.
const SLOTS: u64 = 512;
/// So weit (Welt) fragt ein Texel nach dem Boden, den ein Strich verschoben hat: der Schuttsaum
/// (`rock_apron`) am weitesten. Wer weiter liest, nimmt `state_grad` (fields.wgsl).
const STROKE_REACH: f32 = 0.60;
const STRIDE: u64 = 256;

struct MipStep {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    size: u32,
}

pub struct Relief {
    queue: wgpu::Queue,
    /// Fensterkante in Texeln, Texel der Stufe 0 (Welt), Ecke und Kante der Welt.
    n: i32,
    texel: f32,
    rect: [f32; 4],
    form: wgpu::ComputePipeline,
    shade: wgpu::ComputePipeline,
    baking: Baking,
    clips: RefCell<Clips>,
    growing: RefCell<Option<Growing>>,
    /// Für mehr Stufen reichte der Grafikspeicher nicht: so viele Bilder bis zum nächsten Versuch.
    full: Cell<u32>,
    /// `clips` sind andere, seit das Gelände zuletzt danach fragte.
    grown: Cell<bool>,
    info: wgpu::Buffer,
    mips: Vec<MipStep>,
    top: Top,
    boulders: Boulders,
    pub read_layout: Vec<wgpu::BindGroupLayoutEntry>,
    province: Field,
    bed: Field,
    /// Abfluss, Schutt, Abtrag der Synthese: wo eine Rinne die Bank durchbricht.
    maps: Field,
    fracture: wgpu::TextureView,
    /// Sim-Höhen (Welt-Y) für den Abstand der Kamera zum Boden.
    ground: Vec<f32>,
    cells: usize,
    effort: Effort,
    /// `advance` lässt die Fenster aus, s. `Renderer::windows_later`.
    pub windows_later: Cell<bool>,
    /// Den Fenstern um die Kamera fehlt noch etwas.
    behind: Cell<bool>,
    windows: RefCell<[Window; LEVELS + 1]>,
    raised: Raised,
    dirty: Dirty,
    shade_dirty: Dirty,
    ahead: Cell<Ahead>,
}

/// Texturen der Fenster, eine Schicht je Stufe. Eine Stufe belegt 80 MiB, deshalb gibt es nur so viele, wie die Kamera
/// verlangt hat: aus der Ferne eine, dicht am Boden alle.
struct Clips {
    layers: usize,
    textures: [wgpu::Texture; 4],
    views: Vec<wgpu::TextureView>,
    /// Je Stufe (0 = Welt): Bindungen von `cs_form` und `cs_shade`.
    groups: Vec<[wgpu::BindGroup; 2]>,
}

/// Neue Texturen für mehr Stufen. Sie entstehen auf einem eigenen Faden: Hunderte MiB anzulegen hielte ein Bild auf.
struct Growing {
    /// Welche der vier.
    kinds: Vec<usize>,
    frames: u32,
    /// `None`: Der Grafikspeicher reicht nicht.
    textures: std::thread::JoinHandle<Option<Vec<wgpu::Texture>>>,
}

fn clip_texture(device: &wgpu::Device, n: u32, layers: usize, kind: usize) -> wgpu::Texture {
    // Ganz ohne Schichten geht es nicht.
    let (size, layers) = if layers == 0 { (1, 1) } else { (n, layers as u32) };
    texture(device, "relief clip", size, layers, 1, READ[kind])
}

/// So viele Stufen fasst `t`.
fn layers(t: &wgpu::Texture) -> usize {
    if t.width() == 1 { 0 } else { t.depth_or_array_layers() as usize }
}

/// Was `bake.wgsl` auf jeder Stufe bindet.
struct Baking {
    device: wgpu::Device,
    /// Für `cs_form` und `cs_shade`.
    layouts: [wgpu::BindGroupLayout; 2],
    /// Sim-Felder in der Reihenfolge von `FIELDS`.
    fields: Vec<Field>,
    scans: [wgpu::TextureView; 2],
    means: wgpu::Buffer,
    sampler: wgpu::Sampler,
    clouds: wgpu::TextureView,
    raised: Field,
    params: wgpu::Buffer,
    /// Weltstufe: Versatz, Licht, Albedo, Gewichte.
    whole: [wgpu::Texture; 4],
    /// Die Weltstufe hat keine gröbere.
    empty: wgpu::TextureView,
}

impl Baking {
    /// Gemeinsam für alle Schritte in Gruppe 3.
    fn shared(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        let mut shared: Vec<_> = self.fields.iter().enumerate().map(|(k, f)| f.entry(k as u32)).collect();
        shared.extend([
            view_entry(20, &self.scans[0]),
            view_entry(21, &self.scans[1]),
            wgpu::BindGroupEntry { binding: 22, resource: self.means.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 23, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            view_entry(24, &self.clouds),
            self.raised.entry(25),
            wgpu::BindGroupEntry {
                binding: 30,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.params,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
                }),
            },
        ]);
        shared
    }

    fn clips(&self, textures: [wgpu::Texture; 4]) -> Clips {
        let layers = textures.iter().map(layers).min().expect("vier Texturen");
        let at = |k: usize, level: usize| {
            if level == 0 { slice(&self.whole[k], 0, 0) } else { slice(&textures[k], level as u32 - 1, 0) }
        };
        let groups = (0..=layers).map(|level| {
            let group = |label, layout, extra: &[(u32, &wgpu::TextureView)]| {
                let mut entries = self.shared();
                entries.extend(extra.iter().map(|(b, v)| view_entry(*b, v)));
                let desc = wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries };
                self.device.create_bind_group(&desc)
            };
            let [disp, light, albedo, weights] = [0, 1, 2, 3].map(|k| at(k, level));
            let parent = |k| if level == 0 { self.empty.clone() } else { at(k, level - 1) };
            let shade = [(33, &disp), (35, &parent(1)), (36, &parent(3)), (37, &light), (38, &albedo), (39, &weights)];
            [
                group("relief form", &self.layouts[0], &[(31, &disp), (32, &albedo)]),
                group("relief shade", &self.layouts[1], &shade),
            ]
        });
        let groups = groups.collect();
        let array =
            wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() };
        let views = (self.whole.iter().map(|t| t.create_view(&Default::default())))
            .chain(textures.iter().map(|t| t.create_view(&array)))
            .collect();
        Clips { layers, textures, views, groups }
    }
}

/// Platz für Blöcke (32 Byte je Stück) und Raster der Kandidaten je Größenklasse
/// (Gegenstück `CELLS` in boulders.wgsl).
const MAX_BOULDERS: u64 = 1 << 20;
const BOULDER_CELLS: [(&str, f32); 5] = [
    ("cs_place_huge", 0.70),
    ("cs_place_large", 0.30),
    ("cs_place_medium", 0.13),
    ("cs_place_small", 0.060),
    ("cs_place_piles", 0.42),
];

/// Was `Relief::advance` als Nächstes tut.
#[derive(Clone, Copy, PartialEq)]
enum Ahead {
    Start,
    Bake,
    Top,
    Boulders,
}

/// Gelände eines Stands, wie `passes/terrain` es liest: Fenster samt ihrer Lage, Weltstufe,
/// Höhe, Gestein, Karten. Hält nur Griffe; der nächste Stand gleitet daraus hervor.
pub struct Drawn {
    info: wgpu::Buffer,
    views: Vec<wgpu::TextureView>,
    fields: [wgpu::TextureView; 4],
    size: [u32; 2],
}

impl Drawn {
    /// Bindungen 17–29 in passes/terrain/relief.wgsl.
    pub fn layout() -> Vec<wgpu::BindGroupLayoutEntry> {
        let mut e = vec![uniform_entry(17, false)];
        e.extend((18..22).map(|b| tex_entry(b, FLOAT)));
        e.extend((22..26).map(array_entry));
        e.extend((26..30).map(|b| tex_entry(b, FLOAT)));
        e
    }

    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        let mut e = vec![wgpu::BindGroupEntry { binding: 17, resource: self.info.as_entire_binding() }];
        e.extend(self.views.iter().chain(&self.fields).zip(18..).map(|(v, b)| view_entry(b, v)));
        e
    }

    /// Gleiche Auflösung: nur dann treffen dieselben Stufen dieselbe Texelgröße.
    pub fn matches(&self, other: &Drawn) -> bool {
        self.size == other.size
    }
}

/// Was Striche am Relief überholt haben (`Relief::raise`).
#[derive(Default)]
struct Raised {
    /// Alle Zellen mit Strichen, die dem Stand fehlen.
    all: RefCell<Vec<Rect>>,
    /// Das Gebiet in Arbeit (Zellen), und was weit davon weg liegt. Dort steht noch das Relief vor
    /// dem Strich, auch in den Fenstern: Es ist nach wenigen Bildern dran.
    area: Cell<Rect>,
    waiting: RefCell<Vec<Rect>>,
    /// Je Stufe, was vom Gebiet noch den Boden vor dem Strich zeigt (Texel der Stufe). Die Weltstufe
    /// zeichnet auch das, die Fenster darüber lassen es aus.
    stale: Cell<[Rect; LEVELS + 1]>,
    /// Angesparte GPU-Zeit (ms) für die Weltstufe: Sie backt das ganze Gebiet auf einmal.
    saved: Cell<f32>,
}

/// Schätzt, was ein Rechteck des Reliefs kostet: Fels rechnet Bänke, Klüfte und Platten, Land
/// kaum etwas. Summentafel über die Felsnähe der Sim-Zellen, eine Abfrage kostet nichts.
struct Effort {
    sums: Vec<u32>,
    n: usize,
}

impl Effort {
    /// `heights`: Welt-Y, n×n.
    fn new(heights: &[f32], n: usize, cell: f32) -> Effort {
        let mut sums = vec![0u32; (n + 1) * (n + 1)];
        for j in 0..n {
            let mut row = 0;
            for i in 0..n {
                let at = |i: usize, j: usize| heights[j.min(n - 1) * n + i.min(n - 1)];
                let slope = (at(i + 1, j) - at(i.saturating_sub(1), j))
                    .hypot(at(i, j + 1) - at(i, j.saturating_sub(1)))
                    / (2.0 * cell);
                row += (255.0 * ((slope - 0.3) / 0.5).clamp(0.0, 1.0)) as u32;
                sums[(j + 1) * (n + 1) + i + 1] = sums[j * (n + 1) + i + 1] + row;
            }
        }
        Effort { sums, n }
    }

    /// Anteil Fels in `r`, einem Rechteck auf dem Gitter mit `side` Texeln je Weltkante.
    fn rock(&self, r: &Rect, side: i32) -> f32 {
        let cell = |v: i32, up: i64| ((v as i64 * self.n as i64 + up) / side as i64).clamp(0, self.n as i64) as usize;
        let lo = r.min.map(|v| cell(v, 0));
        let hi = [0, 1].map(|a| cell(r.max[a], side as i64 - 1).max(lo[a] + 1).min(self.n));
        let at = |x: usize, z: usize| self.sums[z * (self.n + 1) + x] as i64;
        let sum = at(hi[0], hi[1]) - at(lo[0], hi[1]) - at(hi[0], lo[1]) + at(lo[0], lo[1]);
        let cells = (hi[0] - lo[0]) * (hi[1] - lo[1]);
        sum as f32 / (255 * cells.max(1)) as f32
    }

    /// GPU-Zeit (ms).
    fn ms(&self, r: &Rect, side: i32) -> f32 {
        let [land, rock] = MS_PER_MILLION;
        r.area() as f32 * 1e-6 * (land + (rock - land) * self.rock(r, side))
    }
}

/// Setzt die Blöcke der ganzen Welt, einmal je neuem Stand.
struct Boulders {
    instances: wgpu::Buffer,
    /// Dieselben, wie sie im vorigen Stand lagen.
    was: wgpu::Buffer,
    counter: wgpu::Buffer,
    /// Je Kandidat sein Platz in `instances`, für den nächsten Stand.
    slots: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Dasselbe mit den Blöcken des Vorgängers, einmal: danach sind dessen Puffer frei.
    after: Cell<Option<wgpu::BindGroup>>,
    /// Pipeline und Arbeitsgruppen je Kante.
    steps: Vec<(wgpu::ComputePipeline, u32)>,
}

/// Blöcke des gezeigten Stands (`Carry`): Was der nächste wieder setzt, bleibt stehen.
#[derive(Clone)]
pub struct BoulderCarry {
    instances: wgpu::Buffer,
    slots: wgpu::Buffer,
}

/// `surface_top`: Zeichnen von oben, dann Mips.
struct Top {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    indices: wgpu::Buffer,
    index_count: u32,
    tiles: u32,
    target: wgpu::TextureView,
    device: wgpu::Device,
    mips: Vec<MipStep>,
}

/// Nie geteilt, s. `Renderer::advance`.
fn texture(device: &wgpu::Device, label: &str, size: u32, layers: u32, mips: u32, format: F) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    device.texture_own(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST // Fenster ziehen in mehr Schichten um
            // Zum Nullen, s. synth.rs; Snorm kann kein Bildziel sein.
            | if format == F::Rgba8Snorm { U::empty() } else { U::RENDER_ATTACHMENT },
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn slice(t: &wgpu::Texture, layer: u32, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_array_layer: layer,
        array_layer_count: Some(1),
        base_mip_level: mip,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) }
}

fn uniform_entry(binding: u32, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: frame::ALL,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Relief {
    pub fn new(init: &PassInit) -> anyhow::Result<Relief> {
        let device = init.device;
        let world = &init.scene.manifest.world;
        let rect = world_rect(world);
        let n = (init.switches.get("relief_res").clamp(256.0, 4096.0) as u32).next_power_of_two();

        // Weltstufe mit Mips, darüber die Fenster als Schichten.
        let mips = n.ilog2() + 1;
        let whole = READ.map(|f| texture(device, "relief world", n, 1, mips, f));

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("relief repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let scans = scans::Scans::new(init)?;
        let means = device.buffer_with(&wgpu::util::BufferInitDescriptor {
            label: Some("scan means"),
            contents: bytemuck::cast_slice(&scans.means),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let clouds = clouds::texture(device, init.queue);
        let params =
            device.buffer("relief params", SLOTS * STRIDE, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);

        // Gemeinsam: Sim-Felder, Scans, Parameter.
        let fields = FIELDS.iter().map(|n| init.fields.get(n)).collect::<anyhow::Result<Vec<_>>>()?;
        let mut shared_layout: Vec<_> = fields.iter().enumerate().map(|(k, f)| f.layout_entry(k as u32)).collect();
        shared_layout.extend([
            array_entry(20),
            array_entry(21),
            uniform_entry(22, false),
            sampler_entry(23),
            tex_entry(24, FLOAT),
            tex_entry(25, FLOAT),
            uniform_entry(30, true),
        ]);

        let module = init.shaders.module(device, "fields/relief/bake.wgsl")?;
        let layout = |label, extra: &[wgpu::BindGroupLayoutEntry]| {
            let entries = [&shared_layout[..], extra].concat();
            device.group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &entries })
        };
        let form_layout = layout("relief form", &[storage_entry(31, F::Rgba16Float), storage_entry(32, F::Rgba8Unorm)]);
        // Die Bankwerte der Form warten im Platz der Albedo, bis die Schattierung sie liest und
        // überschreibt: gelesen wird dort erst, was schattiert ist (`Window`).
        let mut waiting = storage_entry(38, F::Rgba8Unorm);
        if let wgpu::BindingType::StorageTexture { access, .. } = &mut waiting.ty {
            *access = wgpu::StorageTextureAccess::ReadWrite;
        }
        let shade_layout = layout(
            "relief shade",
            &[
                tex_entry(33, FLOAT),
                tex_entry(35, FLOAT),
                tex_entry(36, FLOAT),
                storage_entry(37, F::Rgba8Snorm),
                waiting,
                storage_entry(39, F::Rgba8Unorm),
            ],
        );
        let pipeline = |layout: &wgpu::BindGroupLayout, entry| {
            frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(layout)), entry)
        };
        let (form, shade) = (pipeline(&form_layout, "cs_form"), pipeline(&shade_layout, "cs_shade"));
        let baking = Baking {
            device: device.clone(),
            layouts: [form_layout, shade_layout],
            fields,
            scans: [scans.albedo, scans.normal],
            means,
            sampler,
            clouds,
            raised: init.fields.get("raised")?,
            params,
            whole,
            empty: slice(&texture(device, "relief empty", 1, 1, 1, F::Rgba8Unorm), 0, 0),
        };
        // Beim Bau weiß niemand, wo die Kamera steht, wenn die Fenster gebacken werden.
        let clips = baking.clips(std::array::from_fn(|kind| clip_texture(device, n, 0, kind)));
        let whole = &baking.whole;

        let boulders = {
            use wgpu::BufferUsages as U;
            let instances = device.buffer("boulders", MAX_BOULDERS * 32, U::STORAGE);
            let was = device.buffer("boulders was", MAX_BOULDERS * 32, U::STORAGE);
            let counter = device.buffer("boulder counter", 32, U::STORAGE | U::INDIRECT | U::COPY_SRC);
            let candidates: u64 = BOULDER_CELLS.iter().map(|(_, cell)| ((rect[3] / cell).ceil() as u64).pow(2)).sum();
            let slots = device.buffer("boulder slots", candidates * 4, U::STORAGE | U::COPY_DST);
            let none = device.buffer("boulder none", 32, U::STORAGE);
            let storage = |binding, read_only| {
                frame::buffer_entry(
                    binding,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only },
                )
            };
            let layout = layout(
                "boulders",
                &[
                    tex_entry(33, FLOAT),
                    storage(40, false),
                    storage(41, false),
                    storage(42, false),
                    storage(43, true),
                    storage(44, true),
                    tex_entry(45, FLOAT),
                    storage(46, false),
                ],
            );
            let disp = whole[0].create_view(&Default::default());
            let group = |old_slots: &wgpu::Buffer, old: &wgpu::Buffer, height: &wgpu::TextureView| {
                let mut entries = baking.shared();
                entries.extend([view_entry(33, &disp), view_entry(45, height)]);
                entries.push(wgpu::BindGroupEntry { binding: 46, resource: was.as_entire_binding() });
                entries.extend(
                    [&instances, &counter, &slots, old_slots, old]
                        .into_iter()
                        .zip(40..)
                        .map(|(b, binding)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }),
                );
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("boulders"),
                    layout: &layout,
                    entries: &entries,
                })
            };
            let after = init.carry.and_then(|c| c.boulders.as_ref().zip(c.ground.as_ref()));
            let after = after.map(|(b, ground)| group(&b.slots, &b.instances, ground.height()));
            let group = group(&none, &none, &baking.empty);
            let module = init.shaders.module(device, "fields/relief/boulders.wgsl")?;
            let pipeline_layout = init.layouts.world(device, Some(&layout));
            let step = |entry, groups| (frame::compute_pipeline(device, &module, &pipeline_layout, entry), groups);
            let mut steps = vec![step("cs_clear", 1)];
            steps.extend(BOULDER_CELLS.map(|(entry, cell)| step(entry, ((rect[3] / cell).ceil() as u32).div_ceil(8))));
            steps.push(step("cs_finish", 1));
            Boulders { instances, was, counter, slots, group, after: Cell::new(after), steps }
        };

        // Mittlere Albedo der Fläche (√-kodiert, Mips): die Quelle für den Abpraller.
        init.fields.register("relief_albedo", Field::new(whole[2].clone(), rect));
        // R Fels, G lose Steine, B nass: für den Bewuchs (Vertrag: README § Oberfläche).
        init.fields.register("relief_weights", Field::new(whole[3].clone(), rect));
        let mut read_layout = vec![uniform_entry(0, false)];
        read_layout.extend((1..5).map(|b| tex_entry(b, FLOAT)));
        read_layout.extend((5..9).map(array_entry));
        read_layout.extend([sampler_entry(9), array_entry(10), array_entry(11), uniform_entry(12, false)]);
        let province = init.fields.get("sim_lithProvince")?;
        let bed = init.fields.get("sim_lithBed")?;
        let maps = init.fields.get("terrain_maps")?;
        read_layout.extend([
            province.layout_entry(13),
            bed.layout_entry(14),
            fracture::layout_entry(15),
            maps.layout_entry(16),
        ]);
        let fracture = fracture::texture(device, init.queue);

        let ground: Vec<f32> =
            init.scene.buffer("heights")?.f32s()?.into_iter().map(|h| h * world.height_scale).collect();
        Ok(Relief {
            queue: init.queue.clone(),
            n: n as i32,
            texel: rect[3] / n as f32,
            rect,
            form,
            shade,
            info: device.buffer(
                "relief info",
                std::mem::size_of::<Info>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            mips: mip_steps(init, whole)?,
            top: Top::new(init, &slice(&whole[0], 0, 0), n)?,
            boulders,
            read_layout,
            baking,
            clips: clips.into(),
            growing: RefCell::default(),
            full: Cell::new(0),
            grown: Cell::new(false),
            province,
            bed,
            maps,
            fracture,
            effort: Effort::new(&ground, world.n, world.cell),
            windows_later: Cell::new(false),
            behind: Cell::new(false),
            ground,
            cells: world.n,
            windows: Default::default(),
            raised: Raised::default(),
            dirty: Dirty::on(DEPENDS),
            shade_dirty: Dirty::on(SHADE_DEPENDS),
            ahead: Cell::new(Ahead::Start),
        })
    }

    /// Einträge zum Lesen, passend zu `read_layout` (Bindungen 0–16); `own`: `drawn` dieses Stands.
    pub fn read_entries<'a>(&'a self, own: &'a Drawn) -> Vec<wgpu::BindGroupEntry<'a>> {
        let b = &self.baking;
        let mut e = vec![wgpu::BindGroupEntry { binding: 0, resource: own.info.as_entire_binding() }];
        e.extend(own.views.iter().zip(1..).map(|(v, b)| view_entry(b, v)));
        e.push(wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::Sampler(&b.sampler) });
        e.extend(b.scans.iter().zip(10..).map(|(v, b)| view_entry(b, v)));
        e.push(wgpu::BindGroupEntry { binding: 12, resource: b.means.as_entire_binding() });
        e.extend([self.province.entry(13), self.bed.entry(14), view_entry(15, &self.fracture), self.maps.entry(16)]);
        e
    }

    /// Gibt es seit der letzten Frage andere Fenster-Texturen? Dann gilt ein neues `drawn`.
    pub fn grown(&self) -> bool {
        self.grown.take()
    }

    /// Griffe auf alles, woraus das Gelände dieses Stands gezeichnet wird; `height`: das Feld.
    pub fn drawn(&self, height: &Field) -> Drawn {
        Drawn {
            info: self.info.clone(),
            views: self.clips.borrow().views.clone(),
            fields: [height, &self.province, &self.bed, &self.maps].map(|f| f.view.clone()),
            size: [self.n as u32, height.texture.width()],
        }
    }

    /// Bruch-Würfel und umlaufender Sampler ab Bindung `first` (common/fracture.wgsl).
    pub fn fracture_entries(&self, first: u32) -> Vec<(wgpu::BindGroupLayoutEntry, wgpu::BindingResource<'_>)> {
        vec![
            (fracture::layout_entry(first), wgpu::BindingResource::TextureView(&self.fracture)),
            (sampler_entry(first + 1), wgpu::BindingResource::Sampler(&self.baking.sampler)),
        ]
    }

    /// Laufen die Fenster der Kamera noch nach?
    pub fn behind(&self) -> bool {
        self.behind.get()
    }

    /// Gesetzte Blöcke, ihre Lage im vorigen Stand und ihr Zähler (s. fields/relief/boulders.wgsl).
    pub fn boulders(&self) -> [&wgpu::Buffer; 3] {
        [&self.boulders.instances, &self.boulders.was, &self.boulders.counter]
    }

    pub fn carry(&self) -> BoulderCarry {
        BoulderCarry { instances: self.boulders.instances.clone(), slots: self.boulders.slots.clone() }
    }

    /// Kleinster Abstand der Kamera zum Gelände, aus den Sim-Zellen der Umgebung.
    fn ground_distance(&self, eye: glam::Vec3) -> f32 {
        let cell = self.rect[3] / self.cells as f32;
        let c = [(eye.x - self.rect[0]) / cell, (eye.z - self.rect[1]) / cell].map(|v| v as i32);
        let side = self.cells as i32;
        let mut best = f32::MAX;
        for j in -24..=24 {
            for i in -24..=24 {
                let (x, z) = ((c[0] + i).clamp(0, side - 1), (c[1] + j).clamp(0, side - 1));
                let p = glam::Vec3::new(
                    self.rect[0] + (x as f32 + 0.5) * cell,
                    self.ground[(z * side + x) as usize],
                    self.rect[1] + (z as f32 + 0.5) * cell,
                );
                best = best.min(p.distance(eye));
            }
        }
        (best - cell).max(0.2)
    }

    /// Ein Strich hat den Boden in diesen Sim-Zellen (x, z) verschoben, `raised` kennt ihn schon:
    /// `record` backt dort den Fels, der auf dem jetzigen Boden ansteht, so wie ihn auch der nächste
    /// Weltstand zeigt. Erst die Weltstufe, dann nach und nach die Fenster um die Kamera.
    pub(crate) fn raise(&self, cells: Rect) {
        gather(&mut self.raised.all.borrow_mut(), cells);
        let area = self.raised.area.get();
        if area.is_empty() || area.near(&cells) {
            self.begin(&cells);
        } else {
            gather(&mut self.raised.waiting.borrow_mut(), cells);
        }
    }

    /// Nimmt Zellen in das Gebiet auf, das `rework` gerade nacharbeitet.
    fn begin(&self, cells: &Rect) {
        let area = self.raised.area.get();
        if area.is_empty() {
            // Angespart wird je Gebiet, was vom vorigen übrig ist, verfällt.
            self.raised.saved.set(0.0);
        }
        self.raised.area.set(area.union(cells));
        let mut stale = self.raised.stale.get();
        for (level, stale) in stale.iter_mut().enumerate() {
            *stale = stale.union(&self.texels(cells, level));
        }
        self.raised.stale.set(stale);
    }

    /// Sim-Zellen als Texel der Stufe, samt dem Umkreis, in dem Fels nach der Form seiner Nachbarn und
    /// die Verdeckung nach ihrer Höhe fragt.
    fn texels(&self, cells: &Rect, level: usize) -> Rect {
        let side = (self.n as i64) << level;
        let n = self.cells as i64;
        let r = Rect::new(
            cells.min.map(|v| (v as i64 * side / n) as i32),
            cells.max.map(|v| (v as i64 * side).div_euclid(n) as i32 + 1),
        );
        let rim = ((STROKE_REACH / self.texel).ceil() as i32).max(clip::BORDER) + 1;
        r.grown(rim << level).intersect(&Rect::new([0, 0], [side as i32; 2]))
    }

    /// Was ein Strich überholt hat, von grob nach fein, soweit `budget` (ms) reicht: Stufe, Form und
    /// Schattierung. Eine Stufe baut auf der gröberen auf, deshalb endet es bei der ersten, die nicht
    /// fertig wird.
    fn rework(&self, windows: &[Window; LEVELS + 1], budget: &mut f32) -> Vec<(usize, Rect, Rect)> {
        if self.raised.area.get().is_empty() {
            let Some(next) = self.raised.waiting.borrow_mut().pop() else { return Vec::new() };
            self.begin(&next);
        }
        let mut stale = self.raised.stale.get();
        let mut jobs = Vec::new();
        for (level, window) in windows.iter().enumerate() {
            let open = stale[level].intersect(&window.shade);
            let ms = |r: &Rect| r.area() as f32 * 1e-6 * MS_PER_MILLION[1];
            let mut rows = open.size()[1];
            if level == 0 && !open.is_empty() {
                // Ganz oder gar nicht: Es gibt nichts Gröberes, das eine Lücke deckte.
                let saved = self.raised.saved.get() + *budget;
                let enough = saved >= ms(&open);
                self.raised.saved.set(if enough { 0.0 } else { saved });
                if !enough {
                    break;
                }
            } else if ms(&open) > *budget {
                if *budget <= 0.0 {
                    break;
                }
                // Von oben nach unten: Was bleibt, ist wieder ein Rechteck. Ein schmalster Streifen darf
                // das Budget überziehen, sonst käme ein knappes nie voran.
                rows = ((*budget / ms(&open) * rows as f32) as i32 / 8 * 8).max(clip::LEAST);
            }
            let (form, part) = window.slice(&open, rows);
            if !part.is_empty() {
                *budget -= ms(&part);
                jobs.push((level, form, part));
            }
            if part != open {
                stale[level].min[1] = part.max[1];
                break;
            }
            stale[level] = Rect::default();
        }
        self.raised.stale.set(stale);
        if stale.iter().all(Rect::is_empty) {
            self.raised.area.take();
        }
        jobs
    }

    /// Nach `height`, vor allen Lesern. `upstream`: Gelände neu. Liefert, ob
    /// `surface_top` neu ist.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, upstream: bool) -> bool {
        // Nur eine andere Sonne: neu gebacken wird, Bestand und Blöcke bleiben stehen.
        let moved = self.dirty.check(ctx, upstream);
        let fresh = self.shade_dirty.check(ctx, moved);
        let budget = if fresh { f32::INFINITY } else { ctx.switches.get("relief_budget").min(ctx.field_ms) };
        self.bake(encoder, ctx, fresh, true, budget);
        if moved {
            self.top.draw(encoder, ctx);
            self.top.reduce(encoder, ctx);
            self.place_boulders(encoder, ctx);
        }
        moved
    }

    /// Dasselbe für einen Stand, der noch nicht zu sehen ist: je Aufruf eine Scheibe von
    /// höchstens rund `ms` Millisekunden GPU. `true`: alles steht.
    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, ms: f32) -> bool {
        let next = match self.ahead.get() {
            stage @ (Ahead::Start | Ahead::Bake) => {
                // Die Schalter gelten ab jetzt als gesehen, sonst backte das erste Bild noch einmal.
                self.dirty.check(ctx, true);
                self.shade_dirty.check(ctx, true);
                let windows = !self.windows_later.get();
                if self.bake(encoder, ctx, stage == Ahead::Start, windows, ms) { Ahead::Top } else { Ahead::Bake }
            }
            Ahead::Top => {
                self.top.draw(encoder, ctx);
                Ahead::Boulders
            }
            Ahead::Boulders => {
                self.top.reduce(encoder, ctx);
                self.place_boulders(encoder, ctx);
                Ahead::Start
            }
        };
        self.ahead.set(next);
        next == Ahead::Start
    }

    fn place_boulders(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        encoder.clear_buffer(&self.boulders.slots, 0, None);
        let after = self.boulders.after.take();
        let mut pass = ctx.compute(encoder, "fields/boulders");
        pass.set_bind_group(3, after.as_ref().unwrap_or(&self.boulders.group), &[0]);
        for (pipeline, groups) in &self.boulders.steps {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(*groups, *groups, 1);
        }
    }

    /// Sorgt für `wanted` Fenster-Stufen und liefert, wie viele davon es schon gibt. Mehr kommen nach `GROW_FRAMES`
    /// Bildern dazu, mit `now` sofort. Bis dahin zeichnet die gröbere Stufe, und reicht der Speicher nicht, bleibt es
    /// für `FULL_FRAMES` dabei. Gibt es schon welche, zieht eine Textur nach der anderen um: So liegt nie der ganze alte
    /// Satz neben dem neuen.
    fn grow(&self, encoder: &mut wgpu::CommandEncoder, wanted: usize, now: bool) -> usize {
        let mut growing = self.growing.borrow_mut();
        let mut clips = self.clips.borrow_mut();
        loop {
            let held = clips.layers;
            if growing.is_none() && wanted <= held {
                return wanted.min(held);
            }
            if growing.is_none() && self.full.get() > 0 {
                self.full.update(|n| n - 1);
                return wanted.min(held);
            }
            let order = growing.get_or_insert_with(|| {
                let short = (0..READ.len()).filter(|&kind| layers(&clips.textures[kind]) < wanted);
                let kinds: Vec<_> = short.take(if held == 0 { READ.len() } else { 1 }).collect();
                let (device, n, make) = (self.baking.device.clone(), self.n as u32, kinds.clone());
                let make = move || {
                    let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                    let textures = make.into_iter().map(|kind| clip_texture(&device, n, wanted, kind)).collect();
                    pollster::block_on(scope.pop()).is_none().then_some(textures)
                };
                Growing { kinds, frames: 0, textures: std::thread::spawn(make) }
            });
            if !now && order.frames < GROW_FRAMES {
                order.frames += 1;
                return wanted.min(held);
            }
            let Growing { kinds, textures, .. } = growing.take().expect("eben bestellt");
            let Some(new) = textures.join().expect("Faden der Fenster-Stufen") else {
                self.full.set(FULL_FRAMES);
                continue;
            };
            let mut textures = clips.textures.clone();
            for (kind, new) in kinds.into_iter().zip(new) {
                if held > 0 {
                    let size = wgpu::Extent3d { depth_or_array_layers: held as u32, ..new.size() };
                    encoder.copy_texture_to_texture(textures[kind].as_image_copy(), new.as_image_copy(), size);
                }
                textures[kind] = new;
            }
            *clips = self.baking.clips(textures);
            self.grown.set(true);
        }
    }

    /// Backt, was der Weltstufe und den Fenstern um die Kamera fehlt, höchstens `budget` ms GPU
    /// (`fresh`: alles verwerfen und neu; ohne `near` nur die Weltstufe). `true`: nichts fehlt mehr.
    fn bake(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, fresh: bool, near: bool, budget: f32) -> bool {
        let mut budget = budget / ctx.rate(PASS);
        let now = budget == f32::INFINITY;
        let mut windows = self.windows.borrow_mut();
        let n = self.n;
        let mut slots: Vec<Params> = Vec::new();
        // Aufträge je Stufe: Bereiche in `slots` für Form und Schattierung.
        let mut runs: Vec<(usize, std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
        let struck = self.raised.all.borrow();
        let raised = |r: &Rect, level| struck.iter().any(|a| !r.intersect(&self.texels(a, level)).is_empty());
        let push = |slots: &mut Vec<Params>, level: usize, rects: &[Rect]| {
            let from = slots.len();
            for r in rects {
                slots.push(Params {
                    base: r.min,
                    size: r.size().map(|v| v as u32),
                    texel: self.texel * 0.5f32.powi(level as i32),
                    n,
                    level: level as i32,
                    side: n << level,
                    raised: raised(r, level) as u32,
                    pad: [0; 3],
                });
            }
            from..slots.len()
        };
        if fresh {
            *windows = Default::default();
        }
        let all = Rect::new([0, 0], [n, n]);
        let mut done = true;
        // In Scheiben beginnen die Fenster erst im Bild nach der Weltstufe: ihre Texturen zum
        // ersten Mal zu benutzen kostet selbst einige Millisekunden.
        let sliced = budget.is_finite() && windows[0].shade != all;
        if windows[0].shade != all {
            let jobs = windows[0].advance(all, all, n, 0, &mut budget, |r| self.effort.ms(r, n));
            let form = push(&mut slots, 0, &jobs.form);
            let shade = push(&mut slots, 0, &jobs.shade);
            runs.push((0, form, shade));
            done = windows[0].shade == all;
        }

        if fresh {
            self.raised.stale.take();
            self.raised.area.take();
            self.raised.waiting.take();
        }
        // Die Fenster folgen der Kamera auch, solange ein Strich nachgearbeitet wird: Ein Drittel gehört
        // ihnen, der Rest und was sie nicht brauchen dem Strich.
        let pending = !self.raised.area.get().is_empty() || !self.raised.waiting.borrow().is_empty();
        let whole = done;
        if pending {
            budget /= 3.0;
        }
        let third = budget;

        // Fenster-Stufen: so viele, wie der nächste Bodenpunkt verlangt.
        let u = ctx.uniforms;
        let eye = u.camera_pos.truncate();
        let px = 2.0 * (u.camera.y * 0.5).tan() * u.viewport.w * self.ground_distance(eye);
        // Eine Stufe mehr: Wände wollen feiner gelesen werden als der Boden davor.
        let need = ((self.texel / (px * TEXEL_PER_PIXEL)).log2().ceil() + 1.0).max(0.0) as usize;
        let wanted = if near { need.min(ctx.switches.get("relief_levels") as usize).min(LEVELS) } else { 0 };
        let levels = self.grow(encoder, wanted, now);
        let forward = -u.inv_view.z_axis.truncate();
        let ahead = glam::Vec2::new(forward.x, forward.z);
        // Vor die Kamera gerückt, senkrecht nach unten blickend mittig.
        let ahead = ahead.normalize_or_zero() * (1.6 * ahead.length()).min(1.0) * 0.55;
        // Die Fenster bauen auf der ganzen Weltstufe auf.
        done &= !sliced;
        for level in 1..=if done { levels } else { 0 } {
            let texel = self.texel * 0.5f32.powi(level as i32);
            let half = 0.5 * n as f32;
            let center =
                [(eye.x - self.rect[0]) / texel + ahead.x * half, (eye.z - self.rect[1]) / texel + ahead.y * half];
            let target = clip::window(center, n, level as u32);
            let parent = windows[level - 1].shade;
            let side = n << level;
            let before = windows[level];
            let jobs =
                windows[level].advance(target, parent, n, level as u32, &mut budget, |r| self.effort.ms(r, side));
            if slots.len() + jobs.form.len() + jobs.shade.len() > SLOTS as usize {
                // Nichts davon wird gebacken, also gilt es auch nicht.
                windows[level] = before;
                done = false;
                break;
            }
            done &= windows[level].form == target.intersect(&parent.finer());
            let form = push(&mut slots, level, &jobs.form);
            let shade = push(&mut slots, level, &jobs.shade);
            runs.push((level, form, shade));
        }
        // Danach: Was die Fenster eben im Gebiet des Strichs gebacken haben, wird mit überholt.
        if pending && whole && slots.len() + 2 * (LEVELS + 1) <= SLOTS as usize {
            for (level, form, shade) in self.rework(&windows, &mut (2.0 * third + budget.max(0.0))) {
                let form = push(&mut slots, level, &[form]);
                let shade = push(&mut slots, level, &[shade]);
                runs.push((level, form, shade));
            }
        }
        done &= self.raised.area.get().is_empty() && self.raised.waiting.borrow().is_empty();
        done &= levels == wanted || self.full.get() > 0;
        let stale = self.raised.stale.get();

        if !slots.is_empty() {
            let texels: u64 = slots.iter().map(|p| p.size[0] as u64 * p.size[1] as u64).sum();
            let runs_with = |r: &&(usize, std::ops::Range<usize>, std::ops::Range<usize>)| !r.1.is_empty();
            let levels: Vec<_> = runs.iter().filter(runs_with).map(|r| r.0.to_string()).collect();
            let ms: f32 = (runs.iter())
                .flat_map(|(level, form, _)| slots[form.clone()].iter().map(move |p| (n << level, p)))
                .map(|(side, p)| {
                    let max = [0, 1].map(|a| p.base[a] + p.size[a] as i32);
                    self.effort.ms(&Rect::new(p.base, max), side)
                })
                .sum();
            ctx.expect(PASS, ms);
            let texels = texels as f64 * 1e-6;
            ctx.trace.event(format!("Relief Stufe {} ({texels:.2} Mio. Texel, {ms:.1} ms)", levels.join("+")));
            let mut bytes = vec![0u8; slots.len() * STRIDE as usize];
            for (k, p) in slots.iter().enumerate() {
                let at = k * STRIDE as usize;
                bytes[at..at + std::mem::size_of::<Params>()].copy_from_slice(bytemuck::bytes_of(p));
            }
            self.queue.write_buffer(&self.baking.params, 0, &bytes);
            let clips = self.clips.borrow();
            let mut pass = ctx.compute(encoder, PASS);
            for (level, form, shade) in runs {
                for (pipeline, group, range) in [(&self.form, 0, form), (&self.shade, 1, shade)] {
                    pass.set_pipeline(pipeline);
                    for k in range {
                        pass.set_bind_group(3, &clips.groups[level][group], &[(k as u64 * STRIDE) as u32]);
                        let [w, h] = slots[k].size;
                        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                    }
                }
                if level == 0 && windows[0].shade == all {
                    dispatch_mips(&mut pass, &self.mips);
                }
            }
        }

        let mut info =
            Info { grid: [n as f32, self.texel, levels as f32, 0.0], rect: [[0.0; 4]; 8], hole: [NO_HOLE; 8] };
        for (k, w) in windows.iter().enumerate() {
            let t = self.texel * 0.5f32.powi(k as i32);
            let world = |r: &Rect| {
                [
                    self.rect[0] + r.min[0] as f32 * t,
                    self.rect[1] + r.min[1] as f32 * t,
                    self.rect[0] + r.max[0] as f32 * t,
                    self.rect[1] + r.max[1] as f32 * t,
                ]
            };
            if !w.shade.is_empty() {
                info.rect[k] = world(&w.shade);
            }
            if !stale[k].is_empty() {
                info.hole[k] = world(&stale[k]);
            }
        }
        self.queue.write_buffer(&self.info, 0, bytemuck::bytes_of(&info));
        self.behind.set(!done);
        done
    }
}

fn dispatch_mips(pass: &mut wgpu::ComputePass<'_>, steps: &[MipStep]) {
    for m in steps {
        pass.set_pipeline(&m.pipeline);
        pass.set_bind_group(3, &m.group, &[]);
        pass.dispatch_workgroups(m.size.div_ceil(8), m.size.div_ceil(8), 1);
    }
}

fn mip_steps(init: &PassInit, textures: &[wgpu::Texture]) -> anyhow::Result<Vec<MipStep>> {
    let device = init.device;
    let module = init.shaders.module(device, "fields/relief/mip.wgsl")?;
    let mut steps = Vec::new();
    for t in textures {
        let (binding, entry) = match t.format() {
            F::Rgba16Float => (1, "cs_mip16"),
            F::Rgba8Unorm => (2, "cs_mip8"),
            F::Rgba8Snorm => (4, "cs_mip8s"),
            _ => (3, "cs_mip32"),
        };
        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(entry),
            entries: &[tex_entry(0, FLOAT), storage_entry(binding, t.format())],
        });
        let pipeline = frame::compute_pipeline(device, &module, &init.layouts.world(device, Some(&layout)), entry);
        for mip in 1..t.mip_level_count() {
            let (src, dst) = (slice(t, 0, mip - 1), slice(t, 0, mip));
            steps.push(MipStep {
                pipeline: pipeline.clone(),
                group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(entry),
                    layout: &layout,
                    entries: &[view_entry(0, &src), view_entry(binding, &dst)],
                }),
                size: t.width() >> mip,
            });
        }
    }
    Ok(steps)
}

/// Quads je Kachelkante, Gegenstück `PATCH` in top.wgsl.
const PATCH: u32 = 64;

impl Top {
    fn new(init: &PassInit, disp: &wgpu::TextureView, n: u32) -> anyhow::Result<Top> {
        let device = init.device;
        let size = init.fields.get("height")?.texture.width();
        use wgpu::TextureUsages as U;
        let usage = U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::STORAGE_BINDING | U::COPY_SRC;
        let top = device.texture_own(&wgpu::TextureDescriptor {
            mip_level_count: size.ilog2() + 1,
            ..texture_2d("surface_top", [size; 2], TOP_FORMAT, usage)
        });

        let layout = device.group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surface_top"),
            entries: &[tex_entry(0, FLOAT)],
        });
        let module = init.shaders.module(device, "fields/relief/top.wgsl")?;
        let pipeline = device.render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("surface_top"),
            layout: Some(&init.layouts.world(device, Some(&layout))),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(frame::depth_state(true, wgpu::CompareFunction::Greater, Default::default())),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(TOP_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let mut idx = Vec::with_capacity((PATCH * PATCH * 6) as usize);
        for j in 0..PATCH {
            for i in 0..PATCH {
                let a = j * (PATCH + 1) + i;
                idx.extend_from_slice(&[a, a + PATCH + 1, a + 1, a + 1, a + PATCH + 1, a + PATCH + 2]);
            }
        }
        let steps = mip_steps(init, std::slice::from_ref(&top))?;
        let out = Top {
            pipeline,
            group: frame::view_group(device, "surface_top", &layout, &[disp]),
            index_count: idx.len() as u32,
            indices: frame::index_buffer(device, "surface_top", &idx),
            tiles: (n / PATCH).pow(2),
            target: slice(&top, 0, 0),
            device: device.clone(),
            mips: steps,
        };
        init.fields.register("surface_top", Field::new(top, world_rect(&init.scene.manifest.world)));
        Ok(out)
    }

    fn draw(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        // Nur für diesen einen Durchgang, sonst lägen dauerhaft 68 MB dafür brach.
        let depth = self.device.texture_own(&texture_2d(
            "surface_top depth",
            [self.target.texture().width(); 2],
            crate::targets::DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        ));
        let depth = depth.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("surface_top"),
            color_attachments: &[frame::color_attachment(&self.target, true)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: ctx.timestamps("fields/top"),
            ..Default::default()
        });
        pass.set_bind_group(0, ctx.frame, &[]);
        pass.set_bind_group(1, ctx.surface, &[]);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(3, &self.group, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..self.tiles);
    }

    fn reduce(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let mut pass = ctx.compute(encoder, "fields/top_mips");
        dispatch_mips(&mut pass, &self.mips);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links Land, rechts ein Hang: Fels kostet, wo er steht, in jeder Auflösung gleich viel.
    #[test]
    fn effort_follows_the_rock() {
        let n = 64;
        let heights: Vec<f32> = (0..n * n).map(|k| ((k % n) as f32 - 32.0).max(0.0) * 2.0).collect();
        let e = Effort::new(&heights, n, 1.0);
        for side in [64, 256, 2048] {
            let half = side / 2;
            let at = |x0, x1| e.rock(&Rect::new([x0, 0], [x1, side]), side);
            assert!(at(0, half - side / 32) == 0.0 && at(half + side / 32, side) > 0.99, "Kante {side}");
            assert!((at(0, side) - 0.5).abs() < 0.03, "ganze Welt: {}", at(0, side));
            let small = Rect::new([side - 1, 5], [side, 6]);
            assert!(e.rock(&small, side) > 0.99 && e.ms(&small, side) > 0.0);
        }
    }
}
