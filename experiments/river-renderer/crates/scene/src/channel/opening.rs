//! Wie sich ein neues Flussbett im Übergang zweier Stände öffnet: vom Einlauf her stromab und
//! in jedem Querschnitt zuerst im Stromstrich, dann zu den Ufern hin. Gelände, Wasser und
//! Pflanzen lesen denselben örtlichen Fortschritt (`common/lift.wgsl::settle_at`), sonst läge
//! das Kiesbett vor dem Fluss da.
//!
//! Je Texel Beginn und Dauer in Anteilen des ganzen Übergangs. (0, 1) = der gewöhnliche Gang,
//! dahin läuft das Feld am Rand stetig aus. Beginn + Dauer ≤ 1: Am Ende steht überall genau der
//! neue Stand. Wo ein Lauf wandert (`drift.rs`), folgen sein Versatz und, als Dauer über 1, wann
//! sein Ufer ankommt.

use super::drift::{self, Before, Move};
use super::raster::half_bits;
use super::station::Station;
use super::{Input, lerp, smoothstep};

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
/// So weit neben ihr (Zellen) endet die Rinne, die ein neuer Zubringer durch stehendes Land zieht.
const RILL: f32 = 1.5;
/// Von hier an (Zellen neben der Uferlinie) läuft es in den gewöhnlichen Gang aus.
const FADE: f32 = 4.0;
/// So weit (Zellen) neben dem alten Wasser liegt neues Bett; näher ist es ein wandernder Lauf,
/// der im gewöhnlichen Gang gleitet.
const APART: [f32; 2] = [0.5, 2.5];
/// Kleinere Läufe (Zellen Einzugsgebiet) öffnen kein Bett.
const FLOW: [f32; 2] = [300.0, 900.0];

/// Kantenlänge des Felds je Sim-Zelle.
const FINE: usize = 2;
/// Bis zu diesem Anteil neues Bett gilt vor einem wandernden Ufer noch die Wanderung.
const BOTH: f32 = 0.3;

/// Ein altes Bett hält so lange (Anteil des Übergangs), bis sein Ersatz offen ist: Verlandete es
/// zugleich, liefe der Fluss unterwegs nirgends.
const CLOSES: f32 = 0.45;

/// Stützpunkt einer neuen Strecke.
struct Fresh {
    /// Stromstrich (Zellen).
    pos: [f32; 2],
    half: f32,
    start: f32,
    weight: f32,
    /// Nur die Rinne selbst: Verlängerung in einen wandernden Lauf hinein.
    rill: bool,
}

/// Was ein Texel sammelt: Beginn, Gewicht des neuen Betts samt Umland, Gewicht nur seiner Rinne,
/// Gewicht eines verlassenen Betts.
#[derive(Clone, Copy)]
struct Texel {
    start: f32,
    opens: f32,
    rill: f32,
    closes: f32,
}

/// Beginn und Dauer je Texel (Halbfloat-Bits) auf `size`² über dem Sim-Raster; leer, wenn sich
/// zwischen den gezeigten Läufen `before` (`old`) und `now` weder ein neues Bett öffnet noch ein
/// Lauf wandert. Dahinter der Versatz wandernder Läufe (`drift.rs`): Sie öffnen kein Bett.
pub(super) fn field(
    input: &Input,
    before: &Wet,
    old: &Before,
    now: &[Vec<Station>],
    moves: &[Vec<Move>],
) -> (usize, Vec<[u16; 4]>) {
    let drift = drift::field(input, now, moves);
    let fresh: Vec<Fresh> =
        now.iter().zip(moves).flat_map(|(run, moves)| stretches(input, before, &drift, run, moves)).collect();
    if fresh.is_empty() && drift.is_empty() {
        return (0, Vec::new());
    }
    let size = input.n * FINE;
    let mut at = vec![Texel { start: 1.0 - DURATION, opens: 0.0, rill: 0.0, closes: 0.0 }; size * size];
    for f in &fresh {
        for (k, d) in around(input.n, FINE, f.pos, f.half + if f.rill { RILL } else { REACH }) {
            let t = &mut at[k];
            let beside = (d - f.half).max(0.0);
            let bank = BANK * (d / f.half).min(1.0).powi(2);
            // Bis zum Rand der Reichweite holt jeder Punkt den spätesten Beginn ein: Dort zählt
            // der Stützpunkt nicht mehr, und das Feld bleibt stetig.
            let start = f.start + bank;
            let late = start + (1.0 - DURATION - start).max(0.0) * smoothstep(0.0, REACH, beside);
            t.start = t.start.min(late);
            t.rill = t.rill.max(f.weight * (1.0 - smoothstep(-0.3 * f.half, RILL, d - f.half)));
            if !f.rill {
                t.opens = t.opens.max(f.weight * (1.0 - smoothstep(FADE, REACH, beside)));
            }
        }
    }
    let runs = Wet::new(input, now.iter().map(|r| &r[..]));
    for s in old.stations() {
        let c = [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
        let w = s.open * smoothstep(APART[0], APART[1], runs.distance(c)) * smoothstep(FLOW[0], FLOW[1], s.discharge);
        let half = s.half[0].max(s.half[1]) / input.cell;
        if w > 0.0 {
            for (k, d) in around(input.n, FINE, c, half + REACH) {
                at[k].closes = at[k].closes.max(w * (1.0 - smoothstep(1.0, REACH, d - half)));
            }
        }
    }
    let calm = [0.0, 1.0, 0.0, 0.0].map(half_bits);
    let bits = |(k, t): (usize, Texel)| {
        let [i, j] = [k % size, k / size].map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
        let [x, z, arrives, inner, leaves] = drift::sample(&drift, input.n, i, j);
        if t.opens.max(t.rill).max(t.closes) == 0.0 && [x, z] == [0.0; 2] {
            return calm;
        }
        // Eine Uhr je Ort: Wohin ein Lauf wandert, zöge das neue Bett eines Zubringers ihn sonst
        // auseinander. Vor dessen neuem Ufer öffnet es sich wie jedes andere, dahinter nur seine
        // Rinne durch das stehende Land, damit er unterwegs nicht abreißt.
        let moved = smoothstep(0.0, 0.25, x.hypot(z));
        let beyond = 1.0 - moved * (1.0 - smoothstep(1.0, 1.4, arrives));
        let meets = smoothstep(0.4, 0.8, inner).max(smoothstep(0.7, 0.95, arrives));
        let new = (t.opens * beyond).max(t.rill * moved * meets);
        // Die Rinne steht offen, bis das Ufer sie erreicht: Danach zeigt sie das neue Hauptbett.
        let due = 1.0 - moved * (1.0 - arrives.clamp(0.05, 1.0));
        let start = t.start.min((1.0 - DURATION) * due);
        let takes = DURATION.min(due - start);
        // Wo beides zusammentrifft, geht das neue Bett vor.
        let old = t.closes * beyond * (1.0 - new);
        let w = new + old;
        let share = if w > 0.0 { new / w } else { 1.0 };
        let (start, takes) = (lerp(CLOSES, start, share), lerp(1.0 - CLOSES, takes, share));
        // Über 1 steht in der Dauer die Ankunft des Ufers. Dazwischen klingt erst der Versatz aus, dann
        // die Ankunft, dann setzt das neue Bett ein: Ein Sprung im Feld risse einen Schlitz ins Land.
        // In der Rinne bleibt der Versatz: An ihrem Saum stünde sonst ein Grat im Hauptfluss.
        let ends = |from: f32, w: f32| 1.0 - smoothstep(from, from + 0.5 * BOTH, w);
        let shift = ends(0.0, t.opens.max(t.closes) * beyond);
        let arrives = ends(0.5 * BOTH, w) * moved * arrives;
        let opens = (w - BOTH * moved).max(0.0) / (1.0 - BOTH * moved);
        // Wo sich kein Bett öffnet, steht im Beginn, wann das hintere Ufer abzieht.
        let first = if opens > 0.0 { opens * start } else { leaves * moved * shift };
        [first, 1.0 + arrives - opens * (1.0 - takes), x * shift, z * shift].map(half_bits)
    };
    (size, at.into_iter().enumerate().map(bits).collect())
}

/// Neue Strecken eines Laufs, je Stützpunkt mit Beginn ab ihrem Einlauf.
fn stretches(input: &Input, before: &Wet, drift: &[[f32; 5]], run: &[Station], moves: &[Move]) -> Vec<Fresh> {
    let cells = |s: &Station| [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell);
    let apart: Vec<f32> = (run.iter().zip(moves))
        .map(|(s, m)| if s.speed > 0.0 { before.distance(cells(s)) * s.open * (1.0 - m.1) } else { 0.0 })
        .collect();
    let mut out = Vec::new();
    let mut from = 0;
    for part in apart.chunk_by(|a, b| (*a > 0.0) == (*b > 0.0)) {
        let to = from + part.len();
        let far = part.iter().copied().fold(0.0, f32::max);
        if far > APART[0] {
            let length = run[to - 1].s - run[from].s;
            let first = out.len();
            for (s, _) in run[from..to].iter().zip(part) {
                // Im Bogen liegt der Stromstrich am Prallhang (section.rs).
                let side = 0.6 * s.bend * s.half[(s.bend >= 0.0) as usize];
                let c = cells(s);
                out.push(Fresh {
                    pos: [c[0] - side * s.tan[1] / input.cell, c[1] + side * s.tan[0] / input.cell],
                    half: (s.half[0].max(s.half[1]) / input.cell).max(0.5),
                    start: ALONG * (s.s - run[from].s) / length.max(FULL_LENGTH),
                    weight: smoothstep(APART[0], APART[1], far) * smoothstep(FLOW[0], FLOW[1], s.discharge),
                    rill: false,
                });
            }
            let ends = [(from == 0, first), (to == run.len(), out.len() - 1)];
            for (_, k) in ends.into_iter().filter(|e| e.0) {
                reach_out(input, drift, k, &mut out);
            }
        }
        from = to;
    }
    out.retain(|f| f.weight > 0.0);
    out
}

/// Mündet der Lauf in einen wandernden, endet er in dessen neuer Mitte. Unterwegs steht dessen Ufer
/// noch davor: Seine Rinne geht ihm entgegen, so weit das neue Hauptbett reicht.
fn reach_out(input: &Input, drift: &[[f32; 5]], end: usize, out: &mut Vec<Fresh>) {
    let Fresh { mut pos, half, start, weight, .. } = out[end];
    for _ in 0..32 {
        let [x, z, _, inner, _] = drift::sample(drift, input.n, pos[0], pos[1]);
        let far = x.hypot(z);
        if far < 0.1 || inner < 0.7 {
            break;
        }
        pos = [pos[0] - 0.5 * x / far, pos[1] - 0.5 * z / far];
        out.push(Fresh { pos, half, start, weight, rill: true });
    }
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

    fn field(input: &Input, old: &[Station], now: &[Vec<Station>], moves: &[Vec<Move>]) -> (usize, Vec<[u16; 4]>) {
        let (wet, was) = (Wet::new(input, [old].into_iter()), Before::new(input, [old].into_iter()));
        super::field(input, &wet, &was, now, moves)
    }

    /// Ein Lauf aus `run`, der im alten Stand keinen Vorgänger hat.
    fn still() -> Vec<Move> {
        vec![([0.0; 2], 0.0); 200]
    }

    /// Fortschritt nach `clock` an einer Zelle, wie `settle_at` ihn rechnet.
    fn progress((size, field): &(usize, Vec<[u16; 4]>), x: f32, z: f32, clock: f32) -> f32 {
        let t = |v: f32| ((v + 0.5) * FINE as f32) as usize;
        let [start, duration, ..] = field[t(z) * size + t(x)].map(from_half);
        ((clock - start) / duration.min(1.0 - start)).clamp(0.0, 1.0)
    }

    #[test]
    fn a_new_bed_opens_from_its_inlet_and_from_the_middle() {
        let input = input();
        let old = run(0.0);
        let field = field(&input, &old, &[run(20.0)], &[still()]);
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
        let (size, field) = field(&input, &old, &[run(20.0)], &[still()]);
        let v: Vec<[f32; 4]> = field.iter().map(|t| t.map(from_half)).collect();
        let most = (0..size * (size - 1)).filter(|k| k % size + 1 < size).fold(0.0f32, |m, k| {
            let step = |a: usize| (0..2).map(|c| (v[k][c] - v[a][c]).abs()).fold(0.0, f32::max);
            m.max(step(k + 1)).max(step(k + size))
        });
        assert!(most < 0.12, "Sprung von {most} zwischen zwei Texeln");
        assert!(v.iter().all(|[s, d, ..]| *s >= 0.0 && s + d <= 1.0 + 1e-3));
    }

    #[test]
    fn a_wandering_river_keeps_its_clock_where_a_new_tributary_joins() {
        let input = input();
        let old = run(0.0);
        // Der Fluss rückt um 10 Zellen nach z = 50, von dort zweigt ein neues Bett nach z = 70 ab.
        let now: Vec<_> = old.iter().map(|s| Station { pos: [s.pos[0], s.pos[1] + 1.6], ..*s }).collect();
        let tributary: Vec<_> = (old[..80].iter().enumerate())
            .map(|(i, s)| Station { pos: [75.0 * 0.16, (75.0 - 0.32 * i as f32) * 0.16], tan: [0.0, -1.0], ..*s })
            .collect();
        let moves = [vec![([0.0, 1.6], 1.0); 200], still()[..80].to_vec()];
        let (size, field) = field(&input, &old, &[now, tributary], &moves);
        let near = |x: f32, z: f32| {
            let t = |v: f32| ((v + 0.5) * FINE as f32) as usize;
            field[t(z) * size + t(x)].map(from_half)
        };
        let at = |z: f32| near(75.0, z);
        for (x, z) in [(75.0, 40.0), (75.0, 45.0), (68.0, 45.0), (68.0, 50.0), (82.0, 50.0)] {
            let v = near(x, z);
            assert!(v[1] >= 1.0 && v[3] > 1.4, "auf dem Weg des Flusses, ({x}, {z}): {v:?}");
        }
        // Von der neuen Mitte an steht die Rinne des Zubringers offen, bevor das Ufer (Ankunft
        // (z − 42) / 10) da ist: Er reißt unterwegs nicht ab.
        for z in [50.0, 51.0, 52.0] {
            let [start, takes, ..] = at(z);
            assert!(takes < 0.5 && start + takes < (z - 42.0) / 10.0 + 0.05, "Rinne, z = {z}: {:?}", at(z));
        }
        for z in [58.0, 65.0] {
            assert!(at(z)[1] < 0.9 && at(z)[3].abs() < 0.3, "im neuen Bett, z = {z}: {:?}", at(z));
        }
        // Neben der Rinne rutscht vor dem neuen Ufer (z = 52) kein Land, sonst klaffte dort ein Schlitz;
        // in ihr nicht mehr, sobald sie offen ist. Gezählt wie in `lift.wgsl`: Versatz, solange der
        // Ort zwischen beiden Ständen steht.
        let slides = |v: [f32; 4], clock: f32| {
            let [start, takes, _, d] = v;
            if takes < 1.0 {
                let c = ((clock - start) / takes.min(1.0 - start)).clamp(0.0, 1.0);
                return 2.0 * c * (1.0 - c) * d;
            }
            let edge = 0.14 / d.max(0.1);
            let stands = smoothstep(-0.2 * edge, edge, takes - 1.0 - clock) * smoothstep(0.1, 0.5, d);
            2.0 * clock * (1.0 - clock) * d * (1.0 - stands)
        };
        for z in (104..140).map(|t| 0.5 * t as f32) {
            for (x, clock) in [(68.0, 0.3), (68.0, 0.5), (68.0, 0.7), (82.0, 0.5), (82.0, 0.7), (75.0, 0.9)] {
                let far = slides(near(x, z), clock);
                assert!(far < 0.1, "({x}, {z}) bei {clock}: {far} aus {:?}", near(x, z));
            }
        }
    }

    #[test]
    fn a_river_that_only_wanders_opens_nothing() {
        let input = input();
        let old = run(0.0);
        assert_eq!(field(&input, &old, &[run(1.5)], &[still()]).0, 0);
    }
}
