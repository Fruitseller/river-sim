//! Stillwasser: Seen, Tümpel in der Aue und das Meer als Spiegelfeld. Nichts
//! davon ist gesetzt: nass ist, wo die Sim Wasser über dem Gelände hält
//! (`filled` > `heights`, ohne Eis). Seen brauchen Tiefe; in der Aue (Bankzellen,
//! Altarme) zählen auch flache Senken, dort steht das Wasser wirklich flach.

use std::collections::BinaryHeap;

use super::march::{Item, distance_to, march};
use super::raster::NO_WATER;
use super::{Input, Place, lerp, smoothstep};

/// Außerhalb der Aue ist stehendes Wasser, das nirgends tiefer ist als der erste Wert (Welt-Y), nasse
/// Wiese, ab dem zweiten ein See. Dazwischen sinkt der Spiegel stetig bis auf den Grund: An einer
/// harten Grenze würde ein ganzer See zur Wiese, weil er um einen Zentimeter flacher wird.
const SHALLOW: [f32; 2] = [0.05, 0.10];
/// Kleinster See (Zellen).
const LAKE_CELLS: usize = 8;
/// Flachste Senke der Aue, die als Tümpel gilt (Welt-Y), und kleinste Fläche.
const POND_DEPTH: f32 = 0.008;
const POND_CELLS: usize = 4;

/// Stehendes Wasser an einem Weltpunkt.
#[derive(Clone, Copy, Debug)]
pub struct Still {
    /// Spiegel von See und Meer (Welt-Y), jenseits des Ufers unter das Gelände
    /// fallend.
    pub level: f32,
    /// Tümpel der Aue: Grenzen fürs Gelände relativ zum Spiegel. Die Synthese
    /// glättet Mulden dieser Größe weg, deshalb kommt ihr Grund aus der Sim.
    pub pond: Option<Pond>,
}

#[derive(Clone, Copy, Debug)]
pub struct Pond {
    /// Spiegel (Welt-Y), fällt wie der eines Sees ab.
    pub level: f32,
    /// Tiefe der Mulde unter dem Spiegel, negativ am Ufer.
    pub depth: f32,
    /// Abstand zum Wasser (Welt), 0 darin.
    pub shore: f32,
}

pub struct StillWater {
    /// Abstand zum nächsten Seepunkt (Zellen) und dessen Spiegel.
    lake: (Vec<f32>, Vec<f32>),
    pond: (Vec<f32>, Vec<f32>),
    sea: Vec<f32>,
}

impl StillWater {
    #[cfg(test)]
    pub fn new(input: &Input) -> StillWater {
        StillWater::with_deltas(input, &[])
    }

    /// `deltas`: Zellen, die ein Fächer unter den Meeresspiegel legen kann (`delta::Memory::below`), leer ohne.
    pub fn with_deltas(input: &Input, deltas: &[bool]) -> StillWater {
        let n = input.n;
        // Je Zelle, wie weit ihr Spiegel unter dem der Sim liegt.
        let mut low = vec![0.0f32; n * n];
        let above_sea = |k: usize| input.filled[k] > input.sea + 1e-3;
        let (mut lakes, mut in_lake) = (Vec::new(), vec![false; n * n]);
        for area in areas(n, |k| above_sea(k) && input.standing(k) > 0.01) {
            if area.len() < LAKE_CELLS {
                continue;
            }
            let deep = area.iter().map(|&k| input.standing(k)).fold(0.0, f32::max);
            // In der Aue bleibt flaches Wasser stehen, als Tümpel. Reicht eine Fläche nur hinein, sinkt sie
            // um den Anteil draußen, Tümpel und See gleich weit: Sonst stünde einer höher als der andere.
            let outside = area.iter().filter(|&&k| !input.floodplain[k]).count() as f32 / area.len() as f32;
            let sinks = outside * deep * (1.0 - smoothstep(SHALLOW[0], SHALLOW[1], deep));
            for k in area {
                low[k] = sinks;
                // Der dünne Film am Rand zählt nur als Tümpel. Er sinkt mit, sonst bliebe er als Ring stehen.
                let (i, j) = (k % n, k / n);
                for b in j.saturating_sub(1)..(j + 2).min(n) {
                    for a in i.saturating_sub(1)..(i + 2).min(n) {
                        if input.standing(b * n + a) <= 0.01 {
                            low[b * n + a] = low[b * n + a].max(sinks);
                        }
                    }
                }
                in_lake[k] = (deep >= SHALLOW[1] || !input.floodplain[k]) && input.standing(k) - sinks > 0.01;
                if in_lake[k] {
                    lakes.push(k);
                }
            }
        }
        let pond = |k: usize| input.floodplain[k] && !in_lake[k] && above_sea(k);
        let mut ponds = areas(n, |k| pond(k) && input.standing(k) - low[k] > POND_DEPTH);
        ponds.retain(|a| a.len() >= POND_CELLS);
        let ponds = broad(n, &ponds.concat());
        let field = |seeds: &[usize], reach: f32| {
            let seeds: Vec<_> = seeds.iter().map(|&k| (k, 0.0f32)).collect();
            let (dist, origin) = march(n, &seeds, |_| 1.0, reach);
            let level = |&o: &u32| if o == u32::MAX { NO_WATER } else { input.filled[o as usize] - low[o as usize] };
            (dist, origin.iter().map(level).collect::<Vec<_>>())
        };
        // Meer: vom Rand her zusammenhängend unter dem Meeresspiegel.
        let edge = (0..n).flat_map(|k| [k, (n - 1) * n + k, k * n, k * n + n - 1]);
        std::thread::scope(|scope| {
            let sea = scope.spawn(|| {
                crate::step_back();
                let mut seen = vec![false; n * n];
                let mut sea = flood(n, edge, &mut seen, |k| input.h[k] < input.sea || plate(input, k));
                // Unter einen Fächer reicht es, soweit er daran grenzt, und keine Zelle darüber hinaus: Eine Mulde hinter
                // dem Strand bleibt trocken.
                if !deltas.is_empty() {
                    let beside = |k: usize, seen: &[bool]| around4(n, k).any(|o| seen[o]);
                    let start: Vec<usize> = (0..n * n).filter(|&k| deltas[k] && beside(k, &seen)).collect();
                    sea.extend(flood(n, start, &mut seen, |k| deltas[k]));
                }
                distance_to(n, &sea, 6.0)
            });
            StillWater { lake: field(&lakes, 6.0), pond: field(&ponds, 4.0), sea: sea.join().expect("Meer") }
        })
    }

    /// Der Spiegel, wenn er in all diesen Zellen (Spalten, Zeilen) derselbe ist: offenes Meer oder
    /// Land weit weg von jedem Wasser. `on` liefert dort überall genau das.
    pub fn everywhere(&self, input: &Input, [columns, rows]: [std::ops::Range<usize>; 2]) -> Option<f32> {
        let first = self.sea[rows.start * input.n + columns.start];
        if first != 0.0 && first != f32::INFINITY {
            return None;
        }
        let same = |k: usize| self.sea[k] == first && self.lake.1[k] <= NO_WATER && self.pond.1[k] <= NO_WATER;
        let all = rows.into_iter().all(|j| columns.clone().all(|i| same(j * input.n + i)));
        all.then_some(if first == 0.0 { input.sea } else { NO_WATER })
    }

    #[cfg(test)]
    pub fn at(&self, input: &Input, p: [f32; 2]) -> Still {
        self.on(input, [0, 1].map(|c| input.place((p[c] - input.origin[c]) / input.cell)))
    }

    /// Das stehende Wasser an einer Lage im Sim-Raster (Spalte, Zeile).
    pub(super) fn on(&self, input: &Input, c: [Place; 2]) -> Still {
        let drop = |d: f32| {
            let y = (d.min(1e3) - 1.6).max(0.0);
            y * y * 1.5 + y * 0.3
        };
        let near = c[1].near * input.n + c[0].near;
        let mut level = input.sea - drop(input.sample_far(&self.sea, c));
        if self.lake.1[near] > NO_WATER {
            level = level.max(self.lake.1[near] - drop(input.sample_far(&self.lake.0, c)));
        }
        let mut pond = None;
        if self.pond.1[near] > NO_WATER {
            let w = self.pond.1[near];
            let away = input.sample_far(&self.pond.0, c);
            // Talseits liegt das Gelände tiefer als der Spiegel, ohne dass dort Wasser
            // stünde: außerhalb der nassen Zellen zählt nur der Abstand. Sonst grübe der
            // Tümpel sich den Hang hinab einen Graben.
            let inside = 1.0 - smoothstep(0.55, 1.05, away);
            let depth = lerp(-0.03, w - input.sample_at(&input.h, c), inside);
            if away < 2.5 {
                let shore = if depth > 0.0 { 0.0 } else { away * input.cell };
                // Jenseits des Ufers fällt der Spiegel schneller als jeder Hang.
                let level = w - drop(away + 0.6) - 3.0 * input.cell * (away - 1.0).max(0.0);
                pond = Some(Pond { level, depth, shore });
            }
        }
        Still { level: level.max(NO_WATER), pond }
    }
}

/// So hoch (Welt) über dem Meer schüttet die Sim die Platte vor einer Mündung auf. `plate_relief` (fields/height.wgsl)
/// blendet seine Rinnen bis zum Doppelten aus.
pub const PLATE_HIGH: f32 = 0.05;
/// In diesem Umkreis (Welt) sucht der Shader die Platte,
pub const PLATE_REACH: f32 = 1.1;
/// und von diesem Anteil an gilt sie, ab dem zweiten ganz.
pub const PLATE_SHARE: [f32; 2] = [0.30, 0.55];

/// Kann die Zelle zu einer Mündungsplatte gehören? Deren Rinnen und Lagunen liegen unter dem Meeresspiegel, also reicht
/// er bis dorthin, und der Shader gräbt nur, wo er hinreicht. Großzügiger als dessen Regel: Unter Land, das er nicht
/// anrührt, bleibt das Meer unsichtbar.
fn plate(input: &Input, k: usize) -> bool {
    let flat = |k: usize| (-0.05..2.0 * PLATE_HIGH).contains(&(input.h[k] - input.sea));
    if !flat(k) {
        return false;
    }
    let (i, j, n, r) = (k % input.n, k / input.n, input.n, (PLATE_REACH / input.cell).ceil() as usize);
    let range = |v: usize| v.saturating_sub(r)..(v + r + 1).min(n);
    let near = |a: usize, b: usize| a.abs_diff(i).pow(2) + b.abs_diff(j).pow(2) <= r * r;
    let disc = range(j).flat_map(|b| range(i).map(move |a| (a, b))).filter(|&(a, b)| near(a, b));
    let (all, land) = disc.fold((0, 0), |(all, land), (a, b)| (all + 1, land + flat(b * n + a) as usize));
    land as f32 > 0.8 * PLATE_SHARE[0] * all as f32
}

impl Pond {
    /// Höchste und niedrigste Geländehöhe über dem Spiegel. `room`: Höhe des
    /// Gerinne-Ufers darüber; zu einem tieferen Fluss hin läuft der Grund aus.
    pub fn bounds(&self, room: f32) -> (f32, f32) {
        // Die Mitte etwas tiefer als im groben Raster, das Ufer knapp darüber.
        let bed = (-1.35 * self.depth.max(0.0) - 0.004 * smoothstep(0.0, 0.01, self.depth)).max(-room);
        let bank = 0.006 * smoothstep(0.0, 0.01, -self.depth);
        let open = smoothstep(0.10, 0.34, self.shore);
        (
            lerp(bed.max(-0.2) + bank, 3.0, open),
            if self.depth > 0.0 { bed } else { bank - 6.0 * smoothstep(0.02, 0.20, self.shore) },
        )
    }
}

/// Wasser unter dieser Tiefe (Welt) prüft `held` nicht: Kein Leser zeigt es, und nach einem
/// Schritt der Sim trägt fast jede Zelle so einen Film.
const FILM: f32 = 0.002;

/// Senkt `filled` auf das, was der Boden `h` halten kann (Welt-Y). Die Sim füllt ihre Senken am
/// Anfang eines Schritts, `h` ist sein Ende: Was er dazwischen abträgt, stünde sonst als Wasser am
/// Hang. An einer frisch gehobenen Küste ist das je Schritt eine halbe Einheit.
///
/// Jede nasse Zelle steht höchstens so hoch wie die niedrigste Schwelle auf dem Weg ins Trockene,
/// gesucht vom Rand jeder Fläche nach innen (Priority Flood nur über die nassen Zellen, mit den acht
/// Nachbarn der Sim).
pub fn held(n: usize, h: &[f32], filled: &mut [f32], sea: f32) {
    let old: &[f32] = filled;
    let wet: Vec<bool> = h.iter().zip(old).map(|(h, f)| f - h > FILM && *f > sea + 1e-3).collect();
    let near = |k: usize| {
        let (i, j) = ((k % n) as isize, (k / n) as isize);
        let around = (-1..=1).flat_map(|b| (-1..=1).map(move |a| (a, b))).filter(|d| *d != (0, 0));
        // `None`: außerhalb der Welt.
        around.map(move |(a, b)| {
            let inside = |v: isize| (0..n as isize).contains(&v);
            (inside(i + a) && inside(j + b)).then(|| ((j + b) * n as isize + i + a) as usize)
        })
    };
    let mut level = vec![f32::INFINITY; n * n];
    let mut heap = BinaryHeap::new();
    for k in (0..n * n).filter(|&k| wet[k]) {
        // Auch unter einem Film am flachen Ufer steht der Spiegel des Sees, nicht der Boden.
        let out = |o: Option<usize>| match o {
            None => Some(sea),
            Some(o) => (!wet[o]).then(|| h[o].max(old[o]).max(sea)),
        };
        let sill = near(k).filter_map(out).fold(f32::INFINITY, f32::min);
        if sill < f32::INFINITY {
            level[k] = sill.max(h[k]);
            heap.push(Item(level[k], k as u32));
        }
    }
    while let Some(Item(at, k)) = heap.pop() {
        if at > level[k as usize] {
            continue;
        }
        for o in near(k as usize).flatten().filter(|&o| wet[o]) {
            let sill = at.max(h[o]);
            if sill < level[o] {
                level[o] = sill;
                heap.push(Item(sill, o as u32));
            }
        }
    }
    for (f, level) in filled.iter_mut().zip(level) {
        *f = f.min(level);
    }
}

/// Nur Zellen, die mit drei Nachbarn ein Quadrat bilden. Eine Rinne von einer Zelle Breite ist
/// kein Tümpel: schräg im Raster stünde sie als Perlenkette dunkler Löcher da.
fn broad(n: usize, cells: &[usize]) -> Vec<usize> {
    let mut wet = vec![false; n * n];
    cells.iter().for_each(|&k| wet[k] = true);
    let square = |k: usize| k % n + 1 < n && k / n + 1 < n && wet[k] && wet[k + 1] && wet[k + n] && wet[k + n + 1];
    let corner = |k: &usize| [0, 1, n, n + 1].iter().any(|d| k.checked_sub(*d).is_some_and(square));
    cells.iter().copied().filter(corner).collect()
}

/// Zusammenhängende Flächen (4 Nachbarn) der Zellen mit `wet`.
pub(super) fn areas(n: usize, wet: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; n * n];
    let mut out = Vec::new();
    for start in 0..n * n {
        if !seen[start] && wet(start) {
            out.push(flood(n, [start], &mut seen, &wet));
        }
    }
    out
}

/// Alle Zellen, die von `start` aus über Zellen mit `wet` erreichbar sind, ohne die schon
/// besuchten (`seen`, wird ergänzt).
fn flood(
    n: usize,
    start: impl IntoIterator<Item = usize>,
    seen: &mut [bool],
    wet: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let mut stack: Vec<usize> = start.into_iter().filter(|&k| wet(k)).collect();
    let mut out = Vec::new();
    while let Some(k) = stack.pop() {
        if std::mem::replace(&mut seen[k], true) {
            continue;
        }
        out.push(k);
        stack.extend(around4(n, k).filter(|&o| !seen[o] && wet(o)));
    }
    out
}

fn around4(n: usize, k: usize) -> impl Iterator<Item = usize> {
    let (i, j) = (k % n, k / n);
    let near = [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
    near.into_iter().filter(|x| x.0).map(|x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 24;

    /// Ebene, die um `fall` je Spalte sinkt, dazu die Höhen einzelner Zellen.
    fn ground(fall: f32, cells: &[(usize, usize, f32)]) -> Vec<f32> {
        let mut h: Vec<f32> = (0..N * N).map(|k| 10.0 - fall * (k % N) as f32).collect();
        cells.iter().for_each(|&(i, j, y)| h[j * N + i] = y);
        h
    }

    /// Am Hang fließt alles ab: Der Boden vor dem Schritt der Sim ist kein See über dem danach.
    #[test]
    fn what_a_step_wears_off_a_slope_is_no_water() {
        let before = ground(0.3, &[]);
        let mut after = before.clone();
        // Ein Block, den der Schritt 0,4 tief abtrug, wie am Fuß eines gehobenen Bergs.
        (6..14).flat_map(|j| (5..15).map(move |i| j * N + i)).for_each(|k| after[k] -= 0.4);
        let mut filled = before;
        held(N, &after, &mut filled, 0.0);
        // Nur die unterste Stufe des Blocks hält Wasser: Vor ihr steht jetzt der alte Boden.
        let deep = filled.iter().zip(&after).map(|(f, h)| f - h).fold(0.0, f32::max);
        let wet = filled.iter().zip(&after).filter(|(f, h)| *f - *h > FILM).count();
        assert!(deep <= 0.1 + 1e-4 && wet <= 8, "{wet} nasse Zellen, bis {deep} tief");
    }

    /// Ein See bleibt, wie er ist; hat der Schritt seinen Auslass eingetieft, sinkt er mit ihm,
    /// auch über Eck.
    #[test]
    fn a_lake_stands_as_high_as_its_outlet() {
        let bowl: Vec<_> = (8..14).flat_map(|j| (8..14).map(move |i| (i, j, 9.0))).collect();
        let mut h = ground(0.0, &bowl);
        let full: Vec<f32> = h.iter().map(|h| h.max(10.0)).collect();
        let mut filled = full.clone();
        held(N, &h, &mut filled, 0.0);
        assert_eq!(filled, full);
        // Rinne vom Eck des Sees schräg bis an den Rand der Welt.
        (0..8).for_each(|i| h[i * N + i] = 9.4);
        held(N, &h, &mut filled, 0.0);
        for &(i, j, _) in &bowl {
            assert_eq!(filled[j * N + i], 9.4);
        }
        assert!((0..8).all(|i| filled[i * N + i] == 9.4), "die Rinne ist leer");
    }

    /// Ein flaches Ufer trägt am Rand nur einen Film. Er ist kein Auslass.
    #[test]
    fn a_shallow_shore_does_not_drain_the_lake() {
        let slope: Vec<_> = (0..N * N)
            .map(|k| ((k % N) as f32 - 12.0).hypot((k / N) as f32 - 12.0))
            .map(|d| 9.9 + 0.0007 * d * d)
            .collect();
        let level = 9.948;
        let full: Vec<f32> = slope.iter().map(|h| h.max(level)).collect();
        assert!(slope.iter().any(|h| (level - FILM..level).contains(h)), "ohne Film prüft der Test nichts");
        let mut filled = full.clone();
        held(N, &slope, &mut filled, 0.0);
        assert_eq!(filled, full);
    }

    /// Unter den Meeresspiegel läuft kein See aus.
    #[test]
    fn a_lagoon_keeps_the_level_of_the_sea() {
        let h = ground(0.0, &[(5, 5, 7.0), (6, 5, 7.0)]);
        let sea = 9.0;
        let mut filled = h.clone();
        (filled[5 * N + 5], filled[5 * N + 6]) = (9.5, 9.5);
        let mut open = h.clone();
        (0..6).for_each(|j| open[j * N + 5] = 7.0);
        held(N, &open, &mut filled, sea);
        assert_eq!([filled[5 * N + 5], filled[5 * N + 6]], [sea, sea]);
    }

    /// Runde Mulde, in der Wasser `deep` tief steht; `aue` sagt je Spalte, ob sie zur Aue gehört.
    fn bowl(deep: f32, aue: impl Fn(usize) -> bool) -> Input {
        let slope = |k: usize| ((k % N) as f32 - 12.0).hypot((k / N) as f32 - 12.0) * 0.012;
        let h: Vec<f32> = (0..N * N).map(|k| 10.0 + slope(k)).collect();
        Input {
            n: N,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            filled: h.iter().map(|h| h.max(10.0 + deep)).collect(),
            h,
            ice: vec![0.0; N * N],
            floodplain: (0..N * N).map(|k| aue(k % N)).collect(),
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Wird ein See flacher, schrumpft er zur Wiese, statt auf einmal zu verschwinden.
    #[test]
    fn a_lake_growing_shallow_shrinks_into_a_meadow() {
        let lake = |deep: f32| {
            let input = bowl(deep, |_| false);
            let still = StillWater::new(&input);
            let level = still.at(&input, [12.0 * 0.16, 12.0 * 0.16]).level;
            (still.lake.0.iter().filter(|d| **d == 0.0).count(), level - 10.0)
        };
        let steps: Vec<_> = (0..=30).map(|i| lake(0.12 - 0.003 * i as f32)).collect();
        assert!(steps[0].0 > 150 && (steps[6].1 - 0.102).abs() < 1e-3, "ein See steht wie in der Sim: {steps:?}");
        assert_eq!(steps[30].0, 0, "nasse Wiese");
        for w in steps.windows(2) {
            assert!(w[1].0 <= w[0].0 && w[0].0 - w[1].0 < 40, "auf einmal {} statt {} Zellen", w[1].0, w[0].0);
        }
    }

    /// Reicht ein sinkender See in die Aue, steht kein Tümpel höher als er daneben. Liegt er ganz darin,
    /// bleibt er stehen, wie er ist, als Tümpel.
    #[test]
    fn a_sinking_lake_leaves_no_ring_of_ponds() {
        let levels = |deep: f32, from: usize| {
            let still = StillWater::new(&bowl(deep, |column| column >= from));
            let of = |(dist, level): &(Vec<f32>, Vec<f32>)| -> Vec<f32> {
                dist.iter().zip(level).filter(|(d, _)| **d == 0.0).map(|(_, l)| l - 10.0).collect()
            };
            (of(&still.lake), of(&still.pond))
        };
        for deep in [0.06, 0.07, 0.08, 0.09, 0.12] {
            for from in [0, 6, 12, 15, 18] {
                let (lake, pond) = levels(deep, from);
                let all = lake.iter().chain(&pond);
                let (least, most) = all.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
                assert!(most - least < 1e-3, "Tiefe {deep}, Aue ab {from}: Spiegel {least} bis {most}");
            }
            assert!(levels(deep, 0).1.len() + levels(deep, 0).0.len() > 40, "in der Aue bleibt das Wasser stehen");
        }
        // Und keiner verliert auf einmal einen Teil seiner Fläche, gleich wie weit er in die Aue reicht.
        for from in [0, 6, 12, 15, 18, N] {
            let wet = |deep: f32| {
                let (lake, pond) = levels(deep, from);
                (lake.len() + pond.len()) as i32
            };
            for i in 0..35 {
                let (a, b) = (wet(0.13 - 0.003 * i as f32), wet(0.127 - 0.003 * i as f32));
                assert!((a - b).abs() < 45, "Aue ab {from}, Tiefe {}: {a} auf {b} Zellen", 0.13 - 0.003 * i as f32);
            }
        }
    }

    /// Die einmal gerechnete Lage liest dieselben Bits wie die Formeln an jedem Punkt, auch am Rand und außerhalb.
    #[test]
    fn a_place_reads_the_same_bits_as_its_coordinate() {
        let mut input = bowl(0.13, |_| true);
        input.h.iter_mut().enumerate().for_each(|(k, h)| *h += 0.001 * (k * 7919 % 101) as f32);
        let far: Vec<f32> =
            (0..N * N).map(|k| if k % 5 == 0 { f32::INFINITY } else { (k % 37) as f32 * 1.7 }).collect();
        let coordinates: Vec<f32> =
            (-20..270).map(|i| i as f32 * 0.1003).chain([0.0, 22.999, 23.0, 0.5, 1.5]).collect();
        for (&x, &z) in coordinates.iter().flat_map(|x| coordinates.iter().map(move |z| (x, z))) {
            let m = N as f32 - 1.001;
            let ([a, b], places) = ([x, z].map(|v| v.clamp(0.0, m)), [x, z].map(|v| input.place(v)));
            let (i, j) = (a as usize, b as usize);
            let (u, v, k) = (a - i as f32, b - j as f32, j * N + i);
            let h = &input.h;
            let near = (h[k] * (1.0 - u) + h[k + 1] * u) * (1.0 - v) + (h[k + N] * (1.0 - u) + h[k + N + 1] * u) * v;
            assert_eq!(input.sample_at(h, places).to_bits(), near.to_bits(), "{x}, {z}");
            let d = |k: usize| far[k].min(40.0);
            let away = lerp(lerp(d(k), d(k + 1), u), lerp(d(k + N), d(k + N + 1), u), v);
            assert_eq!(input.sample_far(&far, places).to_bits(), away.to_bits(), "{x}, {z}");
            assert_eq!(places.map(|p| p.near), [x, z].map(|v| v.round().clamp(0.0, N as f32 - 1.0) as usize));
        }
    }

    /// Unter einer Mündungsplatte steht das Meer, damit ihre Rinnen Wasser führen. Hinter einem Strand nicht.
    #[test]
    fn the_sea_reaches_below_a_delta_plate() {
        let level = |height: &dyn Fn(usize) -> f32| {
            let mut input = bowl(0.0, |_| false);
            input.sea = 0.0;
            // Links Meer, ab Spalte 6 Land.
            input.h = (0..N * N).map(|k| if k % N < 6 { -1.0 } else { height(k % N - 6) }).collect();
            input.filled = input.h.clone();
            let still = StillWater::new(&input);
            still.at(&input, [14.0 * 0.16, 12.0 * 0.16]).level
        };
        assert_eq!(level(&|_| 0.02), 0.0, "Platte");
        assert!(level(&|i| 0.02 + 0.03 * i as f32) < -5.0, "Strand");
    }

    /// Wo ein Fächer unter den Meeresspiegel gräbt, steht das Meer, auch wenn seine Platte klein ist. Durch ihn hindurch
    /// läuft es nicht: Eine Mulde hinter dem Strand bleibt trocken, ebenso einer, der nirgends ans Meer grenzt.
    #[test]
    fn the_sea_reaches_below_a_delta_but_no_further() {
        let mut input = bowl(0.0, |_| false);
        input.sea = 0.0;
        // Meer, Strand unter einem Fächer, dahinter eine Mulde.
        let height = |i: usize, j: usize| match i {
            0..6 => -1.0,
            12..18 if (4..20).contains(&j) => -0.2,
            _ => 0.15,
        };
        input.h = (0..N * N).map(|k| height(k % N, k / N)).collect();
        input.filled = input.h.clone();
        let level = |delta: std::ops::Range<usize>, column: f32| {
            let deltas: Vec<bool> =
                (0..N * N).map(|k| delta.contains(&(k % N)) && (4..20).contains(&(k / N))).collect();
            StillWater::with_deltas(&input, &deltas).at(&input, [column * 0.16, 12.0 * 0.16]).level
        };
        assert!(level(0..0, 9.0) < -0.05, "ohne Fächer");
        assert_eq!(level(6..12, 11.0), 0.0, "Fächer");
        assert!(level(6..12, 14.0) < -0.2, "Mulde dahinter: {}", level(6..12, 14.0));
        assert!(level(12..18, 15.0) < -0.2, "Mulde ohne Meer daneben");
    }

    #[test]
    fn a_ditch_one_cell_wide_is_no_pond() {
        // Schräge Treppe von (2, 2) an, darunter ein Tümpel von 3 × 2 Zellen mit einem Ausläufer.
        let stair = [22, 23, 33, 34, 44, 45];
        let pond = [72, 73, 74, 82, 83, 84];
        assert_eq!(broad(10, &[&stair[..], &pond, &[85, 86]].concat()), pond);
    }
}
