//! Wie sich ein neues Flussbett im Übergang zweier Stände öffnet: vom Einlauf her stromab und
//! in jedem Querschnitt zuerst im Stromstrich, dann zu den Ufern hin. Gelände, Wasser und
//! Pflanzen lesen denselben örtlichen Fortschritt (`common/lift.wgsl::settle_at`), sonst läge
//! das Kiesbett vor dem Fluss da.
//!
//! Je Texel Beginn und Dauer in Anteilen des ganzen Übergangs. (0, 1) = der gewöhnliche Gang,
//! dahin läuft das Feld am Rand stetig aus. Beginn + Dauer ≤ 1: Am Ende steht überall genau der
//! neue Stand.

use super::raster::half_bits;
use super::station::Station;
use super::{Input, smoothstep};

/// So lange (Anteil des Übergangs) öffnet sich ein Querschnitt an einem Punkt.
pub const DURATION: f32 = 0.35;
/// Bis dahin hat die Rinne das Ende der neuen Strecke erreicht.
const ALONG: f32 = 0.40;
/// Kürzere Strecken (Welt) brauchen entsprechend weniger.
const FULL_LENGTH: f32 = 4.0;
/// So viel später als der Stromstrich folgt die Uferlinie.
const BANK: f32 = 0.12;
/// So weit neben der Uferlinie (Zellen) reicht das Feld; dort beginnt das Land zuletzt.
const REACH: f32 = 9.0;
/// Von hier an (Zellen neben der Uferlinie) läuft es in den gewöhnlichen Gang aus.
const FADE: f32 = 4.0;
/// So weit (Zellen) neben dem alten Wasser liegt neues Bett; näher ist es ein wandernder Lauf,
/// der im gewöhnlichen Gang gleitet.
const APART: [f32; 2] = [0.5, 2.5];
/// Kleinere Läufe (Zellen Einzugsgebiet) öffnen kein Bett.
const FLOW: [f32; 2] = [300.0, 900.0];

/// Kantenlänge des Felds je Sim-Zelle.
const FINE: usize = 2;

/// Stützpunkt einer neuen Strecke.
struct Fresh {
    /// Stromstrich (Zellen).
    pos: [f32; 2],
    half: f32,
    start: f32,
    weight: f32,
}

/// Beginn und Dauer je Texel (Halbfloat-Bits) auf `size`² über dem Sim-Raster; leer, wenn sich
/// zwischen den gezeigten Läufen `before` und `now` kein neues Bett öffnet.
pub(super) fn field(input: &Input, before: &Wet, now: &[Vec<Station>]) -> (usize, Vec<[u16; 2]>) {
    let fresh: Vec<Fresh> = now.iter().flat_map(|run| stretches(input, before, run)).collect();
    if fresh.is_empty() {
        return (0, Vec::new());
    }
    let size = input.n * FINE;
    // Beginn und Gewicht; ohne Gewicht zählt der Beginn nicht.
    let mut at = vec![[1.0 - DURATION, 0.0f32]; size * size];
    for f in &fresh {
        for (k, d) in around(input.n, FINE, f.pos, f.half + REACH) {
            let beside = (d - f.half).max(0.0);
            let bank = BANK * (d / f.half).min(1.0).powi(2);
            // Bis zum Rand der Reichweite holt jeder Punkt den spätesten Beginn ein: Dort zählt
            // der Stützpunkt nicht mehr, und das Feld bleibt stetig.
            let start = f.start + bank;
            let late = start + (1.0 - DURATION - start).max(0.0) * smoothstep(0.0, REACH, beside);
            at[k][0] = at[k][0].min(late);
            at[k][1] = at[k][1].max(f.weight * (1.0 - smoothstep(FADE, REACH, beside)));
        }
    }
    let bits = |[start, w]: [f32; 2]| [half_bits(w * start), half_bits(1.0 - w * (1.0 - DURATION))];
    (size, at.into_iter().map(bits).collect())
}

/// Neue Strecken eines Laufs, je Stützpunkt mit Beginn ab ihrem Einlauf.
fn stretches(input: &Input, before: &Wet, run: &[Station]) -> Vec<Fresh> {
    let cells = |s: &Station| [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
    let apart: Vec<f32> =
        run.iter().map(|s| if s.speed > 0.0 { before.distance(cells(s)) * s.open } else { 0.0 }).collect();
    let mut out = Vec::new();
    let mut from = 0;
    for part in apart.chunk_by(|a, b| (*a > 0.0) == (*b > 0.0)) {
        let to = from + part.len();
        let far = part.iter().copied().fold(0.0, f32::max);
        if far > APART[0] {
            let length = run[to - 1].s - run[from].s;
            for (s, _) in run[from..to].iter().zip(part) {
                // Im Bogen liegt der Stromstrich am Prallhang (section.rs).
                let side = 0.6 * s.bend * s.half[(s.bend >= 0.0) as usize];
                let c = cells(s);
                out.push(Fresh {
                    pos: [c[0] - side * s.tan[1] / input.cell, c[1] + side * s.tan[0] / input.cell],
                    half: (s.half[0].max(s.half[1]) / input.cell).max(0.5),
                    start: ALONG * (s.s - run[from].s) / length.max(FULL_LENGTH),
                    weight: smoothstep(APART[0], APART[1], far) * smoothstep(FLOW[0], FLOW[1], s.discharge),
                });
            }
        }
        from = to;
    }
    out.retain(|f| f.weight > 0.0);
    out
}

/// Abstand (Zellen) neben dem Wasser der gezeigten Läufe, bis `NEAR`.
pub(super) struct Wet {
    n: usize,
    beside: Vec<f32>,
}

const NEAR: f32 = 3.0;

impl Wet {
    pub fn new<'a>(input: &Input, runs: impl Iterator<Item = &'a [Station]>) -> Wet {
        let mut beside = vec![NEAR; input.n * input.n];
        for s in runs.flatten().filter(|s| s.speed > 0.0) {
            let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
            let half = s.half[0].max(s.half[1]) / input.cell;
            for (k, d) in around(input.n, 1, c, half + NEAR) {
                beside[k] = beside[k].min((d - half).max(0.0));
            }
        }
        Wet { n: input.n, beside }
    }

    fn distance(&self, c: [f32; 2]) -> f32 {
        let [i, j] = c.map(|v| (v.round().max(0.0) as usize).min(self.n - 1));
        self.beside[j * self.n + i]
    }
}

/// Texel (`fine` je Zelle) im Umkreis `r` (Zellen) um `c` mit ihrem Abstand.
fn around(n: usize, fine: usize, c: [f32; 2], r: f32) -> impl Iterator<Item = (usize, f32)> {
    let size = n * fine;
    // Texelmitten decken dieselbe Fläche wie die Zellen (`sim_uv`).
    let cell = move |t: usize| (t as f32 + 0.5) / fine as f32 - 0.5;
    let range = move |v: f32| {
        let t = |v: f32| ((v + 0.5) * fine as f32 - 0.5).clamp(0.0, size as f32 - 1.0);
        t(v - r).ceil() as usize..=t(v + r) as usize
    };
    range(c[1]).flat_map(move |j| {
        range(c[0]).filter_map(move |i| {
            let d = (cell(i) - c[0]).hypot(cell(j) - c[1]);
            (d <= r).then_some((j * size + i, d))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::from_half;
    use super::*;

    fn input() -> Input {
        let flat = vec![0.0; 128 * 128];
        Input {
            n: 128,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            h: flat.clone(),
            filled: flat.clone(),
            ice: flat,
            floodplain: vec![false; 128 * 128],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Lauf entlang x bei Zelle z = 40; ab Zelle 50 schwenkt er um `off` Zellen zur Seite.
    fn run(off: f32) -> Vec<Station> {
        (0..200)
            .map(|i| {
                let x = 10.0 + 0.5 * i as f32;
                let z = 40.0 + off * smoothstep(50.0, 60.0, x) * (1.0 - smoothstep(90.0, 100.0, x));
                Station {
                    pos: [x * 0.16, z * 0.16],
                    tan: [1.0, 0.0],
                    s: i as f32 * 0.08,
                    discharge: 5000.0,
                    half: [0.32; 2],
                    speed: 0.4,
                    open: 1.0,
                    ..Station::default()
                }
            })
            .collect()
    }

    /// Fortschritt nach `clock` an einer Zelle, wie `settle_at` ihn rechnet.
    fn progress((size, field): &(usize, Vec<[u16; 2]>), x: f32, z: f32, clock: f32) -> f32 {
        let t = |v: f32| ((v + 0.5) * FINE as f32) as usize;
        let [start, duration] = field[t(z) * size + t(x)].map(from_half);
        ((clock - start) / duration.min(1.0 - start)).clamp(0.0, 1.0)
    }

    #[test]
    fn a_new_bed_opens_from_its_inlet_and_from_the_middle() {
        let input = input();
        let old = run(0.0);
        let field = field(&input, &Wet::new(&input, [&old[..]].into_iter()), &[run(20.0)]);
        let at = |x, z, clock| progress(&field, x, z, clock);
        // Stromab später, zu den Ufern hin später.
        assert!(at(62.0, 60.0, 0.4) > at(75.0, 60.0, 0.4) + 0.1, "{} {}", at(62.0, 60.0, 0.4), at(75.0, 60.0, 0.4));
        assert!(at(75.0, 60.0, 0.45) > at(75.0, 62.0, 0.45) + 0.1);
        assert!(at(75.0, 62.0, 0.5) > at(75.0, 66.0, 0.5) + 0.1);
        for (x, z) in [(20.0, 40.0), (75.0, 60.0), (75.0, 66.0), (75.0, 90.0), (56.0, 50.0)] {
            assert_eq!([at(x, z, 0.0), at(x, z, 1.0)], [0.0, 1.0], "Ende nicht genau bei {x},{z}");
        }
        // Weit weg und im alten Lauf der gewöhnliche Gang.
        assert_eq!(at(75.0, 90.0, 0.3), 0.3);
        assert_eq!(at(20.0, 40.0, 0.3), 0.3);
    }

    #[test]
    fn the_field_has_no_steps() {
        let input = input();
        let old = run(0.0);
        let (size, field) = field(&input, &Wet::new(&input, [&old[..]].into_iter()), &[run(20.0)]);
        let v: Vec<[f32; 2]> = field.iter().map(|t| t.map(from_half)).collect();
        let most = (0..size * (size - 1)).filter(|k| k % size + 1 < size).fold(0.0f32, |m, k| {
            let step = |a: usize| (0..2).map(|c| (v[k][c] - v[a][c]).abs()).fold(0.0, f32::max);
            m.max(step(k + 1)).max(step(k + size))
        });
        assert!(most < 0.12, "Sprung von {most} zwischen zwei Texeln");
        assert!(v.iter().all(|[s, d]| *s >= 0.0 && s + d <= 1.0 + 1e-3));
    }

    #[test]
    fn a_river_that_only_wanders_opens_nothing() {
        let input = input();
        let old = run(0.0);
        assert_eq!(field(&input, &Wet::new(&input, [&old[..]].into_iter()), &[run(1.5)]).0, 0);
    }
}
