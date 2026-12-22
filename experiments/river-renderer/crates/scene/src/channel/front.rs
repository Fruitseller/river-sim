//! Grobes Wasser gleich nach einem Pinselstrich, solange der volle Stand noch rechnet: Das Wasser
//! nimmt den neuen Weg nicht überall zugleich, sondern läuft vom Einlauf her ein, der verlassene
//! Lauf fällt in denselben Sekunden von dort her trocken, Seen steigen und sinken. Grundlage ist
//! das D8-Netz samt Seespiegel vor und nach dem Strich, betrachtet nur, was am Strich hängt:
//! nach einem Zeitraffer hat sich das Netz auch weit weg geändert.

use super::network::dist;
use super::station::{INCISION, WIDTH_CAP_CELLS, width_cells};
use super::still::areas;

/// Kleinster gezeigter Lauf (Zellen Einzugsgebiet).
const MIN_FLOW: f32 = 300.0;
/// Führt eine Zelle weniger als diesen Anteil, gehört das Wasser nicht mehr ihr.
const SHARE: f32 = 0.5;
/// Ab dieser Änderung (Welt) zählt eine Zelle als verändert.
const MOVED: f32 = 0.004;
/// So viele Zellen darf ein Weg fremdes Wasser queren.
const GAP: usize = 6;
/// Tempo der Front (Welt/s), und in welchen Grenzen (s) sie am Ende ist.
const SPEED: f32 = 2.5;
const SECONDS: [f32; 2] = [1.0, 4.0];
/// So lange (s) steigt oder sinkt der Spiegel an einer Stelle. Gegenstück `RISE` in live.wgsl.
pub const RISE: f32 = 0.7;
/// Wie tief ein Lauf unter seinen Spiegel sinkt, bis er sicher leer ist, tiefer als das tiefste
/// Bett (Welt), und über wie viele Zellen eine Änderung am Ende ihres Wegs ausläuft.
const EMPTY: f32 = 0.45;
const FADE: f32 = 2.0;
/// So hoch steht Wasser höchstens über Boden, der neben dem Lauf abfällt (Welt).
const SHEET: f32 = 0.04;
/// Um so viel je Zelle fällt der Spiegel oberhalb einer Bachmündung ins leere Bett ab.
const BACKWATER: f32 = 0.03;
/// Grobes Bett eines neuen Laufs: Tiefe je Breite (wie `station.rs`) und in welchen Grenzen (Welt),
/// kleinste halbe Breite und Reichweite der Böschung (Zellen), deren Gefälle und Krümmung.
const BED: f32 = 0.29;
const BED_DEPTH: [f32; 2] = [0.08, 0.30];
const BED_HALF: f32 = 1.0;
const BANK: f32 = 6.0;
const BANK_RISE: [f32; 2] = [1.2, 2.0];
/// So lange (s) vor dem Wasser beginnt es sich einzugraben.
const AHEAD: f32 = 0.35;

/// Ein Stand der Sim auf ihrem Raster: Höhe und Seespiegel (Welt), Empfänger (−1 = Senke, Meer),
/// Einzugsgebiet (Zellen).
#[derive(Clone, Copy)]
pub struct State<'a> {
    pub heights: &'a [f32],
    pub filled: &'a [f32],
    pub receiver: &'a [i32],
    pub area: &'a [f32],
}

/// Je Zelle: Der Spiegel geht ab `start` (s nach dem Strich) in `RISE` Sekunden auf `to` (Welt),
/// so hoch wie ihn der nächste volle Stand zeigen wird. Er kommt vom gezeigten Wasser her, wo keines
/// ist, von `from`; liegt `from` über `to`, läuft hier ein Lauf leer. `weight` 0 = keine Änderung.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    pub from: f32,
    pub to: f32,
    pub start: f32,
    pub weight: f32,
}

/// Bett eines neuen Laufs in einer Zelle: Ab `start` (s nach dem Strich) sinkt der Boden in `RISE`
/// Sekunden auf `ground` (Welt), falls er darüber liegt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    pub cell: usize,
    pub ground: f32,
    pub start: f32,
}

/// Was sich zwischen `before` und `after` am Wasser ändert (n²) und wo es sich ein Bett gräbt,
/// `None` = nichts. Die Sim lässt neues Wasser über den unberührten Boden laufen, das Bett entsteht
/// erst mit dem nächsten Stand: bis dahin läge der Lauf unter Hangform und Wald begraben.
pub fn changes(n: usize, cell: f32, before: &State, after: &State) -> Option<(Vec<Change>, Vec<Bed>)> {
    let mut near: Vec<bool> = before.heights.iter().zip(after.heights).map(|(a, b)| (a - b).abs() > MOVED).collect();
    if !near.contains(&true) {
        return None;
    }
    near = grown(n, &near);
    let mut out = vec![Change::default(); n * n];

    // Seen: jede zusammenhängende Fläche mit neuem Spiegel, die an den Strich reicht.
    let wet = |s: &State, k: usize| s.filled[k] - s.heights[k] > MOVED;
    let moved = |k: usize| (wet(before, k) || wet(after, k)) && (before.filled[k] - after.filled[k]).abs() > MOVED;
    let (mut rising, mut lake_here) = (vec![false; n * n], vec![false; n * n]);
    let mut lakes = areas(n, moved);
    lakes.retain(|a| a.iter().any(|&k| near[k]));
    for lake in lakes {
        let floor = |s: &State| lake.iter().map(|&k| s.heights[k]).fold(f32::MAX, f32::min);
        let (floor, dry) = (floor(after), floor(before));
        for &k in &lake {
            let from = if wet(before, k) { before.filled[k] } else { floor.min(dry) };
            let to = if wet(after, k) { after.filled[k] } else { floor.min(dry) - MOVED };
            out[k] = Change { from, to, start: 0.0, weight: 1.0 };
            (near[k], rising[k], lake_here[k]) = (true, to > from, true);
        }
        // Eine Zelle übers Ufer: die Uferlinie zieht das Gelände. Ein Lauf darf sie nehmen.
        for k in lake {
            let change = out[k];
            for o in neighbours(n, k).filter(|&o| !wet(before, o) && !wet(after, o)) {
                out[o] = change;
            }
        }
    }
    let near = grown(n, &near);
    let rising = grown(n, &rising);

    // Neuer und verlassener Lauf getrennt: Wo sie sich decken, sinkt oder steigt das Wasser vom einen
    // Spiegel zum anderen.
    let mut courses = [true, false].map(|_| vec![(f32::MAX, Change::default()); n * n]);
    let mut beds = vec![(f32::MAX, 0.0); n * n];
    // Wo der Strich den Boden unter einem bleibenden Fluss verschob, geht sein Spiegel mit.
    let shifted = |k: usize| near[k] && (after.filled[k] - before.filled[k]).abs() > MOVED;
    let passes = [(after, before, true), (before, after, false)]
        .map(|(own, other, fills)| (own, other, fills, ways(n, own, other, &near, |k| fills && shifted(k))));
    // Ohne die Enden, dort fließt es weiter wie bisher.
    let changing = [1, 0].map(|p| {
        let mut on = vec![false; n * n];
        passes[p].3.iter().flat_map(|way| &way[1..way.len() - 1]).for_each(|&k| on[k] = true);
        on
    });
    for ((own, other, fills, ways), leaves) in passes.iter().zip(&changing) {
        let (own, other, fills) = (*own, *other, *fills);
        let shifted = |k: usize| fills && shifted(k);
        for way in ways {
            // Wasser des anderen Stands näher als `reach`, das nicht selbst gerade kommt oder geht.
            let stays = |k: usize, reach: f32, flow: f32| {
                let p = at(n, k);
                around(n, p, p, reach).any(|o| other.area[o] >= flow && !leaves[o] && dist(at(n, o), p) <= reach)
            };
            let long = length(n, way);
            let seconds = (long.last().unwrap() * cell / SPEED).clamp(SECONDS[0], SECONDS[1]);
            // Ein Überlauf beginnt erst, wenn der See voll ist.
            let spill = way.iter().position(|&k| fills && rising[k]).unwrap_or(way.len());
            let line = smooth(n, way);
            let depth = |q: f32| (BED * width_cells(q) * cell).clamp(BED_DEPTH[0], BED_DEPTH[1]);
            // Ein Bach, der im alten Bett weiterfließt, hält es so weit nass, wie er es füllt.
            let creek = way.iter().map(|&k| {
                let near = around(n, at(n, k), at(n, k), 1.0).filter(|&o| other.area[o] >= MIN_FLOW);
                let sunk = |o: usize| (depth(own.area[k]) - depth(other.area[o])).max(0.0);
                near.map(|o| surface(other, o) - sunk(o)).fold(f32::MIN, f32::max)
            });
            let mut creek: Vec<f32> = creek.collect();
            // Sein Wasser läuft bergauf aus statt an einer Kante zu enden.
            for i in (1..way.len()).rev().filter(|_| !fills) {
                creek[i - 1] = creek[i - 1].max(creek[i] - BACKWATER);
            }
            // Spiegel an jedem Punkt und der leere: im alten Bett der eines Bachs, sonst unter dem Boden,
            // auch unter dem, den der Strich hinterließ.
            let full: Vec<f32> = way.iter().map(|&k| surface(own, k)).collect();
            let empty = way.iter().zip(&full).zip(creek).map(|((&k, &full), creek)| {
                let dug = if fills { 0.0 } else { (own.filled[k] - other.filled[k]).max(0.0) };
                let bare = full - EMPTY - dug;
                if fills { bare } else { creek.clamp(bare, full) }
            });
            let empty: Vec<f32> = empty.collect();
            for i in 1..way.len() {
                let q = own.area[way[i]];
                let half = 0.5 * width_cells(q);
                let reach = half + 2.0;
                let own_bed = [way[i - 1], way[i]].into_iter().any(|k| shifted(k) && stays(k, 1.5, SHARE * q));
                let wait = if i > spill { RISE } else { 0.0 };
                let start = |u: f32| wait + seconds * (long[i - 1] + (long[i] - long[i - 1]) * u) / long[way.len() - 1];
                if fills && !lasting(n, other, way[i], 1.5, SHARE * q) {
                    let (depth, half) = (depth(q), half.max(BED_HALF));
                    for k in around(n, line[i - 1], line[i], half + BANK) {
                        let (d, u) = to_segment(at(n, k), line[i - 1], line[i]);
                        let level = full[i - 1] * (1.0 - u) + full[i] * u;
                        let bank = (d - half).max(0.0) * cell;
                        let ground = level - depth * (1.0 - (d / half).powi(2)).max(0.0)
                            + BANK_RISE[0] * bank
                            + BANK_RISE[1] * bank * bank;
                        if d < half + BANK && ground < beds[k].0 {
                            beds[k] = (ground, (start(u) - AHEAD).max(0.0));
                        }
                    }
                }
                for k in around(n, line[i - 1], line[i], reach) {
                    let p = at(n, k);
                    let (d, u) = to_segment(p, line[i - 1], line[i]);
                    let best = &mut courses[usize::from(!fills)][k];
                    // Näher an Wasser, das bleibt, gehört die Zelle dem.
                    if d >= reach || d >= best.0 || (!own_bed && stays(k, d, SHARE * q)) {
                        continue;
                    }
                    let mix = |v: &[f32]| v[i - 1] + (v[i] - v[i - 1]) * u;
                    let (mut full, mut empty) = (mix(&full), mix(&empty));
                    if fills && !own_bed {
                        // Fällt der Hang neben dem Lauf ab, fließt es an ihm hinab statt darüber zu
                        // stehen, und es taucht aus dem Boden auf, auch aus dem einer Grube.
                        full = full.min(own.heights[k] + SHEET);
                        empty = (full - EMPTY).min(own.heights[k] - MOVED);
                    } else if !fills {
                        empty = empty.min(other.heights[k] - 2.0 * MOVED);
                    }
                    let (from, to) = if fills { (empty, full) } else { (full, empty) };
                    let along = mix(&long);
                    let weight = (reach - d).min(1.0) * (along.min(long[way.len() - 1] - along) / FADE).min(1.0);
                    if (from - to).abs() > MOVED && weight > 0.0 {
                        *best = (d, Change { from, to, start: start(u), weight });
                    }
                }
            }
        }
    }
    let [new, old] = courses;
    for (k, o) in out.iter_mut().enumerate() {
        let (new, old) = (new[k].1, old[k].1);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        if lake_here[k] || new.weight + old.weight == 0.0 {
            continue;
        }
        *o = if old.weight == 0.0 {
            new
        } else if new.weight == 0.0 {
            old
        } else {
            let to = mix(old.to, new.to, new.weight);
            let from = if new.weight < 0.5 { old.from.max(to + MOVED) } else { new.from.min(to - MOVED) };
            let start = mix(new.start, old.start, old.weight);
            Change { from, to, start, weight: new.weight.max(old.weight) }
        };
    }
    // Ringsum dieselben Werte ohne Gewicht: Die Textur wird zwischen den Zellen gemittelt.
    let inner = out.clone();
    for (k, o) in out.iter_mut().enumerate().filter(|(_, o)| o.weight == 0.0) {
        let most = neighbours(n, k).max_by(|&a, &b| inner[a].weight.total_cmp(&inner[b].weight));
        if let Some(c) = most.map(|m| inner[m]).filter(|c| c.weight > 0.0) {
            *o = Change { weight: 0.0, ..c };
        }
    }
    let beds = beds.into_iter().enumerate().filter(|(k, bed)| bed.0 < after.heights[*k] - MOVED);
    let beds = beds.map(|(cell, (ground, start))| Bed { cell, ground, start }).collect();
    inner.iter().any(|c| c.weight > 0.0).then_some((out, beds))
}

/// Spiegel über einer Zelle, wie ihn der volle Stand zeigt: Ein Fluss liegt in seinem Bett etwas
/// unter dem Gelände der Sim (`station.rs`), ein See genau auf ihrem Seespiegel.
fn surface(s: &State, k: usize) -> f32 {
    let river = 1.0 - ((s.filled[k] - s.heights[k]) / 0.1).clamp(0.0, 1.0);
    let size = width_cells(s.area[k]) / WIDTH_CAP_CELLS;
    s.filled[k] - (INCISION[0] + (INCISION[1] - INCISION[0]) * size) * river
}

/// Wege in `own`, die in `other` kein oder viel weniger Wasser führten oder `shifted` sind und an
/// `near` reichen, je vom letzten Punkt, an dem alles beim Alten ist, bis zum nächsten.
fn ways(n: usize, own: &State, other: &State, near: &[bool], shifted: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let fresh = |k: usize| own.area[k] >= MIN_FLOW && (shifted(k) || !lasting(n, other, k, 1.5, SHARE * own.area[k]));
    let mut taken = vec![false; n * n];
    let mut out = Vec::new();
    // Der größte Lauf zuerst, kleinere münden in ihn.
    let mut seeds: Vec<usize> = (0..n * n).filter(|&k| near[k] && fresh(k)).collect();
    seeds.sort_by(|&a, &b| own.area[b].total_cmp(&own.area[a]));
    for seed in seeds {
        if taken[seed] {
            continue;
        }
        let mut head = seed;
        while fresh(head) {
            let donors = neighbours(n, head).filter(|&d| own.receiver[d] == head as i32);
            match donors.max_by(|&a, &b| own.area[a].total_cmp(&own.area[b])) {
                Some(d) if own.area[d] >= MIN_FLOW => head = d,
                _ => break,
            }
        }
        let (mut way, mut last) = (vec![head], 0);
        while let Ok(k) = usize::try_from(own.receiver[way[way.len() - 1]]) {
            let i = way.len();
            way.push(k);
            if fresh(k) {
                last = i;
            }
            if taken[k] || i - last > GAP {
                break;
            }
        }
        way.truncate(last + 2);
        way.iter().skip(1).for_each(|&k| taken[k] = true);
        if way.len() > 2 {
            out.push(way);
        }
    }
    out
}

/// Führt `s` höchstens `reach` Zellen von `k` mindestens `flow`?
fn lasting(n: usize, s: &State, k: usize, reach: f32, flow: f32) -> bool {
    let p = at(n, k);
    around(n, p, p, reach).any(|o| s.area[o] >= flow && dist(at(n, o), p) <= reach)
}

fn at(n: usize, k: usize) -> [f32; 2] {
    [(k % n) as f32, (k / n) as f32]
}

/// Zellen im Rechteck um die Strecke `a`–`b`, `reach` Zellen weiter.
fn around(n: usize, a: [f32; 2], b: [f32; 2], reach: f32) -> impl Iterator<Item = usize> {
    let range = move |c: usize| {
        let (lo, hi) = (a[c].min(b[c]) - reach, a[c].max(b[c]) + reach);
        lo.ceil().max(0.0) as usize..(hi.floor().max(0.0) as usize + 1).min(n)
    };
    range(1).flat_map(move |j| range(0).map(move |i| j * n + i))
}

fn neighbours(n: usize, k: usize) -> impl Iterator<Item = usize> {
    let p = at(n, k);
    around(n, p, p, 1.0).filter(move |&o| o != k)
}

/// `on` samt den Nachbarzellen.
fn grown(n: usize, on: &[bool]) -> Vec<bool> {
    let mut out = on.to_vec();
    (0..n * n).filter(|&k| on[k]).for_each(|k| neighbours(n, k).for_each(|o| out[o] = true));
    out
}

/// Weg ab dem ersten Punkt (Zellen).
fn length(n: usize, way: &[usize]) -> Vec<f32> {
    let mut sum = 0.0;
    let steps = way.windows(2).map(|w| dist(at(n, w[0]), at(n, w[1])));
    std::iter::once(0.0)
        .chain(steps.map(|d| {
            sum += d;
            sum
        }))
        .collect()
}

/// Die Treppe des Rasters geglättet, Enden fest.
fn smooth(n: usize, way: &[usize]) -> Vec<[f32; 2]> {
    let mut line: Vec<[f32; 2]> = way.iter().map(|&k| at(n, k)).collect();
    for _ in 0..4 {
        let old = line.clone();
        for i in 1..line.len() - 1 {
            line[i] = [0, 1].map(|c| 0.25 * old[i - 1][c] + 0.5 * old[i][c] + 0.25 * old[i + 1][c]);
        }
    }
    line
}

/// Abstand von `p` zur Strecke und wo auf ihr (0…1).
fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let (v, d) = ([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
    let u = ((v[0] * d[0] + v[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-9)).clamp(0.0, 1.0);
    (dist(v, [u * d[0], u * d[1]]), u)
}

#[cfg(test)]
mod tests {
    use super::super::lerp;
    use super::*;

    const N: usize = 80;
    const CELL: f32 = 0.156;

    struct Land {
        heights: Vec<f32>,
        filled: Vec<f32>,
        receiver: Vec<i32>,
        area: Vec<f32>,
    }

    impl Land {
        fn state(&self) -> State<'_> {
            State { heights: &self.heights, filled: &self.filled, receiver: &self.receiver, area: &self.area }
        }
    }

    /// Ebene mit einem Fluss entlang der Eckpunkte `path` (Zellen), er fällt stetig.
    fn land(path: &[[usize; 2]]) -> Land {
        let mut l = Land {
            heights: vec![1.0; N * N],
            filled: vec![1.0; N * N],
            receiver: vec![-1; N * N],
            area: vec![1.0; N * N],
        };
        let mut cells = vec![path[0][1] * N + path[0][0]];
        for w in path.windows(2) {
            let mut p = w[0];
            while p != w[1] {
                p = [0, 1].map(|c| if p[c] < w[1][c] { p[c] + 1 } else { p[c] - (p[c] > w[1][c]) as usize });
                cells.push(p[1] * N + p[0]);
            }
        }
        for (i, &k) in cells.iter().enumerate() {
            l.receiver[k] = cells.get(i + 1).map_or(-1, |&r| r as i32);
            l.area[k] = 4000.0 + i as f32;
            l.heights[k] = 0.8 - 0.002 * i as f32;
            l.filled[k] = l.heights[k];
        }
        l
    }

    /// Schleife von links nach rechts, und derselbe Fluss durch ihren Hals gestochen.
    fn cut_loop() -> (Land, Land) {
        let before = land(&[[2, 40], [30, 40], [30, 70], [50, 70], [50, 40], [78, 40]]);
        let mut after = land(&[[2, 40], [78, 40]]);
        // Das alte Bett bleibt stehen, nur der Hals ist abgetragen.
        let h = |i: usize| before.heights[40 * N + i];
        for k in 0..N * N {
            let i = (k % N) as f32;
            let neck = lerp(h(30), h(50), (i - 30.0) / 20.0);
            let h = if before.area[k] > 1.0 { before.heights[k] } else { neck };
            if before.area[k] > 1.0 || after.area[k] > 1.0 {
                (after.heights[k], after.filled[k]) = (h, h);
            }
        }
        (before, after)
    }

    #[test]
    fn a_cut_neck_fills_from_the_inlet_and_the_loop_drains_from_there() {
        let (before, after) = cut_loop();
        let (c, _) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        let at = |i: usize, j: usize| c[j * N + i];
        // Durch den Hals steigt das Wasser nacheinander von links nach rechts.
        let neck: Vec<Change> = (33..48).map(|i| at(i, 40)).collect();
        assert!(neck.iter().all(|c| c.weight == 1.0 && c.to > c.from), "{neck:?}");
        assert!(neck.windows(2).all(|w| w[0].start < w[1].start));
        // Die Schleife fällt in Fließrichtung trocken: hinab, hinüber, herauf.
        let ring = [at(30, 50), at(30, 65), at(40, 70), at(50, 65), at(50, 50)];
        assert!(ring.iter().all(|c| c.weight == 1.0 && c.to < c.from), "{ring:?}");
        assert!(ring.windows(2).all(|w| w[0].start < w[1].start), "{ring:?}");
        // Beides ist in Sekunden vorbei.
        assert!(c.iter().all(|c| (0.0..=SECONDS[1]).contains(&c.start)));
        // Vor und hinter der Schleife fließt es weiter wie bisher, abseits ist nichts.
        for (i, j) in [(10, 40), (70, 40), (40, 55), (5, 5)] {
            assert_eq!(at(i, j).weight, 0.0, "{i},{j}");
        }
    }

    /// Der neue Lauf gräbt sich ein: knapp vor dem Wasser, unter dessen Spiegel, mit Böschungen bis
    /// an den Hang. Im bleibenden Fluss und in der verlassenen Schleife bewegt sich kein Boden.
    #[test]
    fn a_new_course_digs_its_bed_just_ahead_of_the_water() {
        let (before, mut after) = cut_loop();
        // Der Hals liegt in einem Rücken, dessen Rinne eine Zelle breit ist.
        for k in (0..N * N).filter(|k| (32..49).contains(&(k % N)) && k / N != 40 && k / N < 60) {
            after.heights[k] = 1.4;
        }
        let (c, beds) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        let at = |i: usize, j: usize| beds.iter().find(|b| b.cell == j * N + i);
        for i in 34..47 {
            let (water, bed) = (c[40 * N + i], at(i, 40).unwrap());
            assert!(bed.ground < water.to - 0.05 && bed.start <= water.start, "{i}: {bed:?} {water:?}");
            let across: Vec<f32> = (40..=43).map(|j| at(i, j).unwrap().ground).collect();
            assert!(across.windows(2).all(|w| w[0] < w[1]) && across[3] < 1.4, "{i}: {across:?}");
        }
        for (i, j) in [(10, 40), (70, 40), (30, 60), (40, 70), (40, 52)] {
            assert_eq!(at(i, j), None, "{i},{j}");
        }
    }

    /// Reicht der Aushub in den Fluss, sinkt dessen Spiegel dort sofort mit, statt über der Grube
    /// stehen zu bleiben; davor bleibt er.
    #[test]
    fn the_level_of_the_river_follows_the_pit_at_the_inlet() {
        let (before, mut after) = cut_loop();
        for k in [27, 28, 29, 30].map(|i| 40 * N + i).into_iter().chain([42, 43, 46].map(|j| j * N + 30)) {
            after.heights[k] -= 0.3;
            after.filled[k] = after.heights[k];
        }
        let (c, _) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        for i in [28, 29, 30] {
            let (c, k) = (c[40 * N + i], 40 * N + i);
            assert!(c.weight == 1.0 && c.start < 0.5 * RISE, "{i}: {c:?}");
            assert!((0.0..=INCISION[1]).contains(&(after.filled[k] - c.to)), "{i}: {c:?}");
        }
        assert_eq!(c[40 * N + 20].weight, 0.0);
        // Auch im verlassenen Bett hängt nichts über dem Aushub: gleich neben dem Fluss steht es mit
        // dessen Spiegel, weiter weg ist es leer.
        assert!(c[43 * N + 30].to < c[40 * N + 30].to + 0.01, "{:?}", c[43 * N + 30]);
        assert!(c[46 * N + 30].to < after.heights[46 * N + 30], "{:?}", c[46 * N + 30]);
    }

    /// Neuer und verlassener Lauf dicht nebeneinander: Der Spiegel geht in jeder Zelle vom alten zum
    /// neuen, statt zwischen beiden Läufen von Zelle zu Zelle zu wechseln.
    #[test]
    fn a_course_beside_the_old_one_takes_its_level_over() {
        let mut before = land(&[[2, 40], [78, 40]]);
        (41 * N..43 * N).for_each(|k| (before.heights[k], before.filled[k]) = (0.7, 0.7));
        let mut after = land(&[[2, 40], [20, 40], [20, 43], [60, 43], [60, 40], [78, 40]]);
        // Der Graben daneben ist 0,5 tiefer, das alte Bett steht noch.
        for k in 0..N * N {
            if after.area[k] > 1.0 && k / N != 40 {
                after.heights[k] = before.heights[40 * N + k % N] - 0.5;
            } else {
                after.heights[k] = before.heights[k];
            }
            after.filled[k] = after.heights[k];
        }
        let (c, _) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        for i in 28..52 {
            let at = |j: usize| c[j * N + i];
            // Zwischen beiden hängt nichts: von einer Zelle zur nächsten fällt der Spiegel nicht im Zickzack.
            let across: Vec<f32> = (39..=44).map(|j| at(j).to).collect();
            let turns = across.windows(3).filter(|w| (w[1] - w[0]) * (w[2] - w[1]) < -0.02).count();
            assert!(turns <= 1, "{i}: {across:?}");
            // In der Rinne fließt es, im alten Bett daneben bleibt nichts, auch am Ufer zwischen beiden.
            let depth = |j: usize| at(j).to - after.heights[j * N + i];
            assert!(depth(43) > -INCISION[1] && depth(40) < -0.3 && depth(42) < 0.0, "{i}: {across:?}");
            assert!(at(43).from < after.heights[43 * N + i], "{i}: {:?}", at(43));
        }
    }

    #[test]
    fn a_creek_keeps_flowing_in_the_drained_loop() {
        let (before, mut after) = cut_loop();
        let creek = land(&[[40, 70], [50, 70], [50, 41]]);
        for k in (0..N * N).filter(|&k| creek.area[k] > 1.0) {
            (after.area[k], after.receiver[k]) = (900.0, creek.receiver[k]);
        }
        let (c, _) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        // Über dem Bach ist das Bett leer, unter seiner Mündung steht noch dessen Wasser.
        for (i, j, wet) in [(30, 50, false), (35, 70, false), (50, 65, true), (50, 50, true)] {
            let (c, bed) = (c[j * N + i], after.heights[j * N + i]);
            assert!(c.weight == 1.0 && c.to < c.from, "{i},{j}: {c:?}");
            assert!(if wet { c.to > bed - 0.25 } else { c.to < bed - 0.3 }, "{i},{j}: {bed} {c:?}");
        }
        // Oberhalb der Mündung läuft es flach aus.
        let end: Vec<f32> = (30..=40).map(|i| c[70 * N + i].to).collect();
        assert!(end.windows(2).all(|w| (w[1] - w[0]).abs() < 1.5 * BACKWATER), "{end:?}");
    }

    #[test]
    fn far_from_the_stroke_nothing_changes() {
        let (before, mut after) = cut_loop();
        // Dieselbe Verlegung des Netzes ohne Hieb, dazu ein Hieb weit weg.
        after.heights = before.heights.clone();
        after.filled = before.filled.clone();
        assert!(changes(N, CELL, &before.state(), &after.state()).is_none());
        after.heights[5 * N + 5] -= 0.1;
        after.filled[5 * N + 5] -= 0.1;
        assert!(changes(N, CELL, &before.state(), &after.state()).is_none());
    }

    #[test]
    fn a_dam_fills_its_lake_before_it_spills() {
        let before = land(&[[2, 40], [78, 40]]);
        let mut after = land(&[[2, 40], [38, 40], [38, 60], [78, 60]]);
        for i in 39..79 {
            (after.heights[40 * N + i], after.filled[40 * N + i]) =
                (before.heights[40 * N + i], before.heights[40 * N + i]);
        }
        (after.heights[40 * N + 40], after.filled[40 * N + 40]) = (1.2, 1.2);
        for i in 25..40 {
            after.filled[40 * N + i] = 0.95;
        }
        let (c, _) = changes(N, CELL, &before.state(), &after.state()).unwrap();
        let at = |i: usize, j: usize| c[j * N + i];
        let lake = at(30, 40);
        assert!(lake.start == 0.0 && lake.to == 0.95 && lake.from < 0.8, "{lake:?}");
        let spill = at(38, 50);
        assert!(spill.weight == 1.0 && spill.to > spill.from && spill.start > RISE, "{spill:?}");
        let below = at(60, 40);
        assert!(below.weight == 1.0 && below.to < below.from, "{below:?}");
    }
}
