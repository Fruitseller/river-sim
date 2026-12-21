//! Mittlere Höhenform der Aue (`aue_form.R`): junge Flächen liegen tiefer, Altarme
//! bekommen ihr Profil zurück. Außerhalb davon exakt 0. Die Rippen kommen erst
//! beim Lesen dazu.

use super::iso::Iso;
use super::oxbow::Bow;
use super::{read, sample2};
use crate::channel::{Input, smoothstep};
use crate::{Scene, SceneError};

/// Junge Flächen sind noch nicht aufgehöht (Nanson 1980): Tiefe und Dauer.
const YOUNG_DEPTH: f32 = 0.008;
const YOUNG_YEARS: f32 = 2500.0;
/// Die Form trägt nie tiefer ab als bis hierher über dem Flussspiegel. Eine
/// Senke (halber Hub) passt noch darunter, ohne Flusswasser freizulegen.
pub(super) const ABOVE_RIVER: f32 = 0.5 * read::AMP_MAX + 0.008;
/// Größte Änderung in beide Richtungen.
const LIMIT: f32 = 0.3;

pub fn mean_form(input: &Input, res: usize, now: f32, iso: &Iso, bows: &[Bow], level: &[f32]) -> Vec<f32> {
    let n = input.n;
    let smooth = filtered(&input.h, n, input.cell);
    // Sim-Seen der Aue: ihre Mulde ungefiltert, sonst passt der Spiegel nicht.
    let aue = |k: usize| {
        let (i, j) = (k % n, k / n);
        iso.bank[k] || bows[2 * j * res + 2 * i].q < 1.3
    };
    let pond: Vec<f32> = (0..n * n)
        .map(|k| {
            let wet = input.filled[k] - input.h[k] > 0.01 && input.filled[k] > input.sea + 1e-3;
            if wet && aue(k) { (input.h[k] - smooth[k]).min(0.0) } else { 0.0 }
        })
        .collect();
    (0..res * res)
        .map(|k| {
            let bow = &bows[k];
            let ground = sample2(&smooth, n, k);
            let w = bow.cover();
            let on = iso.cover[k].max(w);
            let young = -YOUNG_DEPTH * on * (-(now - iso.year[k]) / YOUNG_YEARS).exp();
            // Alte Mulde bis zum Ufer auffüllen, dann das Profil hineinschneiden.
            // Was über das Ufer ragt (Talhang), bleibt.
            let carved = if w > 0.0 {
                ground.max(bow.rim) - bow.depth * (1.0 - bow.q * bow.q).max(0.0).powf(1.5) - ground
            } else {
                0.0
            };
            let form = young + (1.0 - w) * sample2(&pond, n, k) + w * carved;
            let lowest = (sample2(level, n, k) + ABOVE_RIVER - ground).min(0.0);
            form.max(lowest).clamp(-LIMIT, LIMIT)
        })
        .collect()
}

/// Die Fläche, auf der die Gelände-Synthese aufbaut, in Welt-Y. Abschrift von
/// `renderer/src/fields/synth.rs::filtered_heights`: weicht sie dort ab, stimmt
/// die Tiefe der Altarme nicht mehr.
pub fn filtered_heights(scene: &Scene) -> Result<Vec<f32>, SceneError> {
    let input = Input::new(scene)?;
    Ok(filtered(&input.h, input.n, input.cell))
}

fn filtered(raw: &[f32], n: usize, cell: f32) -> Vec<f32> {
    let once = binomial(raw, n);
    let flat = binomial(&binomial(&once, n), n);
    (0..n * n)
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let dx = flat[j * n + (i + 1).min(n - 1)] - flat[j * n + i.saturating_sub(1)];
            let dz = flat[(j + 1).min(n - 1) * n + i] - flat[j.saturating_sub(1) * n + i];
            flat[k] + (once[k] - flat[k]) * smoothstep(0.35, 0.9, dx.hypot(dz) / (2.0 * cell))
        })
        .collect()
}

fn binomial(a: &[f32], n: usize) -> Vec<f32> {
    let at = |i: isize, j: isize| a[j.clamp(0, n as isize - 1) as usize * n + i.clamp(0, n as isize - 1) as usize];
    (0..n * n)
        .map(|k| {
            let (i, j) = ((k % n) as isize, (k / n) as isize);
            let row = |j: isize| 0.25 * at(i - 1, j) + 0.5 * at(i, j) + 0.25 * at(i + 1, j);
            0.25 * row(j - 1) + 0.5 * row(j) + 0.25 * row(j + 1)
        })
        .collect()
}
