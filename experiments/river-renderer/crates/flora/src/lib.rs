//! `flora`: prozedurale Baum- und Strauch-Meshes mit LOD-Kette.
//!
//! Reine CPU-Bibliothek ohne GPU und ohne Assets. [`generate`] baut einen
//! Baum, [`library`] den festen Satz, den der Renderer beim Start erzeugt.
//! Verfahren und Grenzen: `README.md`.

mod cache;
mod conifer;
mod emit;
mod ground;
mod lobed;
pub mod measure;
mod pack;
mod plan;
pub mod raster;
mod rng;
mod shade;
mod snag;
mod species;
mod stand;
mod store;

pub use cache::{Library, library_cached};
pub use ground::{
    GROUND_LODS, GROUND_VARIANTS, GroundKind, GroundPlant, generate_ground, ground_index, ground_library,
};
pub use pack::{PackedMesh, PackedVertex, pack};
pub use species::{Species, Swing, Wind};
pub use stand::{
    STAND_CLOSED, STAND_LODS, STAND_TILE, STAND_VARIANTS, Stand, StandKind, stand_index, stand_library, stands_from,
};

use bytemuck::{Pod, Zeroable};
use emit::Emit;
use glam::Vec3;
use plan::Shell;
use shade::ShadeGrid;
use species::Form;

/// Zahl der LOD-Stufen je Baum.
pub const LODS: usize = 4;

/// Altersstufen der Bibliothek: Sämling, Jungwuchs, reif, überständig.
pub const LIBRARY_AGES: [f32; 4] = [0.05, 0.35, 0.72, 1.0];

/// Varianten je Art und Altersstufe in der Bibliothek.
pub const LIBRARY_VARIANTS: usize = 3;

/// 52 Byte, lauter `f32`, ohne Füllbytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Baumfuß im Ursprung, +Y oben; ein reifer Waldbaum ist etwa 1 hoch.
    pub position: [f32; 3],
    /// Einheitsnormale nach AUSSEN, auch auf der Rückseite eines Blatts
    /// (nicht nach der Blickseite umdrehen); Laub zur Kronenkugel gebogen.
    pub normal: [f32; 3],
    /// Lineare Albedo.
    pub color: [f32; 3],
    /// Himmelslicht, das durch die eigene Krone ankommt: 0 dunkel … 1 frei.
    pub ao: f32,
    /// 0 Holz … 1 Laub (Transluzenz).
    pub leaf: f32,
    /// Auslenk-Gewicht: 0 am Stammfuß … 1.
    pub wind: f32,
    /// Windphase des Hauptasts, 0 … 1; der Stamm hat 0.
    pub phase: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Dreiecksliste, Vorderseite gegen den Uhrzeigersinn. Laub ist offene
    /// Geometrie: ohne Backface-Culling zeichnen.
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Attribute auf Dreieck `t`, baryzentrisch gemischt.
    pub fn sample(&self, t: usize, w: [f32; 3]) -> Vertex {
        let mut out = [0.0f32; 13];
        for (k, w) in w.into_iter().enumerate() {
            let v: [f32; 13] = bytemuck::cast(self.vertices[self.indices[3 * t + k] as usize]);
            for (o, v) in out.iter_mut().zip(v) {
                *o += w * v;
            }
        }
        bytemuck::cast(out)
    }
}

/// Hüllkörper der Krone, Drehkörper um die Y-Achse; umschließt das Laub aller
/// LOD-Stufen (bei Totholz das Astwerk). Für das Kronen-Höhenfeld der Schatten.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrownHull {
    pub base: f32,
    pub top: f32,
    pub radius: f32,
    /// Größter Radius je Höhenachtel, von `base` nach `top`.
    pub profile: [f32; 8],
    /// Mittlere Extinktion σ je Längeneinheit in dieser Hülle: der
    /// Sonnenanteil hinter der Wegstrecke L ist exp(−σ·L).
    pub extinction: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: [f32; 3],
    pub radius: f32,
}

/// `M` ist das Mesh-Format: [`Mesh`] oder [`PackedMesh`] ([`library_cached`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Tree<M = Mesh> {
    pub species: Species,
    pub age: f32,
    pub seed: u64,
    /// [`LODS`] Stufen, fein nach grob.
    pub lods: Vec<M>,
    pub crown: CrownHull,
    /// Umschließt alle LOD-Stufen in Ruhelage (ohne Windauslenkung).
    pub bounds: Sphere,
    /// Mittlere sichtbare Albedo.
    pub albedo: [f32; 3],
}

impl<M> Tree<M> {
    /// Windverhalten dieses Baums: wie [`Species::wind`], der Stamm eines
    /// niedrigeren Baums schwingt im Verhältnis der Höhen schneller.
    pub fn wind(&self) -> Wind {
        let mut wind = self.species.wind();
        wind.trunk.frequency *= (self.species.mature_height() / self.crown.top.max(1e-3)).clamp(1.0, 4.0);
        wind
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Anteil der Kronenkugel an der Laubnormale: 0 Blattfläche … 1 Kugel.
    pub normal_bend: f32,
}

impl Default for Options {
    fn default() -> Self {
        Options { normal_bend: 0.6 }
    }
}

/// Erzeugt einen Baum. `age` läuft von 0 (Sämling) bis 1 (überständig) und
/// wird darauf begrenzt. Gleiche Eingabe ergibt bytegleiche Ausgabe.
pub fn generate(species: Species, age: f32, seed: u64) -> Tree {
    generate_with(species, age, seed, &Options::default())
}

pub fn generate_with(species: Species, age: f32, seed: u64, options: &Options) -> Tree {
    let age = if age.is_nan() { 0.0 } else { age.clamp(0.0, 1.0) };
    let mature = species.mature_height();
    // Gleicher Seed, andere Art: andere Zufallsfolge.
    let stream = seed ^ ((species as u64 + 1) << 56);
    let plan = match species::form(species) {
        Form::Whorled(s) => conifer::plan(&s, mature, age, stream),
        Form::Lobed(s) => lobed::plan(&s, mature, age, stream),
        Form::Snag => snag::plan(mature, age, stream),
    };
    let grid = ShadeGrid::new(if plan.shell == Shell::Bare { &[] } else { &plan.blades[0] }, plan.opacity);
    let emit = Emit { plan: &plan, grid: &grid, normal_bend: options.normal_bend.clamp(0.0, 1.0) };

    let near = emit.lod(0, 1.0);
    let frame = bounds(&[&near]);
    let target = measure::look(&near, frame.center.into(), frame.radius);
    let mut lods = vec![near];
    for lod in 1..LODS {
        lods.push(calibrate(|scale| emit.lod(lod, scale), &target, &frame));
    }

    let all: Vec<&Mesh> = lods.iter().collect();
    Tree { species, age, seed, crown: crown(&lods, &plan), bounds: bounds(&all), albedo: target.albedo.into(), lods }
}

/// Eicht eine grobe Stufe auf `target`: erst die Laubgröße, bis die
/// Silhouettenfläche stimmt, dann Farbe und Helligkeit des Laubs.
fn calibrate(build: impl Fn(f32) -> Mesh, target: &measure::Look, frame: &Sphere) -> Mesh {
    let mut scale = 1.0f32;
    let mut best: Option<(f32, Mesh, measure::Look)> = None;
    for _ in 0..5 {
        let mesh = build(scale);
        let look = measure::look(&mesh, frame.center.into(), frame.radius);
        let ratio = target.area / look.area.max(1e-9);
        let error = (ratio - 1.0).abs();
        if best.as_ref().is_none_or(|b| error < b.0) {
            best = Some((error, mesh, look));
        }
        if error < 0.01 {
            break;
        }
        scale = (scale * ratio.powf(0.75)).clamp(0.4, 2.5);
    }
    let (_, mut mesh, look) = best.expect("mindestens ein Durchlauf");
    if look.leaf_light > 0.0 {
        let light = target.leaf_light / look.leaf_light;
        let tint = target.leaf_albedo / look.leaf_albedo.max(Vec3::splat(1e-6));
        for v in mesh.vertices.iter_mut().filter(|v| v.leaf > 0.5) {
            v.ao = (v.ao * light).min(1.0);
            v.color = (Vec3::from(v.color) * tint).min(Vec3::ONE).into();
        }
    }
    mesh
}

fn bounds(meshes: &[&Mesh]) -> Sphere {
    let points = || meshes.iter().flat_map(|m| &m.vertices).map(|v| Vec3::from(v.position));
    let lo = points().fold(Vec3::splat(f32::MAX), Vec3::min);
    let hi = points().fold(Vec3::splat(f32::MIN), Vec3::max);
    let center = (lo + hi) * 0.5;
    let radius = points().map(|p| p.distance(center)).fold(0.0, f32::max);
    // Rundung der Wurzel darf keinen Eckpunkt hinauslassen.
    Sphere { center: center.into(), radius: radius * 1.0001 }
}

fn crown(lods: &[Mesh], plan: &plan::Plan) -> CrownHull {
    let bare = plan.shell == Shell::Bare;
    let cover: f32 = if bare { 0.0 } else { plan.blades[0].iter().map(|b| 0.5 * b.area()).sum() };
    hull(lods, |v| bare && v.position[1] > 0.2 * plan.height, cover)
}

/// Hülle um alles Laub und die Vertices, die `also` nennt; `cover` ist die
/// halbe Laubfläche darin.
fn hull(lods: &[Mesh], also: impl Fn(&Vertex) -> bool, cover: f32) -> CrownHull {
    let points: Vec<Vec3> =
        lods.iter().flat_map(|m| &m.vertices).filter(|v| v.leaf > 0.5 || also(v)).map(|v| v.position.into()).collect();
    let base = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let top = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let mut profile = [0.0f32; 8];
    for p in &points {
        let k = ((p.y - base) / (top - base).max(1e-9) * 8.0) as usize;
        let r = &mut profile[k.min(7)];
        *r = r.max(p.with_y(0.0).length());
    }
    let volume: f32 = profile.iter().map(|r| std::f32::consts::PI * r * r * (top - base) / 8.0).sum();
    CrownHull {
        base,
        top,
        radius: profile.into_iter().fold(0.0, f32::max),
        profile,
        extinction: cover / volume.max(1e-9),
    }
}

/// Fester Satz für den Renderer: Arten × [`LIBRARY_AGES`] ×
/// [`LIBRARY_VARIANTS`], in dieser Reihenfolge ([`library_index`]). Rechnet
/// auf allen Kernen; das Ergebnis hängt nicht von deren Zahl ab.
pub fn library(seed: u64) -> Vec<Tree> {
    let jobs: Vec<(Species, f32, u64)> = Species::ALL
        .into_iter()
        .flat_map(|s| LIBRARY_AGES.into_iter().map(move |a| (s, a)))
        .flat_map(|(s, a)| (0..LIBRARY_VARIANTS as u64).map(move |v| (s, a, seed.wrapping_mul(1000).wrapping_add(v))))
        .collect();
    on_all_cores(&jobs, |&(species, age, seed)| generate(species, age, seed))
}

/// Verteilt `jobs` auf alle Kerne; das Ergebnis steht in der Reihenfolge der
/// Aufträge und hängt nicht von der Kernzahl ab.
fn on_all_cores<J: Sync, T: Send>(jobs: &[J], make: impl Fn(&J) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || {
        let mut out = vec![];
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(job) = jobs.get(i) else {
                break out;
            };
            out.push((i, make(job)));
        }
    };
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(worker)).collect();
        handles.into_iter().flat_map(|h| h.join().expect("Mesh-Erzeugung")).collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}

/// Platz eines Baums in [`library`]; `stage` zählt [`LIBRARY_AGES`].
pub fn library_index(species: Species, stage: usize, variant: usize) -> usize {
    (species as usize * LIBRARY_AGES.len() + stage) * LIBRARY_VARIANTS + variant
}
