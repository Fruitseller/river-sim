//! Mittlere Höhenform der Aue (`aue_form.R`): junge Flächen liegen tiefer, Altarme
//! bekommen Rinne und Uferwall zurück. Außerhalb davon exakt 0. Die Wälle der Bänke
//! kommen erst beim Lesen dazu.

use super::lobes::{Edges, Lobes};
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
const LIMIT: f32 = 0.4;
/// Gefälle, ab dem ein Hang keine Aue mehr ist (Altarme an der Felswand).
const STEEP: [f32; 2] = [0.35, 0.65];
/// Gefälle QUER zu den Uferlinien, ab dem Wälle ausbleiben: steigt der Grund steiler an
/// als ein Wall, bleibt von Kamm und Senke nur eine Treppenstufe.
const STAIRS: [f32; 2] = [0.07, 0.15];
/// Dasselbe für Schnittkanten, nach dem Gefälle insgesamt.
const TERRACE: [f32; 2] = [0.12, 0.3];

/// Steigung von `ground` (`smooth`) je Zelle, über ±2 Zellen.
pub fn slope(input: &Input, ground: &[f32]) -> Vec<[f32; 2]> {
    let n = input.n;
    par_map(n * n, |k| {
        let (i, j) = (k % n, k / n);
        let dx = ground[j * n + (i + 2).min(n - 1)] - ground[j * n + i.saturating_sub(2)];
        let dz = ground[(j + 2).min(n - 1) * n + i] - ground[j.saturating_sub(2) * n + i];
        [dx, dz].map(|d| d / (4.0 * input.cell))
    })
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
    /// `smooth`, `slope`: die Geländefläche und ihre Steigung. `cut` bleibt leer, bis `cut_by`
    /// es füllt.
    pub fn new(n: usize, smooth: &[f32], slope: &[[f32; 2]], banks: &Lobes, bows: &[Bow], now: f32) -> Surface {
        let steep = steep(n, slope);
        let count = bows.len();
        let total = |k: usize| steep(k)[0].hypot(steep(k)[1]);
        Surface {
            on: par_map(count, |k| banks.cover[k].max(bows[k].cover()) * below(STEEP, total(k))),
            year: par_map(count, |k| lerp(banks.year[k], now - bows[k].age, bows[k].bed()).min(now)),
            cut: Vec::new(),
            walls: par_map(count, |k| {
                let (s, d) = (steep(k), banks.across[k]);
                below(STAIRS, (s[0] * d[0] + s[1] * d[1]).abs())
            }),
            ground: par_map(count, |k| sample2(smooth, n, k)),
        }
    }

    /// `far`: Abstand zum heutigen Fluss (Kanalbreiten) je Zelle.
    pub fn cut_by(&mut self, input: &Input, edges: &Edges, bows: &[Bow], slope: &[[f32; 2]], far: &[f32]) {
        let steep = steep(input.n, slope);
        self.cut = par_map(bows.len(), |k| {
            if edges.cut[k] == 0.0 {
                return 0.0;
            }
            let open = smoothstep(0.7, 1.2, sample2(far, input.n, k).min(1e6));
            edges.cut[k] * below(TERRACE, steep(k)[0].hypot(steep(k)[1])) * (1.0 - bows[k].cover()) * open
        });
    }
}

/// Gefälle je Texel des doppelten Rasters aus `slope(input)`.
fn steep(n: usize, slope: &[[f32; 2]]) -> impl Fn(usize) -> [f32; 2] {
    let axis = [0, 1].map(|c| slope.iter().map(|s| s[c]).collect::<Vec<f32>>());
    move |k| [0, 1].map(|c| sample2(&axis[c], n, k))
}

fn below(limit: [f32; 2], v: f32) -> f32 {
    1.0 - smoothstep(limit[0], limit[1], v)
}

/// Was an der mittleren Form nicht von Wällen und Schnittkanten abhängt.
pub struct Base {
    /// Junge Flächen liegen tiefer.
    young: Vec<f32>,
    /// Hier steht Wasser der Sim, je Zelle.
    standing: Vec<bool>,
    /// So hoch reicht dessen Ufer mindestens (Welt-Y).
    shore: Vec<f32>,
    form: Vec<f32>,
}

impl Base {
    /// `smooth`: die Geländefläche, wie für `surface`.
    pub fn new(input: &Input, smooth: &[f32], surface: &Surface, bows: &[Bow], now: f32) -> Base {
        let n = input.n;
        let res = RES_PER_CELL * n;
        // Sim-Seen der Aue: ihre Mulde ungefiltert, sonst passt der Spiegel nicht.
        let wet = |k: usize| input.filled[k] - input.h[k] > 0.01 && input.filled[k] > input.sea + 1e-3;
        let mut pond = vec![0.0f32; n * n];
        let map = TexelMap { n };
        for lake in patches(n * n, wet, |k, out| out.extend(map.around(k))).into_iter().filter(|l| l.len() >= MIN_POND)
        {
            lake.into_iter().for_each(|k| pond[k] = (input.h[k] - smooth[k]).min(0.0));
        }
        // Drei Ketten, die nichts voneinander wissen.
        let (young, (standing, shore), carved) = std::thread::scope(|scope| {
            let young = scope.spawn(|| {
                crate::step_back();
                // Junge gegen alte Fläche: der Sprung im Alter wird zur Böschung.
                let mut young = par_map(res * res, |k| -YOUNG_DEPTH * (-(now - surface.year[k]) / YOUNG_YEARS).exp());
                for _ in 0..3 {
                    young = binomial(&young, res);
                }
                young
            });
            let standing = scope.spawn(|| {
                crate::step_back();
                // Stehendes Wasser der Sim: ihr Ufer hält Abstand zum Spiegel, nach außen auslaufend.
                let mut standing = vec![false; n * n];
                for pool in patches(n * n, |k| input.standing(k) > 0.004, |k, out| out.extend(map.around(k))) {
                    if pool.len() >= MIN_POOL {
                        pool.into_iter().for_each(|k| standing[k] = true);
                    }
                }
                let shore = par_map(res * res, |t| {
                    // Neben der Aue liest es keiner.
                    if surface.on[t] <= 0.0 {
                        return f32::MIN;
                    }
                    let (k, off) = map.cell(t);
                    let near = (-3..=3).flat_map(|b| (-3..=3).map(move |a| [a, b]));
                    let near = near.filter_map(|d| map.at(k, d).filter(|&m| standing[m]).map(|m| (d, m)));
                    near.map(|(d, m)| {
                        let far = (d[0] as f32 - off[0]).hypot(d[1] as f32 - off[1]);
                        input.filled[m] + ABOVE_POND - 0.25 * (far - 1.0).max(0.0).powi(2)
                    })
                    .fold(f32::MIN, f32::max)
                });
                (standing, shore)
            });
            let carved = {
                // Offene Mulde: die verwischte der Sim bis zum Ufer auffüllen und das Profil
                // hineinschneiden. Was über das Ufer ragt (Talhang) oder tiefer liegt als die Mulde
                // selbst (Bachtal), bleibt. Eine Narbe hat keine Mulde mehr und liegt auf der Bank.
                let carved = par_map(res * res, |k| {
                    let (b, ground) = (&bows[k], surface.ground[k]);
                    b.cover() * (b.open * (b.rim - ground).clamp(0.0, b.depth) + b.profile())
                });
                // Eine Glättung gegen Sägezähne an den Ufern, die schräg im Raster liegen.
                binomial(&carved, res)
            };
            (young.join().expect("Alter"), standing.join().expect("Ufer"), carved)
        });
        let form = par_map(res * res, |k| {
            surface.on[k] * (young[k] + (1.0 - bows[k].cover()) * sample2(&pond, n, k) + carved[k])
        });
        Base { young, standing, shore, form }
    }
}

/// `river`: Spiegel des nächsten Flusses (Welt-Y) und Abstand zu ihm (Kanalbreiten), je
/// Zelle. `detail`: was der Leser an diesem Texel dazulegt (Wälle, Schnittkanten).
/// `width`: Kanalbreite (Zellen). Über gut zwei Kanalbreiten gemittelt heben und senken
/// die Bänke nichts: die Sim-Höhe bleibt, wie sie ist.
pub fn mean_form(
    input: &Input,
    base: &Base,
    surface: &Surface,
    bows: &[Bow],
    river: [&[f32]; 2],
    detail: &[f32],
    width: f32,
) -> Vec<f32> {
    let Base { young, standing, shore, form } = base;
    let n = input.n;
    let res = RES_PER_CELL * n;
    let map = TexelMap { n };
    // Mulden der Sim und die Betten der Altarme sind ausgenommen: sie sollen tiefer liegen.
    let added = par_map(res * res, |k| surface.on[k] * young[k] + detail[k]);
    let broad = blur(&added, res, RES_PER_CELL * width as usize);
    par_map(res * res, |k| {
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
        // Ein Tümpel hat seinen eigenen Spiegel: sein Bett darf unter den des Flusses.
        let lowest = lowest.max(shore[k] - 4.0 * dry) - 4.0 * bows[k].pool();
        let lowest = (lowest - surface.ground[k]).min(0.0);
        (form[k] - on * broad[k]).max(lowest - detail[k]).clamp(-LIMIT, LIMIT)
    })
}

/// Die Fläche, auf der die Gelände-Synthese aufbaut, in Welt-Y. Abschrift von
/// `renderer/src/fields/synth.rs::filtered_heights`: weicht sie dort ab, stimmt
/// die Tiefe der Altarme nicht mehr.
pub fn filtered_heights(scene: &Scene) -> Result<Vec<f32>, SceneError> {
    Ok(smooth(&Input::new(scene)?))
}

pub fn smooth(input: &Input) -> Vec<f32> {
    let Input { h: raw, n, cell, .. } = input;
    let (n, cell) = (*n, *cell);
    let once = binomial(raw, n);
    let flat = binomial(&binomial(&once, n), n);
    par_map(n * n, |k| {
        let (i, j) = (k % n, k / n);
        let dx = flat[j * n + (i + 1).min(n - 1)] - flat[j * n + i.saturating_sub(1)];
        let dz = flat[(j + 1).min(n - 1) * n + i] - flat[j.saturating_sub(1) * n + i];
        flat[k] + (once[k] - flat[k]) * smoothstep(0.35, 0.9, dx.hypot(dz) / (2.0 * cell))
    })
}

fn binomial(a: &[f32], n: usize) -> Vec<f32> {
    let at = |i: isize, j: isize| a[j.clamp(0, n as isize - 1) as usize * n + i.clamp(0, n as isize - 1) as usize];
    par_map(n * n, |k| {
        let (i, j) = ((k % n) as isize, (k / n) as isize);
        let row = |j: isize| 0.25 * at(i - 1, j) + 0.5 * at(i, j) + 0.25 * at(i + 1, j);
        0.25 * row(j - 1) + 0.5 * row(j) + 0.25 * row(j + 1)
    })
}
