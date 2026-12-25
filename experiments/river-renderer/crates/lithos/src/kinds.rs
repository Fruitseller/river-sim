//! Bauanleitungen der Gesteinsarten: welche Kluftscharen, wie viele Zellen,
//! wie die Kanten brechen.
//!
//! Materialrahmen: Y ist die Schichtnormale, X die längste Kluftrichtung.

use crate::field::{Body, Cell, Notch, Plane, Rills};
use crate::noise::{mix2, noise, sphere};
use crate::solid::Pose;
use crate::{RockKind, SizeClass, Surface};
use bake::Rng;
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

/// So weit greifen Nachbarlagen ineinander: mehr als das Relief abträgt, sonst
/// entstehen Tunnel in den Fugen.
const LAP: f32 = 0.0045;

/// Außennormalen der vier Seiten zweier Kluftscharen; Deckel und Boden setzt
/// die Gesteinsart. `skew`: Winkel zwischen den Scharen weicht so weit von 90° ab.
fn joints(rng: &mut Rng, skew: f32, tilt: f32) -> [Vec3; 4] {
    let a = PI * 0.5 + rng.sym(skew);
    let z = Vec3::new(a.cos(), 0.0, a.sin());
    [Vec3::X, Vec3::NEG_X, z, -z].map(|n| rng.tilt(n, tilt))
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
    let seed = rng.bits() as u32;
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
    let sides = joints(rng, 0.30, 0.17);
    let caps = [rng.tilt(Vec3::Y, 0.16), rng.tilt(Vec3::NEG_Y, 0.10)];
    // Auch der Wollsack bleibt ein Quader: gerundete Kanten, flache Seiten.
    let rho = mix2(0.018, 0.125, r);
    let hull = |rng: &mut Rng| {
        let mut planes: Vec<Plane> = sides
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
    let mut body = Body::new(cells, r, rng.bits() as u32);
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
    let sides = joints(rng, 0.28, 0.05);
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
        for (s, n) in sides.iter().enumerate() {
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
            let side = sides[rng.count(0, 3)];
            c.planes.push(Plane::new(rng.tilt(side, 0.25).with_y(0.0), rng.range(0.02, 0.22), broken(r, rng)));
        }
        c.tone = grey(rng, 0.045) * if soft { Vec3::new(0.90, 0.86, 0.80) } else { Vec3::new(1.04, 1.03, 1.01) };
        // Dicke Bänke sind quer geklüftet: Quader statt Bretter.
        if !soft && size != SizeClass::Gravel && rng.chance(0.55) {
            let side = if rng.chance(0.75) { 0 } else { 2 };
            let n = rng.tilt(sides[side], 0.12);
            let at = rng.sym(0.24);
            let mut other = c.clone();
            for (cell, s) in [(&mut c, 1.0), (&mut other, -1.0)] {
                for p in cell.planes.iter_mut().take(4) {
                    p.h -= rng.range(0.0, 0.035);
                }
                cell.planes.push(Plane::new(n * s, at * s + lap, Weathered));
                cell.tone *= 1.0 + rng.sym(0.05);
            }
            cells.push(other);
        }
        cells.push(c);
    }
    let mut hull: Vec<Plane> =
        sides.iter().zip([0.51, 0.51, depth + 0.01, depth + 0.01]).map(|(n, h)| Plane::new(*n, h, Weathered)).collect();
    hull.extend([Plane::new(Vec3::Y, height * 0.51, Bedding), Plane::new(Vec3::NEG_Y, height * 0.51, Bedding)]);
    let mut hull = Cell::new(hull, mix2(0.006, 0.19, r.powf(1.2)));
    chip(&mut hull, 2, (0.03, 0.10), r, rng);
    let mut body = Body::new(cells, r, rng.bits() as u32);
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
    let mut body = Body::new(cells, r, rng.bits() as u32);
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
    let mut body = Body::new(vec![cell], r, rng.bits() as u32);
    body.relief = [(0.008 * (1.1 - r), 3.2), (0.0015, 9.0)];
    (body, Pose::Free)
}

/// Sturzschutt: ein Keil. Zwei große Bruchflächen laufen auf eine Schneide zu,
/// die Klüfte dazwischen sind schiefwinklig; auch gerundet bleibt er schief.
fn talus(r: f32, size: SizeClass, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.26, 0.38), rng.range(0.24, 0.40));
    let sides = joints(rng, 0.70, 0.30);
    let depth = 0.045 * (1.0 - 0.7 * r);
    let mut planes: Vec<Plane> = sides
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
    let mut body = Body::new(vec![cell], r, rng.bits() as u32);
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
    let mut body = Body::new(vec![cell], r, rng.bits() as u32);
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

/// Küstenblock: oben kantiges Hartgestein, in Höhe des Meeresspiegels eine
/// Hohlkehle (+X seewärts tiefer), darunter ein rund geschliffener Fuß.
fn coast(r: f32, rng: &mut Rng) -> (Body, Pose) {
    let half = Vec3::new(0.5, rng.range(0.34, 0.48), rng.range(0.34, 0.46));
    let sides = joints(rng, 0.35, 0.10);
    let depth = 0.036 * (1.0 - 0.7 * r);
    let mut planes: Vec<Plane> = sides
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
    let mut body = Body::new(vec![cell], r, rng.bits() as u32);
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
    let mut body = Body::new(vec![cell], 0.0, rng.bits() as u32);
    body.relief = [(0.022, 5.0), (0.010, 12.0)];
    (body, Pose::Rooted(0.0, 0.60))
}

/// Bevorzugte Größenklasse einer Variante der Bibliothek.
pub(crate) fn default_size(kind: RockKind, seed: u64) -> SizeClass {
    let turn = seed % 3;
    match kind {
        RockKind::Coast => SizeClass::Boulder,
        RockKind::River => [SizeClass::Gravel, SizeClass::Cobble, SizeClass::Boulder][turn as usize],
        RockKind::Shingle => [SizeClass::Gravel, SizeClass::Cobble, SizeClass::Gravel][turn as usize],
        _ => [SizeClass::Boulder, SizeClass::Cobble, SizeClass::Boulder][turn as usize],
    }
}

/// Fleckrauschen je Körper, damit gleiche Formen im Haufen verschieden wirken.
pub(crate) fn body_tone(seed: u32, k: u32) -> f32 {
    1.0 + 0.07 * noise(Vec3::new(k as f32 * 1.7, 0.4, 0.9), seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::Solid;

    /// Die Hohlkehle des Küstenblocks liegt über dem Boden und unter der Krone. Zur See hin (+X)
    /// springt der Block dort hinter Fuß und Überhang zurück.
    #[test]
    fn coast_blocks_are_undercut_above_the_ground() {
        for (r, seed) in [0.05, 0.60].into_iter().flat_map(|r| (0..6).map(move |seed| (r, seed))) {
            let (body, pose) = build(RockKind::Coast, r, SizeClass::Boulder, seed);
            let notch = body.notch.expect("Hohlkehle");
            let mut solid = Solid::rest(body, pose);
            let points = solid.polygonise(0.03).points;
            let top = points.iter().map(|p| p.y).fold(0.0, f32::max);
            let [low, mid, high] = [-0.5, 0.0, 1.6].map(|k| solid.to_mesh(Vec3::Y * (notch.y + k * notch.half)).y);
            assert!(0.0 < low && low < high && high < top, "r={r} seed={seed}: {low} … {high}, Krone {top}");
            let reach = |y: f32| points.iter().filter(|p| (p.y - y).abs() < 0.03).map(|p| p.x).fold(f32::MIN, f32::max);
            let (foot, throat, brow) = (reach(0.03), reach(mid), reach(high));
            assert!(throat + 0.015 < foot.min(brow), "r={r} seed={seed}: {foot} / {throat} / {brow}");
        }
    }
}
