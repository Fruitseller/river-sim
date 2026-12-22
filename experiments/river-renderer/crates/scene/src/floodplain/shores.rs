//! Uferwälle eines Lappens: wo auf dem Weg des Ufers einer steht, wie hoch er ist und
//! wie grobe Leser ihn finden.
//!
//! Zwei Größen kommen aus der Sim. Der WEG: zwischen zwei Altern liegt die Fläche
//! dazwischen, geteilt durch die Länge der Linie. Das TEMPO: Jahre je Weg. Wo das Ufer
//! schnell wanderte, blieben weite, flache Wälle zurück, wo es stand, wuchs ein hoher.
//! Dazu kommt, was die Sim nicht kennt: Hochwasser verschiedener Stärke, als
//! Streuung je Wall.

use super::{CHRON_SIZE, LEVELS, lobes::MIN_PACE, read};

/// Frühere Uferlinie eines Lappens, die einen Wall trägt.
#[derive(Clone, Copy, Debug)]
pub struct Shore {
    pub year: f32,
    /// Weg seit der jüngsten Bank (Kanalbreiten).
    pub way: f32,
    /// Höhe des Walls gegenüber dem Mittel.
    pub hub: f32,
}

/// Grundabstand zweier Wälle bei mittlerem Tempo (Kanalbreiten); mit der Streuung liegt
/// das Mittel bei gut einer halben Breite (Strick et al. 2018).
const SPACING: f32 = 0.4;
/// Kleinster und größter Abstand.
const GAPS: [f32; 2] = [0.24, 2.4];
/// Der jüngste Wall steht gleich hinter dem letzten Ufer.
const FIRST: f32 = 0.12;
/// Kürzer als so viele Kanalbreiten ist kein Weg, auf dem Wälle stehen könnten.
const MIN_TRAVEL: f32 = 0.4;
/// Wirkung des Tempos auf Abstand und Höhe, Streuung der Hochwasser auf beide (jeweils
/// im Logarithmus).
const BY_PACE: [f32; 2] = [0.6, 0.8];
const BY_FLOOD: [f32; 2] = [0.75, 0.85];
/// Neben einem hohen Wall liegt eine breite Senke: Wirkung seiner Stärke auf die Abstände
/// zu beiden Seiten.
const BY_WALL: f32 = 0.2;
/// So hoch ist der höchste Wall eines Satzes mindestens.
const LEADER: f32 = 1.6;
/// Schrittweite auf dem Weg (Kanalbreiten).
const STEP: f32 = 0.02;
/// So weit über beide Enden des Wegs reicht die Tabelle.
const PAD: f32 = 0.5;

pub struct Walls {
    /// Aufsteigend im Weg, `year` ist hier noch das ALTER.
    pub at: Vec<Shore>,
    /// Stützpunkte Alter → Weg.
    path: Vec<[f32; 2]>,
    pub travel: f32,
    /// Streuung von Abstand und Höhe, die allein aus dem Tempo der Sim folgt (ln).
    pub known: [f32; 2],
}

/// `samples`: Alter und Steigung (Jahre je Zelle) der Texel eines Lappens, `per_cell`
/// Texel je Zelle, `width` Kanalbreite (Zellen).
pub fn walls(mut samples: Vec<[f32; 2]>, per_cell: f32, width: f32, seed: u32) -> Walls {
    samples.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let t = &samples;
    let mut out = Walls { at: Vec::new(), path: vec![[0.0, 0.0]], travel: 0.0, known: [0.0; 2] };
    let Some(first) = t.first() else { return out };
    out.path[0][0] = first[0];
    let bins = (t.len() / 60).clamp(3, 64).min(t.len());
    for b in 0..bins {
        let part = &t[b * t.len() / bins..(b + 1) * t.len() / bins];
        let next = t[((b + 1) * t.len() / bins).min(t.len() - 1)][0];
        let years = part[part.len() - 1][0].max(next) - part[0][0];
        let mut pace: Vec<f32> = part.iter().map(|p| p[1]).collect();
        pace.sort_by(f32::total_cmp);
        // Unteres Drittel: der Abstand gilt am Scheitel, zu den Enden laufen die
        // Linien zusammen.
        let pace = pace[pace.len() * 35 / 100];
        let area = part.len() as f32 / per_cell;
        let step = if pace < MIN_PACE { 0.0 } else { (years / pace).min(area / (0.7 * width)) };
        let [age, way] = out.path[out.path.len() - 1];
        out.path.push([age + years.max(1e-3), way + step / width]);
    }
    out.travel = out.path[out.path.len() - 1][1];
    if out.travel < MIN_TRAVEL {
        return out;
    }
    out.place(seed);
    out
}

impl Walls {
    fn place(&mut self, seed: u32) {
        // ln(Jahre je Kanalbreite) entlang des Wegs, über 0,14 Breiten gemittelt.
        let count = (self.travel / STEP) as usize + 1;
        let raw: Vec<f32> = (0..count).map(|k| self.age_at(k as f32 * STEP)).collect();
        let stay: Vec<f32> = (0..count)
            .map(|k| {
                let (a, b) = (k.saturating_sub(4), (k + 4).min(count - 1));
                ((raw[b] - raw[a]) / ((b - a).max(1) as f32 * STEP)).max(1.0).ln()
            })
            .collect();
        let mean = stay.iter().sum::<f32>() / count as f32;
        let still = |s: f32| (stay[((s / STEP) as usize).min(count - 1)] - mean).clamp(-1.2, 1.2);
        let strength = |k: u32| normal(seed, 2 * k + 1);
        let mut ways = vec![FIRST];
        loop {
            let at = ways[ways.len() - 1];
            let k = ways.len() as u32;
            let flood = BY_FLOOD[0] * normal(seed, 2 * k) + BY_WALL * (strength(k - 1) + strength(k));
            let want = (SPACING * (flood - BY_PACE[0] * still(at + 0.3)).exp()).clamp(GAPS[0], GAPS[1]);
            let (lo, hi) = (at + 0.75 * want, (at + 1.3 * want).min(self.travel));
            if lo > self.travel - 0.08 {
                break;
            }
            // In der Nähe des Solls bevorzugt dort, wo das Ufer lange stand.
            let score = |s: f32| still(s) - 0.8 * ((s - at - want) / (0.3 * want)).powi(2);
            let steps = ((hi - lo) / STEP) as usize;
            let best = (0..=steps).map(|k| lo + k as f32 * STEP).max_by(|a, b| score(*a).total_cmp(&score(*b)));
            ways.push(best.unwrap_or(lo));
        }
        let gap = |k: usize| if k == 0 { f32::MAX } else { ways[k] - ways[k - 1] };
        self.at = (0..ways.len())
            .map(|k| {
                let flood = BY_FLOOD[1] * strength(k as u32);
                let hub = (BY_PACE[1] * still(ways[k]) + flood - 0.2).exp().clamp(0.12, 2.2);
                // Dicht hintereinander ist kein Platz für zwei hohe.
                let room = gap(k).min(if k + 1 < ways.len() { gap(k + 1) } else { f32::MAX });
                Shore { year: self.age_at(ways[k]), way: ways[k], hub: hub * (room / 0.4).min(1.0) }
            })
            .collect();
        // Das letzte Ufer vor dem Verlassen trägt die Form des früheren Laufs.
        self.at[0].hub = self.at[0].hub.max(1.2);
        // Ein Hochwasser überragt die anderen: an diesem Wall hält sich das Auge fest.
        if let Some(leader) = self.at.iter_mut().skip(1).max_by(|a, b| a.hub.total_cmp(&b.hub)) {
            leader.hub = leader.hub.max(LEADER);
        }
        let spread = ways.iter().map(|&s| still(s).powi(2)).sum::<f32>() / ways.len() as f32;
        self.known = BY_PACE.map(|e| e * spread.sqrt());
    }

    /// Umkehrung von Alter → Weg.
    fn age_at(&self, way: f32) -> f32 {
        let path = &self.path;
        let k = path.partition_point(|p| p[1] < way).clamp(1, path.len() - 1);
        let (a, b) = (path[k - 1], path[k]);
        a[0] + (b[0] - a[0]) * ((way - a[1]) / (b[1] - a[1]).max(1e-6)).clamp(0.0, 1.0)
    }

    pub fn way_at(&self, age: f32) -> f32 {
        let k = self.path.partition_point(|p| p[0] < age).clamp(1, self.path.len() - 1);
        let (a, b) = (self.path[k - 1], self.path[k]);
        a[1] + (b[1] - a[1]) * ((age - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0)
    }

    /// Wall vor `way` und Anteil bis zum nächsten; an den Enden derselbe Wall zweimal.
    pub fn between(&self, way: f32) -> [(usize, f32); 2] {
        let last = self.at.len() - 1;
        let k = self.at.partition_point(|s| s.way <= way);
        if k == 0 || k > last {
            return [(k.min(last), 1.0), (k.min(last), 0.0)];
        }
        let p = (way - self.at[k - 1].way) / (self.at[k].way - self.at[k - 1].way);
        [(k - 1, 1.0 - p), (k, p)]
    }

    /// Ebene Fläche hinter Wall `k`, auf der älteren (`older`) oder jüngeren Seite: der
    /// Punkt, an dem das Profil die Mitte zwischen Kamm und Senke kreuzt.
    pub fn level_beside(&self, k: Option<usize>, older: bool) -> f32 {
        let Some(k) = k.filter(|&k| k < self.at.len()) else {
            return if older { -0.3 } else { self.travel + 0.3 };
        };
        let near = if older { k + 1 } else { k.wrapping_sub(1) };
        let gap = self.at.get(near).map_or(1.0, |s| (s.way - self.at[k].way).abs());
        let floor = read::floor(gap);
        let share = -floor / (1.0 - floor);
        let reach =
            if older { read::LAND.min(read::SWALE_AT * gap) } else { read::RIVER.min((1.0 - read::SWALE_AT) * gap) };
        let d = (2.0 * share - 1.0).acos() / std::f32::consts::PI * reach;
        self.at[k].way + if older { d } else { -d }
    }
}

/// `aue_chron`: Weg → Phase je Stufe, dazu Höhe und Weg jedes Walls je Stufe.
pub struct Table {
    pub texels: Vec<[f32; 4]>,
    /// Kanalbreiten je Schritt der Weg-Zeilen.
    pub step: f32,
    /// Erster Schritt je Lappen (Weg −`PAD`).
    starts: Vec<f32>,
}

impl Table {
    pub fn new(lobes: &[Walls], oldest: f32, now: f32) -> Table {
        let [w, h] = CHRON_SIZE;
        let rows = read::WAY_ROWS;
        let mut step = 0.04;
        let entries =
            |step: f32| -> usize { lobes.iter().map(|l| ((l.travel + 2.0 * PAD) / step).ceil() as usize + 2).sum() };
        while entries(step) > w * rows {
            step *= 1.1;
        }
        let mut texels = vec![[0.0f32; 4]; w * h];
        let (mut starts, mut start, mut nodes) = (Vec::new(), 0usize, [0usize; LEVELS]);
        for l in lobes {
            starts.push(start as f32);
            let count = ((l.travel + 2.0 * PAD) / step).ceil() as usize + 2;
            for (level, kept) in levels(&l.at).into_iter().enumerate() {
                // An beiden Enden ein Wall ohne Höhe.
                let end = |way: f32| Shore { year: 0.0, way, hub: 0.0 };
                let row: Vec<Shore> = std::iter::once(end(-PAD - 0.1))
                    .chain(kept)
                    .chain([end(l.travel + PAD + 0.1), end(l.travel + PAD + 1.0)])
                    .collect();
                for x in 0..count {
                    let way = x as f32 * step - PAD;
                    let k = row.partition_point(|s| s.way <= way).clamp(1, row.len() - 1) - 1;
                    let p = ((way - row[k].way) / (row[k + 1].way - row[k].way)).clamp(0.0, 1.0);
                    texels[start + x][level] = (nodes[level] + k) as f32 + p;
                }
                for (k, s) in row.iter().enumerate() {
                    let at = nodes[level] + k;
                    // Mehr Wälle als Platz: die letzten bleiben ohne Höhe.
                    if at < w * read::WALL_ROWS {
                        texels[w * rows + at][level] = s.hub * (1.0 + 0.15 * level as f32);
                        texels[w * (rows + read::WALL_ROWS) + at][level] = s.way;
                    }
                }
                nodes[level] += row.len();
            }
            start += count;
        }
        texels[w * (h - 1)] = [oldest, step, nodes[0] as f32, now];
        Table { texels, step, starts }
    }

    /// Wert von `aue_time.G` zu einem Weg im Lappen.
    pub fn coordinate(&self, lobe: usize, way: f32) -> f32 {
        self.starts[lobe] + (way + PAD) / self.step
    }
}

/// Die Wälle je Stufe: Stufe L behält die höchsten im Abstand von mindestens
/// 0,35 · 2^L Kanalbreiten. Jede Stufe ist eine Auswahl der feineren, der jüngste Wall
/// bleibt in allen.
fn levels(at: &[Shore]) -> [Vec<Shore>; LEVELS] {
    let mut kept: Vec<usize> = (0..at.len()).collect();
    std::array::from_fn(|level| {
        if level > 0 {
            let mut order = kept.clone();
            order.sort_by(|&a, &b| at[b].hub.total_cmp(&at[a].hub).then(a.cmp(&b)));
            order.sort_by_key(|&k| k != 0);
            let mut chosen: Vec<usize> = Vec::new();
            for k in order {
                if chosen.iter().all(|&m| (at[m].way - at[k].way).abs() >= 0.35 * (1 << level) as f32) {
                    chosen.push(k);
                }
            }
            chosen.sort_unstable();
            kept = chosen;
        }
        kept.iter().map(|&k| at[k]).collect()
    })
}

/// 0…1, nur aus zwei Nummern.
fn chance(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ 0x5bd1_e995;
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xFFFF) as f32 / 65535.0
}

/// Normalverteilt (Box-Muller), auf ±2 begrenzt.
fn normal(a: u32, b: u32) -> f32 {
    let (u, v) = (chance(a, 2 * b).max(1e-4), chance(a, 2 * b + 1));
    ((-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()).clamp(-2.0, 2.0)
}
