//! Bauanleitungen der Gesteinsarten: welche Kluftscharen, wie viele Zellen,
//! wie die Kanten brechen.
//!
//! Materialrahmen: Y ist die Schichtnormale, X die längste Kluftrichtung.

use crate::field::{Body, Cell, Notch, Plane, Rills, Strike};
use crate::rng::{Rng, mix2, noise, sphere};
use crate::solid::Pose;
use crate::{RockKind, SizeClass, Surface};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

use Surface::{Bedding, Fresh, Weathered};

pub(crate) fn build(kind: RockKind, r: f32, size: SizeClass, seed: u64) -> (Body, Pose) {
    let rng = &mut Rng::new(seed, &[kind as u64, size as u64]);
    match kind {
        RockKind::Granite => granite(r, size, rng),
        RockKind::Bedded => bedded(r, size, rng),
        RockKind::Slate => slate(r, size, rng),
        RockKind::River => river(r, size, false, rng),
        RockKind::Shingle => river(r, size, true, rng),
        RockKind::Talus => talus(r, size, rng),
        RockKind::Moraine => moraine(r, size, rng),
        RockKind::Knob => knob(r, rng),
        RockKind::Ledge => ledge(r, rng),
        RockKind::Coast => coast(r, rng),
    }
}

/// Bruchfläche: frisch, solange der Stein jung ist.
fn broken(r: f32, rng: &mut Rng) -> Surface {
    if rng.unit() > r * 2.2 { Fresh } else { Weathered }
}

fn grey(rng: &mut Rng, spread: f32) -> Vec3 {
    let (v, w) = (1.0 + rng.sym(spread), rng.sym(spread * 0.35));
    Vec3::new(v * (1.0 + w), v, v * (1.0 - w))
}

fn c_tone(tone: Vec3, rng: &mut Rng) -> Vec3 {
    tone * (1.0 + rng.sym(0.05))
}

/// So weit greifen Nachbarlagen ineinander: mehr als das Relief abträgt, sonst
/// entstehen Tunnel in den Fugen.
const LAP: f32 = 0.0045;

/// Vier Seiten zweier Kluftscharen, dazu Deckel und Boden.
struct Block {
    /// Außennormalen der vier Seiten.
    sides: [Vec3; 4],
}

impl Block {
    /// `skew`: Winkel zwischen den Scharen weicht so weit von 90° ab.
    fn new(rng: &mut Rng, skew: f32, tilt: f32) -> Self {
        let a = PI * 0.5 + rng.sym(skew);
        let z = Vec3::new(a.cos(), 0.0, a.sin());
        Block { sides: [Vec3::X, Vec3::NEG_X, z, -z].map(|n| rng.tilt(n, tilt)) }
    }
}

/// Bricht Ecken und Kanten des Polyeders: je eine Ebene, `depth` tief.
fn chip(cell: &mut Cell, count: usize, depth: (f32, f32), r: f32, rng: &mut Rng) {
    for _ in 0..count {
        let corners = cell.corners();
        if corners.is_empty() {
            return;
        }
        let mid = corners.iter().sum::<Vec3>() / corners.len() as f32;
        let p = corners[rng.count(0, corners.len() - 1)];
        // Normale zwischen der Eckrichtung und einer der Flächen: die
        // Fase läuft an einer Kante entlang statt die Ecke zu kappen.
        let side = cell.planes[rng.count(0, cell.planes.len() - 1)].n;
        let along = if side.dot(p - mid) > 0.0 { side * rng.range(0.2, 1.0) } else { Vec3::ZERO };
        let n = rng.tilt(((p - mid).normalize_or(Vec3::Y) + along).normalize(), 0.45);
        let top = corners.iter().map(|c| c.dot(n)).fold(f32::MIN, f32::max);
        let face = broken(r, rng);
        cell.planes.push(Plane::new(n, top - rng.range(depth.0, depth.1), face));
    }
}

/// Bricht große Flächen in flach gegeneinander geneigte Teilflächen.
fn facet(cell: &mut Cell, count: usize, r: f32, rng: &mut Rng) {
    let corners = cell.corners();
    let n = cell.planes.len();
    for _ in 0..count {
        let old = cell.planes[rng.count(0, n - 1)];
        let n = (old.n + rng.dir() * rng.range(0.16, 0.34)).normalize();
        let top = corners.iter().map(|c| c.dot(n)).fold(f32::MIN, f32::max);
        cell.planes.push(Plane::new(n, top - rng.range(0.03, 0.075), broken(r, rng)));
    }
}

/// Gestufte Bruchfläche, die Stufen längs `along`. Unter 5 mm je Meter lohnt
/// sie nicht.
fn gouge(p: Plane, along: Vec3, depth: f32, rng: &mut Rng) -> Plane {
    let fields = [rng.range(2.6, 4.2), rng.range(1.6, 2.8)];
    let seed = rng.next() as u32;
    if depth > 0.005 { p.stepped(along, fields, depth, seed) } else { p }
}

/// Treppenbruch: an der Kante zweier Flächen fehlt ein Keil entlang der Klüfte.
fn step(cell: &mut Cell, r: f32, depth: (f32, f32), rng: &mut Rng) {
    let n = cell.planes.len();
    for _ in 0..12 {
        let (a, b) = (cell.planes[rng.count(0, n - 1)], cell.planes[rng.count(0, n - 1)]);
        if a.n.dot(b.n).abs() > 0.45 || a.n.y < -0.5 || b.n.y < -0.5 {
            continue;
        }
        let (na, nb) = (rng.tilt(a.n, 0.10), rng.tilt(b.n, 0.10));
        let (fa, fb) = (broken(r, rng), broken(r, rng));
        cell.steps.push([
            Plane::new(na, a.h - rng.range(depth.0, depth.1), fa),
            Plane::new(nb, b.h - rng.range(depth.0, depth.1) * 1.8, fb),
        ]);
        return;
    }
}

/// Ungeteilter Kern unter den Klüften: sie bleiben Kerben, keine Schlitze.
fn core(hull: &Cell, depth: f32) -> Cell {
    let mut c = hull.clone();
    c.planes.iter_mut().for_each(|p| p.h -= depth);
    c.steps.clear();
    c.tone *= 0.85;
    c
}

/// Muscheliger Ausbruch an einer Kante.
fn scoop(cell: &Cell, rng: &mut Rng) -> (Vec3, f32) {
    let corners = cell.corners();
    let a = corners[rng.count(0, corners.len() - 1)];
    let mid = corners.iter().sum::<Vec3>() / corners.len() as f32;
    let b = corners[rng.count(0, corners.len() - 1)];
    let p = a.lerp(b, 0.25);
    let out = rng.tilt((p - mid).normalize_or(Vec3::Y), 0.5);
    let radius = rng.range(0.9, 2.2);
    (p + out * (radius - rng.range(0.04, 0.075)), radius)
}

/// Massiges Hartgestein: wenige große Kluftflächen, dicke Kanten; mit der
/// Verwitterung werden daraus Wollsäcke mit abplatzenden Schalen.
fn granite(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.28, 0.42), rng.range(0.32, 0.45));
    let block = Block::new(rng, 0.30, 0.17);
    let caps = [rng.tilt(Vec3::Y, 0.16), rng.tilt(Vec3::NEG_Y, 0.10)];
    // Auch der Wollsack bleibt ein Quader: gerundete Kanten, flache Seiten.
    let rho = mix2(0.018, 0.125, r);
    let hull = |rng: &mut Rng| {
        let mut planes: Vec<Plane> = block
            .sides
            .iter()
            .zip([half.x, half.x, half.z, half.z])
            .map(|(n, h)| {
                let p = Plane::new(*n, h * rng.range(0.93, 1.0), Weathered);
                gouge(p, Vec3::Y, 0.034 * (1.0 - r), rng)
            })
            .collect();
        planes.extend(caps.map(|n| Plane::new(n, half.y, Weathered)));
        planes
    };
    let mut whole = Cell::new(hull(rng), rho);
    let young = 1.0 - 0.75 * r;
    facet(&mut whole, if r < 0.5 { rng.count(1, 3) } else { 0 }, r, rng);
    chip(&mut whole, rng.count(1, 3), (0.08 * young, 0.17 * young), r, rng);
    let cracks = match size {
        SizeClass::Boulder => rng.count(1, 2),
        SizeClass::Cobble if r > 0.5 => 1,
        SizeClass::Cobble => rng.count(0, 1),
        SizeClass::Gravel => 0,
    };
    // Bankungsklüfte teilen den Block in Säcke übereinander.
    let mut stops = vec![-half.y * 1.3];
    for k in 0..cracks {
        let at = (k as f32 + 1.0) / (cracks as f32 + 1.0) * 2.0 - 1.0;
        stops.push(half.y * (at + rng.sym(0.25)));
    }
    stops.push(half.y * 1.3);
    let mut cells = vec![];
    for w in stops.windows(2) {
        let mut c = whole.clone();
        let lap = 0.35 * rho + 0.018 * (1.0 - 0.6 * r);
        if cracks > 0 {
            for p in &mut c.planes {
                p.h -= rng.range(0.0, 0.045);
            }
            c.planes.push(Plane::new(Vec3::Y, w[1] + lap, Weathered));
            c.planes.push(Plane::new(Vec3::NEG_Y, lap - w[0], Weathered));
            (c.lo, c.hi) = (w[0] - lap, w[1] + lap);
        }
        chip(&mut c, rng.count(1, 3), (0.03, 0.07), r, rng);
        if r < 0.7 && rng.chance(0.75) {
            step(&mut c, r, (0.045, 0.09), rng);
        }
        c.tone = grey(rng, 0.05);
        cells.push(c);
    }
    if cracks > 0 {
        cells.push(core(&whole, 0.075));
    }
    let mut body = Body::new(cells, r, rng.next() as u32);
    body.relief = [(0.006 + 0.010 * r, 4.0), (0.003 * r, 13.0)];
    body.facets = (0.030 * (1.0 - r).powi(2), 2.6);
    if r > 0.25 {
        body.shell = 0.017;
        body.pits = [0.015 * r, 4.4, 0.35 * half.y];
    }
    (body, Pose::Free)
}

/// Gebanktes Sedimentgestein: jede Bank bricht an eigenen Klüften, weiche
/// Lagen weichen zurück. Die Fugen sind Geometrie.
fn bedded(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let (count, height) = match size {
        SizeClass::Gravel => (rng.count(2, 3), rng.range(0.22, 0.38)),
        SizeClass::Cobble => (rng.count(3, 4), rng.range(0.28, 0.48)),
        SizeClass::Boulder => (rng.count(4, 6), rng.range(0.38, 0.62)),
    };
    let depth = rng.range(0.34, 0.47);
    let block = Block::new(rng, 0.28, 0.05);
    let weights: Vec<f32> = (0..count).map(|_| rng.range(0.45, 1.5)).collect();
    let sum: f32 = weights.iter().sum();
    let hard = rng.count(0, 1);
    // Treppe: nach oben springt eine Seite Bank für Bank zurück.
    let (stair, tread) = (rng.count(0, 3), rng.range(0.03, 0.10) * (1.0 - 0.6 * r));
    let corner = (rng.range(0.2, 1.3) + PI * 0.5 * rng.count(0, 3) as f32, rng.range(0.42, 0.52));
    let mut y = -height * 0.5;
    let mut cells = vec![];
    for (k, w) in weights.iter().enumerate() {
        let (lo, hi) = (y, y + height * w / sum);
        y = hi;
        let soft = k % 2 != hard && *w < 1.05;
        let recess = if soft { rng.range(0.015, 0.045) } else { 0.0 };
        let mut planes = vec![];
        for (s, n) in block.sides.iter().enumerate() {
            let reach = if s < 2 { 0.5 } else { depth };
            let back = if s == stair { tread * k as f32 } else { 0.0 };
            let face = if rng.unit() > r * 1.6 && !soft { Fresh } else { Weathered };
            planes.push(Plane::new(rng.tilt(*n, 0.035), reach - recess - back + rng.sym(0.022), face));
        }
        let (a, b) = corner;
        let cut = b + rng.sym(0.03) - recess;
        planes.push(Plane::new(Vec3::new(a.cos(), 0.0, a.sin()), cut, broken(r, rng)));
        let rho = mix2(0.006, 0.045, r).min(0.30 * (hi - lo));
        let lap = 0.25 * rho + LAP;
        planes.push(Plane::new(Vec3::Y, hi + lap, Bedding));
        planes.push(Plane::new(Vec3::NEG_Y, lap - lo, Bedding));
        let mut c = Cell::new(planes, rho);
        (c.lo, c.hi) = (lo - lap, hi + lap);
        if !soft {
            chip(&mut c, rng.count(1, 2), (0.025, 0.06), r, rng);
        }
        if k + 1 == count && rng.chance(0.7) {
            // Oberste Bank nur noch halb da.
            let side = block.sides[rng.count(0, 3)];
            c.planes.push(Plane::new(rng.tilt(side, 0.25).with_y(0.0), rng.range(0.02, 0.22), broken(r, rng)));
        }
        c.tone = grey(rng, 0.045) * if soft { Vec3::new(0.90, 0.86, 0.80) } else { Vec3::new(1.04, 1.03, 1.01) };
        // Dicke Bänke sind quer geklüftet: Quader statt Bretter.
        if !soft && size != SizeClass::Gravel && rng.chance(0.55) {
            let side = if rng.chance(0.75) { 0 } else { 2 };
            let n = rng.tilt(block.sides[side], 0.12);
            let at = rng.sym(0.24);
            let mut other = c.clone();
            for (cell, s) in [(&mut c, 1.0), (&mut other, -1.0)] {
                for p in cell.planes.iter_mut().take(4) {
                    p.h -= rng.range(0.0, 0.035);
                }
                cell.planes.push(Plane::new(n * s, at * s + lap, Weathered));
                cell.tone = c_tone(cell.tone, rng);
            }
            cells.push(other);
        }
        cells.push(c);
    }
    let mut hull: Vec<Plane> = block
        .sides
        .iter()
        .zip([0.51, 0.51, depth + 0.01, depth + 0.01])
        .map(|(n, h)| Plane::new(*n, h, Weathered))
        .collect();
    hull.extend([Plane::new(Vec3::Y, height * 0.51, Bedding), Plane::new(Vec3::NEG_Y, height * 0.51, Bedding)]);
    let mut hull = Cell::new(hull, mix2(0.006, 0.19, r.powf(1.2)));
    chip(&mut hull, 2, (0.03, 0.10), r, rng);
    let mut body = Body::new(cells, r, rng.next() as u32);
    body.envelope = Some(hull);
    body.relief = [(0.004, 4.0), (0.0, 1.0)];
    // Karren: Lösungsrillen laufen über die Oberkante der angewitterten Bank.
    if size != SizeClass::Gravel && r > 0.15 {
        let mut lines = vec![];
        let mut x = -0.46;
        while x < 0.46 {
            let from = rng.range(-0.25, 0.15);
            lines.push([x, rng.range(0.045, 0.070), from, 0.7]);
            x += rng.range(0.16, 0.27);
        }
        let plane = Plane::new(Vec3::Y, height * 0.5, Bedding);
        body.rills = Some(Rills {
            across: Vec3::X,
            along: Vec3::Z,
            plane,
            reach: 0.075,
            depth: 0.024 * (1.0 - 0.6 * r),
            lines,
            wobble: 0.05,
        });
    }
    (body, Pose::Free)
}

/// Schiefer: viele dünne Lagen, jede mit eigenem splittrigem Umriss.
fn slate(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let (layers, thick) = match size {
        SizeClass::Gravel => (rng.count(3, 4), rng.range(0.10, 0.15)),
        SizeClass::Cobble => (rng.count(5, 6), rng.range(0.14, 0.20)),
        SizeClass::Boulder => (rng.count(7, 9), rng.range(0.20, 0.30)),
    };
    let depth = rng.range(0.24, 0.40);
    let cells = sheets(layers, thick, depth, r, rng);
    let mut body = Body::new(cells, r, rng.next() as u32);
    let mut hull = vec![Plane::new(Vec3::Y, thick * 0.52, Bedding), Plane::new(Vec3::NEG_Y, thick * 0.52, Bedding)];
    for k in 0..10 {
        let a = TAU * (k as f32 + rng.sym(0.3)) / 10.0;
        let n = Vec3::new(a.cos(), 0.0, a.sin());
        let h = Vec3::new(0.56 * n.x, 0.0, (depth + 0.06) * n.z).length();
        hull.push(Plane::new(n, h, Weathered));
    }
    body.envelope = Some(Cell::new(hull, mix2(0.003, 0.09, r)));
    body.relief = [(0.003, 6.0), (0.0, 1.0)];
    body.wave = (0.022, 2.3);
    let dip = match size {
        SizeClass::Gravel => rng.range(0.0, 0.10),
        SizeClass::Cobble => rng.range(0.08, 0.26),
        SizeClass::Boulder => rng.range(0.16, 0.42),
    };
    (body, Pose::Dipping(dip))
}

/// Stapel dünner Lagen um y = 0.
fn sheets(layers: usize, thick: f32, depth: f32, r: f32, rng: &mut Rng) -> Vec<Cell> {
    // Gemeinsamer spitzer Umriss, den jede Lage leicht verfehlt.
    let sides = rng.count(5, 6);
    let turn = rng.unit() * TAU;
    let outline: Vec<(Vec3, f32)> = (0..sides)
        .map(|k| {
            let a = turn + TAU * (k as f32 + rng.sym(0.28)) / sides as f32;
            let n = Vec3::new(a.cos(), 0.0, a.sin());
            (n, Vec3::new(0.5 * n.x, 0.0, depth * n.z).length() * rng.range(0.80, 1.0))
        })
        .collect();
    let weights: Vec<f32> = (0..layers).map(|_| rng.range(0.5, 1.5)).collect();
    let sum: f32 = weights.iter().sum();
    let mut y = -thick * 0.5;
    let peel = rng.unit() * TAU;
    let mut cells = vec![];
    for (k, w) in weights.iter().enumerate() {
        let (lo, hi) = (y, y + thick * w / sum);
        y = hi;
        let rho = mix2(0.003, 0.016, r).min(0.30 * (hi - lo));
        let lap = 0.25 * rho + LAP;
        let mut planes = vec![Plane::new(Vec3::Y, hi + lap, Bedding), Plane::new(Vec3::NEG_Y, lap - lo, Bedding)];
        for (n, h) in &outline {
            planes.push(Plane::new(rng.tilt(*n, 0.10), h + rng.sym(0.028), broken(r * 0.6, rng)));
        }
        // Obere Lagen sind abgeblättert: jede endet ein Stück früher.
        let left = layers - 1 - k;
        if left < layers / 2 {
            let a = peel + rng.sym(0.5);
            let n = Vec3::new(a.cos(), 0.0, a.sin());
            let reach = Vec3::new(0.5 * n.x, 0.0, depth * n.z).length();
            planes.push(Plane::new(n, reach * (-0.25 + 1.9 * (left as f32 + rng.unit()) / layers as f32), Fresh));
        }
        let mut c = Cell::new(planes, rho);
        (c.lo, c.hi) = (lo - lap, hi + lap);
        c.tone = grey(rng, 0.10);
        cells.push(c);
    }
    cells
}

/// Flussgeröll: dreiachsiges Ellipsoid, von alten Bruchflächen angeschnitten
/// und verrundet; je runder, desto weniger ist von ihnen zu ahnen. `flat`:
/// Strandgeröll, das die Brandung zu Scheiben schiebt statt rollt.
fn river(r: f32, size: SizeClass, flat: bool, rng: &mut Rng) -> (Body, Pose) {
    let count = [13, 11, 9][size as usize];
    let half = if flat {
        Vec3::new(0.5, rng.range(0.085, 0.145), rng.range(0.35, 0.47))
    } else {
        Vec3::new(0.5, rng.range(0.17, 0.29), rng.range(0.31, 0.44))
    };
    // Alte Bruchflächen schneiden das Ellipsoid an, Blöcke mehr als Kies.
    let cut = [0.90, 0.86, 0.80][size as usize] + 0.06 * r;
    let spin = Quat::from_rotation_y(rng.unit() * TAU);
    let mut planes: Vec<Plane> = sphere(count)
        .map(|d| {
            let n = rng.tilt(spin * d, 0.5);
            Plane::new(n, (n * half).length() * rng.range(cut, 1.03), Weathered)
        })
        .collect();
    if r < 0.5 && rng.chance(0.4) {
        // Unterwegs zerbrochen: eine frische Fläche.
        let n = Vec3::new(rng.sym(1.0), rng.range(-0.2, 0.4), rng.sym(1.0)).normalize_or(Vec3::X);
        planes.push(Plane::new(n, (n * half).length() * rng.range(0.55, 0.75), Fresh));
    }
    let mut cell = Cell::new(planes, mix2(0.035, 0.14, r) * if flat { 0.55 } else { 1.0 });
    cell.egg = Some((half, Weathered));
    cell.tone = grey(rng, 0.03);
    let mut body = Body::new(vec![cell], r, rng.next() as u32);
    body.relief = [(0.008 * (1.1 - r), 3.2), (0.0015, 9.0)];
    (body, Pose::Free)
}

/// Sturzschutt: ein Keil. Zwei große Bruchflächen laufen auf eine Schneide zu,
/// die Klüfte dazwischen sind schiefwinklig; auch gerundet bleibt er schief.
fn talus(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.26, 0.38), rng.range(0.24, 0.40));
    let block = Block::new(rng, 0.70, 0.30);
    let depth = 0.045 * (1.0 - 0.7 * r);
    let mut planes: Vec<Plane> = block
        .sides
        .iter()
        .zip([half.x, half.x, half.z, half.z])
        .map(|(n, h)| Plane::new(*n, h * rng.range(0.85, 1.0), broken(r, rng)))
        .collect();
    // Der Keil: die Oberseite fällt zur Schneide (+X) steil ab.
    let wedge = Vec3::new(rng.range(0.45, 0.80), 1.0, rng.sym(0.35));
    let top = Plane::new(wedge, half.y * rng.range(0.62, 0.85), broken(r, rng));
    planes.push(gouge(top, Vec3::Z, depth, rng));
    planes.push(Plane::new(rng.tilt(Vec3::NEG_Y, 0.25), half.y * 0.8, broken(r, rng)));
    planes.push(Plane::new(rng.tilt(Vec3::Y, 0.20), half.y, broken(r, rng)));
    let mut cell = Cell::new(planes, mix2(0.004, 0.060, r));
    facet(&mut cell, rng.count(1, 3), r, rng);
    chip(&mut cell, rng.count(2, 3), (0.09, 0.22), r, rng);
    chip(&mut cell, rng.count(2, 4), (0.03, 0.07), r, rng);
    let steps = if size == SizeClass::Gravel { rng.count(0, 1) } else { rng.count(1, 3) };
    for _ in 0..steps {
        step(&mut cell, r, (0.045, 0.10), rng);
    }
    cell.tone = grey(rng, 0.04);
    let scoops = (0..rng.count(1, 3)).map(|_| scoop(&cell, rng)).collect();
    let mut body = Body::new(vec![cell], r, rng.next() as u32);
    body.scoops = scoops;
    body.relief = [(0.005, 4.0), (0.0, 1.0)];
    body.facets = (0.050 * (1.0 - 0.7 * r), 3.3);
    (body, Pose::Free)
}

/// Moränenblock: Bügeleisenform, geschliffene Flächen mit parallelen Kritzern
/// (Eisfluss +X), Leeseite abgebrochen.
fn moraine(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.21, 0.30), rng.range(0.29, 0.38));
    let mut planes = vec![];
    // Spitze Nase stromauf (−X): zwei Schliffe treffen sich, davor eine Fase.
    for a in [-0.80f32, 0.0, 0.80] {
        let a = a + rng.sym(0.12);
        let n = Vec3::new(-a.cos(), if a.abs() < 0.3 { 0.75 } else { rng.range(0.0, 0.25) }, a.sin());
        planes.push(Plane::new(n, (n.normalize() * half).length() * if a.abs() < 0.3 { 0.90 } else { 0.80 }, Bedding));
    }
    planes.push(Plane::new(Vec3::new(0.12, 0.10, 1.0), half.z, Weathered));
    planes.push(Plane::new(Vec3::new(0.12, 0.05, -1.0), half.z, Weathered));
    // Lee: steil abgerissen.
    planes.push(Plane::new(rng.tilt(Vec3::new(1.0, 0.15, 0.3), 0.2), 0.46, broken(r, rng)));
    planes.push(Plane::new(rng.tilt(Vec3::new(1.0, 0.25, -0.5), 0.2), 0.46, broken(r, rng)));
    // Der große Schliff fällt zur Nase hin ab.
    let polish = Plane::new(Vec3::new(-0.22 + rng.sym(0.08), 1.0, rng.sym(0.18)), half.y * 0.88, Bedding);
    planes.push(polish);
    planes.push(Plane::new(rng.tilt(Vec3::NEG_Y, 0.08), half.y, Weathered));
    // Kanten sind gekappt, die Facetten bleiben auch gerundet eben.
    let mut cell = Cell::new(planes, mix2(0.025, 0.075, r));
    facet(&mut cell, 2, r, rng);
    chip(&mut cell, rng.count(1, 2), (0.05, 0.10), r, rng);
    if r < 0.6 {
        step(&mut cell, r, (0.045, 0.08), rng);
    }
    cell.tone = grey(rng, 0.04);
    let mut body = Body::new(vec![cell], r, rng.next() as u32);
    body.relief = [(0.009, 3.4), (0.0, 1.0)];
    body.facets = (0.012 * (1.0 - r), 2.8);
    if size != SizeClass::Gravel {
        let along = (Vec3::X - polish.n * polish.n.x).normalize();
        let along = (Quat::from_axis_angle(polish.n, rng.sym(0.25)) * along).normalize();
        let lines = (0..rng.count(5, 7))
            .map(|k| {
                let from = rng.range(-0.55, 0.0);
                let at = -0.27 + 0.085 * k as f32 + rng.sym(0.025);
                [at, rng.range(0.022, 0.036), from, from + rng.range(0.45, 0.9)]
            })
            .collect();
        body.rills = Some(Rills {
            across: along.cross(polish.n).normalize(),
            along,
            plane: polish,
            reach: 0.05,
            depth: 0.010 * (1.0 - 0.6 * r),
            lines,
            wobble: 0.0,
        });
    }
    (body, Pose::Free)
}

/// Anstehender Felskopf: Bankung und zwei steile Kluftscharen zerlegen ihn in
/// Quader. Je Kluftsäule fehlen oben verschieden viele, die Flanken sind also
/// gestuft; obenauf liegt eine verwitterte Kappe. Die flache Seite zeigt nach
/// −X (hangauf).
fn knob(r: f32, rng: &mut Rng) -> (Body, Pose) {
    let block = Block::new(rng, 0.28, 0.06);
    let [x, _, z, _] = block.sides;
    let foot = 0.18;
    let levels = rng.count(4, 5);
    let top = rng.range(0.40, 0.52);
    // Ungleiche Kluftabstände.
    let cuts = |n: usize, half: f32, rng: &mut Rng| -> Vec<f32> {
        let w: Vec<f32> = (0..n).map(|_| rng.range(0.70, 1.35)).collect();
        let sum: f32 = w.iter().sum();
        let mut at = vec![-half];
        for w in w {
            at.push(at[at.len() - 1] + 2.0 * half * w / sum);
        }
        at
    };
    let (cols, rows) = (3, rng.count(2, 3));
    let (xs, zs) = (cuts(cols, 0.5, rng), cuts(rows, rng.range(0.38, 0.47), rng));
    let beds = cuts(levels, 0.5, rng);
    let floor = |k: usize| -foot + (top + foot) * (beds[k] + 0.5);
    // Säulenhöhe in Bänken: Gipfel aus der Mitte gerückt, Ränder niedriger.
    let peak = (rng.range(0.4, 0.75) * (cols - 1) as f32, rng.range(0.2, 0.8) * (rows - 1) as f32);
    // Weiche Bänke weichen an allen Säulen zurück: die Bankung läuft durch.
    let soft: Vec<f32> = (0..levels).map(|k| if k % 2 == 1 { rng.range(0.018, 0.034) } else { 0.0 }).collect();
    let mut tall: Vec<Vec<usize>> = (0..cols)
        .map(|i| {
            (0..rows)
                .map(|j| {
                    let away = (i as f32 - peak.0).hypot(j as f32 - peak.1);
                    let lost = (1.15 * away + rng.range(-0.75, 0.45)).round().max(0.0) as usize;
                    (levels - lost.min(levels - 1)).max(2)
                })
                .collect()
        })
        .collect();
    // Keine Zinnen: eine Säule ragt höchstens eine Bank über ihre Nachbarn.
    for _ in 0..levels {
        for i in 0..cols {
            for j in 0..rows {
                let mut most = 0;
                for (a, b) in [(i + 1, j), (i.wrapping_sub(1), j), (i, j + 1), (i, j.wrapping_sub(1))] {
                    most = most.max(tall.get(a).and_then(|c| c.get(b)).copied().unwrap_or(0));
                }
                tall[i][j] = tall[i][j].min(most + 1);
            }
        }
    }
    let height = |i: isize, j: isize| -> usize {
        let inside = i >= 0 && j >= 0 && (i as usize) < cols && (j as usize) < rows;
        if inside { tall[i as usize][j as usize] } else { 0 }
    };
    let rho = mix2(0.008, 0.050, r);
    // Nachbarn greifen weit genug ineinander, dass keine Tunnel bleiben.
    let lap = 0.3 * rho + 0.022;
    let mut cells = vec![];
    for i in 0..cols {
        for j in 0..rows {
            let near = [height(i as isize + 1, j as isize), height(i as isize - 1, j as isize)];
            let side = [height(i as isize, j as isize + 1), height(i as isize, j as isize - 1)];
            let open = [near[0], near[1], side[0], side[1]];
            let dirs = [x, -x, z, -z];
            let ends = [xs[i + 1], -xs[i], zs[j + 1], -zs[j]];
            for (k, &recess) in soft.iter().enumerate().take(tall[i][j]) {
                let cap = k + 1 == tall[i][j];
                let mut planes = vec![];
                for s in 0..4 {
                    // Freie Seiten springen vor und zurück, hangauf (−X) weicht
                    // jede Bank deutlich zurück.
                    let free = open[s] <= k;
                    let back = if free {
                        recess + rng.range(-0.010, 0.016) + if s == 1 { 0.022 * k as f32 } else { 0.0 }
                    } else {
                        -lap
                    };
                    let face = if free { broken(r, rng) } else { Weathered };
                    let p = Plane::new(if free { rng.tilt(dirs[s], 0.05) } else { dirs[s] }, ends[s] - back, face);
                    planes.push(if free { gouge(p, Vec3::Y, 0.026 * (1.0 - 0.8 * r), rng) } else { p });
                }
                let (lo, hi) = (floor(k) - lap, floor(k + 1) + if cap { rng.sym(0.014) } else { lap });
                planes.push(Plane::new(Vec3::NEG_Y, -lo, Weathered));
                planes.push(Plane::new(if cap { rng.tilt(Vec3::Y, 0.09) } else { Vec3::Y }, hi, Bedding));
                let mut c = Cell::new(planes, if cap && k + 1 == levels { 2.2 * rho } else { rho });
                (c.lo, c.hi) = (lo, hi);
                if cap || rng.chance(0.4) {
                    chip(&mut c, rng.count(0, 2), (0.02, 0.06), r, rng);
                }
                c.tone = grey(rng, 0.055);
                cells.push(c);
            }
        }
    }
    // Hülle: Ecken gekappt, mit der Verwitterung rund.
    let mut hull = vec![
        Plane::new(Vec3::NEG_Y, foot + 0.02, Weathered),
        Plane::new(rng.tilt(Vec3::Y, 0.10), top + 0.01, Weathered),
    ];
    for k in 0..8 {
        let a = TAU * (k as f32 + rng.sym(0.25)) / 8.0;
        let n = Vec3::new(a.cos(), rng.range(0.10, 0.34), a.sin()).normalize();
        let reach = Vec3::new(0.56 * n.x, 0.56 * n.y, (zs[rows] + 0.06) * n.z).length();
        hull.push(Plane::new(n, reach * rng.range(0.96, 1.08), broken(r, rng)));
    }
    let mut body = Body::new(cells, r, rng.next() as u32);
    body.envelope = Some(Cell::new(hull, mix2(0.010, 0.17, r)));
    body.relief = [(0.005, 3.6), (0.0, 1.0)];
    body.facets = (0.012 * (1.0 - r), 3.0);
    body.pits = [0.008 + 0.010 * r, 4.4, top - 0.12];
    (body, Pose::Rooted(rng.range(0.03, 0.14), foot / (top + foot)))
}

/// Schichtrippe: einfallende Bänke, die im Streichen (Z) auskeilen und an ein
/// bis zwei Querklüften versetzt sind. Ihre Köpfe stehen verschieden weit aus
/// dem Hang.
fn ledge(r: f32, rng: &mut Rng) -> (Body, Pose) {
    let count = rng.count(5, 6);
    let dip = rng.range(0.40, 0.90);
    let height = rng.range(0.62, 0.78);
    let weights: Vec<f32> = (0..count).map(|_| rng.range(0.4, 1.6)).collect();
    let sum: f32 = weights.iter().sum();
    let block = Block::new(rng, 0.25, 0.08);
    let depth = rng.range(0.42, 0.52);
    // Querklüfte und der Sprung dahinter.
    let mut faults = vec![[rng.range(-0.16, 0.02), rng.range(0.035, 0.075) * if rng.chance(0.5) { 1.0 } else { -1.0 }]];
    if rng.chance(0.5) {
        faults.push([rng.range(0.16, 0.26), -faults[0][1] * rng.range(0.5, 1.3)]);
    }
    let mut ends = vec![-depth];
    ends.extend(faults.iter().map(|f| f[0]));
    ends.push(depth);
    let mut y = -height * 0.5;
    let mut cells = vec![];
    for w in &weights {
        let (lo, hi) = (y, y + height * w / sum);
        y = hi;
        let soft = hi - lo < 0.09;
        let rho = mix2(0.006, 0.045, r).min(0.30 * (hi - lo));
        let lap = 0.25 * rho + LAP;
        let head = rng.sym(0.10);
        for (s, z) in ends.windows(2).enumerate() {
            let back = if soft { rng.range(0.04, 0.075) } else { 0.0 };
            let mut planes = vec![Plane::new(Vec3::Y, hi + lap, Bedding), Plane::new(Vec3::NEG_Y, lap - lo, Bedding)];
            // Köpfe (+X) und Rücken; je Kluftkörper eigener Vorsprung, zum
            // auskeilenden Ende hin kürzer.
            let run = 0.10 * s as f32;
            for (k, n) in block.sides[..2].iter().enumerate() {
                let reach = [0.50, 0.52 + head][k] - back - run + rng.sym(0.045);
                let p = Plane::new(rng.tilt(*n, 0.12), reach, broken(r, rng));
                planes.push(gouge(p, Vec3::Z, 0.030 * (1.0 - 0.7 * r), rng));
            }
            let (first, last) = (s == 0, s + 2 == ends.len());
            let gap = |rim: bool, rng: &mut Rng| if rim { rng.sym(0.045) - back } else { lap };
            planes.push(Plane::new(if last { block.sides[2] } else { Vec3::Z }, z[1] + gap(last, rng), broken(r, rng)));
            planes.push(Plane::new(
                if first { block.sides[3] } else { Vec3::NEG_Z },
                gap(first, rng) - z[0],
                broken(r, rng),
            ));
            let mut c = Cell::new(planes, rho);
            (c.lo, c.hi) = (lo - lap, hi + lap);
            if !soft {
                chip(&mut c, rng.count(0, 2), (0.03, 0.08), r, rng);
            }
            c.tone = grey(rng, 0.05) * if soft { Vec3::new(0.88, 0.84, 0.79) } else { Vec3::ONE };
            cells.push(c);
        }
    }
    let hull = sphere(14)
        .map(|d| {
            let n = rng.tilt(d, 0.25);
            Plane::new(n, (n * Vec3::new(0.64, height * 0.70, depth * 1.30)).length() * 1.08, Weathered)
        })
        .collect();
    let hull = Cell::new(hull, mix2(0.010, 0.13, r));
    // Kern mit ebenen Seiten, damit hinter weichen Lagen kein Loch gähnt.
    let run = 0.10 * faults.len() as f32;
    let mut inner: Vec<Plane> = block
        .sides
        .iter()
        .zip([0.36 - run, 0.36 - run, depth - 0.12, depth - 0.12])
        .map(|(n, h)| Plane::new(*n, h, Weathered))
        .collect();
    inner.extend([Vec3::Y, Vec3::NEG_Y].map(|n| Plane::new(n, height * 0.5 - 0.02, Weathered)));
    let mut inner = Cell::new(inner, 0.01);
    inner.tone = Vec3::new(0.80, 0.77, 0.73);
    cells.push(inner);
    let mut body = Body::new(cells, r, rng.next() as u32);
    body.envelope = Some(hull);
    body.relief = [(0.004, 4.0), (0.0, 1.0)];
    body.wave = (0.014, 1.4);
    body.strike = Some(Strike { thin: rng.range(0.42, 0.62), faults });
    (body, Pose::Rooted(dip, 0.36))
}

/// Küstenblock: oben kantiges Hartgestein, in Höhe des Meeresspiegels eine
/// Hohlkehle (+X seewärts tiefer), darunter ein rund geschliffener Fuß.
fn coast(r: f32, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.34, 0.48), rng.range(0.34, 0.46));
    let block = Block::new(rng, 0.35, 0.10);
    let depth = 0.036 * (1.0 - 0.7 * r);
    let mut planes: Vec<Plane> = block
        .sides
        .iter()
        .zip([half.x, half.x, half.z, half.z])
        .map(|(n, h)| gouge(Plane::new(*n, h * rng.range(0.90, 1.0), broken(r, rng)), Vec3::Y, depth, rng))
        .collect();
    // Die Oberseite fällt landwärts ab, der Überhang schaut zur See.
    let roof = Vec3::new(rng.range(-0.38, 0.10), 1.0, rng.sym(0.25));
    planes.push(gouge(Plane::new(roof, half.y * 0.86, Weathered), Vec3::Z, 0.6 * depth, rng));
    planes.push(Plane::new(Vec3::NEG_Y, half.y, Weathered));
    let mut cell = Cell::new(planes, mix2(0.010, 0.050, r));
    chip(&mut cell, rng.count(2, 4), (0.06, 0.15), r, rng);
    if r < 0.8 {
        step(&mut cell, r, (0.05, 0.10), rng);
    }
    cell.tone = grey(rng, 0.05);
    let mut body = Body::new(vec![cell], r, rng.next() as u32);
    body.relief = [(0.006, 3.6), (0.0, 1.0)];
    body.facets = (0.024 * (1.0 - r), 3.0);
    body.pits = [0.012 + 0.014 * r, 3.8, 0.35 * half.y];
    let cut = 0.10;
    let y = half.y * (-1.0 + 2.0 * cut) + rng.range(0.19, 0.25);
    let foot = 0.13 / body.cells[0].rho;
    body.notch = Some(Notch { y, half: rng.range(0.10, 0.14), depth: rng.range(0.09, 0.13), foot });
    (body, Pose::Rooted(0.0, cut))
}

/// Feinmaterial: flacher Fächer aus Erde und Grus, Spitze nach −X, der Rand
/// läuft auf den Boden aus. Kein Einzelstein, nur Unterlage in Haufen.
pub(crate) fn fan(seed: u64, height: f32, width: f32) -> (Body, Pose) {
    let rng = &mut Rng::new(seed, &[0xfa]);
    // Vom Ellipsoid schaut nur die Kappe über den Boden.
    let half = Vec3::new(0.62, height / 0.40, width / 0.80);
    let ground = 0.60 * half.y;
    let mut planes = vec![Plane::new(Vec3::NEG_Y, 0.0, Surface::Soil), Plane::new(Vec3::Y, half.y, Surface::Soil)];
    planes.extend([Vec3::X, Vec3::NEG_X].map(|n| Plane::new(n, half.x, Surface::Soil)));
    // Zur Spitze hin schmal, dort flach geböscht.
    for s in [-1.0f32, 1.0] {
        let n = Vec3::new(-0.50, 1.6, s).normalize();
        planes.push(Plane::new(n, n.dot(Vec3::new(-0.46, ground, 0.03 * s)), Surface::Soil));
    }
    let mut cell = Cell::new(planes, 0.06);
    cell.egg = Some((half, Surface::Soil));
    let mut body = Body::new(vec![cell], 0.0, rng.next() as u32);
    body.relief = [(0.022, 5.0), (0.010, 12.0)];
    (body, Pose::Rooted(0.0, 0.60))
}

/// Treibholz für den Spülsaum: gebogener, entrindeter Knüppel.
pub(crate) fn stick(seed: u64) -> (Body, Pose) {
    let rng = &mut Rng::new(seed, &[0x57]);
    let radius = rng.range(0.035, 0.055);
    let mut planes: Vec<Plane> = (0..6)
        .map(|k| {
            let a = TAU * (k as f32 + rng.sym(0.2)) / 6.0;
            // Zum Wipfel hin dünner.
            Plane::new(Vec3::new(0.03, a.cos(), a.sin()), radius, Surface::Wood)
        })
        .collect();
    planes.push(Plane::new(rng.tilt(Vec3::X, 0.6), 0.5, Surface::Wood));
    planes.push(Plane::new(rng.tilt(Vec3::NEG_X, 0.4), 0.5, Surface::Wood));
    let mut cell = Cell::new(planes, 0.012);
    cell.tone = grey(rng, 0.06);
    let mut body = Body::new(vec![cell], 0.6, rng.next() as u32);
    body.bend = rng.sym(0.05);
    body.relief = [(0.006, 7.0), (0.0, 1.0)];
    (body, Pose::Free)
}

/// Bevorzugte Größenklasse einer Variante der Bibliothek.
pub(crate) fn default_size(kind: RockKind, seed: u64) -> SizeClass {
    let turn = seed % 3;
    match kind {
        RockKind::Knob | RockKind::Ledge | RockKind::Coast => SizeClass::Boulder,
        RockKind::River => [SizeClass::Gravel, SizeClass::Cobble, SizeClass::Boulder][turn as usize],
        RockKind::Shingle => [SizeClass::Gravel, SizeClass::Cobble, SizeClass::Gravel][turn as usize],
        _ => [SizeClass::Boulder, SizeClass::Cobble, SizeClass::Boulder][turn as usize],
    }
}

/// Fleckrauschen je Körper, damit gleiche Formen im Haufen verschieden wirken.
pub(crate) fn body_tone(seed: u32, k: u32) -> f32 {
    1.0 + 0.07 * noise(Vec3::new(k as f32 * 1.7, 0.4, 0.9), seed)
}
