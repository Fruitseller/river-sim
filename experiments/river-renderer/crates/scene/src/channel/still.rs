//! Stillwasser: Seen, Tümpel in der Aue und das Meer als Spiegelfeld. Nichts
//! davon ist gesetzt: nass ist, wo die Sim Wasser über dem Gelände hält
//! (`filled` > `heights`, ohne Eis). Seen brauchen Tiefe; in der Aue (Bankzellen,
//! Altarme) zählen auch flache Senken, dort steht das Wasser wirklich flach.

use super::march::{distance_to, march};
use super::raster::NO_WATER;
use super::{Input, lerp, smoothstep};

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
    pub fn new(input: &Input) -> StillWater {
        let n = input.n;
        let field = |seeds: &[usize], reach: f32| {
            let seeds: Vec<_> = seeds.iter().map(|&k| (k, 0.0f32)).collect();
            let (dist, origin) = march(n, &seeds, |_| 1.0, reach);
            let level = origin.iter().map(|&o| if o == u32::MAX { NO_WATER } else { input.filled[o as usize] });
            (dist, level.collect::<Vec<_>>())
        };
        let above_sea = |k: usize| input.filled[k] > input.sea + 1e-3;
        // Außerhalb der Aue sind dünne Filme nasse Wiesen, keine Seen.
        let mut lakes = areas(n, |k| above_sea(k) && input.standing(k) > 0.01);
        lakes.retain(|a| a.len() >= 8 && a.iter().any(|&k| input.standing(k) > 0.1));
        let lakes: Vec<usize> = lakes.concat();
        let mut in_lake = vec![false; n * n];
        lakes.iter().for_each(|&k| in_lake[k] = true);
        let mut ponds =
            areas(n, |k| input.floodplain[k] && !in_lake[k] && above_sea(k) && input.standing(k) > POND_DEPTH);
        ponds.retain(|a| a.len() >= POND_CELLS);
        let ponds = broad(n, &ponds.concat());
        // Meer: vom Rand her zusammenhängend unter dem Meeresspiegel.
        let edge = (0..n).flat_map(|k| [k, (n - 1) * n + k, k * n, k * n + n - 1]);
        std::thread::scope(|scope| {
            let sea = scope.spawn(|| {
                crate::step_back();
                distance_to(n, &flood(n, edge, &mut vec![false; n * n], |k| input.h[k] < input.sea), 6.0)
            });
            StillWater { lake: field(&lakes, 6.0), pond: field(&ponds, 4.0), sea: sea.join().expect("Meer") }
        })
    }

    /// Der Spiegel, wenn er in all diesen Zellen (Spalten, Zeilen) derselbe ist: offenes Meer oder
    /// Land weit weg von jedem Wasser. `at` liefert dort überall genau das.
    pub fn everywhere(&self, input: &Input, [columns, rows]: [std::ops::Range<usize>; 2]) -> Option<f32> {
        let first = self.sea[rows.start * input.n + columns.start];
        if first != 0.0 && first != f32::INFINITY {
            return None;
        }
        let same = |k: usize| self.sea[k] == first && self.lake.1[k] <= NO_WATER && self.pond.1[k] <= NO_WATER;
        let all = rows.into_iter().all(|j| columns.clone().all(|i| same(j * input.n + i)));
        all.then_some(if first == 0.0 { input.sea } else { NO_WATER })
    }

    pub fn at(&self, input: &Input, p: [f32; 2]) -> Still {
        let c = [(p[0] - input.origin[0]) / input.cell, (p[1] - input.origin[1]) / input.cell];
        let drop = |d: f32| {
            let y = (d.min(1e3) - 1.6).max(0.0);
            y * y * 1.5 + y * 0.3
        };
        let cell = |v: f32| v.round().clamp(0.0, input.n as f32 - 1.0) as usize;
        let near = cell(c[1]) * input.n + cell(c[0]);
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
            let depth = lerp(-0.03, w - input.sample(&input.h, c[0], c[1]), inside);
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
        let (i, j) = (k % n, k / n);
        let near = [(i > 0, k.wrapping_sub(1)), (i + 1 < n, k + 1), (j > 0, k.wrapping_sub(n)), (j + 1 < n, k + n)];
        stack.extend(near.into_iter().filter(|x| x.0 && !seen[x.1] && wet(x.1)).map(|x| x.1));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ditch_one_cell_wide_is_no_pond() {
        // Schräge Treppe von (2, 2) an, darunter ein Tümpel von 3 × 2 Zellen mit einem Ausläufer.
        let stair = [22, 23, 33, 34, 44, 45];
        let pond = [72, 73, 74, 82, 83, 84];
        assert_eq!(broad(10, &[&stair[..], &pond, &[85, 86]].concat()), pond);
    }
}
