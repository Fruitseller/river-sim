//! Bestands-Körper: ein Stück Kronendach aus vielen Bäumen als EIN Mesh, für
//! Entfernungen, in denen eine Krone nur noch wenige Bildpunkte hat.
//!
//! Die Kronen stammen aus der Baum-Bibliothek, sind also dieselben, die nah
//! als Einzelbäume stehen: LOD0 trägt die Splitter aus dem sichtbaren Teil
//! ihres LOD2 vor einer dunklen Kappe, LOD1 weniger davon, LOD2 nur noch die
//! Kappe. Dazwischen schließt ein Sockel den Blick auf den Boden.

use crate::plan::{mix, smooth};
use crate::rng::Rng;
use crate::{
    CrownHull, LIBRARY_VARIANTS, Mesh, Species, Sphere, Tree, Vertex, bounds, calibrate, hull, library, library_index,
    measure, on_all_cores,
};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// Kantenlänge der quadratischen Kachel, in Höhen eines reifen Waldbaums. Die
/// Kronenfüße liegen in ±`STAND_TILE`/2 um den Ursprung.
pub const STAND_TILE: f32 = 1.4;
/// LOD-Stufen je Körper.
pub const STAND_LODS: usize = 3;
/// Varianten je Bestand: erst [`STAND_CLOSED`] geschlossene, dann Ränder.
pub const STAND_VARIANTS: usize = 4;
/// Zahl der geschlossenen Varianten; ab hier fällt der Saum nach +X.
pub const STAND_CLOSED: usize = 2;

/// Dreiecke, die LOD0 und LOD1 mit Splittern auffüllen.
const BUDGET: [usize; 2] = [1400, 560];

/// Bestandstypen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum StandKind {
    /// Fichte mit Tanne: gezackte, dunkle Spitzenreihe.
    Spruce,
    /// Lärche mit Fichte: heller, lichter gezackt.
    Larch,
    /// Kiefer: flache Schirme auf einer Höhe.
    Pine,
    /// Krummholz-Teppich, etwa 0,25 hoch.
    MountainPine,
    /// Buche mit Ahorn: wolkig, geschlossen.
    Beech,
    /// Bergmischwald: Spitzen über Kuppeln.
    Mixed,
    /// Birke mit Kiefer: Vorwald.
    Birch,
    /// Weichholzaue: Weide und Erle, einzelne Pappeln ragen heraus.
    Riparian,
    /// Hartholzaue: Eiche, Esche, Ahorn.
    Hardwood,
    /// Gebüsch, etwa 0,25 hoch.
    Shrub,
}

struct Recipe {
    /// Abstand der Kronenfüße.
    spacing: f32,
    trees: &'static [Species],
    /// Arten im Waldmantel.
    mantle: &'static [Species],
}

impl StandKind {
    pub const ALL: [StandKind; 10] = [
        StandKind::Spruce,
        StandKind::Larch,
        StandKind::Pine,
        StandKind::MountainPine,
        StandKind::Beech,
        StandKind::Mixed,
        StandKind::Birch,
        StandKind::Riparian,
        StandKind::Hardwood,
        StandKind::Shrub,
    ];

    /// Arten der Kronen, häufige mehrfach; die erste gibt den Ton an.
    pub fn species(self) -> &'static [Species] {
        self.recipe().trees
    }

    fn recipe(self) -> Recipe {
        use Species::*;
        let (spacing, trees, mantle): (f32, &[Species], &[Species]) = match self {
            StandKind::Spruce => (0.36, &[Spruce, Spruce, Fir, Spruce, Fir], &[Spruce, Shrub]),
            StandKind::Larch => (0.40, &[Larch, Larch, Spruce, Larch], &[Larch, MountainPine]),
            StandKind::Pine => (0.44, &[Pine], &[Pine, Shrub]),
            StandKind::MountainPine => (0.30, &[MountainPine], &[MountainPine]),
            StandKind::Beech => (0.56, &[Beech, Beech, Maple, Beech], &[Shrub, Maple]),
            StandKind::Mixed => (0.46, &[Spruce, Beech, Fir, Maple, Beech], &[Shrub, Birch]),
            StandKind::Birch => (0.40, &[Birch, Birch, Pine, Birch], &[Shrub, Birch]),
            StandKind::Riparian => (0.44, &[Willow, Alder, Willow, Poplar, Alder, Willow], &[Willow, Shrub]),
            StandKind::Hardwood => (0.56, &[Oak, Ash, Oak, Maple, Ash], &[Shrub, Alder]),
            StandKind::Shrub => (0.30, &[Shrub], &[Shrub]),
        };
        Recipe { spacing, trees, mantle }
    }
}

/// Ein Stück Kronendach. `M` wie bei [`Tree`].
#[derive(Clone, Debug, PartialEq)]
pub struct Stand<M = Mesh> {
    pub kind: StandKind,
    pub variant: usize,
    pub seed: u64,
    /// [`STAND_LODS`] Stufen, fein nach grob.
    pub lods: Vec<M>,
    /// Hülle um die Kachelmitte, wie bei Bäumen.
    pub crown: CrownHull,
    pub bounds: Sphere,
    /// Mittlere sichtbare Albedo: Bezug, um den Körper umzufärben.
    pub albedo: [f32; 3],
}

impl<M> Stand<M> {
    /// Fällt der Saum nach +X zum Boden ab?
    pub fn is_edge(&self) -> bool {
        self.variant >= STAND_CLOSED
    }
}

/// Platz eines Körpers in [`stand_library`].
pub fn stand_index(kind: StandKind, variant: usize) -> usize {
    kind as usize * STAND_VARIANTS + variant
}

/// Fester Satz für den Renderer: [`StandKind::ALL`] × [`STAND_VARIANTS`].
/// Rechnet die Baum-Bibliothek mit; wer sie schon hat, nimmt
/// [`stands_from`].
pub fn stand_library(seed: u64) -> Vec<Stand> {
    stands_from(&library(seed), seed)
}

/// Wie [`stand_library`], aus den Bäumen von [`library`] mit demselben `seed`.
pub fn stands_from(trees: &[Tree], seed: u64) -> Vec<Stand> {
    let jobs: Vec<(StandKind, usize)> =
        StandKind::ALL.into_iter().flat_map(|k| (0..STAND_VARIANTS).map(move |v| (k, v))).collect();
    on_all_cores(&jobs, |&(kind, variant)| stand(trees, kind, variant, seed))
}

/// Eine Krone im Bestand.
struct Crown<'a> {
    tree: &'a Tree,
    foot: Vec3,
    turn: Quat,
    /// Breite und Höhe gegenüber dem Einzelbaum: im Schluss wachsen Kronen
    /// schmaler.
    scale: Vec3,
    phase: f32,
    tone: Vec3,
    /// Steht im Freien: auch der untere Teil der Krone ist zu sehen.
    open: bool,
}

impl Crown<'_> {
    fn hull(&self) -> (Vec3, Vec3) {
        let c = &self.tree.crown;
        let half = Vec3::new(c.radius, (c.top - c.base) * 0.5, c.radius) * self.scale;
        (self.foot + Vec3::Y * ((c.top + c.base) * 0.5 * self.scale.y), half.max(Vec3::splat(1e-3)))
    }

    fn vertex(&self, v: &Vertex) -> Vertex {
        let n = self.turn * Vec3::from(v.normal) / self.scale;
        Vertex {
            position: (self.foot + self.turn * Vec3::from(v.position) * self.scale).into(),
            normal: n.normalize_or(Vec3::Y).into(),
            color: (Vec3::from(v.color) * self.tone).min(Vec3::ONE).into(),
            // Jede Krone für sich, darin jeder Ast.
            phase: (self.phase + 0.3 * v.phase).fract(),
            ..*v
        }
    }
}

fn stand(trees: &[Tree], kind: StandKind, variant: usize, seed: u64) -> Stand {
    let crowns = plant(trees, kind, variant, seed);
    let edge = variant >= STAND_CLOSED;
    // Maßstab: dieselben Bäume, vollständig, nur vom Nachbarn beschattet.
    let mut whole = Mesh::default();
    for (k, c) in crowns.iter().enumerate() {
        let m = &c.tree.lods[2];
        let first = whole.vertices.len() as u32;
        whole.vertices.extend(m.vertices.iter().map(|v| c.vertex(v)));
        whole.indices.extend(m.indices.iter().map(|i| first + i));
        shade(&mut whole.vertices[first as usize..], k, &crowns);
    }
    plinth(&mut whole, &crowns, edge, 8);
    let frame = bounds(&[&whole]);
    let target = measure::look(&whole, frame.center.into(), frame.radius);
    let lods: Vec<Mesh> =
        (0..STAND_LODS).map(|lod| calibrate(|scale| body(&crowns, edge, lod, scale), &target, &frame)).collect();
    let all: Vec<&Mesh> = lods.iter().collect();
    let cover: f32 = crowns
        .iter()
        .map(|c| {
            let h = &c.tree.crown;
            let volume: f32 = h.profile.iter().map(|r| std::f32::consts::PI * r * r * (h.top - h.base) / 8.0).sum();
            volume * h.extinction * c.scale.y
        })
        .sum();
    Stand {
        kind,
        variant,
        seed,
        crown: hull(&lods, |_| false, cover),
        bounds: bounds(&all),
        albedo: target.albedo.into(),
        lods,
    }
}

/// Verteilt die Kronen auf versetzte Reihen in der Kachel. Der Randabstand ist
/// die halbe Teilung: aneinandergelegte Kacheln setzen das Muster fort.
fn plant<'a>(trees: &'a [Tree], kind: StandKind, variant: usize, seed: u64) -> Vec<Crown<'a>> {
    let recipe = kind.recipe();
    let edge = variant >= STAND_CLOSED;
    let low = recipe.trees.iter().all(|s| s.mature_height() < 0.4);
    let cols = (STAND_TILE / recipe.spacing).round() as usize;
    let rows = (STAND_TILE / (recipe.spacing * 0.866)).round() as usize;
    let step = Vec3::new(STAND_TILE / cols as f32, 0.0, STAND_TILE / rows as f32);
    let mut start = Rng::new(seed, &[kind as u64, variant as u64]);
    let shift = start.unit() * recipe.trees.len() as f32;
    let mut out = vec![];
    for j in 0..rows {
        for i in 0..cols {
            let mut r = Rng::new(seed, &[kind as u64, variant as u64, (j * cols + i) as u64]);
            let row = if j % 2 == 0 { 0.25 } else { 0.75 };
            let foot = Vec3::new(i as f32 + row + r.sym(0.33), 0.0, j as f32 + 0.5 + r.sym(0.33)) * step
                - Vec3::new(0.5, 0.0, 0.5) * STAND_TILE;
            // 0 im Bestand … 1 am Saum.
            let x = if edge { smooth(-0.15, 0.5, foot.x / STAND_TILE) } else { 0.0 };
            let mut add = |species: Species, foot: Vec3, height: f32, open: bool| {
                let tree = &trees[library_index(species, 2, (r.unit() * LIBRARY_VARIANTS as f32) as usize)];
                let wide = (0.62 * recipe.spacing / tree.crown.radius).clamp(0.6, 1.25);
                let light = r.range(0.80, 1.22);
                let warm = r.sym(0.09);
                out.push(Crown {
                    tree,
                    foot,
                    turn: Quat::from_rotation_y(r.unit() * TAU),
                    scale: Vec3::new(wide, 1.0, wide) * height * r.range(0.88, 1.10),
                    phase: r.unit(),
                    tone: Vec3::new(light * (1.0 + warm), light, light * (1.0 - warm)),
                    open,
                });
            };
            let species = recipe.trees[(j * cols + i + shift as usize) % recipe.trees.len()];
            if x > 0.72 && !low {
                // Waldmantel: drei niedrige, gestaffelte Kronen statt eines Baums.
                for (k, side) in [-0.33f32, 0.0, 0.33].into_iter().enumerate() {
                    let s = recipe.mantle[(i + j + k) % recipe.mantle.len()];
                    let ahead = if k == 1 { 0.15 } else { -0.35 };
                    let height = if k == 1 { 0.26 } else { 0.42 };
                    add(s, foot + Vec3::new(ahead, 0.0, side) * step, (height / s.mature_height()).min(1.35), true);
                }
            } else {
                add(species, foot, mix(1.0, if low { 0.45 } else { 0.62 }, x), x > 0.3);
            }
        }
    }
    out
}

/// Himmelslicht, das die Nachbarkronen durchlassen.
fn shade(vertices: &mut [Vertex], own: usize, crowns: &[Crown]) {
    let tilted = |a: f32| Vec3::new(a.cos(), 1.0, a.sin()).normalize();
    let sky = [Vec3::Y, tilted(0.4), tilted(0.4 + TAU * 0.25), tilted(0.4 + TAU * 0.5), tilted(0.4 + TAU * 0.75)];
    let hulls: Vec<(Vec3, Vec3, f32)> = crowns
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != own)
        .map(|(_, c)| (c.hull().0, c.hull().1, c.tree.crown.extinction))
        .collect();
    for v in vertices {
        let p = Vec3::from(v.position);
        let light = sky.map(|d| {
            let depth: f32 = hulls
                .iter()
                .map(|&(centre, half, sigma)| {
                    // Sehne des Strahls im Ellipsoid.
                    let (o, d) = ((p - centre) / half, d / half);
                    let (a, b, c) = (d.dot(d), o.dot(d), o.dot(o) - 1.0);
                    let root = (b * b - a * c).max(0.0).sqrt();
                    sigma * ((-b + root).max(0.0) - (-b - root).max(0.0)) / a
                })
                .sum();
            (-depth).exp()
        });
        v.ao *= light.iter().sum::<f32>() / sky.len() as f32;
    }
}

fn body(crowns: &[Crown], edge: bool, lod: usize, scale: f32) -> Mesh {
    let mut mesh = Mesh::default();
    for (k, c) in crowns.iter().enumerate() {
        let first = mesh.vertices.len();
        // Der verdeckte Unterbau fehlt.
        let h = &c.tree.crown;
        let floor = if c.open { f32::MIN } else { mix(h.base, h.top, 0.22) };
        if lod == 2 {
            cap(&mut mesh, c, crowns.len(), scale, 1.0);
        } else {
            if spire(c.tree.species) {
                for p in pieces(&c.tree.lods[3], floor) {
                    copy(&mut mesh, c, &c.tree.lods[3], &p, 0.88 * scale, 0.62);
                }
            } else if lod == 1 {
                cap(&mut mesh, c, crowns.len(), 0.72 * scale, 0.35);
            }
            let used = mesh.indices.iter().rev().take_while(|i| **i as usize >= first).count() / 3;
            let spare = (BUDGET[lod] / crowns.len()).saturating_sub(used);
            let shards = pieces(&c.tree.lods[2], floor);
            let size = shards.iter().map(|p| p.len()).sum::<usize>() as f32 / shards.len().max(1) as f32;
            let n = ((spare as f32 / size) as usize).min(shards.len());
            let grow = (shards.len() as f32 / n.max(1) as f32).sqrt().min(1.5);
            for i in 0..n {
                copy(&mut mesh, c, &c.tree.lods[2], &shards[i * shards.len() / n], grow * scale, 1.0);
            }
        }
        // Entartete Dreiecke halten die Teile einer Krone zusammen: der
        // Renderer dünnt nach zusammenhängenden Elementen aus.
        let mut last = first as u32;
        let mut links = vec![];
        for t in mesh.indices.chunks(3).filter(|t| t[0] as usize >= first) {
            let low = t[0].min(t[1]).min(t[2]);
            if low > last {
                links.extend([first as u32, low, low]);
            }
            last = last.max(t[0]).max(t[1]).max(t[2]);
        }
        mesh.indices.extend(links);
        shade(&mut mesh.vertices[first..], k, crowns);
    }
    plinth(&mut mesh, crowns, edge, if lod == 2 { 4 } else { 8 });
    mesh
}

/// Laub-Elemente eines Baums als Dreieckslisten, deren Mitte über `floor`
/// liegt. Ein Element belegt aufeinanderfolgende Vertices.
fn pieces(m: &Mesh, floor: f32) -> Vec<Vec<[u32; 3]>> {
    let mut out: Vec<Vec<[u32; 3]>> = vec![];
    let mut top = None;
    for t in m.indices.chunks(3).map(|t| [t[0], t[1], t[2]]) {
        if m.vertices[t[0] as usize].leaf < 0.5 {
            continue;
        }
        if top.is_none_or(|top| t.iter().all(|&i| i > top)) {
            out.push(vec![]);
        }
        top = top.max(t.iter().copied().max());
        if t.iter().map(|&i| m.vertices[i as usize].position[1]).sum::<f32>() / 3.0 > floor {
            out.last_mut().expect("eben angelegt").push(t);
        }
    }
    out.retain(|p| !p.is_empty());
    out
}

/// Setzt ein Element in den Bestand, um seine Mitte skaliert.
fn copy(mesh: &mut Mesh, c: &Crown, from: &Mesh, piece: &[[u32; 3]], scale: f32, dim: f32) {
    let mut used: Vec<u32> = piece.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    let place = |i: u32| Vec3::from(from.vertices[i as usize].position);
    let mid = used.iter().map(|&i| place(i)).sum::<Vec3>() / used.len() as f32;
    let first = mesh.vertices.len() as u32;
    mesh.vertices.extend(used.iter().map(|&i| {
        let v = from.vertices[i as usize];
        c.vertex(&Vertex { position: (mid + (place(i) - mid) * scale).into(), ao: v.ao * dim, ..v })
    }));
    let slot = |i: u32| first + used.binary_search(&i).expect("eigener Vertex") as u32;
    mesh.indices.extend(piece.iter().flatten().map(|&i| slot(i)));
}

fn spire(s: Species) -> bool {
    matches!(s, Species::Spruce | Species::Fir | Species::Larch)
}

/// Geschlossene Kappe einer Krone aus Zelten: Nadelbäume eine Spitze, andere
/// drei ungleiche Buckel. Sind es viele kleine Kronen, genügt einer.
fn cap(mesh: &mut Mesh, c: &Crown, crowns: usize, scale: f32, dim: f32) {
    let h = &c.tree.crown;
    let leaves = || c.tree.lods[3].vertices.iter().filter(|v| v.leaf > 0.5);
    let color = leaves().map(|v| Vec3::from(v.color)).sum::<Vec3>() / leaves().count().max(1) as f32;
    let (centre, half) = (Vec3::Y * (h.base + h.top) * 0.5, Vec3::new(h.radius, (h.top - h.base) * 0.5, h.radius));
    let mut r = Rng::new(c.phase.to_bits() as u64, &[7]);
    let spire = spire(c.tree.species);
    let humps = if spire || crowns > 16 { 1 } else { 3 };
    let spin = r.unit() * TAU;
    for k in 0..humps {
        let first = mesh.vertices.len() as u32;
        // Buckel im Einheitskörper der Krone.
        let a = spin + TAU * k as f32 / humps as f32;
        let (seat, wide, top, rim) = match (spire, humps) {
            (true, _) => (Vec3::ZERO, 0.85, 1.0, -0.70),
            (_, 1) => (Vec3::ZERO, 0.95, 0.85, -0.10),
            _ => {
                let y = [0.92, 0.70, 0.45][k] + r.sym(0.08);
                (Vec3::new(a.cos(), 0.0, a.sin()) * [0.28, 0.42, 0.50][k], r.range(0.58, 0.72), y, y - 0.85)
            }
        };
        let tone = color * if humps > 1 { r.range(0.82, 1.18) } else { 1.0 };
        for s in 0..5 {
            let b = spin + TAU * (s as f32 + r.sym(0.25)) / 4.0;
            let out = Vec3::new(b.cos(), 0.0, b.sin()) * if s == 0 { 0.0 } else { 1.0 };
            let y = if s == 0 { top } else { rim + r.sym(0.14) };
            let d = seat + out * (wide * r.range(0.82, 1.14)) + Vec3::Y * y;
            let p = centre + d * half * Vec3::new(scale, scale.min(1.0), scale);
            let up = if spire { 0.45 } else { 0.65 };
            mesh.vertices.push(c.vertex(&Vertex {
                position: p.into(),
                normal: (out + (seat + Vec3::Y * if s == 0 { 1.0 } else { up })).normalize_or(Vec3::Y).into(),
                color: tone.into(),
                ao: dim * if s == 0 { 1.0 } else { 0.30 },
                leaf: 1.0,
                wind: (0.35 * (p.y / h.top).max(0.0).powi(2) + 0.3 * d.with_y(0.0).length()).min(1.0),
                phase: 0.0,
            }));
        }
        (0..4).for_each(|s| mesh.indices.extend([first, first + 1 + (s + 1) % 4, first + 1 + s]));
    }
}

/// Dunkler Sockel zwischen den Kronen: schließt den Blick auf den Boden und
/// ist am Rand das Bestandesinnere. Er zählt als Holz: steht still und wird
/// nie ausgedünnt.
fn plinth(mesh: &mut Mesh, crowns: &[Crown], edge: bool, sides: u32) {
    let n = crowns.len() as f32;
    let color = crowns.iter().map(|c| Vec3::from(c.tree.albedo) * c.tone).sum::<Vec3>() / n * 0.4;
    // Höhe des Dachs an einer Stelle: Mittel der Kronen, nach Nähe gewichtet.
    let roof = |x: f32, z: f32| {
        let (mut sum, mut weight) = (0.0, 0.0);
        for c in crowns {
            let w = 1.0 / (0.02 + (c.foot - Vec3::new(x, 0.0, z)).length_squared());
            let h = &c.tree.crown;
            sum += w * mix(h.base, h.top, 0.28) * c.scale.y;
            weight += w;
        }
        sum / weight
    };
    let first = mesh.vertices.len() as u32;
    let mut push = |p: Vec3, n: Vec3, ao: f32| {
        mesh.vertices.push(Vertex {
            position: p.into(),
            normal: n.normalize_or(Vec3::Y).into(),
            color: color.into(),
            ao,
            leaf: 0.0,
            wind: 0.0,
            phase: 0.0,
        });
    };
    let shift = if edge { -0.12 * STAND_TILE } else { 0.0 };
    push(Vec3::new(shift, roof(shift, 0.0), 0.0), Vec3::Y, 0.10);
    for s in 0..sides {
        let a = TAU * (s as f32 + if sides == 4 { 0.5 } else { 0.0 }) / sides as f32;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        // Auf das Quadrat der Kachel gezogen.
        let r = 0.5 * STAND_TILE / out.x.abs().max(out.z.abs());
        let mut p = out * r;
        if edge {
            p.x = p.x.min(0.22 * STAND_TILE);
        }
        // Böschung statt Wand: unter den Randkronen verborgen, und zwischen
        // zwei Kacheln bleibt nur eine dunkle Fuge.
        let top = p * 0.72;
        push(top + Vec3::Y * roof(top.x, top.z), Vec3::Y, 0.10);
        push(p * 1.02 + Vec3::Y * 0.04, out * 0.5 + Vec3::Y, 0.05);
    }
    for s in 0..sides {
        let (a, b) = (first + 1 + 2 * s, first + 1 + 2 * ((s + 1) % sides));
        mesh.indices.extend([first, b, a, a, b, a + 1, b, b + 1, a + 1]);
    }
}
