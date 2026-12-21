//! Hochwasser-Chronik: eine unregelmäßige Folge von Ereignissen mit Stärken,
//! für die ganze Welt dieselbe. Je Ereignis eine Rippe, auf der Linie des Jahres.
//! Gestaltet, nicht simuliert: die Sim hat keine Abflussschwankung.

use super::CHRON_SIZE;

/// Stufen, verschachtelt: jedes Ereignis der Stufe L gehört auch zu L − 1. Der
/// mittlere Abstand der Stufe L ist `t0 · 2^L`.
pub const LEVELS: usize = 4;
/// Kleinster Abstand zweier Ereignisse als Anteil von `t0`: begrenzt die Flanken.
const MIN_GAP: f32 = 0.4;

pub struct Chronicle {
    /// Mittlerer Ereignisabstand der Stufe 0 (Jahre).
    pub t0: f32,
    /// Jahre von `aue_chron`, dazu das Jahr heute.
    pub span: [f32; 2],
    pub now: f32,
    /// Je Stufe (Jahr, Hub-Faktor) der Ereignisse, aufsteigend. Das erste liegt
    /// vor `span[0]`, das letzte hinter `span[1]`.
    pub events: [Vec<[f32; 2]>; LEVELS],
}

impl Chronicle {
    pub fn new(seed: u64, oldest: f32, now: f32, t0: f32) -> Chronicle {
        // Runder Anfang: ein paar Jahre mehr Vorgeschichte ändern die Folge nicht.
        let span = [(oldest / 1000.0).floor() * 1000.0 - 1000.0, now + 1.0];
        // Mindestens zwei Texel je Ereignis, sonst verfehlt die Tabelle Kämme.
        let t0 = t0.max(2.0 * (span[1] - span[0]) / CHRON_SIZE[0] as f32);
        let mut rng = SplitMix(seed ^ 0x6175_655F_6368_726F);
        let mut all: Vec<[f32; 2]> = Vec::new();
        let mut year = span[0] - 40.0 * t0;
        while year < span[1] + 40.0 * t0 {
            // Gamma(k = 2) mit Mittel 1; Stärke log-normal, σ = 0,5 (Box-Muller).
            let gamma = -0.5 * (rng.unit().ln() + rng.unit().ln());
            let normal = (-2.0 * rng.unit().ln()).sqrt() * (std::f32::consts::TAU * rng.unit()).cos();
            year += t0 * (MIN_GAP + (1.0 - MIN_GAP) * gamma);
            all.push([year, (0.5 * normal).exp()]);
        }
        let events = std::array::from_fn(|level| with_hub(&strongest(&all, t0, level), t0, level));
        Chronicle { t0, span, now, events }
    }

    /// Texel von `aue_chron` (Belegung s. `floodplain`).
    pub fn texels(&self) -> Vec<[f32; 4]> {
        let [w, h] = CHRON_SIZE;
        let mut out = vec![[0.0; 4]; w * h];
        for (level, events) in self.events.iter().enumerate() {
            let first = events.partition_point(|e| e[0] <= self.span[0]) - 1;
            let mut k = first;
            for (x, texel) in out[..w].iter_mut().enumerate() {
                let year = self.span[0] + (self.span[1] - self.span[0]) * x as f32 / (w - 1) as f32;
                while events[k + 1][0] <= year {
                    k += 1;
                }
                let t = (year - events[k][0]) / (events[k + 1][0] - events[k][0]);
                texel[level] = (k - first) as f32 + t;
            }
            for (x, e) in events[first..=k + 1].iter().enumerate() {
                out[w + x][level] = e[1];
                out[2 * w + x][level] = e[0];
            }
        }
        out[3 * w] = [self.span[0], self.span[1], self.t0, self.now];
        out
    }
}

/// Ereignisse, die in ±Fenster die stärksten sind; das Fenster ist so gewählt,
/// dass im Mittel eines je `t0 · 2^level` übrig bleibt. Größere Fenster behalten
/// eine Teilmenge der kleineren, daher die Verschachtelung.
fn strongest(all: &[[f32; 2]], t0: f32, level: usize) -> Vec<[f32; 2]> {
    let pick = |window: f32| -> Vec<[f32; 2]> {
        let keep = |k: usize| {
            let beats = |m: &usize| (all[*m][1], *m) <= (all[k][1], k);
            (0..k).rev().take_while(|&m| all[k][0] - all[m][0] <= window).all(|m| beats(&m))
                && (k + 1..all.len()).take_while(|&m| all[m][0] - all[k][0] <= window).all(|m| beats(&m))
        };
        // Die äußersten bleiben immer: die Tabelle braucht Nachbarn an den Enden.
        (0..all.len()).filter(|&k| k == 0 || k + 1 == all.len() || keep(k)).map(|k| all[k]).collect()
    };
    if level == 0 {
        return all.to_vec();
    }
    let want = all.len() >> level;
    let (mut lo, mut hi) = (0.0, 4.0 * t0 * (1 << level) as f32);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if pick(mid).len() > want { lo = mid } else { hi = mid }
    }
    pick(hi)
}

/// Stärke → Hub-Faktor. Wo zwei Ereignisse enger stehen als im Mittel, wird die
/// Rippe niedriger statt steiler; der Faktor gehört zum Kamm, nicht zum
/// Zwischenraum, deshalb bleibt das Relief am Kamm stetig.
fn with_hub(events: &[[f32; 2]], t0: f32, level: usize) -> Vec<[f32; 2]> {
    let mean = t0 * (1 << level) as f32;
    let gap = |a: usize, b: usize| events.get(b).map_or(mean, |e| e[0] - events[a][0]);
    (0..events.len())
        .map(|k| {
            let near = gap(k, k + 1).min(if k > 0 { gap(k - 1, k) } else { mean });
            let size = events[k][1].sqrt().clamp(0.7, 1.4) * (1.0 + 0.35 * level as f32);
            [events[k][0], size * (near / mean).min(1.0)]
        })
        .collect()
}

/// Zufallsfolge nur aus dem Seed (Steele et al. 2014).
struct SplitMix(u64);

impl SplitMix {
    /// 0 < x ≤ 1.
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (((z ^ (z >> 31)) >> 40) + 1) as f32 / (1u64 << 24) as f32
    }
}
