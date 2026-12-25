//! `lithos`: prozedurale Gesteinskörper und Haufen mit LOD-Kette.
//!
//! Reine CPU-Bibliothek ohne GPU und ohne Assets. [`generate`] baut einen
//! Stein, [`library`] einen Satz davon, [`aggregate_library`] fertige Haufen. Verfahren und Grenzen: `README.md`.

mod aggregate;
mod cache;
mod field;
mod hull;
mod kinds;
pub mod measure;
mod noise;
mod pack;
mod refine;
mod simplify;
mod skin;
mod solid;
mod surface;

pub use aggregate::{AGGREGATE_VARIANTS, Aggregate, AggregateKind, Scour, aggregate_library, generate_aggregate};
pub use cache::{Library, library_cached};
pub use pack::{PackedMesh, PackedVertex, pack};

pub use bake::Sphere;
use bake::{bounds, on_all_cores};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use simplify::Simplifier;
use solid::Solid;

/// Zahl der LOD-Stufen je Körper.
pub const LODS: usize = 4;

/// Varianten je Zeile in [`library`].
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
    /// Feinmaterial (Erde, Grus) in Haufen: Farbe vom Boden nehmen.
    Soil = 5,
}

impl Surface {
    pub fn code(self) -> f32 {
        self as u8 as f32
    }
}

/// Gesteinsart als Formgeber. Die Zahlen gehen in die Zufallsfolge ein: Wer sie
/// ändert, ändert alle Formen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RockKind {
    /// Massiges Hartgestein (Granit, Gneis) bis zum Wollsack.
    Granite = 0,
    /// Gebanktes Sedimentgestein (Kalk, Sandstein).
    Bedded = 1,
    /// Schiefer.
    Slate = 2,
    /// Flussgeröll.
    River = 3,
    /// Frischer Sturzschutt.
    Talus = 4,
    /// Moränenblock, gekritzt.
    Moraine = 5,
    /// Küstenblock mit Brandungs-Hohlkehle; +X zeigt zur See.
    Coast = 8,
    /// Strandgeröll: flache Scheiben.
    Shingle = 9,
}

impl RockKind {
    pub const ALL: [RockKind; 8] = [
        RockKind::Granite,
        RockKind::Bedded,
        RockKind::Slate,
        RockKind::River,
        RockKind::Talus,
        RockKind::Moraine,
        RockKind::Coast,
        RockKind::Shingle,
    ];
}

/// Größenklasse. Sie ändert die FORM (kleine Stücke haben weniger Bänke und
/// Klüfte); das Mesh ist immer auf 1 normiert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeClass {
    Gravel,
    Cobble,
    Boulder,
}

/// Geschlossene Fläche: Backface-Culling ist erlaubt.
pub type Mesh = bake::Mesh<Vertex>;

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

#[derive(Clone, Debug, PartialEq)]
pub struct Rock {
    pub kind: RockKind,
    pub rounding: f32,
    pub seed: u64,
    /// [`LODS`] Stufen, fein nach grob.
    pub lods: Vec<Mesh>,
    /// Umschließt alle LOD-Stufen.
    pub bounds: Sphere,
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
    };
    [near, if near >= 600 { 150 } else { 110 }, 36, 12]
}

/// Kantenlänge des Rohgitters, bezogen auf einen Körper der Länge 1. Dünne
/// Lagen brauchen es fein, ein Geröll nicht.
fn grid_step(kind: RockKind) -> f32 {
    match kind {
        RockKind::River | RockKind::Shingle => 0.042,
        RockKind::Bedded | RockKind::Slate => 0.030,
        _ => 0.034,
    }
}

/// Erzeugt einen Stein; die Größenklasse folgt aus Art und `seed`.
/// `rounding` läuft von 0 (frisch gebrochen) bis 1 (vom Fluss gerundet).
/// Gleiche Eingabe ergibt bytegleiche Ausgabe.
pub fn generate(kind: RockKind, rounding: f32, seed: u64) -> Rock {
    let size = kinds::default_size(kind, seed);
    let (body, pose) = kinds::build(kind, rounding, size, seed);
    let notch = body.notch;
    let (solid, lods) = solidify(body, pose, budgets(kind, size), grid_step(kind));
    let bounds = bounds(&lods);
    // Die Hohlkehle sitzt knapp über dem mittleren Wasserspiegel.
    let waterline = notch.map(|n| {
        let height = |y: f32| solid.to_mesh(Vec3::new(0.0, y, 0.0)).y;
        let (level, splash) = (height(n.y - 0.5 * n.half), height(n.y + 1.6 * n.half));
        Waterline { level, splash, toward: [1.0, 0.0], shore: -1.0 }
    });
    Rock { kind, rounding, seed, lods, bounds, waterline }
}

/// Feld → Standlage → Rohnetz → LOD-Kette, geeicht auf LOD0.
fn solidify(body: field::Body, pose: solid::Pose, budgets: [usize; LODS], step: f32) -> (Solid, Vec<Mesh>) {
    let mut solid = Solid::rest(body, pose);
    let soup = solid.polygonise(step);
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
    (solid, lods)
}

/// Eicht jede Stufe: mittlerer Ton genau 1 (die Gesteinsfarbe kommt im
/// Renderer aus dem Gelände, kein Stein darf sie verschieben), dann die groben
/// auf Silhouettenfläche und Licht von LOD0.
fn match_look(lods: &mut [Mesh]) {
    let frame = bounds(&*lods);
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

/// Steine für den Renderer: je Zeile (Art, Rundung) [`LIBRARY_VARIANTS`]
/// Varianten hintereinander. Rechnet auf allen Kernen; das Ergebnis hängt
/// nicht von deren Zahl ab.
pub fn library(rows: &[(RockKind, f32)], seed: u64) -> Vec<Rock> {
    // Vielfache von 6: die Variante bestimmt die Größenklasse.
    let seeds = (0..LIBRARY_VARIANTS as u64).map(|v| seed.wrapping_mul(600).wrapping_add(v));
    let jobs: Vec<(RockKind, f32, u64)> =
        rows.iter().flat_map(|&(k, r)| seeds.clone().map(move |s| (k, r, s))).collect();
    on_all_cores(&jobs, |&(kind, rounding, seed)| generate(kind, rounding, seed))
}
