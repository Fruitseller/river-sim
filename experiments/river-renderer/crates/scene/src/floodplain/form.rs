//! Mittlere Höhenform der Aue (`aue_form.R`): junge Flächen liegen tiefer, Altarme
//! bekommen Rinne und Uferwall zurück. Außerhalb davon exakt 0. Die Wälle der Bänke
//! kommen erst beim Lesen dazu.

use super::lobes::Lobes;
use super::oxbow::Bow;
use super::{RES_PER_CELL, TexelMap, patches, read, sample2};
use crate::channel::{Input, lerp, smoothstep};
use crate::{Scene, SceneError};

/// Junge Flächen sind noch nicht aufgehöht (Nanson 1980): Tiefe und Dauer.
const YOUNG_DEPTH: f32 = 0.018;
const YOUNG_YEARS: f32 = 2500.0;
/// Die Form trägt nie tiefer ab als bis hierher über dem Flussspiegel. Eine
/// Senke (halber Hub) passt noch darunter, ohne Flusswasser freizulegen.
pub(super) const ABOVE_RIVER: f32 = 0.5 * read::AMP_MAX + 0.008;
/// Kleinere Sim-Seen (Zellen) zeichnet auch das Wasser nicht: ihre Mulde wäre ein Loch.
const MIN_POND: usize = 8;
/// Größte Änderung in beide Richtungen.
const LIMIT: f32 = 0.3;
/// Gefälle, ab dem ein Hang keine Aue mehr ist (Altarme an der Felswand).
const STEEP: [f32; 2] = [0.35, 0.65];

/// Was an einem Texel liegt, Bank und Altarm zusammengeführt.
pub struct Surface {
    /// Deckung ohne den heutigen Fluss.
    pub on: Vec<f32>,
    /// Jahr der Ablagerung, im Altarm-Bett das des Abschnürens.
    pub year: Vec<f32>,
    /// Glatte Geländefläche ohne Aue.
    ground: Vec<f32>,
}

impl Surface {
    pub fn new(input: &Input, banks: &Lobes, bows: &[Bow], now: f32) -> Surface {
        let n = input.n;
        let ground = filtered(&input.h, n, input.cell);
        let flat: Vec<f32> = (0..n * n)
            .map(|k| {
                let (i, j) = (k % n, k / n);
                let dx = ground[j * n + (i + 2).min(n - 1)] - ground[j * n + i.saturating_sub(2)];
                let dz = ground[(j + 2).min(n - 1) * n + i] - ground[j.saturating_sub(2) * n + i];
                1.0 - smoothstep(STEEP[0], STEEP[1], dx.hypot(dz) / (4.0 * input.cell))
            })
            .collect();
        let count = bows.len();
        Surface {
            on: (0..count).map(|k| banks.cover[k].max(bows[k].cover()) * sample2(&flat, n, k)).collect(),
            year: (0..count).map(|k| lerp(banks.year[k], now - bows[k].age, bows[k].bed()).min(now)).collect(),
            ground: (0..count).map(|k| sample2(&ground, n, k)).collect(),
        }
    }
}

/// `river`: Spiegel des nächsten Flusses (Welt-Y) und Abstand zu ihm (Zellen), je
/// Zelle; `width`: Kanalbreite (Zellen).
pub fn mean_form(
    input: &Input,
    surface: &Surface,
    bows: &[Bow],
    river: [&[f32]; 2],
    now: f32,
    width: f32,
) -> Vec<f32> {
    let n = input.n;
    let res = RES_PER_CELL * n;
    let smooth = filtered(&input.h, n, input.cell);
    // Sim-Seen der Aue: ihre Mulde ungefiltert, sonst passt der Spiegel nicht.
    let wet = |k: usize| input.filled[k] - input.h[k] > 0.01 && input.filled[k] > input.sea + 1e-3;
    let mut pond = vec![0.0f32; n * n];
    let map = TexelMap { n };
    for lake in patches(n * n, wet, |k| map.around(k).collect()).into_iter().filter(|l| l.len() >= MIN_POND) {
        lake.into_iter().for_each(|k| pond[k] = (input.h[k] - smooth[k]).min(0.0));
    }
    // Junge gegen alte Fläche: der Sprung im Alter wird zur Böschung.
    let mut young: Vec<f32> =
        surface.year.iter().map(|y| -YOUNG_DEPTH * (-(now - y) / YOUNG_YEARS).exp()).collect();
    for _ in 0..3 {
        young = binomial(&young, res);
    }
    (0..res * res)
        .map(|k| {
            let on = surface.on[k];
            if on <= 0.0 {
                return 0.0;
            }
            let (bow, ground) = (&bows[k], surface.ground[k]);
            // Offene Mulde: die verwischte der Sim bis zum Ufer auffüllen und das
            // Profil hineinschneiden. Was über das Ufer ragt (Talhang), bleibt. Eine
            // Narbe hat keine Mulde mehr und liegt auf der Bank.
            let open = 1.0 - smoothstep(0.7, 0.9, bow.fill);
            let carved = if bow.fill >= 0.0 {
                bow.cover() * (open * (bow.rim - ground).max(0.0) + bow.profile())
            } else {
                0.0
            };
            let form = on * (young[k] + (1.0 - bow.cover()) * sample2(&pond, n, k) + carved);
            // Nur am Fluss: weiter weg liegt sein Spiegel oft über der Aue, ohne dass
            // dort Wasser stünde.
            let free = smoothstep(0.9 * width, 1.8 * width, sample2(river[1], n, k).min(1e6));
            let lowest = (sample2(river[0], n, k) + ABOVE_RIVER - free - ground).min(0.0);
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
