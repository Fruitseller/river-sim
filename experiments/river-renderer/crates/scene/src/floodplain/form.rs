//! Mittlere Höhenform der Aue (`aue_form.R`): junge Flächen liegen tiefer, Altarme
//! bekommen Rinne und Uferwall zurück. Außerhalb davon exakt 0. Die Wälle der Bänke
//! kommen erst beim Lesen dazu.

use super::lobes::Lobes;
use super::oxbow::Bow;
use super::{RES_PER_CELL, TexelMap, blur, par_map, patches, sample2};
use crate::channel::{Input, lerp, smoothstep};
use crate::{Scene, SceneError};

/// Junge Flächen sind noch nicht aufgehöht (Nanson 1980): Tiefe und Dauer.
const YOUNG_DEPTH: f32 = 0.018;
const YOUNG_YEARS: f32 = 2500.0;
/// Samt Wällen und Senken bleibt die Aue so hoch über dem Flussspiegel, damit auch die
/// Rauheit des Geländes kein Flusswasser freilegt.
pub(super) const ABOVE_RIVER: f32 = 0.03;
const ABOVE_POND: f32 = 0.012;
/// Kleinster Tümpel (Zellen), der ein Ufer bekommt.
const MIN_POOL: usize = 4;
/// Kleinere Sim-Seen (Zellen) zeichnet auch das Wasser nicht: ihre Mulde wäre ein Loch.
const MIN_POND: usize = 8;
/// Größte Änderung in beide Richtungen.
const LIMIT: f32 = 0.3;
/// Gefälle, ab dem ein Hang keine Aue mehr ist (Altarme an der Felswand).
const STEEP: [f32; 2] = [0.35, 0.65];
/// Gefälle QUER zu den Uferlinien, ab dem Wälle ausbleiben: steigt der Grund steiler an
/// als ein Wall, bleibt von Kamm und Senke nur eine Treppenstufe.
const STAIRS: [f32; 2] = [0.07, 0.15];
/// Dasselbe für Schnittkanten, nach dem Gefälle insgesamt.
const TERRACE: [f32; 2] = [0.12, 0.3];

/// Steigung der geglätteten Geländefläche je Zelle, über ±2 Zellen.
pub fn slope(input: &Input) -> Vec<[f32; 2]> {
    let (n, ground) = (input.n, filtered(&input.h, input.n, input.cell));
    (0..n * n)
        .map(|k| {
            let (i, j) = (k % n, k / n);
            let dx = ground[j * n + (i + 2).min(n - 1)] - ground[j * n + i.saturating_sub(2)];
            let dz = ground[(j + 2).min(n - 1) * n + i] - ground[j.saturating_sub(2) * n + i];
            [dx, dz].map(|d| d / (4.0 * input.cell))
        })
        .collect()
}

/// Was an einem Texel liegt, Bank und Altarm zusammengeführt.
pub struct Surface {
    /// Deckung ohne den heutigen Fluss.
    pub on: Vec<f32>,
    /// Jahr der Ablagerung, im Altarm-Bett das des Abschnürens.
    pub year: Vec<f32>,
    /// Stärke der Schnittkante an diesem Ort: nicht am Steilhang, nicht im Bett eines
    /// Altarms, der sein eigenes Ufer hat, und nicht am heutigen Fluss.
    pub cut: Vec<f32>,
    /// Anteil der Uferwälle, der am Gefälle übrig bleibt.
    pub walls: Vec<f32>,
    /// Glatte Geländefläche ohne Aue.
    ground: Vec<f32>,
}

impl Surface {
    /// `slope`: `slope(input)`. `far`: Abstand zum heutigen Fluss (Kanalbreiten) je Zelle.
    pub fn new(input: &Input, banks: &Lobes, bows: &[Bow], slope: &[[f32; 2]], far: &[f32], now: f32) -> Surface {
        let n = input.n;
        let ground = filtered(&input.h, n, input.cell);
        let axis = [0, 1].map(|c| slope.iter().map(|s| s[c]).collect::<Vec<f32>>());
        let steep = |k: usize| [0, 1].map(|c| sample2(&axis[c], n, k));
        let below = |limit: [f32; 2], v: f32| 1.0 - smoothstep(limit[0], limit[1], v);
        let total = |k: usize| {
            let s = steep(k);
            s[0].hypot(s[1])
        };
        let count = bows.len();
        Surface {
            on: (0..count).map(|k| banks.cover[k].max(bows[k].cover()) * below(STEEP, total(k))).collect(),
            year: (0..count).map(|k| lerp(banks.year[k], now - bows[k].age, bows[k].bed()).min(now)).collect(),
            cut: (0..count)
                .map(|k| {
                    let open = smoothstep(0.7, 1.2, sample2(far, n, k).min(1e6));
                    banks.cut[k] * below(TERRACE, total(k)) * (1.0 - bows[k].cover()) * open
                })
                .collect(),
            walls: (0..count)
                .map(|k| {
                    let (s, d) = (steep(k), banks.across[k]);
                    below(STAIRS, (s[0] * d[0] + s[1] * d[1]).abs())
                })
                .collect(),
            ground: (0..count).map(|k| sample2(&ground, n, k)).collect(),
        }
    }
}

/// `river`: Spiegel des nächsten Flusses (Welt-Y) und Abstand zu ihm (Kanalbreiten), je
/// Zelle. `detail`: was der Leser an diesem Texel dazulegt (Wälle, Schnittkanten).
/// `width`: Kanalbreite (Zellen). Über gut zwei Kanalbreiten gemittelt heben und senken
/// die Bänke nichts: die Sim-Höhe bleibt, wie sie ist.
pub fn mean_form(
    input: &Input,
    surface: &Surface,
    bows: &[Bow],
    river: [&[f32]; 2],
    detail: &[f32],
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
    let mut young: Vec<f32> = surface.year.iter().map(|y| -YOUNG_DEPTH * (-(now - y) / YOUNG_YEARS).exp()).collect();
    for _ in 0..3 {
        young = binomial(&young, res);
    }
    // Stehendes Wasser der Sim: ihr Ufer hält Abstand zum Spiegel, nach außen auslaufend.
    let mut standing = vec![false; n * n];
    for pool in patches(n * n, |k| input.standing(k) > 0.004, |k| map.around(k).collect()) {
        if pool.len() >= MIN_POOL {
            pool.into_iter().for_each(|k| standing[k] = true);
        }
    }
    let shore = par_map(res * res, |t| {
        let (k, off) = map.cell(t);
        let near = (-3..=3).flat_map(|b| (-3..=3).map(move |a| [a, b]));
        let near = near.filter_map(|d| map.at(k, d).filter(|&m| standing[m]).map(|m| (d, m)));
        near.map(|(d, m)| {
            let far = (d[0] as f32 - off[0]).hypot(d[1] as f32 - off[1]);
            input.filled[m] + ABOVE_POND - 0.25 * (far - 1.0).max(0.0).powi(2)
        })
        .fold(f32::MIN, f32::max)
    });
    let form: Vec<f32> = (0..res * res)
        .map(|k| {
            let on = surface.on[k];
            if on <= 0.0 {
                return 0.0;
            }
            let (bow, ground) = (&bows[k], surface.ground[k]);
            // Offene Mulde: die verwischte der Sim bis zum Ufer auffüllen und das
            // Profil hineinschneiden. Was über das Ufer ragt (Talhang) oder tiefer
            // liegt als die Mulde selbst (Bachtal), bleibt. Eine Narbe hat keine Mulde
            // mehr und liegt auf der Bank.
            let carved = bow.cover() * (bow.open * (bow.rim - ground).clamp(0.0, bow.depth) + bow.profile());
            on * (young[k] + (1.0 - bow.cover()) * sample2(&pond, n, k) + carved)
        })
        .collect();
    // Mulden der Sim und die Betten der Altarme sind ausgenommen: sie sollen tiefer liegen.
    let added: Vec<f32> = (0..res * res).map(|k| surface.on[k] * young[k] + detail[k]).collect();
    let broad = blur(&added, res, RES_PER_CELL * width as usize);
    (0..res * res)
        .map(|k| {
            let on = surface.on[k];
            if on <= 0.0 {
                return 0.0;
            }
            // Nur am Fluss: weiter weg liegt sein Spiegel oft über der Aue, ohne dass
            // dort Wasser stünde.
            let free = smoothstep(0.9, 1.8, sample2(river[1], n, k).min(1e6));
            let lowest = sample2(river[0], n, k) + ABOVE_RIVER - free;
            // Im Bett eines Altarms darf Wasser stehen, sonst nicht neben dem der Sim.
            let dry = standing[map.cell(k).0] as u8 as f32 + bows[k].bed();
            let lowest = lowest.max(shore[k] - 4.0 * dry);
            let lowest = (lowest - surface.ground[k]).min(0.0);
            (form[k] - on * broad[k]).max(lowest - detail[k]).clamp(-LIMIT, LIMIT)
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
