//! Linien gleichen Alters: `sim_barAge` in Ablagerungsjahre umgerechnet, auf
//! doppelte Auflösung gebracht und geglättet, aber nur zwischen Zellen, deren
//! Alter stetig ineinander übergeht. Wo ein früherer Prallhang ältere Aue
//! angeschnitten hat, springt das Alter, und der Sprung bleibt eine Kante.

use super::{MIN_JUMP, median, par_map, sample2};
use crate::channel::march::march;

/// Felder auf dem doppelten Sim-Raster.
pub struct Iso {
    /// Ablagerungsjahr; neben den Bänken das des nächsten Bank-Texels.
    pub year: Vec<f32>,
    /// |∇Jahr| in Jahren je Welteinheit.
    pub grad: Vec<f32>,
    /// Abstand zur nächsten Altersdiskordanz (Welt), + auf der älteren Seite.
    pub disc: Vec<f32>,
    /// 1 auf Bankzellen, bilinear auslaufend.
    pub cover: Vec<f32>,
    /// Bankzellen nach der Bereinigung.
    pub bank: Vec<bool>,
    /// Verworfene Bankzellen und Zellen, deren Alter als Ausreißer nicht zählt.
    pub dropped: [usize; 2],
    /// Ältestes Ablagerungsjahr (heute, wenn es keine Bank gibt).
    pub oldest: f32,
}

/// Halbe Kante des Fensters (Zellen), in dem Nachbarn als verbunden gelten.
const R: i32 = 2;
const W: usize = 2 * R as usize + 1;
/// Reichweite der Ausgleichsebene (Zellen): von jedem Texel der Mittelzelle aus
/// ganz im Fenster. Glättet die etwa eine Zelle breiten Altersstufen der Sim.
const REACH: f32 = 2.25;
/// Weiter als so viele Texel wird nichts fortgesetzt.
const EXTEND: f32 = 48.0;
/// Glättungen des Kantenabstands.
const SMOOTH: usize = 6;
/// Kleinste zusammenhängende Bank (Zellen, 0,7 Welteinheiten²): darunter ein Fleck.
const MIN_BANK: usize = 30;
/// So viele Zellen gleicher Herkunft braucht ein eigenes Alter INNERHALB einer
/// Bank; kleinere Einsprengsel bekommen das Jahr ihrer Umgebung.
const MIN_PATCH: usize = 12;
const NONE: u32 = u32::MAX;

/// Ein Texel: Jahr und Steigung, die Zelle, zu deren Bank er gehört, und der
/// Vorsprung ihrer Bank vor der nächsten im Fenster (0 genau auf der Grenze).
#[derive(Clone, Copy)]
struct Texel {
    year: f32,
    grad: f32,
    cell: u32,
    lead: f32,
}

const EMPTY: Texel = Texel { year: 0.0, grad: 0.0, cell: NONE, lead: 0.0 };

/// Zusammenhang der 5×5 Zellen um eine Mitte: gleiche Nummer = über stetige
/// Kanten verbunden, 0 = keine Bank.
type Window = [u8; W * W];

pub fn isochrones(n: usize, cell: f32, now: f32, age: &[f32]) -> Iso {
    let res = 2 * n;
    let bank = clean(n, age);
    let mut year: Vec<f32> = (0..n * n).map(|k| if bank[k] { now - age[k] } else { f32::NAN }).collect();
    let oldest = year.iter().copied().fold(now, f32::min);
    let odd = small_patches(n, &year, &Links::new(n, &year));
    odd.iter().for_each(|&k| year[k] = f32::NAN);
    let links = Links::new(n, &year);
    let all = age.iter().filter(|a| **a >= 0.0).count();
    let dropped = [all - bank.iter().filter(|b| **b).count(), odd.len()];

    let windows: Vec<Option<Window>> =
        par_map(n, |j| (0..n).map(|i| window(n, &year, &links, i, j)).collect::<Vec<_>>())
            .into_iter()
            .flatten()
            .collect();
    let mut texels: Vec<Texel> = par_map(res, |tj| {
        (0..res)
            .map(|ti| windows[tj / 2 * n + ti / 2].map_or(EMPTY, |w| fit(n, cell, now, &year, &w, ti, tj)))
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();

    // Neben den Bänken das nächste Bank-Texel fortsetzen: bilineares Lesen am
    // Rand trifft damit auf keine erfundenen Jahre.
    let seeds: Vec<_> = (0..res * res).filter(|&k| texels[k].cell != NONE).map(|k| (k, 0.0)).collect();
    let (_, origin) = march(res, &seeds, |_| 1.0, EXTEND);
    for k in 0..res * res {
        if texels[k].cell == NONE {
            texels[k] = match origin[k] {
                u32::MAX => Texel { year: oldest, ..EMPTY },
                o => texels[o as usize],
            };
        }
    }
    let disc = discordance(n, cell, &windows, &mut texels);
    let mask: Vec<f32> = bank.iter().map(|&b| f32::from(b)).collect();
    Iso {
        year: texels.iter().map(|t| t.year).collect(),
        grad: texels.iter().map(|t| t.grad).collect(),
        disc,
        cover: (0..res * res).map(|k| sample2(&mask, n, k)).collect(),
        bank,
        dropped,
        oldest,
    }
}

/// Bankzellen ohne Sprenkel: morphologisch geöffnet (Kreuz aus fünf Zellen, Säume
/// unter drei Zellen Breite fallen weg), dann nur Gebiete ab `MIN_BANK` Zellen.
fn clean(n: usize, age: &[f32]) -> Vec<bool> {
    let cross = |k: usize| {
        let (i, j) = (k % n, k / n);
        [
            Some(k),
            (i > 0).then(|| k - 1),
            (i + 1 < n).then_some(k + 1),
            (j > 0).then(|| k - n),
            (j + 1 < n).then_some(k + n),
        ]
    };
    let bank: Vec<bool> = age.iter().map(|&a| a >= 0.0).collect();
    // Der Weltrand zählt beim Abtragen nicht als Lücke.
    let core: Vec<bool> = (0..n * n).map(|k| cross(k).into_iter().flatten().all(|m| bank[m])).collect();
    let mut open: Vec<bool> = (0..n * n).map(|k| cross(k).into_iter().flatten().any(|m| core[m])).collect();
    for patch in patches(n * n, |k| open[k], |k| cross(k).into_iter().flatten().collect()) {
        if patch.len() < MIN_BANK {
            patch.iter().for_each(|&k| open[k] = false);
        }
    }
    open
}

/// Zellen, die mit weniger als `MIN_PATCH` anderen stetig zusammenhängen.
fn small_patches(n: usize, year: &[f32], links: &Links) -> Vec<usize> {
    let near = |k: usize| {
        let (i, j) = ((k % n) as i32, (k / n) as i32);
        let dirs = DIRS.into_iter().flat_map(|d| [d, [-d[0], -d[1]]]);
        dirs.filter(|d| {
            let p = [i + d[0], j + d[1]];
            p.iter().all(|&c| c >= 0 && c < n as i32) && links.linked(i, j, *d)
        })
        .map(|d| ((j + d[1]) * n as i32 + i + d[0]) as usize)
        .collect()
    };
    let small = patches(n * n, |k| !year[k].is_nan(), near).into_iter().filter(|p| p.len() < MIN_PATCH);
    small.flatten().collect()
}

/// Zusammenhängende Gebiete über `near`.
fn patches(count: usize, on: impl Fn(usize) -> bool, near: impl Fn(usize) -> Vec<usize>) -> Vec<Vec<usize>> {
    let mut seen: Vec<bool> = (0..count).map(|k| !on(k)).collect();
    let mut out = Vec::new();
    for start in 0..count {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut patch = vec![start];
        let mut next = 0;
        while next < patch.len() {
            for m in near(patch[next]) {
                if !std::mem::replace(&mut seen[m], true) {
                    patch.push(m);
                }
            }
            next += 1;
        }
        out.push(patch);
    }
    out
}

impl Iso {
    /// Median des Gradienten auf Bänken unter 5000 Jahren (Jahre/Welt), sonst auf
    /// allen; `None`, wo nichts wandert.
    pub fn young_gradient(&self, now: f32) -> Option<f32> {
        let pick = |max_age: f32| {
            let on = |k: &usize| self.cover[*k] > 0.9 && self.grad[*k] > 1.0 && now - self.year[*k] < max_age;
            median((0..self.year.len()).filter(on).map(|k| self.grad[k]).collect())
        };
        pick(5000.0).or_else(|| pick(f32::MAX))
    }
}

/// Richtungen der Kanten: Ost, Süd, Südost, Südwest.
const DIRS: [[i32; 2]; 4] = [[1, 0], [0, 1], [1, 1], [-1, 1]];

/// Stetige Kanten je Zelle, ein Bit je Richtung aus `DIRS`.
struct Links {
    n: usize,
    bits: Vec<u8>,
}

impl Links {
    fn new(n: usize, year: &[f32]) -> Links {
        let at = |i: i32, j: i32| {
            if i < 0 || j < 0 || i >= n as i32 || j >= n as i32 { f32::NAN } else { year[j as usize * n + i as usize] }
        };
        // Übliche Differenz je Zelle auf EINER Seite der Kante, Mittel über 3×3
        // Paare dahinter. Je Seite, damit der Sprung selbst nicht mitzählt.
        let pace = |i: i32, j: i32, d: [i32; 2]| {
            let side = if d[0] != 0 && d[1] != 0 { [d[0], 0] } else { [d[1], d[0]] };
            let (mut sum, mut count) = (0.0, 0.0f32);
            for s in -1..=1 {
                for t in 0..3 {
                    let p = [i + s * side[0] + t * d[0], j + s * side[1] + t * d[1]];
                    let v = (at(p[0] + d[0], p[1] + d[1]) - at(p[0], p[1])).abs();
                    if v.is_finite() {
                        (sum, count) = (sum + v, count + 1.0);
                    }
                }
            }
            if count > 0.0 { sum / count } else { f32::INFINITY }
        };
        let bits = par_map(n * n, |k| {
            let (i, j) = ((k % n) as i32, (k / n) as i32);
            let mut bits = 0;
            for (b, d) in DIRS.into_iter().enumerate() {
                let jump = (at(i + d[0], j + d[1]) - at(i, j)).abs();
                if jump.is_nan() {
                    continue;
                }
                let behind = pace(i, j, [-d[0], -d[1]]).min(pace(i + d[0], j + d[1], d));
                let usual = if behind.is_finite() { behind } else { 0.0 };
                if jump <= (3.0 * usual).max(MIN_JUMP) {
                    bits |= 1 << b;
                }
            }
            bits
        });
        Links { n, bits }
    }

    fn linked(&self, i: i32, j: i32, d: [i32; 2]) -> bool {
        let (i, j, b) = match DIRS.iter().position(|e| *e == d) {
            Some(b) => (i, j, b),
            None => (i + d[0], j + d[1], DIRS.iter().position(|e| *e == [-d[0], -d[1]]).expect("Nachbar")),
        };
        self.bits[j as usize * self.n + i as usize] >> b & 1 == 1
    }
}

/// `None`, wo die drei mal drei Zellen um die Mitte keine Bank enthalten.
fn window(n: usize, year: &[f32], links: &Links, i: usize, j: usize) -> Option<Window> {
    let at = |a: i32, b: i32| (i as i32 + a, j as i32 + b);
    let inside = |(x, y): (i32, i32)| x >= 0 && y >= 0 && x < n as i32 && y < n as i32;
    let bank = |p: (i32, i32)| inside(p) && !year[p.1 as usize * n + p.0 as usize].is_nan();
    if !(-1..=1).any(|b| (-1..=1).any(|a| bank(at(a, b)))) {
        return None;
    }
    let mut out = [0u8; W * W];
    let mut next = 0;
    for start in 0..W * W {
        let p = [(start % W) as i32 - R, (start / W) as i32 - R];
        if out[start] != 0 || !bank(at(p[0], p[1])) {
            continue;
        }
        next += 1;
        out[start] = next;
        let mut stack = vec![p];
        while let Some(p) = stack.pop() {
            for d in DIRS.into_iter().flat_map(|d| [d, [-d[0], -d[1]]]) {
                let q = [p[0] + d[0], p[1] + d[1]];
                if q[0].abs() > R || q[1].abs() > R || !bank(at(q[0], q[1])) {
                    continue;
                }
                let slot = slot(q);
                let (x, y) = at(p[0], p[1]);
                if out[slot] == 0 && links.linked(x, y, d) {
                    out[slot] = next;
                    stack.push(q);
                }
            }
        }
    }
    Some(out)
}

fn slot(p: [i32; 2]) -> usize {
    (p[1] + R) as usize * W + (p[0] + R) as usize
}

/// Jahr an einem Texel: gewichtete Ausgleichsebene durch die Zellen der Bank,
/// die hier am stärksten vertreten ist. Eine Ebene statt eines Mittelwerts,
/// weil der Rand der Bank sonst das Jahr zur Mitte zöge.
fn fit(n: usize, cell: f32, now: f32, year: &[f32], w: &Window, ti: usize, tj: usize) -> Texel {
    let (ci, cj) = ((ti / 2) as i32, (tj / 2) as i32);
    let off = [ti, tj].map(|t| if t % 2 == 0 { -0.25f32 } else { 0.25 });
    // Anteil je Bank: quadratischer B-Spline, die Grenze wird damit rund
    // statt treppig.
    let spline = |d: f32| {
        let d = d.abs();
        if d < 0.5 { 0.75 - d * d } else { 0.5 * (1.5 - d).max(0.0).powi(2) }
    };
    let mut share = [0.0f32; W * W + 1];
    let mut near = [(f32::MAX, NONE); W * W + 1];
    for b in -1..=1 {
        for a in -1..=1 {
            let label = w[slot([a, b])] as usize;
            if label == 0 {
                continue;
            }
            let d = [a as f32 - off[0], b as f32 - off[1]];
            share[label] += spline(d[0]) * spline(d[1]);
            let r = d[0] * d[0] + d[1] * d[1];
            if r < near[label].0 {
                near[label] = (r, ((cj + b) * n as i32 + ci + a) as u32);
            }
        }
    }
    let own = (1..share.len()).fold(0, |m, l| if share[l] > share[m] { l } else { m });
    if share[own] < 0.1 {
        return EMPTY;
    }
    let second = (1..share.len()).filter(|&l| l != own).map(|l| share[l]).fold(0.0, f32::max);

    // Jahre relativ zur nächsten Zelle: f32 bleibt damit genau.
    let base = year[near[own].1 as usize];
    let (mut s, mut sx, mut sz, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut xx, mut xz, mut zz, mut xy, mut zy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for b in -R..=R {
        for a in -R..=R {
            if w[slot([a, b])] as usize != own {
                continue;
            }
            let (x, z) = (a as f32 - off[0], b as f32 - off[1]);
            let g = (1.0 - (x * x + z * z) / (REACH * REACH)).max(0.0).powi(2);
            let y = year[((cj + b) * n as i32 + ci + a) as usize] - base;
            (s, sx, sz, sy) = (s + g, sx + g * x, sz + g * z, sy + g * y);
            (xx, xz, zz) = (xx + g * x * x, xz + g * x * z, zz + g * z * z);
            (xy, zy) = (xy + g * x * y, zy + g * z * y);
        }
    }
    let (mx, mz, my) = (sx / s, sz / s, sy / s);
    // Der Zusatz hält eine Zelle breite Reste ohne Steigung quer dazu.
    let (cxx, cxz, czz) = (xx / s - mx * mx + 0.005, xz / s - mx * mz, zz / s - mz * mz + 0.005);
    let (cxy, czy) = (xy / s - mx * my, zy / s - mz * my);
    let det = cxx * czz - cxz * cxz;
    let slope = [(cxy * czz - czy * cxz) / det, (czy * cxx - cxy * cxz) / det];
    Texel {
        year: (base + my - slope[0] * mx - slope[1] * mz).min(now),
        grad: slope[0].hypot(slope[1]) / cell,
        cell: near[own].1,
        lead: share[own] - second,
    }
}

/// Vorzeichenbehafteter Abstand zur nächsten Grenze zwischen zwei Bänken, deren
/// Alter springt. Der Rand einer Bank gegen Fluss oder Talhang ist keine: dort
/// ist unbekannt, wie alt die andere Seite ist. Texel, die das Glätten auf die
/// andere Seite legt, bekommen deren Jahr: Sprung und Kante bleiben am selben Ort.
fn discordance(n: usize, cell: f32, windows: &[Option<Window>], texels: &mut [Texel]) -> Vec<f32> {
    let res = 2 * n;
    let texel = 0.5 * cell;
    let same = |a: usize, b: usize| {
        let (p, q) = (texels[a], texels[b]);
        let jump = (p.year - q.year).abs();
        if p.cell == q.cell || jump <= MIN_JUMP {
            return true;
        }
        let (ci, cj) = ((a % res / 2) as i32, (a / res / 2) as i32);
        let label = |c: u32| {
            let d = [c as i32 % n as i32 - ci, c as i32 / n as i32 - cj];
            let w = windows[cj as usize * n + ci as usize].as_ref()?;
            (d[0].abs() <= R && d[1].abs() <= R).then(|| w[slot(d)])
        };
        match (label(p.cell), label(q.cell)) {
            (Some(x), Some(y)) => x == y,
            // Fortgesetzte Jahre: dort zählt nur der Sprung selbst.
            _ => jump <= 3.0 * p.grad.max(q.grad) * texel,
        }
    };
    // Saaten je Seite: [jünger, älter].
    let mut seeds = [Vec::new(), Vec::new()];
    for k in 0..res * res {
        let (i, j) = (k % res, k / res);
        let (mut inverse, mut jump) = (0.0f32, 0.0f32);
        for axis in [
            [i.checked_sub(1).map(|_| k - 1), (i + 1 < res).then_some(k + 1)],
            [j.checked_sub(1).map(|_| k - res), (j + 1 < res).then_some(k + res)],
        ] {
            let mut near = f32::INFINITY;
            for m in axis.into_iter().flatten().filter(|&m| if m < k { !same(m, k) } else { !same(k, m) }) {
                let (a, b) = (texels[k].lead, texels[m].lead);
                near = near.min((a / (a + b).max(1e-6)).clamp(0.02, 0.98));
                let d = texels[m].year - texels[k].year;
                if d.abs() > jump.abs() {
                    jump = d;
                }
            }
            inverse += 1.0 / (near * near);
        }
        if inverse > 0.0 {
            seeds[usize::from(jump > 0.0)].push((k, inverse.sqrt().recip()));
        }
    }
    // Jede Seite für sich, die Saaten der anderen sperren: sonst läuft eine Front
    // über die Kante und nimmt ihr Vorzeichen mit.
    let reach = 1.0 / texel;
    let side = |own: usize| {
        let mut wall = vec![false; res * res];
        seeds[1 - own].iter().for_each(|s| wall[s.0] = true);
        march(res, &seeds[own], |k| if wall[k] { f32::INFINITY } else { 1.0 }, reach).0
    };
    let (young, old) = (side(0), side(1));
    let raw: Vec<f32> =
        young.iter().zip(&old).map(|(&y, &o)| if y < o { -y.min(reach) } else { o.min(reach) }).collect();
    // Die Kante folgt den Zellen der Sim in Treppen: längs glätten. Nachbarn, die
    // um mehr als zwei Texel abweichen, liegen an einer anderen Kante.
    let mut out = raw.clone();
    for _ in 0..SMOOTH {
        let old = out;
        out = par_map(res * res, |k| {
            let (i, j) = (k % res, k / res);
            if old[k].abs() > 4.0 || i == 0 || j == 0 || i + 1 == res || j + 1 == res {
                return old[k];
            }
            let (mut sum, mut weight) = (0.0, 0.0);
            for (b, wb) in [(k - res, 1.0), (k, 2.0), (k + res, 1.0)] {
                for (m, wa) in [(b - 1, 1.0), (b, 2.0), (b + 1, 1.0)] {
                    if (old[m] - old[k]).abs() < 2.0 {
                        (sum, weight) = (sum + wa * wb * old[m], weight + wa * wb);
                    }
                }
            }
            sum / weight
        });
    }
    let moved: Vec<bool> = raw.iter().zip(&out).map(|(a, b)| a * b < 0.0).collect();
    let before = texels.to_vec();
    for k in (res + 1..res * (res - 1) - 1).filter(|&k| moved[k]) {
        let around = [k - res - 1, k - res, k - res + 1, k - 1, k + 1, k + res - 1, k + res, k + res + 1];
        let mut own = around.into_iter().filter(|&m| !moved[m] && raw[m] * out[k] > 0.0).map(|m| before[m]);
        if let Some(first) = own.next() {
            let (sum, count) = own.fold((first.year, 1.0), |(s, c), t| (s + t.year, c + 1.0));
            texels[k] = Texel { year: sum / count, ..first };
        }
    }
    out.iter().map(|d| d * texel).collect()
}
