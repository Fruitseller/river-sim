//! `lithos`: prozedurale Gesteinskörper und Haufen mit LOD-Kette.
//!
//! Reine CPU-Bibliothek ohne GPU und ohne Assets. [`generate`] baut einen
//! Stein, [`library`] den festen Satz für den Renderer, [`aggregate_library`]
//! fertige Haufen. Verfahren und Grenzen: `README.md`.

mod aggregate;
mod cache;
mod field;
mod hull;
mod kinds;
pub mod measure;
mod pack;
pub mod raster;
mod refine;
mod rng;
mod simplify;
mod skin;
mod solid;
mod store;
mod surface;

pub use aggregate::{
    AGGREGATE_VARIANTS, Aggregate, AggregateKind, Scour, aggregate_index, aggregate_library, generate_aggregate,
};
pub use cache::{Library, library_cached};
pub use pack::{PackedMesh, PackedVertex, pack};

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use simplify::Simplifier;
use solid::Solid;

/// Zahl der LOD-Stufen je Körper.
pub const LODS: usize = 4;

/// Rundungsstufen der Bibliothek: frisch, angewittert, kantengerundet, rund.
pub const LIBRARY_ROUNDING: [f32; 4] = [0.0, 0.3, 0.65, 1.0];

/// Varianten je Art und Rundungsstufe in der Bibliothek.
pub const LIBRARY_VARIANTS: usize = 6;

/// 52 Byte, lauter `f32`, ohne Füllbytes. Aufbau wie `flora::Vertex`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// Schwerpunkt der Auflagefläche im Ursprung, +Y oben, größte
    /// Ausdehnung 1.
    pub position: [f32; 3],
    /// Einheitsnormale nach außen; an Bruchkanten doppelte Vertices.
    pub normal: [f32; 3],
    /// Albedo-FAKTOR um 1,0 (0 … 2), linear; Gesteinsfarbe kommt vom Gelände.
    pub color: [f32; 3],
    /// Himmelslicht gegenüber einer freien Fläche gleicher Neigung, 0 … 1.
    pub ao: f32,
    /// [`Surface`] als Zahl, je Dreieck konstant.
    pub face: f32,
    /// Auflage für Schnee und Moos: 1 = flach und nach oben offen.
    pub up: f32,
    /// Krümmung: 0 Fuge, 0,5 eben, 1 Grat.
    pub edge: f32,
}

/// Art einer Fläche; der Wert steht als `f32` in [`Vertex::face`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Frischer Bruch: hell, rau, ohne Flechten.
    Fresh = 0,
    /// Verwitterte Oberfläche: trägt Flechten.
    Weathered = 1,
    /// Schicht-, Schieferungs- oder Schliffläche: glatt.
    Bedding = 2,
    /// Auflage und Überhang: feucht, ohne Schnee.
    Underside = 3,
    /// Treibholz im Spülsaum: kein Gestein.
    Wood = 4,
    /// Feinmaterial (Erde, Grus) in Haufen: Farbe vom Boden nehmen.
    Soil = 5,
}

impl Surface {
    pub fn code(self) -> f32 {
        self as u8 as f32
    }
}

/// Gesteinsart als Formgeber.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RockKind {
    /// Massiges Hartgestein (Granit, Gneis) bis zum Wollsack.
    Granite,
    /// Gebanktes Sedimentgestein (Kalk, Sandstein).
    Bedded,
    /// Schiefer.
    Slate,
    /// Flussgeröll.
    River,
    /// Frischer Sturzschutt.
    Talus,
    /// Moränenblock, gekritzt.
    Moraine,
    /// Massiger Felskopf, der aus dem Hang ragt.
    Knob,
    /// Einfallende Schichtrippe, die aus dem Hang ragt, auskeilend nach +Z.
    Ledge,
    /// Küstenblock mit Brandungs-Hohlkehle; +X zeigt zur See.
    Coast,
    /// Strandgeröll: flache Scheiben.
    Shingle,
}

impl RockKind {
    pub const ALL: [RockKind; 10] = [
        RockKind::Granite,
        RockKind::Bedded,
        RockKind::Slate,
        RockKind::River,
        RockKind::Talus,
        RockKind::Moraine,
        RockKind::Knob,
        RockKind::Ledge,
        RockKind::Coast,
        RockKind::Shingle,
    ];
}

/// Größenklasse. Sie ändert die FORM (kleine Stücke haben weniger Bänke und
/// Klüfte); das Mesh ist immer auf 1 normiert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SizeClass {
    Gravel,
    Cobble,
    Boulder,
}

impl SizeClass {
    /// Vorschlag für den Instanz-Maßstab in Welteinheiten (1 ≈ 100 m,
    /// überhöht wie die Bäume).
    pub fn world_size(self) -> [f32; 2] {
        match self {
            SizeClass::Gravel => [0.015, 0.045],
            SizeClass::Cobble => [0.045, 0.12],
            SizeClass::Boulder => [0.12, 0.45],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Dreiecksliste, Vorderseite gegen den Uhrzeigersinn, geschlossen:
    /// Backface-Culling ist erlaubt.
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: [f32; 3],
    pub radius: f32,
}

/// Hauptachsen, lang nach kurz: halbe Ausdehnung und Einheitsrichtung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes {
    pub half: [f32; 3],
    pub dirs: [[f32; 3]; 3],
}

/// Auflagefläche in y = 0 als Ellipse um den Ursprung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    /// Halbachsen, lang zuerst.
    pub half: [f32; 2],
    /// Winkel der langen Achse gegen +X in Richtung +Z (rad).
    pub angle: f32,
    pub area: f32,
}

/// Empfohlene Wasserlinie im Mesh-Raum, für Körper und Haufen am Wasser.
/// Nass ist, was unter `level` liegt; zwischen `level` und `splash` wird der
/// Stein überspült (dunkel, blank, ohne Moos und Schnee).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waterline {
    /// Höhe des Wasserspiegels über y = 0.
    pub level: f32,
    /// Bis zu dieser Höhe spült oder spritzt das Wasser.
    pub splash: f32,
    /// Einheitsvektor (x, z) vom Land zum Wasser.
    pub toward: [f32; 2],
    /// Uferlinie: Wasser steht, wo `dot(p.xz, toward) >= shore`. −1 heißt:
    /// der ganze Körper steht im Wasser.
    pub shore: f32,
}

/// `M` ist das Mesh-Format: [`Mesh`] oder [`PackedMesh`] ([`library_cached`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Rock<M = Mesh> {
    pub kind: RockKind,
    pub rounding: f32,
    pub size: SizeClass,
    pub seed: u64,
    /// [`LODS`] Stufen, fein nach grob.
    pub lods: Vec<M>,
    /// Umschließt alle LOD-Stufen.
    pub bounds: Sphere,
    pub axes: Axes,
    pub support: Support,
    /// Empfohlene Einsinktiefe (Anteil der größten Ausdehnung), damit der
    /// Stein im Boden sitzt statt darauf zu stehen.
    pub sink: f32,
    /// Nur Küstenblöcke.
    pub waterline: Option<Waterline>,
}

/// Dreiecksbudget je Stufe.
fn budgets(kind: RockKind, size: SizeClass) -> [usize; LODS] {
    let near = match (kind, size) {
        (RockKind::River | RockKind::Shingle, SizeClass::Gravel) => 320,
        (RockKind::River | RockKind::Shingle, _) => 420,
        (RockKind::Moraine, _) => 640,
        (RockKind::Granite | RockKind::Talus | RockKind::Coast, _) => 800,
        (RockKind::Bedded | RockKind::Slate, SizeClass::Boulder) => 800,
        (RockKind::Bedded | RockKind::Slate, _) => 600,
        (RockKind::Knob | RockKind::Ledge, _) => 800,
    };
    [near, if near >= 600 { 150 } else { 110 }, 36, 12]
}

/// Kantenlänge des Rohgitters, bezogen auf einen Körper der Länge 1. Dünne
/// Lagen brauchen es fein, ein Geröll nicht.
fn grid_step(kind: RockKind) -> f32 {
    match kind {
        RockKind::River | RockKind::Shingle => 0.042,
        RockKind::Bedded | RockKind::Slate => 0.030,
        // Im Material größer als 1: der Boden schneidet ihn an.
        RockKind::Ledge => 0.037,
        RockKind::Knob => 0.031,
        _ => 0.034,
    }
}

/// Erzeugt einen Stein; die Größenklasse folgt aus Art und `seed`.
/// `rounding` läuft von 0 (frisch gebrochen) bis 1 (vom Fluss gerundet) und
/// wird darauf begrenzt. Gleiche Eingabe ergibt bytegleiche Ausgabe.
pub fn generate(kind: RockKind, rounding: f32, seed: u64) -> Rock {
    generate_sized(kind, rounding, kinds::default_size(kind, seed), seed)
}

pub fn generate_sized(kind: RockKind, rounding: f32, size: SizeClass, seed: u64) -> Rock {
    let rounding = if rounding.is_nan() { 0.0 } else { rounding.clamp(0.0, 1.0) };
    let (body, pose) = kinds::build(kind, rounding, size, seed);
    let notch = body.notch;
    let (solid, lods, axes, support) = solidify(body, pose, budgets(kind, size), grid_step(kind));
    let sink = match kind {
        RockKind::Knob | RockKind::Ledge | RockKind::Coast => 0.05,
        // Blöcke sacken ein, Kies liegt fast frei auf.
        _ => {
            let height = lods[0].vertices.iter().map(|v| v.position[1]).fold(0.0, f32::max);
            height * [0.10, 0.14, 0.20][size as usize]
        }
    };
    let bounds = bounds(&lods);
    // Die Hohlkehle sitzt knapp über dem mittleren Wasserspiegel.
    let waterline = notch.map(|n| {
        let height = |y: f32| solid.to_mesh(Vec3::new(0.0, y, 0.0)).y;
        let (level, splash) = (height(n.y - 0.5 * n.half), height(n.y + 1.6 * n.half));
        Waterline { level, splash, toward: [1.0, 0.0], shore: -1.0 }
    });
    Rock { kind, rounding, size, seed, lods, bounds, axes, support, sink, waterline }
}

/// Feld → Standlage → Rohnetz → LOD-Kette, geeicht auf LOD0.
fn solidify(
    body: field::Body,
    pose: solid::Pose,
    budgets: [usize; LODS],
    step: f32,
) -> (Solid, Vec<Mesh>, Axes, Support) {
    let mut solid = Solid::rest(body, pose);
    let soup = solid.polygonise(step);
    let axes = solid::axes(&soup.points, &soup.tris);
    let support = solid::support(&soup.points, &soup.tris).1;
    // Nah: Kantenkollaps mit allen Fugen. Fern: konvexe Hülle.
    let mut simplifier = Simplifier::new(&soup.points, &soup.normals, &soup.tris);
    let extremes = hull::extremes(&soup.points);
    let mut lods = vec![];
    for (lod, n) in budgets.into_iter().enumerate() {
        let (points, tris) = if lod < 2 {
            simplifier.reduce(n, &solid);
            let (mut points, mut tris) = simplifier.mesh();
            refine::refine(&mut points, &mut tris, &solid);
            (points, tris)
        } else {
            let (mut points, tris) = hull::hull(&extremes, n / 2 + 2);
            // Die wenigen Ecken treffen die Auflage nicht immer.
            let low = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
            points.iter_mut().for_each(|p| p.y -= low);
            (points, tris)
        };
        lods.push(skin::dress(&points, &tris, &solid));
    }
    match_look(&mut lods);
    (solid, lods, axes, support)
}

/// Eicht jede Stufe: mittlerer Ton genau 1 (die Gesteinsfarbe kommt im
/// Renderer aus dem Gelände, kein Stein darf sie verschieben), dann die groben
/// auf Silhouettenfläche und Licht von LOD0.
fn match_look(lods: &mut [Mesh]) {
    let frame = bounds(lods);
    let look = |m: &Mesh| measure::look(m, frame.center.into(), frame.radius * 1.1);
    let mut target = measure::Look::default();
    for (lod, mesh) in lods.iter_mut().enumerate() {
        let mut now = look(mesh);
        for _ in 0..3 {
            let scale = (target.area / now.area.max(1e-9)).sqrt().clamp(0.8, 1.25);
            if lod == 0 || (scale - 1.0).abs() < 0.003 {
                break;
            }
            for v in &mut mesh.vertices {
                v.position = v.position.map(|x| x * scale);
            }
            now = look(mesh);
        }
        let gain = now.tone.max(Vec3::splat(1e-6)).recip();
        for v in &mut mesh.vertices {
            v.color = (Vec3::from(v.color) * gain).min(Vec3::splat(2.0)).into();
        }
        if lod == 0 {
            target = look(mesh);
            continue;
        }
        for _ in 0..2 {
            let light = target.light / look(mesh).light.max(1e-9);
            for v in &mut mesh.vertices {
                v.ao = (v.ao * light).clamp(0.0, 1.0);
            }
        }
    }
}

fn bounds(meshes: &[Mesh]) -> Sphere {
    let points = || meshes.iter().flat_map(|m| &m.vertices).map(|v| Vec3::from(v.position));
    let lo = points().fold(Vec3::splat(f32::MAX), Vec3::min);
    let hi = points().fold(Vec3::splat(f32::MIN), Vec3::max);
    let center = (lo + hi) * 0.5;
    let radius = points().map(|p| p.distance(center)).fold(0.0, f32::max);
    // Rundung der Wurzel darf keinen Eckpunkt hinauslassen.
    Sphere { center: center.into(), radius: radius * 1.0001 }
}

/// Fester Satz für den Renderer: Arten × [`LIBRARY_ROUNDING`] ×
/// [`LIBRARY_VARIANTS`], in dieser Reihenfolge ([`library_index`]). Rechnet
/// auf allen Kernen; das Ergebnis hängt nicht von deren Zahl ab.
pub fn library(seed: u64) -> Vec<Rock> {
    let jobs: Vec<(RockKind, f32, u64)> = RockKind::ALL
        .into_iter()
        .flat_map(|k| LIBRARY_ROUNDING.into_iter().map(move |r| (k, r)))
        .flat_map(|(k, r)| {
            // Vielfache von 6: die Variante bestimmt die Größenklasse.
            (0..LIBRARY_VARIANTS as u64).map(move |v| (k, r, seed.wrapping_mul(600).wrapping_add(v)))
        })
        .collect();
    on_all_cores(&jobs, |&(kind, rounding, seed)| generate(kind, rounding, seed))
}

/// Platz eines Steins in [`library`]; `stage` zählt [`LIBRARY_ROUNDING`].
pub fn library_index(kind: RockKind, stage: usize, variant: usize) -> usize {
    (kind as usize * LIBRARY_ROUNDING.len() + stage) * LIBRARY_VARIANTS + variant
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
