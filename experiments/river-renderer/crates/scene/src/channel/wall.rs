//! Wo ein wandernder Lauf einen Hang untergräbt, weicht die Wand im Übergang als Ganzes zurück.
//!
//! Sie rückt so weit wie der Lauf an ihrem Fuß: In seinem Bezug liegen alte und neue Wand übereinander. Das alte Land
//! davor steht still, bis die Kante es erreicht. `drift.rs` kennt nur die Ankunft des Ufers, und das liegt vor dem Fuß der
//! Wand: Nach dieser Uhr sänke ihr letztes Stück an Ort und Stelle, und unterwegs stünden zwei halbhohe Wände
//! hintereinander.

use super::{Input, drift, lerp};
use crate::floodplain::par_map;

/// So viel (Welt-Y) verliert ein Ort, der zur Wand gehört, mehr als seine Gegend, und so viel höher lag er als das Land,
/// das zu ihm rückt.
const FALLS: f32 = 0.25;
/// Was die Gegend sinkt, hinter der Kante wie davor, ist keine Wand: das Wenigste an diesen Orten (Wege des Laufs).
const AROUND: [f32; 4] = [-2.0, -1.0, 1.0, 2.0];
/// So steil lag er im Mittel über den Weg, sonst zählte das Ufer eines Betts in ebenem Land. Ein Hang, in den der Fluss
/// eben erst eine Wand schneidet, ist kaum steiler.
const STEEP: f32 = 0.25;
/// So tief liegt das wandernde Land unter ihm, wenn er abbricht.
const EDGE: f32 = 0.12;
/// So oft wird der Weg der Kante geprüft.
const STEPS: usize = 16;

/// Je Sim-Zelle die Ankunft der Kante (Anteil des Wegs) und 1, wo eine Wand weicht. Leer, wenn keine es tut.
/// `was`: Höhen des vorigen Stands samt dem, was Striche seither bewegten, leer ohne; `drift`: `drift::field`.
pub(super) fn field(input: &Input, was: &[f32], drift: &[[f32; 5]]) -> Vec<[f32; 2]> {
    if was.len() != input.h.len() || drift.is_empty() {
        return Vec::new();
    }
    let n = input.n;
    let edge = par_map(n * n, |k| breaks(input, was, drift, k));
    if edge.iter().all(Option::is_none) {
        return Vec::new();
    }
    let near = |a: usize| a.saturating_sub(1)..=(a + 1).min(n - 1);
    let beside = |k: usize| near(k / n).any(|j| edge[j * n..][near(k % n)].iter().any(Option::is_some));
    let mut out = par_map(n * n, |k| {
        let bank = drift[k][2];
        match edge[k] {
            Some(t) => [bank.min(t), 1.0],
            // Am stehenden Land dahinter kommt die Kante zuletzt an, nicht erst irgendwann.
            None if beside(k) => [bank.min(1.0), 1.0],
            None => [bank, 0.0],
        }
    });
    drift::blur(&mut out, n, 1);
    drift::blur(&mut out, n, n);
    out
}

/// Wann (Anteil des Wegs) die Kante die Zelle `k` erreicht, falls sie zu einer Wand gehört.
pub(super) fn breaks(input: &Input, was: &[f32], drift: &[[f32; 5]], k: usize) -> Option<f32> {
    let [x, z, ..] = drift[k];
    let (lost, far) = (was[k] - input.h[k], x.hypot(z));
    if lost <= FALLS || far <= drift::LEAST {
        return None;
    }
    // Höhen entlang des Wegs, `t` Wege vor der Zelle.
    let [x, z] = [x, z].map(|v| v / input.cell);
    let along = |h: &[f32], t: f32| input.sample(h, (k % input.n) as f32 + t * x, (k / input.n) as f32 + t * z);
    let sinks = |t: f32| along(was, t) - along(&input.h, t);
    let sinks = AROUND.map(sinks).into_iter().fold(f32::INFINITY, f32::min).max(0.0);
    if lost - sinks <= FALLS || was[k] - along(was, -1.0) <= FALLS.max(STEEP * far) {
        return None;
    }
    let mut last = 0.0;
    for step in 1..=STEPS {
        let t = step as f32 / STEPS as f32;
        // So tief liegt das mitwandernde Profil nun unter dem alten Land.
        let below = was[k] - lerp(along(was, -t), along(&input.h, 1.0 - t), t) - t * sinks;
        if below > EDGE {
            // `last` lag noch darüber, sonst wäre hier schon Schluss gewesen.
            let part = (EDGE - last) / (below - last);
            return Some(t - (1.0 - part) / STEPS as f32);
        }
        last = below;
    }
    None
}
