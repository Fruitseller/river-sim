//! Haufen: rund 20 bis 40 Körper als EIN Mesh.
//!
//! Die Körper werden nacheinander auf ein Höhenraster fallen gelassen und
//! legen sich an, was schon da liegt; Sortierung und Neigung gibt die Art des
//! Haufens vor. Die Verschattung rechnet gegen die Vereinigung ALLER Felder:
//! dunkle Zwickel zwischen den Steinen machen aus Einzelstücken einen Haufen.

use crate::field::Body;
use crate::hull::{extremes, hull};
use crate::kinds::{self, body_tone};
use crate::rng::{Rng, mix2, noise, smooth};
use crate::skin::{self, Shape};
use crate::solid::{Pose, Solid};
use crate::{LODS, Mesh, RockKind, SizeClass, Sphere, Surface, Waterline, bounds, match_look, on_all_cores, solidify};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// Varianten je Art in [`aggregate_library`].
pub const AGGREGATE_VARIANTS: usize = 4;

/// Mesh-Raum aller Haufen: größte waagerechte Ausdehnung etwa 1, Boden y = 0
/// (die Körper stecken ein Stück darunter).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AggregateKind {
    /// Ausschnitt einer Schutthalde; +X ist hangab, dort liegt das Grobe. Die
    /// Ebene y = 0 ist die Böschung. Variante = Gestein: Bruchschutt, Kalk,
    /// Schiefer, Granit.
    Talus,
    /// Blockwerk-Riegel quer zum Fluss (Riegel längs Z, Fluss nach +X).
    BoulderBar,
    /// Kies-Patch, dachziegelartig gegen die Strömung (+X) geneigt; grob am
    /// Bankkopf (−X), fein am Ende.
    GravelPatch,
    /// Spülsaum aus Geröll und Treibholz entlang X, Wasser bei +Z.
    DriftLine,
    /// Küstenblöcke mit Hohlkehle und rundem Geröll am Fuß; +X zur See.
    SurfBlocks,
    /// Strandgeröll-Saum längs Z: flache Scheiben, seewärts (+X) einfallend,
    /// grob am Strandwall (−X), fein am Wasser.
    ShingleBeach,
    /// Blockstufe einer Stromschnelle quer zum Fluss (+X), dahinter der Kolk.
    BoulderStep,
    /// Sturzmasse eines Uferanbruchs: frische Blöcke auf einem Fächer aus
    /// Feinmaterial; Prallhang bei −X, Fluss bei +X.
    BankSlump,
    /// Geröllzunge auf dem Schwemmkegel, talab nach +X: Stirn und Ränder grob.
    FanTongue,
}

impl AggregateKind {
    pub const ALL: [AggregateKind; 9] = [
        AggregateKind::Talus,
        AggregateKind::BoulderBar,
        AggregateKind::GravelPatch,
        AggregateKind::DriftLine,
        AggregateKind::SurfBlocks,
        AggregateKind::ShingleBeach,
        AggregateKind::BoulderStep,
        AggregateKind::BankSlump,
        AggregateKind::FanTongue,
    ];

    /// Vorschlag für den Instanz-Maßstab in Welteinheiten.
    pub fn world_size(self) -> [f32; 2] {
        match self {
            AggregateKind::Talus => [0.5, 1.2],
            AggregateKind::BoulderBar => [0.4, 1.0],
            AggregateKind::GravelPatch => [0.2, 0.5],
            AggregateKind::DriftLine => [0.3, 0.7],
            AggregateKind::SurfBlocks => [0.5, 1.2],
            AggregateKind::ShingleBeach => [0.25, 0.6],
            AggregateKind::BoulderStep => [0.4, 1.0],
            AggregateKind::BankSlump => [0.4, 0.9],
            AggregateKind::FanTongue => [0.4, 1.0],
        }
    }

    /// Wasserlinie bei einem Haufen dieser Höhe; `None` abseits vom Wasser.
    fn waterline(self, height: f32) -> Option<Waterline> {
        let line = |level: f32, splash: f32, toward: [f32; 2], shore: f32| {
            Some(Waterline { level: level * height, splash: splash * height, toward, shore })
        };
        match self {
            AggregateKind::Talus | AggregateKind::FanTongue => None,
            // Mitten im Fluss: die Köpfe schauen heraus.
            AggregateKind::BoulderBar => line(0.45, 0.80, [1.0, 0.0], -1.0),
            // Nur bei Hochwasser überströmt.
            AggregateKind::GravelPatch => line(0.0, 0.50, [0.0, 1.0], 0.20),
            AggregateKind::DriftLine => line(0.0, 0.25, [0.0, 1.0], 0.10),
            AggregateKind::SurfBlocks => line(0.18, 0.55, [1.0, 0.0], -0.35),
            AggregateKind::ShingleBeach => line(0.0, 0.60, [1.0, 0.0], 0.10),
            // `level` ist das Unterwasser, über die Krone schießt es bis `splash`.
            AggregateKind::BoulderStep => line(0.12, 0.70, [1.0, 0.0], -1.0),
            AggregateKind::BankSlump => line(0.05, 0.30, [1.0, 0.0], 0.18),
        }
    }
}

/// Kolk hinter einer Blockstufe: Vorschlag für eine Mulde im Flussbett
/// (Ellipse in der Ebene y = 0, Mesh-Maßstab).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scour {
    /// Mitte (x, z).
    pub center: [f32; 2],
    /// Halbachsen (längs, quer zum Fluss).
    pub half: [f32; 2],
    /// Tiefe unter y = 0.
    pub depth: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aggregate<M = Mesh> {
    pub kind: AggregateKind,
    pub variant: usize,
    pub seed: u64,
    /// Zahl der Einzelkörper.
    pub bodies: usize,
    /// [`LODS`] Stufen; die letzte fasst die Körper zu wenigen
    /// Buckeln zusammen.
    pub lods: Vec<M>,
    pub bounds: Sphere,
    pub waterline: Option<Waterline>,
    pub scour: Option<Scour>,
}

/// Körper der Haufen sind im Bild klein und bekommen eine knappere Kette.
const BUDGETS: [usize; LODS] = [340, 92, 26, 10];
/// Buckel der letzten Stufe und Ecken je Buckel (je 2·V − 4 Dreiecke).
const LUMPS: usize = 7;
const LUMP_CORNERS: usize = 8;

struct Stone {
    solid: Solid,
    lods: Vec<Mesh>,
    bounds: Sphere,
}

/// Formen, aus denen ein Haufen wählt; alle Varianten teilen sich einen Satz.
type Pool = Vec<Stone>;

/// Bauplan eines Vorrats.
struct Recipe;

impl Recipe {
    fn list(kind: AggregateKind, variant: usize, seed: u64) -> Vec<(Body, Pose)> {
        use RockKind::*;
        use SizeClass::*;
        let list: Vec<(RockKind, f32, SizeClass)> = match kind {
            AggregateKind::Talus => {
                let rock = [Talus, Bedded, Slate, Granite][variant % 4];
                let mut list: Vec<_> =
                    (0..7).map(|k| (rock, 0.05 + 0.05 * k as f32, if k < 4 { Cobble } else { Gravel })).collect();
                list.extend([(Talus, 0.1, Gravel), (Talus, 0.25, Gravel)]);
                list
            }
            AggregateKind::BoulderBar => vec![
                (River, 0.35, Boulder),
                (River, 0.6, Boulder),
                (Granite, 0.75, Cobble),
                (Granite, 0.95, Cobble),
                (Moraine, 0.8, Gravel),
                (River, 0.8, Cobble),
                (River, 0.9, Cobble),
                (Talus, 0.8, Gravel),
            ],
            AggregateKind::GravelPatch => {
                (0..9).map(|k| (River, 0.55 + 0.05 * k as f32, if k % 3 == 0 { Cobble } else { Gravel })).collect()
            }
            AggregateKind::DriftLine => {
                (0..7).map(|k| (River, 0.6 + 0.05 * k as f32, if k % 2 == 0 { Cobble } else { Gravel })).collect()
            }
            AggregateKind::SurfBlocks => vec![
                (Coast, 0.05, Boulder),
                (Coast, 0.30, Boulder),
                (Coast, 0.60, Boulder),
                (Granite, 0.55, Cobble),
                (River, 0.55, Boulder),
                (River, 0.75, Cobble),
                (River, 0.90, Cobble),
                (Shingle, 0.80, Cobble),
            ],
            AggregateKind::ShingleBeach => {
                (0..9).map(|k| (Shingle, 0.60 + 0.05 * k as f32, if k % 3 == 0 { Cobble } else { Gravel })).collect()
            }
            AggregateKind::BoulderStep => vec![
                (Granite, 0.35, Boulder),
                (Granite, 0.55, Boulder),
                (Granite, 0.75, Boulder),
                (Moraine, 0.60, Cobble),
                (River, 0.40, Boulder),
                (River, 0.60, Cobble),
                (River, 0.80, Cobble),
                (Talus, 0.60, Gravel),
            ],
            AggregateKind::BankSlump => vec![
                (Talus, 0.0, Boulder),
                (Bedded, 0.05, Cobble),
                (Granite, 0.05, Cobble),
                (Talus, 0.1, Cobble),
                (Talus, 0.0, Gravel),
                (Bedded, 0.1, Gravel),
                (Talus, 0.2, Gravel),
            ],
            AggregateKind::FanTongue => vec![
                (River, 0.25, Boulder),
                (Moraine, 0.45, Cobble),
                (Talus, 0.55, Cobble),
                (River, 0.35, Cobble),
                (River, 0.50, Gravel),
                (Talus, 0.50, Gravel),
                (River, 0.60, Gravel),
            ],
        };
        let salt = |k: usize| seed.wrapping_mul(977).wrapping_add(k as u64 + 100 * kind as u64);
        let mut out: Vec<_> = list
            .into_iter()
            .enumerate()
            .map(|(k, (rock, rounding, size))| kinds::build(rock, rounding, size, salt(k)))
            .collect();
        match kind {
            AggregateKind::DriftLine => out.extend((0..4).map(|k| kinds::stick(salt(k)))),
            // Feinmaterial steht als letztes im Vorrat.
            AggregateKind::BankSlump => out.push(kinds::fan(salt(50), 0.13, 0.46)),
            AggregateKind::FanTongue => out.push(kinds::fan(salt(50), 0.085, 0.30)),
            _ => {}
        }
        out
    }

    fn cook((body, pose): &(Body, Pose)) -> Stone {
        let (solid, lods, ..) = solidify(body.clone(), *pose, BUDGETS, 0.036);
        let bounds = bounds(&lods);
        Stone { solid, lods, bounds }
    }

    /// Nur die Halde wechselt mit der Variante das Gestein.
    fn key(kind: AggregateKind, variant: usize) -> usize {
        if kind == AggregateKind::Talus { variant % 4 } else { 0 }
    }
}

struct Placed<'a> {
    stone: &'a Stone,
    turn: Quat,
    scale: f32,
    at: Vec3,
    tone: f32,
}

impl Placed<'_> {
    fn out(&self, p: Vec3) -> Vec3 {
        self.at + self.turn * (p * self.scale)
    }

    fn into(&self, p: Vec3) -> Vec3 {
        self.turn.inverse() * (p - self.at) / self.scale
    }

    fn center(&self) -> Vec3 {
        self.out(self.stone.bounds.center.into())
    }
}

/// Vereinigung aller Körper.
struct Pile<'a> {
    placed: Vec<Placed<'a>>,
    centers: Vec<(Vec3, f32)>,
}

impl<'a> Pile<'a> {
    fn new(placed: Vec<Placed<'a>>) -> Self {
        let centers = placed.iter().map(|b| (b.center(), b.stone.bounds.radius * b.scale)).collect();
        Pile { placed, centers }
    }

    fn nearest(&self, p: Vec3) -> (f32, usize) {
        let mut best = (f32::INFINITY, 0);
        for (i, (c, r)) in self.centers.iter().enumerate() {
            if p.distance(*c) - r < best.0 {
                let b = &self.placed[i];
                let d = b.stone.solid.distance(b.into(p)) * b.scale;
                if d < best.0 {
                    best = (d, i);
                }
            }
        }
        best
    }
}

impl Shape for Pile<'_> {
    fn distance(&self, p: Vec3) -> f32 {
        self.nearest(p).0
    }

    fn gradient(&self, p: Vec3, eps: f32) -> Vec3 {
        let b = &self.placed[self.nearest(p).1];
        b.turn * b.stone.solid.gradient(b.into(p), eps / b.scale)
    }

    fn surface(&self, p: Vec3) -> (Surface, Vec3, u32) {
        let b = &self.placed[self.nearest(p).1];
        let (face, tone, seed) = b.stone.solid.surface(b.into(p));
        (face, tone * b.tone, seed)
    }

    fn grain(&self, p: Vec3) -> f32 {
        self.placed[self.nearest(p).1].scale
    }
}

/// Oberkante des bisherigen Haufens.
struct Bed {
    top: Vec<f32>,
}

const CELLS: usize = 150;
const REACH: f32 = 0.75;

impl Bed {
    fn cell(p: Vec3) -> Option<usize> {
        let u = ((p.x + REACH) / (2.0 * REACH) * CELLS as f32).floor();
        let v = ((p.z + REACH) / (2.0 * REACH) * CELLS as f32).floor();
        let n = CELLS as f32;
        (u >= 0.0 && v >= 0.0 && u < n && v < n).then_some(v as usize * CELLS + u as usize)
    }

    /// Proben auf der Oberfläche eines Körpers, dichter als das Raster.
    fn probes(b: &Placed) -> Vec<Vec3> {
        let mesh = &b.stone.lods[1];
        let mut out = vec![];
        for t in mesh.indices.as_chunks::<3>().0 {
            let p = [t[0], t[1], t[2]].map(|i| b.out(mesh.vertices[i as usize].position.into()));
            let long = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
            let n = (long / (1.4 * REACH / CELLS as f32)).ceil() as usize;
            for i in 0..=n {
                for j in 0..=n - i {
                    let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                    out.push(p[0] * (1.0 - u - v) + p[1] * u + p[2] * v);
                }
            }
        }
        out
    }

    /// So weit muss der Körper gehoben werden, bis er aufliegt.
    fn lift(&self, probes: &[Vec3]) -> f32 {
        probes.iter().map(|p| Self::cell(*p).map_or(0.0, |c| self.top[c]) - p.y).fold(f32::MIN, f32::max)
    }

    fn add(&mut self, probes: &[Vec3]) {
        for p in probes {
            if let Some(c) = Self::cell(*p) {
                self.top[c] = self.top[c].max(p.y);
            }
        }
    }

    /// Mittlere Neigung unter einer Stelle.
    fn normal(&self, at: Vec3, radius: f32) -> Vec3 {
        let h = |dx: f32, dz: f32| {
            (0..5)
                .map(|k| {
                    let s = (k as f32 - 2.0) * 0.35 * radius;
                    let q = at + Vec3::new(dx * radius + dz.abs() * s, 0.0, dz * radius + dx.abs() * s);
                    Self::cell(q).map_or(0.0, |c| self.top[c])
                })
                .sum::<f32>()
                / 5.0
        };
        Vec3::new(h(-1.0, 0.0) - h(1.0, 0.0), 2.0 * radius, h(0.0, -1.0) - h(0.0, 1.0)).normalize()
    }
}

/// Wunsch für den nächsten Körper.
struct Wish {
    stone: usize,
    size: f32,
    x: f32,
    z: f32,
    turn: Quat,
    /// Anteil, mit dem er sich an die Neigung darunter anlegt.
    lean: f32,
    /// So weit rutscht er (in Körperlängen), um tiefer zu liegen. 0: er steht
    /// fest am Platz auf dem Boden, Nachbarn verkeilen sich mit ihm.
    slide: f32,
    sink: f32,
}

fn wishes(kind: AggregateKind, stones: usize, rng: &mut Rng) -> Vec<Wish> {
    let yaw = |rng: &mut Rng| Quat::from_rotation_y(rng.unit() * TAU);
    let mut out = vec![];
    match kind {
        AggregateKind::Talus => {
            let count = rng.count(32, 38);
            for k in 0..count {
                // Von unten nach oben gelegt: das Feine liegt auf dem Groben.
                let x = 0.42 - 0.90 * (k as f32 / count as f32).powf(0.95) + rng.sym(0.07);
                let down = smooth(-0.5, 0.45, x);
                let spread = mix2(0.16, 0.46, down);
                let size = mix2(0.10, 0.285, down.powf(1.2)) * rng.range(0.62, 1.22);
                let z = rng.sym(spread) * rng.range(0.7, 1.0);
                // Platten legen sich hangparallel, die lange Achse hangab.
                let turn = Quat::from_rotation_y(rng.sym(0.9) + if rng.chance(0.5) { TAU / 2.0 } else { 0.0 });
                let turn = Quat::from_axis_angle(rng.dir(), rng.unit() * 0.30) * turn;
                out.push(Wish { stone: rng.count(0, stones - 1), size, x, z, turn, lean: 0.8, slide: 0.6, sink: 0.14 });
            }
        }
        AggregateKind::BoulderBar => {
            // Erst die Ecksteine, dann füllt Kleineres die Lücken.
            let keys = rng.count(6, 7);
            for k in 0..keys {
                let z = (k as f32 + 0.5) / keys as f32 * 0.92 - 0.46 + rng.sym(0.03);
                let turn = Quat::from_axis_angle(rng.dir(), 0.22 * rng.unit()) * yaw(rng);
                let size = rng.range(0.19, 0.31);
                out.push(Wish {
                    stone: rng.count(0, 4),
                    size,
                    x: rng.sym(0.055),
                    z,
                    turn,
                    lean: 0.2,
                    slide: 0.6,
                    sink: 0.26,
                });
            }
            for _ in 0..rng.count(13, 17) {
                let turn = Quat::from_axis_angle(rng.dir(), 0.5 * rng.unit()) * yaw(rng);
                let size = rng.range(0.055, 0.15);
                // Im Strömungsschatten (+X) sammelt sich mehr.
                let x = rng.range(-0.13, 0.17);
                out.push(Wish {
                    stone: rng.count(2, stones - 1),
                    size,
                    x,
                    z: rng.sym(0.48),
                    turn,
                    lean: 0.7,
                    slide: 0.6,
                    sink: 0.20,
                });
            }
        }
        AggregateKind::GravelPatch => {
            // Stromab zuerst: jeder Stein lehnt sich an den nächsten unter ihm.
            let count = 40;
            for k in 0..count {
                let x = 0.42 - 0.86 * k as f32 / (count - 1) as f32 + rng.sym(0.04);
                let size = mix2(0.215, 0.10, smooth(-0.45, 0.4, x)) * rng.range(0.70, 1.2);
                let half = 0.36 * (1.0 - (x / 0.56).powi(2)).max(0.05).sqrt();
                // Zeilen im Goldenen Schnitt statt Zufall: gleichmäßig dicht.
                let z = half * (2.0 * (k as f32 * 0.618_034 + rng.sym(0.08)).rem_euclid(1.0) - 1.0);
                // Lange Achse quer zur Strömung, Fläche stromauf geneigt.
                let across = Quat::from_rotation_y(TAU * 0.25 + rng.sym(0.55));
                let dip = Quat::from_rotation_z(rng.range(0.28, 0.62)) * Quat::from_rotation_x(rng.sym(0.15));
                let stone = rng.count(0, stones - 1);
                out.push(Wish { stone, size, x, z, turn: dip * across, lean: 0.0, slide: 0.6, sink: 0.22 });
            }
        }
        AggregateKind::DriftLine => {
            let line = |x: f32, seed: u32| 0.055 * noise(Vec3::new(x * 3.0, 0.2, 5.1), seed);
            let bow = rng.next() as u32;
            for k in 0..rng.count(26, 31) {
                let x = -0.46 + 0.92 * (k as f32 * 0.618_034).fract();
                let size = rng.range(0.045, 0.125);
                let turn = Quat::from_axis_angle(rng.dir(), 0.35 * rng.unit()) * yaw(rng);
                let z = line(x, bow) + rng.sym(0.055);
                out.push(Wish { stone: rng.count(0, stones - 5), size, x, z, turn, lean: 0.8, slide: 0.6, sink: 0.18 });
            }
            for _ in 0..rng.count(4, 6) {
                let x = rng.sym(0.30);
                let turn = Quat::from_rotation_y(rng.sym(0.45)) * Quat::from_rotation_z(rng.sym(0.08));
                let size = rng.range(0.22, 0.42);
                let z = line(x, bow) + rng.sym(0.045);
                out.push(Wish { stone: stones - rng.count(1, 4), size, x, z, turn, lean: 0.9, slide: 0.6, sink: 0.02 });
            }
        }
        AggregateKind::SurfBlocks => {
            // Wenige große Blöcke, die Hohlkehle zur See gedreht.
            let keys = rng.count(3, 4);
            for k in 0..keys {
                let z = (k as f32 + 0.5) / keys as f32 * 0.84 - 0.42 + rng.sym(0.05);
                let size = rng.range(0.70, 1.25) * 1.05 / keys as f32;
                let turn = Quat::from_rotation_y(rng.sym(0.55));
                let x = -0.06 + rng.sym(0.13);
                out.push(Wish { stone: rng.count(0, 2), size, x, z, turn, lean: 0.0, slide: 0.0, sink: 0.04 });
            }
            // Am Fuß rundes Geröll, seewärts mehr; mitgerissene Kleinblöcke.
            for _ in 0..rng.count(20, 26) {
                let turn = Quat::from_axis_angle(rng.dir(), 0.35 * rng.unit()) * yaw(rng);
                let size = rng.range(0.045, 0.15);
                let x = rng.range(-0.24, 0.34);
                let stone = rng.count(3, stones - 1);
                // Weit rutschen: auf den Blöcken selbst bleibt nichts liegen.
                out.push(Wish { stone, size, x, z: rng.sym(0.46), turn, lean: 0.8, slide: 2.5, sink: 0.24 });
            }
        }
        AggregateKind::ShingleBeach => {
            // Vom Wasser zum Wall gelegt, jede Scheibe lehnt an der vorigen.
            let count = 40;
            for k in 0..count {
                let x = 0.22 - 0.44 * k as f32 / (count - 1) as f32 + rng.sym(0.025);
                let size = mix2(0.225, 0.110, smooth(-0.24, 0.20, x)) * rng.range(0.80, 1.15);
                let z = 0.47 * (2.0 * (k as f32 * 0.618_034 + rng.sym(0.06)).rem_euclid(1.0) - 1.0);
                // Brandung kommt von +X: die Scheiben fallen seewärts ein.
                let dip = Quat::from_rotation_z(-rng.range(0.16, 0.42)) * Quat::from_rotation_x(rng.sym(0.12));
                let turn = dip * Quat::from_rotation_y(TAU * 0.25 + rng.sym(0.6));
                out.push(Wish { stone: rng.count(0, stones - 1), size, x, z, turn, lean: 0.0, slide: 0.6, sink: 0.16 });
            }
        }
        AggregateKind::BoulderStep => {
            // Riegel als flacher Bogen gegen die Strömung, dicht an dicht.
            let keys = rng.count(4, 5);
            let arch = |z: f32| 0.35 * z * z - 0.05;
            for k in 0..keys {
                let z = (k as f32 + 0.5) / keys as f32 * 0.92 - 0.46 + rng.sym(0.02);
                let turn = Quat::from_axis_angle(rng.dir(), 0.16 * rng.unit()) * yaw(rng);
                let size = rng.range(1.15, 1.55) / keys as f32;
                let x = arch(z) + rng.sym(0.03);
                out.push(Wish { stone: rng.count(0, 4), size, x, z, turn, lean: 0.0, slide: 0.0, sink: 0.22 });
            }
            // Zweite Lage: verkeilt auf den Lücken.
            for k in 0..keys - 1 {
                let z = (k as f32 + 1.0) / keys as f32 * 0.90 - 0.45 + rng.sym(0.03);
                let turn = Quat::from_axis_angle(rng.dir(), 0.30 * rng.unit()) * yaw(rng);
                let size = rng.range(0.13, 0.24);
                let x = arch(z) - rng.range(0.0, 0.08);
                out.push(Wish { stone: rng.count(0, 5), size, x, z, turn, lean: 0.7, slide: 0.25, sink: 0.30 });
            }
            // Oberwasser: Kleines staut sich an. Unterwasser: Kranz um den Kolk.
            for k in 0..rng.count(16, 20) {
                let turn = Quat::from_axis_angle(rng.dir(), 0.4 * rng.unit()) * yaw(rng);
                let (x, z, size) = if k % 3 < 2 {
                    let z = rng.sym(0.46);
                    (arch(z) - rng.range(0.10, 0.22), z, rng.range(0.05, 0.12))
                } else {
                    let a = rng.sym(1.35);
                    (0.14 + 0.30 * a.cos(), 0.44 * a.sin(), rng.range(0.05, 0.10))
                };
                out.push(Wish { stone: rng.count(3, stones - 1), size, x, z, turn, lean: 0.8, slide: 0.6, sink: 0.24 });
            }
        }
        AggregateKind::BankSlump => {
            let fan = Wish {
                stone: stones - 1,
                size: 0.90,
                x: 0.0,
                z: 0.0,
                turn: Quat::IDENTITY,
                lean: 0.0,
                slide: 0.0,
                sink: 0.0,
            };
            out.push(fan);
            for k in 0..rng.count(26, 32) {
                // Große Blöcke rollen am weitesten, Kleines bleibt oben liegen.
                let big = k < 7;
                let size = if big { rng.range(0.14, 0.27) } else { rng.range(0.035, 0.11) };
                let x = if big { rng.range(-0.08, 0.34) } else { rng.range(-0.36, 0.40) };
                let z = rng.sym(mix2(0.10, 0.40, smooth(-0.45, 0.35, x)));
                let turn = Quat::from_axis_angle(rng.dir(), 0.7 * rng.unit()) * yaw(rng);
                let stone = if big { rng.count(0, 3) } else { rng.count(3, stones - 2) };
                out.push(Wish { stone, size, x, z, turn, lean: 0.6, slide: 0.6, sink: 0.26 });
            }
        }
        AggregateKind::FanTongue => {
            let fan = Wish {
                stone: stones - 1,
                size: 0.95,
                x: 0.0,
                z: 0.0,
                turn: Quat::IDENTITY,
                lean: 0.0,
                slide: 0.0,
                sink: 0.0,
            };
            out.push(fan);
            for k in 0..39 {
                let turn = Quat::from_axis_angle(rng.dir(), 0.35 * rng.unit()) * yaw(rng);
                let (x, z, size) = if k < 13 {
                    // Stirn: ein Bogen aus dem Gröbsten.
                    let a = rng.sym(1.15);
                    (0.16 + 0.27 * a.cos() + rng.sym(0.03), 0.27 * a.sin(), rng.range(0.10, 0.19))
                } else if k < 27 {
                    // Seitliche Wälle.
                    let x = rng.range(-0.46, 0.22);
                    let side = if k % 2 == 0 { 1.0 } else { -1.0 };
                    (x, side * (mix2(0.11, 0.25, smooth(-0.5, 0.2, x)) + rng.sym(0.03)), rng.range(0.07, 0.13))
                } else {
                    let x = rng.range(-0.44, 0.30);
                    (x, rng.sym(0.13), rng.range(0.04, 0.08))
                };
                let stone = if size > 0.10 { rng.count(0, 3) } else { rng.count(2, stones - 2) };
                out.push(Wish { stone, size, x, z, turn, lean: 0.8, slide: 0.6, sink: 0.24 });
            }
        }
    }
    out
}

fn settle<'a>(pool: &'a [Stone], list: Vec<Wish>, rng: &mut Rng) -> Vec<Placed<'a>> {
    let mut bed = Bed { top: vec![0.0; CELLS * CELLS] };
    let mut placed = vec![];
    let ground = rng.next() as u32;
    for (k, w) in list.into_iter().enumerate() {
        let stone = &pool[w.stone];
        let mut best: Option<(f32, Placed, Vec<Vec3>)> = None;
        // Ein paar Rutschversuche: der Stein nimmt die tiefste Lücke.
        for t in 0..if w.slide > 0.0 { 12 } else { 1 } {
            let nudge = if t == 0 { Vec3::ZERO } else { rng.dir().with_y(0.0) * (w.slide * w.size) };
            let at = Vec3::new(w.x, 0.0, w.z) + nudge;
            let n = bed.normal(at, 0.4 * w.size);
            let turn = Quat::from_rotation_arc(Vec3::Y, Vec3::Y.lerp(n, w.lean).normalize()) * w.turn;
            let mut b = Placed { stone, turn, scale: w.size, at, tone: body_tone(ground, k as u32) };
            let mut probes = Bed::probes(&b);
            let rest =
                if w.slide > 0.0 { bed.lift(&probes) } else { -probes.iter().map(|p| p.y).fold(f32::MAX, f32::min) };
            let lift = rest - w.sink * w.size * stone.bounds.radius;
            b.at.y = lift;
            probes.iter_mut().for_each(|p| p.y += lift);
            let height = b.center().y;
            if best.as_ref().is_none_or(|b| height < b.0) {
                best = Some((height, b, probes));
            }
        }
        let (_, b, probes) = best.expect("mindestens ein Versuch");
        bed.add(&probes);
        placed.push(b);
    }
    placed
}

/// Einzelkörper zusammenlegen; Verschattung und Auflage aus dem ganzen Haufen.
fn merge(pile: &Pile, lod: usize) -> Mesh {
    let mut mesh = Mesh::default();
    for b in &pile.placed {
        // Große Körper feiner als kleine.
        let level = match (lod, b.scale) {
            (0, s) if s > 0.15 => 0,
            (0, s) if s > 0.05 => 1,
            (0, _) => 2,
            (1, s) if s > 0.17 => 1,
            (1, s) if s > 0.06 => 2,
            (1, _) => 3,
            (_, s) if s > 0.24 => 2,
            _ => 3,
        };
        let part = &b.stone.lods[level.min(LODS - 1)];
        let first = mesh.vertices.len() as u32;
        for v in &part.vertices {
            let mut v = *v;
            let p = b.out(v.position.into());
            let n = b.turn * Vec3::from(v.normal);
            (v.position, v.normal) = (p.into(), n.into());
            v.color = v.color.map(|c| (c * b.tone).min(2.0));
            v.ao = skin::ambient(pile, p.with_y(p.y.max(0.0)), n, 0.5 * (b.scale + 0.16));
            v.up = skin::cover(n, v.ao);
            mesh.vertices.push(v);
        }
        mesh.indices.extend(part.indices.iter().map(|i| i + first));
    }
    mesh
}

/// Letzte Stufe: der Haufen als wenige Buckel, je eine konvexe Hülle um die
/// Körper, die beieinander liegen.
fn lumps(pile: &Pile) -> Mesh {
    let at: Vec<Vec3> = pile.centers.iter().map(|c| c.0).collect();
    let nearest = |p: Vec3, seeds: &[Vec3]| {
        (0..seeds.len()).min_by(|&a, &b| p.distance(seeds[a]).total_cmp(&p.distance(seeds[b]))).unwrap()
    };
    // Lloyd-Schritte ab gleichmäßig aus der Liste gegriffenen Körpern.
    let mut seeds: Vec<Vec3> = (0..LUMPS).map(|k| at[k * at.len() / LUMPS]).collect();
    for _ in 0..8 {
        let group: Vec<usize> = at.iter().map(|p| nearest(*p, &seeds)).collect();
        for (k, seed) in seeds.iter_mut().enumerate() {
            let mine: Vec<Vec3> = at.iter().zip(&group).filter(|(_, g)| **g == k).map(|(p, _)| *p).collect();
            if !mine.is_empty() {
                *seed = mine.iter().sum::<Vec3>() / mine.len() as f32;
            }
        }
    }
    let (mut points, mut tris) = (vec![], vec![]);
    for k in 0..LUMPS {
        let cloud: Vec<Vec3> = pile
            .placed
            .iter()
            .filter(|b| nearest(b.center(), &seeds) == k)
            .flat_map(|b| b.stone.lods[2].vertices.iter().map(|v| b.out(v.position.into())))
            .collect();
        if cloud.is_empty() {
            continue;
        }
        let (p, t) = hull(&extremes(&cloud), LUMP_CORNERS);
        let first = points.len() as u32;
        points.extend(p);
        tris.extend(t.iter().map(|t| t.map(|i| i + first)));
    }
    skin::dress(&points, &tris, pile)
}

fn assemble(pool: &[Stone], kind: AggregateKind, variant: usize, seed: u64) -> Aggregate {
    let rng = &mut Rng::new(seed, &[kind as u64, variant as u64, 0xa66]);
    let list = wishes(kind, pool.len(), rng);
    let mut pile = Pile::new(settle(pool, list, rng));
    // Größte waagerechte Ausdehnung auf 1.
    let spread = |axis: fn(Vec3) -> f32| {
        let p =
            || pile.placed.iter().flat_map(|b| b.stone.lods[1].vertices.iter().map(|v| axis(b.out(v.position.into()))));
        (p().fold(f32::MAX, f32::min), p().fold(f32::MIN, f32::max))
    };
    let (x, z) = (spread(|p| p.x), spread(|p| p.z));
    let (shift, scale) = (Vec3::new(x.0 + x.1, 0.0, z.0 + z.1) * -0.5, 1.0 / (x.1 - x.0).max(z.1 - z.0));
    for b in &mut pile.placed {
        b.at = (b.at + shift) * scale;
        b.scale *= scale;
    }
    let pile = Pile::new(pile.placed);
    let mut lods: Vec<Mesh> = (0..LODS - 1).map(|l| merge(&pile, l)).collect();
    lods.push(lumps(&pile));
    match_look(&mut lods);
    let height = lods[0].vertices.iter().map(|v| v.position[1]).fold(0.0, f32::max);
    // Der Wasserstrahl trifft gleich hinter dem Riegel auf.
    let scour = (kind == AggregateKind::BoulderStep).then(|| {
        let at = (Vec3::new(0.18, 0.0, 0.0) + shift) * scale;
        Scour { center: [at.x, at.z], half: [0.20 * scale, 0.34 * scale], depth: 0.45 * height }
    });
    let waterline = kind.waterline(height);
    Aggregate { kind, variant, seed, bodies: pile.placed.len(), bounds: bounds(&lods), lods, waterline, scour }
}

/// Baut einen Haufen; `variant` wählt bei der Halde auch das Gestein.
pub fn generate_aggregate(kind: AggregateKind, variant: usize, seed: u64) -> Aggregate {
    let pool = on_all_cores(&Recipe::list(kind, variant, seed), Recipe::cook);
    assemble(&pool, kind, variant, seed)
}

/// Fester Satz: Arten × [`AGGREGATE_VARIANTS`] ([`aggregate_index`]).
pub fn aggregate_library(seed: u64) -> Vec<Aggregate> {
    let heaps: Vec<(AggregateKind, usize)> =
        AggregateKind::ALL.into_iter().flat_map(|k| (0..AGGREGATE_VARIANTS).map(move |v| (k, v))).collect();
    // Alle Vorräte in EINER Auftragsliste, damit kein Kern wartet.
    let mut keys: Vec<(AggregateKind, usize)> = heaps.iter().map(|&(k, v)| (k, Recipe::key(k, v))).collect();
    keys.dedup();
    let lists: Vec<_> = keys.iter().map(|&(k, v)| Recipe::list(k, v, seed)).collect();
    let mut stones = on_all_cores(&lists.iter().flatten().collect::<Vec<_>>(), |r| Recipe::cook(r)).into_iter();
    let pools: Vec<Pool> = lists.iter().map(|l| stones.by_ref().take(l.len()).collect()).collect();
    on_all_cores(&heaps, |&(kind, v)| {
        let at = keys.iter().position(|k| *k == (kind, Recipe::key(kind, v))).expect("Vorrat");
        assemble(&pools[at], kind, v, seed)
    })
}

pub fn aggregate_index(kind: AggregateKind, variant: usize) -> usize {
    kind as usize * AGGREGATE_VARIANTS + variant
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(kind: AggregateKind) -> Vec<Wish> {
        (0..6).flat_map(|v| wishes(kind, 9, &mut Rng::new(5, &[v]))).collect()
    }

    fn mean(values: impl Iterator<Item = f32>) -> f32 {
        let v: Vec<f32> = values.collect();
        v.iter().sum::<f32>() / v.len() as f32
    }

    #[test]
    fn scree_is_coarse_downhill() {
        let w = list(AggregateKind::Talus);
        let low = mean(w.iter().filter(|w| w.x > 0.2).map(|w| w.size));
        let high = mean(w.iter().filter(|w| w.x < -0.2).map(|w| w.size));
        assert!(low > 1.7 * high, "unten {low}, oben {high}");
    }

    #[test]
    fn gravel_dips_upstream_and_fines_downstream() {
        let w = list(AggregateKind::GravelPatch);
        assert!(w.iter().all(|w| (w.turn * Vec3::Y).x < -0.15), "Steine müssen stromauf einfallen");
        let head = mean(w.iter().filter(|w| w.x < -0.2).map(|w| w.size));
        let tail = mean(w.iter().filter(|w| w.x > 0.2).map(|w| w.size));
        assert!(head > 1.3 * tail, "Kopf {head}, Ende {tail}");
    }

    #[test]
    fn shingle_dips_seaward_and_is_sorted() {
        let w = list(AggregateKind::ShingleBeach);
        assert!(w.iter().all(|w| (w.turn * Vec3::Y).x > 0.1), "Scheiben müssen seewärts einfallen");
        let berm = mean(w.iter().filter(|w| w.x < -0.12).map(|w| w.size));
        let sea = mean(w.iter().filter(|w| w.x > 0.12).map(|w| w.size));
        assert!(berm > 1.5 * sea, "Wall {berm}, Wasser {sea}");
    }

    #[test]
    fn tongue_front_is_coarse() {
        let w = list(AggregateKind::FanTongue);
        let stones = || w.iter().filter(|w| w.size < 0.9);
        let front = mean(stones().filter(|w| w.x > 0.30).map(|w| w.size));
        let core = mean(stones().filter(|w| w.x < 0.1 && w.z.abs() < 0.10).map(|w| w.size));
        assert!(front > 1.6 * core, "Stirn {front}, Kern {core}");
    }
}
