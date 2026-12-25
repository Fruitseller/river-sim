//! Wandernde Läufe: Wohin ist der Fluss zwischen zwei Weltständen gerückt? Ein Lauf, der seine
//! eigene Breite weit zur Seite wandert, ist weder ein neues Bett noch ein verlassenes. Blendete
//! das Bild beide Stände nur ineinander, stünde auf halbem Weg Wiese im Fluss.
//!
//! Das Feld nennt je Zelle den Versatz (Welt, xz) vom vorigen in den neuen Stand, null fern der
//! Läufe. Gelände, Boden und Wasser lesen damit den alten Stand dort, woher ein Ort kommt, und den
//! neuen dort, wohin er geht (`common/lift.wgsl::drifted`): Bett, Ufer und Kiesbank rücken als
//! Ganzes. An beiden Enden des Übergangs steht genau der jeweilige Stand.

use super::raster::by_strips;
use super::station::Station;
use super::{Input, smoothstep};
use crate::floodplain::par_map;

/// Weiter (Welt) gilt ein Lauf nicht mehr als derselbe, ein schmaler schon nach so vielen Breiten: Ein
/// Bach, der zwanzig Breiten daneben liegt, hat ein neues Bett, er ist nicht dorthin gewandert.
const FAR: f32 = 2.5;
const WIDTHS: f32 = 6.0;
/// Kleinere Läufe (Zellen Einzugsgebiet) zeichnet niemand (`Params::min_discharge`).
const FLOW: f32 = 160.0;
/// Weniger Versatz (Welt) sieht niemand.
pub(super) const LEAST: f32 = 0.02;
/// Über so viele Stützpunkte je Seite ist der Versatz gemittelt, und so läuft er an einem Ende aus.
const SMOOTH: usize = 10;
/// So viele Stützpunkte ohne Vorgänger überbrückt der Versatz, und so weit (Welt) darf er springen.
const GAP: usize = 24;
const JUMP: f32 = 1.2;
/// Neben dem Ufer reicht der Versatz so weit (Welt), mindestens aber `SLACK`-mal so weit, wie er
/// groß ist: Das Land daneben wird gestaucht und gedehnt und darf sich nicht überschlagen.
const BESIDE: f32 = 1.0;
const SLACK: f32 = 2.6;
/// Abzug vor dem Übergang.
const GONE: f32 = -0.5;
/// Jeder Ort folgt dem nächsten Lauf: So weit (Welt) neben dem Ufer zählt einer nur noch ein Achtel.
/// Zählten alle gleich, zöge ein breiter wandernder Fluss den stehenden Bach nebenan aus seinem Bett.
const NEAREST: f32 = 0.1;
/// Ankunft, die nie kommt.
const NEVER: f32 = 3.0;

/// Versatz und Gewicht 0…1 eines Stützpunkts; ohne Gewicht gibt es im alten Stand keinen Lauf dazu, oder der Versatz
/// verfehlt ihn (`opening.rs::missed`).
pub(super) type Move = ([f32; 2], f32);

/// Die Läufe eines Stands, nach Ort.
pub(super) struct Before {
    origin: [f32; 2],
    side: i32,
    /// Lauf und Stützpunkt in `lines`.
    bins: Vec<Vec<[u32; 2]>>,
    lines: Vec<Vec<Station>>,
}

impl Before {
    pub fn new<'a>(input: &Input, runs: impl Iterator<Item = &'a [Station]>) -> Before {
        let side = (input.n as f32 * input.cell / FAR).ceil() as i32 + 1;
        let bins = vec![Vec::new(); (side * side) as usize];
        let mut before = Before { origin: input.origin, side, bins, lines: Vec::new() };
        for (k, run) in runs.enumerate() {
            let line: Vec<Station> = run.iter().filter(|s| flows(s)).copied().collect();
            for (i, s) in line.iter().enumerate() {
                let [x, z] = before.bin(s.pos);
                before.bins[(z * side + x) as usize].push([k as u32, i as u32]);
            }
            before.lines.push(line);
        }
        before
    }

    /// Die Stützpunkte in den Fächern um `p`.
    fn around(&self, p: [f32; 2]) -> impl Iterator<Item = &Station> {
        let [i, j] = self.bin(p);
        let within = move |v: i32| (v - 1).max(0)..=(v + 1).min(self.side - 1);
        within(j)
            .flat_map(move |j| within(i).flat_map(move |i| &self.bins[(j * self.side + i) as usize]))
            .map(|&[k, i]| &self.lines[k as usize][i as usize])
    }

    /// Die sichtbaren Läufe, jeder stromab.
    pub fn lines(&self) -> &[Vec<Station>] {
        &self.lines
    }

    fn bin(&self, p: [f32; 2]) -> [i32; 2] {
        [0, 1].map(|c| (((p[c] - self.origin[c]) / FAR) as i32).clamp(0, self.side - 1))
    }

    /// Abstand (Welt) von `s` zum nächsten Lauf, der fast so breit ist wie er, bis `FAR`: zur Mitte und zum Wasser.
    /// Ein Rinnsal, das in seinem Bett zurückbleibt, führt ihn nicht weiter.
    pub fn beside(&self, s: &Station) -> [f32; 2] {
        self.near(s, 0.7 * wide(s))
    }

    /// Dasselbe für jeden Lauf, der breiter ist als `least` (Welt).
    pub fn near(&self, s: &Station, least: f32) -> [f32; 2] {
        self.around(s.pos)
            .filter(|o| wide(o) > least)
            .map(|o| ((o.pos[0] - s.pos[0]).hypot(o.pos[1] - s.pos[1]), o.half[0].max(o.half[1])))
            .fold([FAR; 2], |[mid, edge], (d, half)| [mid.min(d), edge.min((d - half).max(0.0))])
    }

    /// Nächster alter Stützpunkt derselben Richtung und ähnlicher Breite.
    fn find(&self, s: &Station) -> Option<&Station> {
        let far = FAR.min(WIDTHS * wide(s));
        let mut best: Option<(f32, &Station)> = None;
        for o in self.around(s.pos) {
            let d = (o.pos[0] - s.pos[0]).hypot(o.pos[1] - s.pos[1]);
            let along = o.tan[0] * s.tan[0] + o.tan[1] * s.tan[1];
            let like = (wide(o) / wide(s)).clamp(0.01, 100.0);
            if d < best.map_or(far, |b| b.0) && along > 0.5 && (0.4..2.5).contains(&like) {
                best = Some((d, o));
            }
        }
        best.map(|b| b.1)
    }
}

fn flows(s: &Station) -> bool {
    s.speed > 0.0 && s.discharge >= FLOW
}

pub(super) fn wide(s: &Station) -> f32 {
    s.half[0] + s.half[1]
}

/// Wie sehr ein Lauf mit diesem Versatz (Welt) an seinem Ort bleibt, 0…1.
pub(super) fn stands(by: [f32; 2]) -> f32 {
    1.0 - smoothstep(0.05, 0.2, by[0].hypot(by[1]))
}

/// Je Lauf und Stützpunkt, woher er kommt.
pub(super) fn moves(before: &Before, now: &[Vec<Station>]) -> Vec<Vec<Move>> {
    par_map(now.len(), |r| {
        let run = &now[r];
        let mut was: Vec<_> = run
            .iter()
            .map(|s| before.find(s).filter(|_| flows(s)).map(|o| [0, 1].map(|c| s.pos[c] - o.pos[c])))
            .collect();
        bridge(&mut was);
        cut_off(run, &mut was);
        let mut out = vec![([0.0; 2], 0.0); run.len()];
        let mut from = 0;
        for piece in was.chunk_by(|a, b| joined(*a, *b)) {
            let to = from + piece.len();
            let raw: Vec<[f32; 2]> = piece.iter().flatten().copied().collect();
            // Ein Stück, das rückt, blendet an seinen Enden aus, und kurz sagt es zu wenig. Eins, das
            // steht, hält sein Bett bis zuletzt, auch das letzte Stück vor der Mündung.
            for i in 0..raw.len() {
                let part = &raw[i.saturating_sub(SMOOTH)..(i + SMOOTH + 1).min(raw.len())];
                let mean = [0, 1].map(|c| part.iter().map(|d| d[c]).sum::<f32>() / part.len() as f32);
                let end = |open: bool, k: usize| {
                    if open { smoothstep(0.0, 2.0 * SMOOTH as f32, k as f32) } else { 1.0 }
                };
                let long = f32::from(raw.len() > 2 * SMOOTH);
                let moves = long * end(from > 0, i) * end(to < run.len(), raw.len() - 1 - i);
                let stands = stands(mean);
                out[from + i] = (mean, moves.max(stands));
            }
            from = to;
        }
        out
    })
}

/// Kurze Lücken, etwa an einer Mündung, füllt der Versatz ihrer beiden Seiten.
fn bridge(was: &mut [Option<[f32; 2]>]) {
    let mut last: Option<usize> = None;
    for i in 0..was.len() {
        let Some(b) = was[i] else { continue };
        if let Some((l, a)) = last.and_then(|l| Some((l, was[l]?))).filter(|(l, _)| (2..=GAP).contains(&(i - l))) {
            for (k, gap) in was[l..i].iter_mut().enumerate().skip(1) {
                let t = k as f32 / (i - l) as f32;
                *gap = Some([0, 1].map(|c| a[c] + t * (b[c] - a[c])));
            }
        }
        last = Some(i);
    }
}

/// Bricht ein Fluss durch, liegt der Anfang des neuen Wegs noch neben dem alten und wäre bis `FAR` ein
/// wandernder Lauf. Wanderte er, risse er am Ende dieses Stücks vom Rest ab. Von dort zurück bis dorthin, wo beide
/// Betten sich zur Hälfte decken, gilt deshalb auch er als neues Bett. Ein Durchbruch ist, wo der Versatz auf einen
/// anderen alten Arm springt oder auf ein längeres Stück der alte Lauf fehlt; ein kurzes ist nur eine verlegte
/// Mündung.
fn cut_off(run: &[Station], was: &mut [Option<[f32; 2]>]) {
    let mut from = 0;
    let mut pieces = Vec::new();
    for piece in was.chunk_by(|a, b| joined(*a, *b)) {
        pieces.push(from..from + piece.len());
        from += piece.len();
    }
    let tears = |beside: &std::ops::Range<usize>| was[beside.start].is_some() || beside.len() > 2 * SMOOTH;
    let apart = |i: &usize| was[*i].is_some_and(|d| d[0].hypot(d[1]) > 0.5 * wide(&run[*i]));
    let mut new = Vec::new();
    for pair in pieces.windows(2) {
        let [before, after] = pair else { continue };
        if tears(before) {
            new.extend(after.clone().take_while(apart));
        }
        if tears(after) {
            new.extend(before.clone().rev().take_while(apart));
        }
    }
    new.into_iter().for_each(|i| was[i] = None);
}

/// Gehören zwei Nachbarn zum selben alten Lauf? In einem Bogen und an einer Mündung springt der
/// nächste alte Punkt ein Stück, ohne dass dort ein anderer Fluss läge.
fn joined(a: Option<[f32; 2]>, b: Option<[f32; 2]>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a[0] - b[0]).hypot(a[1] - b[1]) < JUMP,
        (None, None) => true,
        _ => false,
    }
}

/// Je Sim-Zelle, leer, wenn nichts gewandert ist:
/// - 0, 1 Versatz (Welt, xz),
/// - 2 wann das vordere Ufer ankommt, in Anteilen des Wegs. 0: Es war schon da, `NEVER`: Es kommt
///   nicht hin. Davor steht das alte Land still und bricht erst ab, wenn das Ufer es erreicht,
/// - 3 ob der Ort im neuen Bett liegt: 1 von der Mitte nach vorn, 0 am hinteren Ufer, wo schon dessen
///   Bank liegt,
/// - 4 wann das hintere Ufer abzieht. Danach steht das Land still, samt allem, was darauf wächst: Alt
///   ist es, wo das Ufer nie war (unter 0), sonst neue Bank.
pub(super) fn field(input: &Input, now: &[Vec<Station>], moves: &[Vec<Move>]) -> Vec<[f32; 5]> {
    let far = |m: &Move| m.0[0].hypot(m.0[1]);
    if !moves.iter().flatten().any(|m| m.1 > 0.0 && far(m) > LEAST) {
        return Vec::new();
    }
    let (n, cell) = (input.n, input.cell);
    // Abdrücke in der Reihenfolge, in der sie sich summieren: Ort (Zelle), wie weit zurück auf dem Weg, Versatz
    // samt Gewicht, seine Länge, halbe Breite.
    let mut stamps = Vec::new();
    for (run, moves) in now.iter().zip(moves) {
        for (s, m) in run.iter().zip(moves).step_by(4).filter(|(_, m)| m.1 > 0.0) {
            let d = far(m);
            // Der ganze Weg vom alten zum neuen Ort rückt, nicht nur seine Enden.
            for k in 0..if d > LEAST { 3 } else { 1 } {
                let back = 0.5 * k as f32;
                let c = [0, 1].map(|a| (s.pos[a] - back * m.0[a] - input.origin[a]) / cell);
                stamps.push((c, back, *m, d, 0.5 * wide(s)));
            }
        }
    }
    let mut field = vec![[0.0; 5]; n * n];
    by_strips(&mut field, n, |rows, strip| {
        // Gewichtete Summe des Versatzes, Summe der Gewichte, größte Hülle, gewichtete Ankunft, Lage im
        // neuen Bett, gewichteter Abzug.
        let mut sum = vec![[0.0f32; 7]; strip.len()];
        for &(c, back, m, d, half) in &stamps {
            let reach = BESIDE.max(SLACK * d);
            let long = d.max(LEAST);
            let r = (half + reach) / cell;
            let range = |v: f32| (v - r).ceil().max(0.0) as usize..=((v + r).max(0.0) as usize).min(n - 1);
            let (first, last) = range(c[1]).into_inner();
            for j in first.max(rows.start)..(last + 1).min(rows.end) {
                for i in range(c[0]) {
                    let at = [i as f32 - c[0], j as f32 - c[1]].map(|v| v * cell);
                    let beside = (at[0].hypot(at[1]) - half).max(0.0);
                    let hull = m.1 * (1.0 - smoothstep(0.05 * reach, reach, beside));
                    let w = hull * hull * (NEAREST / (NEAREST + beside)).powi(3);
                    // Wie weit der Ort vor der Mitte des alten Laufs liegt.
                    let ahead = (at[0] * m.0[0] + at[1] * m.0[1]) / long + (1.0 - back) * d;
                    let arrives = ((ahead - half) / long).clamp(0.0, NEVER);
                    let leaves = ((ahead + half) / long).clamp(GONE, 1.0);
                    let behind = (-(at[0] * m.0[0] + at[1] * m.0[1]) / long).max(0.0);
                    let within = back == 0.0 && at[0].hypot(at[1]) < 1.2 * half;
                    let inner = if within { 1.0 - behind / half } else { 0.0 };
                    let t = &mut sum[(j - rows.start) * n + i];
                    *t = [
                        t[0] + w * m.0[0],
                        t[1] + w * m.0[1],
                        t[2] + w,
                        t[3].max(hull),
                        t[4] + w * arrives,
                        t[5].max(inner),
                        t[6] + w * leaves,
                    ];
                }
            }
        }
        for (out, t) in strip.iter_mut().zip(sum).filter(|(_, t)| t[2] > 0.0) {
            *out = [t[0] / t[2] * t[3], t[1] / t[2] * t[3], t[4] / t[2], t[5], t[6] / t[2]];
        }
    });
    blur(&mut field, n, 1);
    blur(&mut field, n, n);
    field
}

/// `field` an einem Ort (Zellen), bilinear.
pub(super) fn sample<const N: usize>(field: &[[f32; N]], n: usize, x: f32, z: f32) -> [f32; N] {
    if field.is_empty() {
        return [0.0; N];
    }
    let [(i, u), (j, v)] = [x, z].map(|a| {
        let a = a.clamp(0.0, n as f32 - 1.001);
        (a as usize, a.fract())
    });
    let k = j * n + i;
    let four = [field[k], field[k + 1], field[k + n], field[k + n + 1]];
    if four == [[0.0; N]; 4] {
        return [0.0; N];
    }
    std::array::from_fn(|c| {
        let row = |a: usize| four[a][c] + u * (four[a + 1][c] - four[a][c]);
        row(0) + v * (row(2) - row(0))
    })
}

/// Kern 1 4 6 4 1 längs einer Achse, `stride` 1 oder `size`: Knicke zwischen zwei Läufen mit
/// verschiedenem Versatz falteten das Land dazwischen.
pub(super) fn blur<const N: usize>(field: &mut Vec<[f32; N]>, size: usize, stride: usize) {
    let from = std::mem::take(field);
    let at = |k: usize, off: isize| {
        let i = if stride == 1 { k % size } else { k / size } as isize;
        from[(k as isize + ((i + off).clamp(0, size as isize - 1) - i) * stride as isize) as usize]
    };
    *field = par_map(from.len(), |k| {
        // Weit weg von jedem Lauf ist nichts zu tun.
        if (-2..=2).all(|off| at(k, off) == [0.0; N]) {
            return [0.0; N];
        }
        std::array::from_fn(|c| {
            (at(k, -2)[c] + 4.0 * at(k, -1)[c] + 6.0 * from[k][c] + 4.0 * at(k, 1)[c] + at(k, 2)[c]) / 16.0
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        sized(128)
    }

    fn sized(n: usize) -> Input {
        let flat = vec![0.0; n * n];
        Input {
            n,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            h: flat.clone(),
            filled: flat.clone(),
            ice: flat,
            floodplain: vec![false; n * n],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Lauf entlang x bei z = 10, in der Mitte um `off` (Welt) ausgebuchtet.
    fn run(off: f32) -> Vec<Station> {
        (0..200)
            .map(|i| {
                let x = 2.0 + 0.08 * i as f32;
                let bend = smoothstep(5.0, 9.0, x) * (1.0 - smoothstep(11.0, 15.0, x));
                Station {
                    pos: [x, 10.0 + off * bend],
                    tan: [1.0, 0.0],
                    s: i as f32 * 0.08,
                    discharge: 5000.0,
                    half: [0.3; 2],
                    speed: 0.4,
                    open: 1.0,
                    ..Station::default()
                }
            })
            .collect()
    }

    fn drift(old: &[Station], new: &[Station]) -> Vec<[f32; 5]> {
        let input = input();
        let before = Before::new(&input, [old].into_iter());
        let now = [new.to_vec()];
        field(&input, &now, &moves(&before, &now))
    }

    /// `field`, wie es ein Faden der Reihe nach aufsummiert.
    fn serial(input: &Input, now: &[Vec<Station>], moves: &[Vec<Move>]) -> Vec<[f32; 5]> {
        let far = |m: &Move| m.0[0].hypot(m.0[1]);
        let (n, cell) = (input.n, input.cell);
        // Gewichtete Summe des Versatzes, Summe der Gewichte, größte Hülle, gewichtete Ankunft, Lage im
        // neuen Bett, gewichteter Abzug.
        let mut sum = vec![[0.0f32; 7]; n * n];
        for (run, moves) in now.iter().zip(moves) {
            for (s, m) in run.iter().zip(moves).step_by(4).filter(|(_, m)| m.1 > 0.0) {
                let (d, half) = (far(m), 0.5 * wide(s));
                let reach = BESIDE.max(SLACK * d);
                let long = d.max(LEAST);
                // Der ganze Weg vom alten zum neuen Ort rückt, nicht nur seine Enden.
                for k in 0..if d > LEAST { 3 } else { 1 } {
                    let back = 0.5 * k as f32;
                    let c = [0, 1].map(|a| (s.pos[a] - back * m.0[a] - input.origin[a]) / cell);
                    let r = (half + reach) / cell;
                    let range = |v: f32| (v - r).ceil().max(0.0) as usize..=((v + r).max(0.0) as usize).min(n - 1);
                    for j in range(c[1]) {
                        for i in range(c[0]) {
                            let at = [i as f32 - c[0], j as f32 - c[1]].map(|v| v * cell);
                            let beside = (at[0].hypot(at[1]) - half).max(0.0);
                            let hull = m.1 * (1.0 - smoothstep(0.05 * reach, reach, beside));
                            let w = hull * hull * (NEAREST / (NEAREST + beside)).powi(3);
                            // Wie weit der Ort vor der Mitte des alten Laufs liegt.
                            let ahead = (at[0] * m.0[0] + at[1] * m.0[1]) / long + (1.0 - back) * d;
                            let arrives = ((ahead - half) / long).clamp(0.0, NEVER);
                            let leaves = ((ahead + half) / long).clamp(GONE, 1.0);
                            let behind = (-(at[0] * m.0[0] + at[1] * m.0[1]) / long).max(0.0);
                            let within = k == 0 && at[0].hypot(at[1]) < 1.2 * half;
                            let inner = if within { 1.0 - behind / half } else { 0.0 };
                            let t = &mut sum[j * n + i];
                            *t = [
                                t[0] + w * m.0[0],
                                t[1] + w * m.0[1],
                                t[2] + w,
                                t[3].max(hull),
                                t[4] + w * arrives,
                                t[5].max(inner),
                                t[6] + w * leaves,
                            ];
                        }
                    }
                }
            }
        }
        let mut field: Vec<[f32; 5]> = sum
            .into_iter()
            .map(|t| {
                if t[2] > 0.0 {
                    [t[0] / t[2] * t[3], t[1] / t[2] * t[3], t[4] / t[2], t[5], t[6] / t[2]]
                } else {
                    [0.0; 5]
                }
            })
            .collect();
        let blur = |field: &mut Vec<[f32; 5]>, size: usize, stride: usize| {
            let from = std::mem::take(field);
            let at = |k: usize, off: isize| {
                let i = if stride == 1 { k % size } else { k / size } as isize;
                from[(k as isize + ((i + off).clamp(0, size as isize - 1) - i) * stride as isize) as usize]
            };
            field.extend((0..from.len()).map(|k| {
                // Weit weg von jedem Lauf ist nichts zu tun.
                if (-2..=2).all(|off| at(k, off) == [0.0; 5]) {
                    return [0.0; 5];
                }
                [0, 1, 2, 3, 4].map(|c| {
                    (at(k, -2)[c] + 4.0 * at(k, -1)[c] + 6.0 * from[k][c] + 4.0 * at(k, 1)[c] + at(k, 2)[c]) / 16.0
                })
            }));
        };
        blur(&mut field, n, 1);
        blur(&mut field, n, n);
        field
    }

    /// Verteilt kommt Bit für Bit dasselbe heraus, auch wo Läufe sich überlagern, am Rand der Welt und im
    /// letzten Streifen, wenn er kürzer ist.
    #[test]
    fn strips_sum_to_the_same_bits_as_one_thread() {
        // 130 Zellen lassen dem letzten Streifen zwei Zeilen.
        for n in [128, 130] {
            let input = sized(n);
            let aside = |off: f32, z: f32| -> Vec<Station> {
                run(off).into_iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + z], ..s }).collect()
            };
            let old = [run(0.0), aside(0.0, 1.1), aside(0.4, -9.9), aside(0.0, 10.3)];
            let now = [run(1.5), aside(0.3, 1.1), aside(1.0, -9.9), aside(-0.5, 10.3)];
            let before = Before::new(&input, old.iter().map(|r| &r[..]));
            let moves = moves(&before, &now);
            for (run, moves) in now.iter().zip(&moves) {
                assert_eq!(super::moves(&before, std::slice::from_ref(run))[0], *moves);
            }
            let bits = |f: Vec<[f32; 5]>| -> Vec<[u32; 5]> { f.into_iter().map(|t| t.map(f32::to_bits)).collect() };
            let field = bits(field(&input, &now, &moves));
            assert!(field.iter().filter(|t| t[1] != 0).count() > 500, "es wandert zu wenig");
            assert!(field[(n - 2) * n..].iter().any(|t| t[1] != 0), "n = {n}: in den letzten Zeilen wandert nichts");
            assert!(field == bits(serial(&input, &now, &moves)), "n = {n}");
        }
    }

    /// Der neue Weg schneidet eine Schleife ab: Kein Stück davon wandert halb hinüber, es risse vom Rest ab.
    #[test]
    fn a_cutoff_opens_a_new_bed_instead_of_wandering_halfway() {
        let input = input();
        let old = run(5.0);
        let before = Before::new(&input, [&old[..]].into_iter());
        for (new, what) in
            [(run(0.0), "ganz"), (run(0.0)[..120].to_vec(), "bis zu einer Mündung mitten in der Schleife")]
        {
            let moves = &moves(&before, std::slice::from_ref(&new))[0];
            assert!(moves.iter().filter(|m| m.1 > 0.5).count() > 20, "{what}: davor läuft der Fluss weiter");
            for (s, (d, w)) in new.iter().zip(moves) {
                assert!(*w == 0.0 || d[0].hypot(d[1]) < 0.4, "{what}: bei {:?} um {d:?} mit {w}", s.pos);
            }
        }
    }

    /// Auch ein einzelner Wert reicht nach beiden Seiten zwei Zellen weit, ohne Loch neben sich.
    #[test]
    fn the_blur_reaches_the_direct_neighbours() {
        for (stride, step) in [(1, 1), (16, 16)] {
            let mut field = vec![[0.0; 5]; 256];
            field[8 * 16 + 8] = [16.0; 5];
            blur(&mut field, 16, stride);
            let along: Vec<f32> = (0..7).map(|k| field[8 * 16 + 8 + k * step - 3 * step][0]).collect();
            assert_eq!(along, [0.0, 1.0, 4.0, 6.0, 4.0, 1.0, 0.0], "Schrittweite {stride}");
        }
    }

    #[test]
    fn a_wandering_river_takes_its_banks_along() {
        let field = drift(&run(0.0), &run(1.5));
        let at = |x: f32, z: f32| sample(&field, 128, x / 0.16, z / 0.16);
        // Auf dem ganzen Weg vom alten zum neuen Ort rückt alles gleich weit.
        for z in [10.0, 10.75, 11.5] {
            assert!((at(10.0, z)[1] - 1.5).abs() < 0.2, "bei z = {z}: {:?}", at(10.0, z));
        }
        // Das vordere Ufer (0,3 vor der Mitte) kommt der Reihe nach an, hinter ihm war es schon.
        let when = [9.5, 10.3, 11.05, 11.8, 12.6].map(|z| at(10.0, z)[2]);
        assert!(when[0] < 0.05 && when[1] < 0.15 && (0.35..0.65).contains(&when[2]), "{when:?}");
        assert!((0.8..1.2).contains(&when[3]) && when[4] > 1.3, "{when:?}");
        // Das hintere Ufer (0,3 dahinter) zieht ebenso ab, das Land dahinter hat es nie berührt.
        let when = [8.9, 9.7, 10.45, 11.2, 12.0].map(|z| at(10.0, z)[4]);
        assert!(when[0] < -0.4 && when[1].abs() < 0.15 && (0.35..0.65).contains(&when[2]), "{when:?}");
        assert!((0.8..=1.0).contains(&when[3]) && when[4] > 0.9, "{when:?}");
        assert!(at(10.0, 17.0) == [0.0; 5] && at(3.0, 10.0)[1].abs() < 0.05, "fern des Bogens rückt nichts");
        // Das Land daneben wird gestaucht, aber nie umgestülpt: Der Versatz ändert sich langsamer als der Ort.
        for z in 1..128 {
            let d = field[z * 128 + 62][1] - field[(z - 1) * 128 + 62][1];
            assert!(d.abs() < 0.9 * 0.16, "Zeile {z}: {d}");
        }
    }

    #[test]
    fn a_creek_stays_in_its_bed_while_the_river_beside_it_wanders() {
        let creek = |z: f32| -> Vec<Station> {
            let thin = |s: Station| Station { pos: [s.pos[0], z], half: [0.08; 2], discharge: 400.0, ..s };
            run(0.0).into_iter().map(thin).collect()
        };
        let input = input();
        // Hinter dem Fluss, der von z = 10 nach z = 11,5 rückt, und vor ihm. Weniger als seine eigene
        // Breite (0,16) darf der Bach mitgehen.
        for z in [8.9, 12.7] {
            let old = [run(0.0), creek(z)];
            let now = [run(1.5), creek(z)];
            let before = Before::new(&input, old.iter().map(|r| &r[..]));
            let field = field(&input, &now, &moves(&before, &now));
            let at = |z: f32| sample(&field, 128, 10.0 / 0.16, z / 0.16)[1];
            assert!(at(z).abs() < 0.16, "Bach bei z = {z} rückt um {}", at(z));
            assert!((at(10.75) - 1.5).abs() < 0.2, "der Fluss rückt um {}", at(10.75));
            // Auch an der Mündung, hinter der nichts mehr fließt.
            let mouth = |mut s: Vec<Station>| {
                s[110..].iter_mut().for_each(|s| s.speed = 0.0);
                s
            };
            let (old, now) = ([run(0.0), mouth(creek(z))], [run(1.5), mouth(creek(z))]);
            let before = Before::new(&input, old.iter().map(|r| &r[..]));
            let field = super::field(&input, &now, &moves(&before, &now));
            let end = sample(&field, 128, 10.6 / 0.16, z / 0.16)[1];
            assert!(end.abs() < 0.16, "die Mündung bei z = {z} rückt um {end}");
        }
    }

    /// Ein Bach, der viele Breiten daneben wieder auftaucht, ist nicht gewandert: Sonst striche er quer
    /// über alles, was dazwischen fließt.
    #[test]
    fn a_creek_that_jumps_does_not_wander() {
        let thin = |off: f32| -> Vec<Station> {
            run(off).into_iter().map(|s| Station { half: [0.08; 2], discharge: 400.0, ..s }).collect()
        };
        let at = |off: f32| {
            let field = drift(&thin(0.0), &thin(off));
            sample(&field, 128, 10.0 / 0.16, (10.0 + 0.5 * off) / 0.16)[1]
        };
        assert!((at(0.6) - 0.6).abs() < 0.15, "nah wandert er: {}", at(0.6));
        assert!(at(1.8).abs() < 0.1, "so weit nicht: {}", at(1.8));
    }

    #[test]
    fn a_confluence_does_not_tear_the_drift_apart() {
        // An der Mündung fehlt dem alten Lauf ein Stück, dahinter geht er mit einem Sprung weiter.
        let old: Vec<_> = (run(0.0).into_iter().enumerate())
            .filter(|(i, _)| !(98..108).contains(i))
            .map(|(i, s)| Station { pos: [s.pos[0], s.pos[1] + if i < 98 { 0.0 } else { 0.4 }], ..s })
            .collect();
        let field = drift(&old, &run(1.5));
        // Bis Spalte 69 buchtet der neue Lauf voll aus.
        for x in 55..69 {
            let d = field[(10.6 / 0.16) as usize * 128 + x][1];
            assert!((1.0..1.6).contains(&d), "Spalte {x}: {d}");
        }
    }

    #[test]
    fn a_river_without_a_past_does_not_wander() {
        // Zu weit weg, quer dazu oder viel schmaler: ein anderer Lauf.
        assert!(drift(&run(0.0), &run(0.0)).is_empty());
        let far: Vec<_> = run(0.0).into_iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 5.0], ..s }).collect();
        assert!(drift(&far, &run(0.0)).is_empty());
        let thin: Vec<_> = run(0.0).into_iter().map(|s| Station { half: [0.05; 2], ..s }).collect();
        assert!(drift(&thin, &run(1.0)).is_empty());
    }
}
