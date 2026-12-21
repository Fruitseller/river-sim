//! Nacharbeit an einem vergröberten Netz: Eckpunkte und Kanten rücken auf das
//! FELD zurück.
//!
//! Der Kantenkollaps wählt gute Orte, aber keine guten Diagonalen: wo ein
//! Dreieck quer über eine schmale Bruchkante läuft, entsteht ein Sägezahn.
//! Zwei Schritte im Wechsel beheben das: Kanten kippen, wenn die andere
//! Diagonale näher am Feld liegt, und jeder Eckpunkt sucht den Schnitt der
//! Tangentialebenen ringsum. Zahl und Zusammenhang der Dreiecke bleiben.

use crate::solid::Solid;
use glam::{Mat3, Vec3};
use std::collections::HashMap;

const ROUNDS: usize = 3;

pub(crate) fn refine(points: &mut [Vec3], tris: &mut [[u32; 3]], solid: &Solid) {
    for _ in 0..ROUNDS {
        flip(points, tris, solid);
        settle(points, tris, solid);
    }
    flip(points, tris, solid);
}

fn cross(p: [Vec3; 3]) -> Vec3 {
    (p[1] - p[0]).cross(p[2] - p[0])
}

/// Höhe über der längsten Seite, bezogen auf diese: 0 Nadel, 0,87 gleichseitig.
fn shape(p: [Vec3; 3]) -> f32 {
    let long = p[0].distance_squared(p[1]).max(p[1].distance_squared(p[2])).max(p[2].distance_squared(p[0]));
    cross(p).length() / long.max(1e-12)
}

fn on_base(p: [Vec3; 3]) -> bool {
    p.iter().all(|p| p.y == 0.0)
}

fn flip(points: &[Vec3], tris: &mut [[u32; 3]], solid: &Solid) {
    // Gerichtete Kante → Dreieck; jede gibt es genau einmal.
    let mut owner: HashMap<[u32; 2], u32> = HashMap::with_capacity(tris.len() * 3);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            owner.insert([tri[k], tri[(k + 1) % 3]], t as u32);
        }
    }
    let mut edges: Vec<[u32; 2]> = owner.keys().copied().filter(|e| e[0] < e[1]).collect();
    edges.sort_unstable();
    let at = |i: u32| points[i as usize];
    let off = |p: Vec3| solid.distance(p).abs();
    for [a, b] in edges {
        let (Some(&s), Some(&t)) = (owner.get(&[a, b]), owner.get(&[b, a])) else { continue };
        let third = |t: u32| tris[t as usize].into_iter().find(|&i| i != a && i != b).expect("Dreieck");
        let (c, d) = (third(s), third(t));
        if c == d || owner.contains_key(&[c, d]) || owner.contains_key(&[d, c]) {
            continue;
        }
        let (pa, pb, pc, pd) = (at(a), at(b), at(c), at(d));
        // Liegt die Kante schon auf der Fläche, gibt es nichts zu gewinnen.
        if off((pa + pb) * 0.5) < 1.5e-3 {
            continue;
        }
        let (old, new) = ([[pa, pb, pc], [pb, pa, pd]], [[pa, pd, pc], [pd, pb, pc]]);
        if old.map(on_base) != [false; 2] {
            continue;
        }
        // Nichts umklappen: beide neuen Seiten schauen wie die alten hinaus.
        let out = old.map(cross).into_iter().sum::<Vec3>().normalize_or(Vec3::Y);
        if new.into_iter().any(|p| cross(p).normalize_or_zero().dot(out) < 0.15 || on_base(p)) {
            continue;
        }
        let error = |e: [Vec3; 2], p: [[Vec3; 3]; 2]| {
            let span = e[0].distance(e[1]);
            let fit = off((e[0] + e[1]) * 0.5) + 0.5 * p.map(|p| off((p[0] + p[1] + p[2]) / 3.0)).iter().sum::<f32>();
            // Bei gleicher Lage gewinnt das rundere Paar.
            fit + 0.02 * span * (0.3 - shape(p[0]).min(shape(p[1]))).max(0.0)
        };
        if error([pc, pd], new) < 0.8 * error([pa, pb], old) - 1e-5 {
            tris[s as usize] = [a, d, c];
            tris[t as usize] = [d, b, c];
            owner.remove(&[a, b]);
            owner.remove(&[b, a]);
            for (e, t) in [([a, d], s), ([d, c], s), ([c, a], s), ([d, b], t), ([b, c], t), ([c, d], t)] {
                owner.insert(e, t);
            }
        }
    }
}

fn settle(points: &mut [Vec3], tris: &[[u32; 3]], solid: &Solid) {
    // Je Dreieck drei Tangentialebenen des Feldes, jeder Ecke eine näher.
    let mut normal = vec![(Mat3::ZERO, Vec3::ZERO, 0.0f32); points.len()];
    let mut around = vec![vec![]; points.len()];
    for (t, tri) in tris.iter().enumerate() {
        let p = tri.map(|i| points[i as usize]);
        let mid = (p[0] + p[1] + p[2]) / 3.0;
        let w = cross(p).length().sqrt();
        for k in 0..3 {
            around[tri[k] as usize].push(t);
            if on_base(p) {
                continue;
            }
            let s = p[k].lerp(mid, 0.55);
            let n = solid.gradient(s, 0.006);
            let lift = n * (n.dot(points[tri[k] as usize] - s) + solid.distance(s)).clamp(-0.1, 0.1);
            let sum = &mut normal[tri[k] as usize];
            sum.0 += Mat3::from_cols(n * n.x, n * n.y, n * n.z) * w;
            sum.1 += lift * w;
            sum.2 += w;
        }
    }
    for i in 0..points.len() {
        let (m, b, w) = normal[i];
        if w <= 0.0 {
            continue;
        }
        let old = points[i];
        let ring = || around[i].iter().map(|&t| tris[t].map(|j| points[j as usize]));
        let near = ring().flatten().map(|p| p.distance(old)).filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
        let step = (m + Mat3::from_diagonal(Vec3::splat(0.03 * w))).inverse() * -b;
        let mut to = old + step.clamp_length_max(0.4 * near);
        to.y = if old.y == 0.0 { 0.0 } else { to.y.max(1e-4) };
        // Nur bewegen, wenn die Dreiecke ringsum danach näher am Feld liegen.
        let miss = |v: Vec3| -> f32 {
            let ends = |&t: &usize| tris[t].map(|j| if j as usize == i { v } else { points[j as usize] });
            around[i].iter().map(ends).map(|p| solid.distance((p[0] + p[1] + p[2]) / 3.0).abs()).sum()
        };
        let fine = around[i].iter().all(|&t| {
            let p = tris[t].map(|j| points[j as usize]);
            let q = tris[t].map(|j| if j as usize == i { to } else { points[j as usize] });
            let (n0, n1) = (cross(p), cross(q));
            n0.dot(n1) >= 0.5 * n0.length() * n1.length() && shape(q) > 0.04f32.min(0.9 * shape(p))
        });
        if fine && to.is_finite() && to.distance(old) > 1e-4 && miss(to) < miss(old) {
            points[i] = to;
        }
    }
}
