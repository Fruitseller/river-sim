//! Uferwälle eines Lappens: wo auf dem Weg des Ufers einer steht, wie hoch er ist und
//! wie grobe Leser ihn finden.
//!
//! Zwei Größen kommen aus der Sim. Der WEG: zwischen zwei Altern liegt die Fläche
//! dazwischen, geteilt durch die Länge der Linie. Das TEMPO: Jahre je Weg. Wo das Ufer
//! schnell wanderte, blieben weite, flache Wälle zurück, wo es stand, wuchs ein hoher.
//!
//! Was die Sim nicht kennt, sind einzelne Hochwasser. Sie stehen in EINER Chronik für die
//! ganze Aue, fest am absoluten Jahr (`flood`): wandert die Welt weiter, bleibt jeder Wall,
//! wo er steht, und nur am jungen Ufer kommen neue dazu.

use super::{CHRON_SIZE, LEVELS, lobes::MIN_PACE, read};

/// Frühere Uferlinie eines Lappens, die einen Wall trägt.
#[derive(Clone, Copy, Debug)]
pub struct Shore {
    pub year: f32,
    /// Weg seit der jüngsten Bank (Kanalbreiten).
    pub way: f32,
    /// Höhe des Walls gegenüber dem Mittel.
    pub hub: f32,
    /// Nummer des Hochwassers in der Chronik.
    pub flood: i32,
}

/// Mittlerer Abstand zweier Wälle (Kanalbreiten, Strick et al. 2018).
const SPACING: f32 = 0.5;
/// Hochwasser, die Wälle bauen könnten: eines je so vielen Jahren. Seine Stärke ist
/// exponentiell verteilt, die stärksten einer langen Zeit ragen also weit heraus.
const FLOOD_YEARS: f32 = 20.0;
/// Platz, den ein Wall um sich lässt (Kanalbreiten): Grundwert, Grenzen, und wie er mit der
/// Stärke des Hochwassers und zufällig schwankt (ln). Neben hohen liegen breite Senken.
const ROOM: f32 = 0.26;
const ROOM_LIMITS: [f32; 2] = [0.22, 2.0];
const ROOM_BY: [f32; 2] = [0.3, 0.75];
/// Kürzer als so viele Kanalbreiten ist kein Weg, auf dem Wälle stehen könnten.
const MIN_TRAVEL: f32 = 0.4;
/// So weit vom Rand des Wegs steht der erste und der letzte.
const MARGIN: f32 = 0.08;
/// Wirkung des Tempos auf Abstand und Höhe, und der Stärke auf die Höhe (ln).
const BY_PACE: [f32; 2] = [0.6, 0.8];
const BY_FLOOD: f32 = 0.6;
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
/// Texel je Zelle, `width` Kanalbreite (Zellen), `now` das Jahr heute.
pub fn walls(mut samples: Vec<[f32; 2]>, per_cell: f32, width: f32, now: f32) -> Walls {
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
    out.place(now);
    out
}

impl Walls {
    fn place(&mut self, now: f32) {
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
        let at = |way: f32| ((way / STEP) as usize).min(count - 1);
        let still = |way: f32| (stay[at(way)] - mean).clamp(-1.2, 1.2);
        // Alle Hochwasser, solange das Ufer hier wanderte, das stärkste zuerst. `rank`: Stärke
        // gegen das, was in der Zeit für einen Wallabstand zu erwarten ist.
        let last = self.path[self.path.len() - 1][0];
        let numbers = ((now - last) / FLOOD_YEARS).floor() as i32..=((now - self.path[0][0]) / FLOOD_YEARS) as i32;
        let mut floods: Vec<(f32, f32, i32)> = numbers
            .filter_map(|number| {
                let (year, strength) = flood(number);
                let way = self.way_at(now - year);
                let usual = (stay[at(way)] + (SPACING / FLOOD_YEARS).ln()).max(0.0);
                let inside = way > MARGIN && way < self.travel - MARGIN;
                inside.then_some((way, (strength - usual).clamp(-2.0, 4.0), number))
            })
            .collect();
        floods.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
        // Ein schwächeres findet nur Platz, wo ihm kein stärkeres zu nahe steht: ein neuer
        // Wall am jungen Ufer ändert damit nichts an den alten.
        let mut taken: Vec<(f32, f32)> = Vec::new();
        for (way, rank, number) in floods {
            if taken.iter().any(|&(other, room)| (other - way).abs() < room) {
                continue;
            }
            let spread = ROOM_BY[0] * rank + ROOM_BY[1] * normal(number as u32, 1) - BY_PACE[0] * still(way);
            taken.push((way, (ROOM * spread.exp()).clamp(ROOM_LIMITS[0], ROOM_LIMITS[1])));
            let hub = (BY_PACE[1] * still(way) + BY_FLOOD * (rank - 0.5)).exp().clamp(0.12, 2.2);
            self.at.push(Shore { year: self.age_at(way), way, hub, flood: number });
        }
        self.at.sort_by(|a, b| a.way.total_cmp(&b.way));
        let spread = self.at.iter().map(|s| still(s.way).powi(2)).sum::<f32>() / self.at.len().max(1) as f32;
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
                let end = |way: f32| Shore { year: 0.0, way, hub: 0.0, flood: 0 };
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
/// 0,35 · 2^L Kanalbreiten. Jede Stufe ist eine Auswahl der feineren.
fn levels(at: &[Shore]) -> [Vec<Shore>; LEVELS] {
    let mut kept: Vec<usize> = (0..at.len()).collect();
    std::array::from_fn(|level| {
        if level > 0 {
            let mut order = kept.clone();
            order.sort_by(|&a, &b| at[b].hub.total_cmp(&at[a].hub).then(a.cmp(&b)));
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

/// Jahr und Stärke (exponentiell verteilt, Mittel 1) eines Hochwassers der Chronik.
fn flood(number: i32) -> (f32, f32) {
    let year = (number as f32 + chance(number as u32, 11)) * FLOOD_YEARS;
    (year, -(1.0 - chance(number as u32, 12)).max(1e-4).ln())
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
