//! Bankeinheiten („Lappen") aus `sim_barAge` und ihre früheren Uferlinien.
//!
//! Ein Lappen ist, was EIN Bogen in einem Zug aufgeschüttet hat: das Alter geht
//! stetig durch, an seinen Grenzen springt es. Das Alter der Sim irrt je Zelle um
//! etwa eine Zelle Uferlage (Knoten stempeln entlang ihrer Normalen, Zellen
//! werden später nachgefüllt); Alterslinien im Abstand einer halben Kanalbreite
//! (3 Zellen) zeigten deshalb vor allem diesen Fehler. Darum gleicht `fit` über den
//! ganzen Lappen aus, längs der Linie viel weiter als quer.

use super::{RES_PER_CELL, TexelMap, median, par_map, patches, read};
use crate::channel::march::march;
use crate::channel::smoothstep;

const NONE: u32 = u32::MAX;
/// Kleinster Fleck, der als Bank zählt (Zellen der Sim).
const MIN_BANK: usize = 30;
/// Kleinster eigener Lappen; kleinere fallen ihrem größten Nachbarn zu.
const MIN_LOBE: usize = 25;
/// Lücken bis zur doppelten Reichweite (Zellen) gehören zur Bank: die Sim hat sie
/// nicht bis zur Bankhöhe aufgefüllt, es sind die Senken zwischen zwei Ufern.
const CLOSE: f32 = 2.3;
/// Nachbarn gehören zusammen, solange ln(Alter + `SOFT`) weniger springt. Im
/// Logarithmus ist der Sprung für junge und alte Bänke dasselbe Maß.
const JUMP: f32 = 0.3;
const SOFT: f32 = 200.0;
/// Reichweiten der Ausgleichsebenen (Zellen): erst rund, dann quer und längs der
/// Alterslinie.
const ROUND: f32 = 6.0;
const ACROSS: f32 = 3.8;
const ALONG: f32 = 9.0;
/// Weiter als so viele Texel wird nichts fortgesetzt.
const EXTEND: f32 = 48.0;
/// Unter so vielen Jahren je Zelle ist keine Wanderung bekannt (fester Lauf,
/// Narbe): dort entsteht kein Ufer.
const MIN_PACE: f32 = 2.0;
/// Streuung der rohen Alter um eine Uferlinie (Wall-Abstände, Median), ab der sie
/// verblasst und verschwindet.
const DOUBT: [f32; 2] = [0.3, 0.6];
/// Ein Kamm, dessen Linie höchstens zu diesem Anteil am Rand des Lappens endet,
/// liefe im Kreis.
const OPEN_ENDS: f32 = 0.25;
/// Kleinere (Texel) zählen in der Statistik nicht als Ring.
const RING: usize = 40;

/// Frühere Uferlinie eines Lappens. Der Index ist zugleich die Phase des Kamms.
#[derive(Clone, Copy, Debug)]
pub struct Shore {
    pub year: f32,
    /// Höhe des Walls gegenüber dem Mittel: lange gehaltene Ufer sind höher.
    pub hub: f32,
}

#[derive(Clone, Debug)]
pub struct Lobe {
    /// Zellen der Sim, die das Alter tragen.
    pub cells: usize,
    /// Kanalbreite (Zellen).
    pub width: f32,
    /// Jüngstes und ältestes Ablagerungsjahr.
    pub years: [f32; 2],
    /// Strecke, um die der Bogen gewandert ist (Kanalbreiten).
    pub travel: f32,
    /// Phase der jüngsten Uferlinie und Zahl der Linien.
    pub first: usize,
    pub count: usize,
}

/// Felder auf dem doppelten Sim-Raster.
pub struct Lobes {
    /// Ablagerungsjahr; neben den Bänken das des nächsten Bank-Texels.
    pub year: Vec<f32>,
    /// Phase der Uferlinien: ganzzahlig auf jedem Kamm, wächst zur älteren Seite.
    pub phase: Vec<f32>,
    /// Abstand zur Grenze gegen einen anderen Lappen (Welt), + ältere Seite, ±1 gekappt.
    pub disc: Vec<f32>,
    /// Deckung 0…1.
    pub cover: Vec<f32>,
    pub list: Vec<Lobe>,
    /// Alle Uferlinien, Index = Phase; zwischen den Lappen leer.
    pub shores: Vec<Shore>,
    /// Bankzellen der Sim ohne Lappen (Flecken) und aufgefüllte Lücken.
    pub dropped: usize,
    pub closed: usize,
    /// Entfernte Kämme, die im Kreis liefen.
    pub rings: usize,
    pub oldest: f32,
}

/// `wet`: Zellen im heutigen Gerinne. `width_at`: Kanalbreite (Zellen) nahe einem Ort.
pub fn lobes(
    n: usize,
    cell: f32,
    now: f32,
    age: &[f32],
    wet: &[bool],
    width_at: impl Fn([f32; 2]) -> f32 + Sync,
) -> Lobes {
    let res = RES_PER_CELL * n;
    let (bank, area) = close(n, age, wet);
    let calm = calm_log_age(n, age, &bank, &area);
    let (label, own, count) = split(n, &calm);
    // Nur Zellen, die zu ihrer Umgebung passen, tragen ein Alter bei.
    let value: Vec<f32> = (0..n * n)
        .map(|k| {
            let fits = bank[k] && own[k] && ((age[k] + SOFT).ln() - calm[k]).abs() < 0.35;
            if fits { age[k] } else { f32::NAN }
        })
        .collect();

    let texels = assign(n, &label);
    let mut range = vec![[f32::MAX, f32::MIN]; count];
    let mut list: Vec<Lobe> = Vec::with_capacity(count);
    let mut middle = vec![[0.0f32; 3]; count];
    for k in (0..n * n).filter(|&k| !value[k].is_nan()) {
        let (r, m) = (&mut range[label[k] as usize], &mut middle[label[k] as usize]);
        *r = [r[0].min(age[k]), r[1].max(age[k])];
        *m = [m[0] + (k % n) as f32, m[1] + (k / n) as f32, m[2] + 1.0];
    }
    let rough = smooth(n, &label, &value, &texels, &range, None);
    let plane = smooth(n, &label, &value, &texels, &range, Some(&rough));
    let plane = smooth(n, &label, &value, &texels, &range, Some(&plane));

    let map = TexelMap { n };
    let mut phase = vec![0.0f32; res * res];
    let mut shores = Vec::new();
    let mut rings = 0;
    let mut members = vec![Vec::new(); count];
    for (k, t) in texels.iter().enumerate().filter(|(_, t)| t.lobe != NONE) {
        members[t.lobe as usize].push(k);
    }
    let lines = par_map(count, |l| {
        let m = middle[l];
        let width = width_at([m[0] / m[2].max(1.0), m[1] / m[2].max(1.0)]);
        let mut walls = walls(&plane, &members[l], &texels, width, l as u32);
        let mut own: Vec<f32> = members[l].iter().map(|&k| walls.phase(plane[k].age)).collect();
        walls.doubt(&members[l], &own, &plane, |t| value[map.cell(t).0], width);
        let found = open_rings(res, &members[l], &mut own);
        soften(res, &members[l], &mut own);
        (width, walls, own, found)
    });
    for (l, (width, walls, own, found)) in lines.into_iter().enumerate() {
        // Durch acht teilbar: die jüngste Uferlinie bleibt in jeder groben Stufe.
        let first = (shores.len() + 2).next_multiple_of(8);
        shores.resize(first, Shore { year: now, hub: 0.0 });
        shores.extend(walls.at.iter().map(|s| Shore { year: now - s.year, hub: s.hub }));
        members[l].iter().zip(own).for_each(|(&k, p)| phase[k] = first as f32 + p);
        rings += found;
        list.push(Lobe {
            cells: middle[l][2] as usize,
            width,
            years: [now - range[l][0], now - range[l][1]],
            travel: walls.travel,
            first,
            count: walls.at.len(),
        });
    }

    let mut year: Vec<f32> = plane.iter().map(|p| now - p.age).collect();
    let disc = borders(res, cell / RES_PER_CELL as f32, &texels, &year);
    // Neben den Bänken das nächste Bank-Texel fortsetzen: bilineares Lesen am
    // Rand trifft damit auf keine erfundenen Werte.
    let oldest = list.iter().map(|l| l.years[1]).fold(now, f32::min);
    let seeds: Vec<_> = (0..res * res).filter(|&k| texels[k].lobe != NONE).map(|k| (k, 0.0)).collect();
    let (_, origin) = march(res, &seeds, |_| 1.0, EXTEND);
    for k in 0..res * res {
        match origin[k] {
            u32::MAX => year[k] = oldest,
            o if o as usize != k => {
                (year[k], phase[k]) = (year[o as usize], phase[o as usize]);
            }
            _ => {}
        }
    }
    let used = (0..n * n).filter(|&k| age[k] >= 0.0 && label[k] != NONE).count();
    Lobes {
        year,
        phase,
        disc,
        cover: texels.iter().map(|t| t.cover).collect(),
        list,
        shores,
        dropped: age.iter().filter(|a| **a >= 0.0).count() - used,
        closed: (0..n * n).filter(|&k| age[k] < 0.0 && label[k] != NONE).count(),
        rings,
        oldest,
    }
}

/// Bankzellen ohne Flecken und die Fläche samt den Lücken dazwischen.
fn close(n: usize, age: &[f32], wet: &[bool]) -> (Vec<bool>, Vec<bool>) {
    let map = TexelMap { n };
    let disc = disc(CLOSE);
    let mut bank: Vec<bool> = age.iter().map(|&a| a >= 0.0).collect();
    let grow = |on: &[bool]| -> Vec<bool> { par_map(n * n, |k| disc.iter().any(|d| map.at(k, *d).is_some_and(|m| on[m]))) };
    let wide = grow(&bank);
    for patch in patches(n * n, |k| wide[k], |k| map.around(k).collect()) {
        if patch.iter().filter(|&&k| bank[k]).count() < MIN_BANK {
            patch.iter().for_each(|&k| bank[k] = false);
        }
    }
    let wide = grow(&bank);
    let area = par_map(n * n, |k| {
        let inside = || disc.iter().all(|d| map.at(k, *d).is_none_or(|m| wide[m]));
        !wet[k] && (bank[k] || inside())
    });
    (bank, area)
}

/// ln(Alter + `SOFT`), Median über 5×5 Bankzellen, `NAN` außerhalb der Fläche.
fn calm_log_age(n: usize, age: &[f32], bank: &[bool], area: &[bool]) -> Vec<f32> {
    let map = TexelMap { n };
    par_map(n * n, |k| {
        if !area[k] {
            return f32::NAN;
        }
        let near = (-2..=2).flat_map(|b| (-2..=2).map(move |a| [a, b]));
        let v = near.filter_map(|d| map.at(k, d)).filter(|&m| bank[m]).map(|m| (age[m] + SOFT).ln()).collect();
        median(v).unwrap_or(f32::NAN)
    })
}

/// Nummer des Lappens je Zelle, ob sie von Anfang an dazugehörte, Zahl der Lappen.
fn split(n: usize, calm: &[f32]) -> (Vec<u32>, Vec<bool>, usize) {
    let map = TexelMap { n };
    let mut label = vec![NONE; n * n];
    let mut size = Vec::new();
    let linked = |k: usize| map.around(k).filter(|&m| (calm[m] - calm[k]).abs() < JUMP).collect();
    let mut rest = Vec::new();
    for patch in patches(n * n, |k| !calm[k].is_nan(), linked) {
        if patch.len() < MIN_LOBE {
            rest.extend(patch);
            continue;
        }
        patch.iter().for_each(|&k| label[k] = size.len() as u32);
        size.push(patch.len());
    }
    let own: Vec<bool> = label.iter().map(|&l| l != NONE).collect();
    let disc = disc(CLOSE);
    for _ in 0..4 {
        let old = label.clone();
        for &k in rest.iter().filter(|&&k| old[k] == NONE) {
            let near = disc.iter().filter_map(|d| map.at(k, *d)).map(|m| old[m]).filter(|&l| l != NONE);
            if let Some(l) = near.max_by_key(|&l| (size[l as usize], l)) {
                label[k] = l;
            }
        }
    }
    (label, own, size.len())
}

#[derive(Clone, Copy)]
struct Texel {
    lobe: u32,
    cover: f32,
    /// Vorsprung vor dem zweitstärksten Lappen, 0 auf der Grenze.
    lead: f32,
}

/// Lappen je Texel nach Anteil in einem glatten Fenster: runde Grenzen statt Treppen.
fn assign(n: usize, label: &[u32]) -> Vec<Texel> {
    let map = TexelMap { n };
    let res = RES_PER_CELL * n;
    par_map(res * res, |t| {
        let (k, off) = map.cell(t);
        let empty = Texel { lobe: NONE, cover: 0.0, lead: 0.0 };
        if map.around(k).chain([k]).all(|m| label[m] == NONE) {
            return empty;
        }
        let (mut share, mut all): (Vec<(u32, f32)>, f32) = (Vec::new(), 0.0);
        for b in -3..=3 {
            for a in -3..=3 {
                let d = [a as f32 - off[0], b as f32 - off[1]];
                let w = (1.0 - (d[0] * d[0] + d[1] * d[1]) / (3.2 * 3.2)).max(0.0).powi(2);
                all += w;
                if let Some(l) = map.at(k, [a, b]).map(|m| label[m]).filter(|&l| l != NONE) {
                    match share.iter_mut().find(|s| s.0 == l) {
                        Some(s) => s.1 += w,
                        None => share.push((l, w)),
                    }
                }
            }
        }
        share.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let Some(&(lobe, most)) = share.first() else { return empty };
        let total = share.iter().map(|s| s.1).sum::<f32>() / all;
        let second = share.get(1).map_or(0.0, |s| s.1);
        Texel { lobe, cover: smoothstep(0.25, 0.75, total), lead: (most - second) / all }
    })
}

/// Alter und Steigung (Jahre je Zelle) am Texel.
#[derive(Clone, Copy)]
struct Plane {
    age: f32,
    slope: [f32; 2],
}

/// Gewichtete Ausgleichsebene durch die Zellen desselben Lappens; mit `along`
/// (dem ersten Durchgang) längs der Alterslinie weiter als quer.
fn smooth(
    n: usize,
    label: &[u32],
    value: &[f32],
    texels: &[Texel],
    range: &[[f32; 2]],
    along: Option<&[Plane]>,
) -> Vec<Plane> {
    let map = TexelMap { n };
    let empty = Plane { age: 0.0, slope: [0.0; 2] };
    let r = if along.is_some() { ALONG } else { ROUND } as i32;
    par_map(texels.len(), |t| {
        let own = texels[t].lobe;
        if own == NONE {
            return empty;
        }
        let (k, off) = map.cell(t);
        let [ax, az, cx, cz] = match along.map(|p| p[t].slope) {
            Some(s) if s[0].hypot(s[1]) > MIN_PACE => {
                let len = s[0].hypot(s[1]);
                let d = [s[0] / len, s[1] / len];
                [d[0] / ACROSS, d[1] / ACROSS, -d[1] / ALONG, d[0] / ALONG]
            }
            _ => [1.0 / ROUND, 0.0, 0.0, 1.0 / ROUND],
        };
        let limits = range[own as usize];
        let base = limits[0];
        let (mut s, mut sx, mut sz, mut sy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (mut xx, mut xz, mut zz, mut xy, mut zy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for b in -r..=r {
            for a in -r..=r {
                let (x, z) = (a as f32 - off[0], b as f32 - off[1]);
                let (p, q) = (ax * x + az * z, cx * x + cz * z);
                let w = 1.0 - p * p - q * q;
                if w <= 0.0 {
                    continue;
                }
                let Some(m) = map.at(k, [a, b]).filter(|&m| label[m] == own && !value[m].is_nan()) else { continue };
                let (g, x, z, y) = ((w * w) as f64, x as f64, z as f64, (value[m] - base) as f64);
                (s, sx, sz, sy) = (s + g, sx + g * x, sz + g * z, sy + g * y);
                (xx, xz, zz) = (xx + g * x * x, xz + g * x * z, zz + g * z * z);
                (xy, zy) = (xy + g * x * y, zy + g * z * y);
            }
        }
        if s < 1e-3 {
            // Aufgefüllte Lücke ohne eigene Zelle in Reichweite.
            return Plane { age: along.map_or(0.5 * (limits[0] + limits[1]), |p| p[t].age), slope: [0.0; 2] };
        }
        let (mx, mz, my) = (sx / s, sz / s, sy / s);
        // Der Zusatz hält schmale Reste ohne Steigung quer dazu.
        let (cxx, cxz, czz) = (xx / s - mx * mx + 0.05, xz / s - mx * mz, zz / s - mz * mz + 0.05);
        let (cxy, czy) = (xy / s - mx * my, zy / s - mz * my);
        let det = cxx * czz - cxz * cxz;
        let slope = [(cxy * czz - czy * cxz) / det, (czy * cxx - cxy * cxz) / det];
        let age = base + (my - slope[0] * mx - slope[1] * mz) as f32;
        Plane { age: age.clamp(limits[0], limits[1]), slope: slope.map(|v| v as f32) }
    })
}

/// Uferlinien eines Lappens über seinem Alter.
struct Walls {
    /// Alter statt Jahr, aufsteigend.
    at: Vec<Shore>,
    /// Stützpunkte Alter → Weg des Ufers seit der jüngsten Bank (Kanalbreiten).
    path: Vec<[f32; 2]>,
    /// Wegmarken der Linien.
    marks: Vec<f32>,
    travel: f32,
}

/// Mittlerer Abstand zweier Uferwälle (Kanalbreiten, Strick et al. 2018).
pub const SPACING: f32 = 0.5;
/// Der jüngste Wall steht gleich hinter dem letzten Ufer.
const FIRST: f32 = 0.12;
/// Schrittweite auf dem Weg (Kanalbreiten).
const STEP: f32 = 0.02;

/// Setzt die Wälle auf den Weg, den der Bogen zurückgelegt hat. Zwischen zwei
/// Altern ist das die Fläche dazwischen durch die Länge der Linie, also der
/// Kehrwert des mittleren Gradienten auf ihr. Ein Wall steht bevorzugt, wo das
/// Ufer lange verharrte (viele Jahre auf wenig Weg): das weiß die Sim.
fn walls(plane: &[Plane], members: &[usize], texels: &[Texel], width: f32, seed: u32) -> Walls {
    let mut t: Vec<[f32; 2]> = members
        .iter()
        .filter(|&&k| texels[k].cover > 0.5)
        .map(|&k| [plane[k].age, plane[k].slope[0].hypot(plane[k].slope[1])])
        .collect();
    t.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let mut out = Walls { at: Vec::new(), path: vec![[0.0, 0.0]], marks: Vec::new(), travel: 0.0 };
    let Some(first) = t.first() else { return out };
    out.path[0][0] = first[0];
    let bins = (t.len() / 60).clamp(3, 64).min(t.len());
    for b in 0..bins {
        let part = &t[b * t.len() / bins..(b + 1) * t.len() / bins];
        let years = part[part.len() - 1][0].max(t[((b + 1) * t.len() / bins).min(t.len() - 1)][0]) - part[0][0];
        let mut pace: Vec<f32> = part.iter().map(|p| p[1]).collect();
        pace.sort_by(f32::total_cmp);
        // Unteres Drittel: der Abstand gilt am Scheitel, zu den Enden laufen die
        // Linien zusammen.
        let pace = pace[pace.len() * 35 / 100];
        let area = part.len() as f32 / (RES_PER_CELL * RES_PER_CELL) as f32;
        let step = if pace < MIN_PACE { 0.0 } else { (years / pace).min(area / (0.7 * width)) };
        let [age, way] = out.path[out.path.len() - 1];
        out.path.push([age + years.max(1e-3), way + step / width]);
    }
    out.travel = out.path[out.path.len() - 1][1];
    if out.travel < 0.4 {
        return out;
    }
    // Jahre je Kanalbreite entlang des Wegs, über 0,14 Breiten gemittelt.
    let count = (out.travel / STEP) as usize + 1;
    let raw: Vec<f32> = (0..count).map(|k| age_at(&out.path, k as f32 * STEP)).collect();
    let stay: Vec<f32> = (0..count)
        .map(|k| {
            let (a, b) = (k.saturating_sub(4), (k + 4).min(count - 1));
            ((raw[b] - raw[a]) / ((b - a).max(1) as f32 * STEP)).max(1.0).ln()
        })
        .collect();
    let mean = stay.iter().sum::<f32>() / count as f32;
    let hub = |s: f32| (0.35 * (stay[((s / STEP) as usize).min(count - 1)] - mean)).exp().clamp(0.75, 1.3);
    let mut at = FIRST;
    out.marks.push(at);
    loop {
        let (lo, hi) = (at + 0.68 * SPACING, at + 1.45 * SPACING);
        if hi > out.travel {
            break;
        }
        let near = &stay[(lo / STEP) as usize..=((hi / STEP) as usize).min(count - 1)];
        let level = near.iter().sum::<f32>() / near.len() as f32;
        let want = SPACING * (0.85 + 0.4 * chance(seed, out.marks.len() as u32));
        let score = |k: usize| {
            let off = (lo - at + k as f32 * STEP - want) / (0.35 * SPACING);
            near[k] - level - 0.8 * off * off
        };
        let best = (0..near.len()).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0);
        at = lo + best as f32 * STEP;
        out.marks.push(at);
    }
    out.at = out.marks.iter().map(|&s| Shore { year: age_at(&out.path, s), hub: hub(s) }).collect();
    // Das letzte Ufer vor dem Verlassen trägt die Form des früheren Laufs.
    out.at[0].hub = 1.4;
    out
}

/// Umkehrung von Alter → Weg.
fn age_at(path: &[[f32; 2]], way: f32) -> f32 {
    let k = path.partition_point(|p| p[1] < way).clamp(1, path.len() - 1);
    let (a, b) = (path[k - 1], path[k]);
    a[0] + (b[0] - a[0]) * ((way - a[1]) / (b[1] - a[1]).max(1e-6)).clamp(0.0, 1.0)
}

impl Walls {
    fn phase(&self, age: f32) -> f32 {
        if self.marks.is_empty() {
            return 0.0;
        }
        let k = self.path.partition_point(|p| p[0] < age).clamp(1, self.path.len() - 1);
        let (a, b) = (self.path[k - 1], self.path[k]);
        let way = a[1] + (b[1] - a[1]) * ((age - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
        let last = self.marks.len() - 1;
        let k = self.marks.partition_point(|m| *m <= way);
        match k {
            0 => (way - self.marks[0]) / SPACING,
            _ if k > last => last as f32 + (way - self.marks[last]) / SPACING,
            _ => (k - 1) as f32 + (way - self.marks[k - 1]) / (self.marks[k] - self.marks[k - 1]),
        }
    }
}

impl Walls {
    /// Wo die rohen Alter weiter um die geglättete Linie streuen als die Wälle
    /// auseinanderstehen, ist die Lage des Ufers nicht bekannt: der Wall verflacht.
    fn doubt(
        &mut self,
        members: &[usize],
        phase: &[f32],
        plane: &[Plane],
        raw: impl Fn(usize) -> f32,
        width: f32,
    ) {
        let mut off = vec![Vec::new(); self.at.len()];
        for (&k, p) in members.iter().zip(phase) {
            let slope = plane[k].slope[0].hypot(plane[k].slope[1]);
            if let Some(v) = off.get_mut(p.round().max(0.0) as usize).filter(|_| !raw(k).is_nan()) {
                v.push((raw(k) - plane[k].age).abs() / slope.max(MIN_PACE));
            }
        }
        for (s, off) in self.at.iter_mut().zip(off) {
            let off = median(off).map_or(1.0, |m| m / (SPACING * width));
            s.hub *= 1.0 - smoothstep(DOUBT[0], DOUBT[1], off);
        }
    }
}

/// 0…1, nur aus Lappen und Nummer.
fn chance(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((h ^ (h >> 13)) & 0xFFFF) as f32 / 65535.0
}

/// Phase nach einem Wall, bei der das Profil die Mitte zwischen Kamm und Senke
/// kreuzt: auf dem Weg zur älteren Senke und zurück zum nächsten Wall.
const LEVEL: [f32; 2] = [0.424 * read::SWALE_AT, 1.0 - 0.424 * (1.0 - read::SWALE_AT)];

/// Wo eine Alterslinie im Lappen im Kreis liefe (ältester Kern, spät
/// nachgefüllter Fleck), endet die Folge der Wälle auf einer ebenen Fläche.
fn open_rings(res: usize, members: &[usize], phase: &mut [f32]) -> usize {
    let index: std::collections::HashMap<usize, usize> = members.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    let near: Vec<[Option<usize>; 4]> = members
        .iter()
        .map(|&k| [k.wrapping_sub(1), k + 1, k.wrapping_sub(res), k + res].map(|m| index.get(&m).copied()))
        .collect();
    let rim: Vec<bool> = near.iter().map(|n| n.iter().any(Option::is_none)).collect();
    let bounds = phase.iter().fold([f32::MAX, f32::MIN], |b, &p| [b[0].min(p), b[1].max(p)]);
    let mut count = 0;
    for older in [true, false] {
        // `beyond`: jenseits des Kamms k, vom Rand des Lappens gesehen.
        let beyond = |p: f32, k: f32| if older { p > k } else { p < k };
        let mut levels: Vec<f32> = (bounds[0].floor() as i32..=bounds[1].ceil() as i32).map(|k| k as f32).collect();
        if !older {
            levels.reverse();
        }
        for k in levels {
            let foot = if older { k - 1.0 + LEVEL[0] } else { k + LEVEL[1] };
            let all = |f: &dyn Fn(usize) -> bool| {
                patches(members.len(), f, |i| near[i].iter().flatten().copied().filter(|&m| f(m)).collect())
            };
            let inside = |i: usize| beyond(phase[i], k);
            let mut closed = vec![false; members.len()];
            let mut found = false;
            for patch in all(&inside) {
                let edge = patch.iter().filter(|&&i| near[i].iter().any(|m| m.is_none_or(|m| !inside(m)))).count();
                let ends = patch.iter().filter(|&&i| rim[i]).count();
                if (ends as f32) < OPEN_ENDS * edge as f32 {
                    found = true;
                    count += usize::from(patch.len() >= RING);
                    patch.iter().for_each(|&i| closed[i] = true);
                }
            }
            if !found {
                continue;
            }
            // Samt dem Hang vor dem Kamm, soweit er zu ihm gehört.
            let flat: Vec<usize> = all(&|i| closed[i] || (beyond(phase[i], foot) && !inside(i)))
                .into_iter()
                .filter(|p| p.iter().any(|&i| closed[i]))
                .flatten()
                .collect();
            flat.iter().for_each(|&i| phase[i] = if older { phase[i].min(foot) } else { phase[i].max(foot) });
        }
    }
    count
}

/// Fünf Runden Binomialglättung im Lappen: nimmt den Kappungen die Knicke.
fn soften(res: usize, members: &[usize], phase: &mut [f32]) {
    let index: std::collections::HashMap<usize, usize> = members.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    for _ in 0..5 {
        let old = phase.to_vec();
        for (i, &k) in members.iter().enumerate() {
            // Paarweise gegenüber: ein fehlender Nachbar am Rand verzieht nichts.
            let pairs = [[k.wrapping_sub(1), k + 1], [k.wrapping_sub(res), k + res]];
            let (mut sum, mut weight) = (2.0 * old[i], 2.0);
            for pair in pairs {
                if let [Some(a), Some(b)] = pair.map(|m| index.get(&m)) {
                    (sum, weight) = (sum + old[*a] + old[*b], weight + 2.0);
                }
            }
            phase[i] = sum / weight;
        }
    }
}

/// Vorzeichenbehafteter Abstand zur nächsten Grenze zwischen zwei Lappen. Der Rand
/// gegen Fluss, Altarm oder Talhang ist keine: dort ist unbekannt, wie alt die
/// andere Seite ist.
fn borders(res: usize, texel: f32, texels: &[Texel], year: &[f32]) -> Vec<f32> {
    let map = TexelMap { n: res };
    // Saaten je Seite: [jünger, älter].
    let mut seeds = [Vec::new(), Vec::new()];
    for k in (0..res * res).filter(|&k| texels[k].lobe != NONE) {
        let (mut inverse, mut jump) = (0.0f32, 0.0f32);
        for axis in [[[-1, 0], [1, 0]], [[0, -1], [0, 1]]] {
            let mut near = f32::INFINITY;
            for m in axis.into_iter().filter_map(|d| map.at(k, d)) {
                if texels[m].lobe == NONE || texels[m].lobe == texels[k].lobe {
                    continue;
                }
                let (a, b) = (texels[k].lead, texels[m].lead);
                near = near.min((a / (a + b).max(1e-6)).clamp(0.02, 0.98));
                let d = year[m] - year[k];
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
    // über die Grenze und nimmt ihr Vorzeichen mit.
    let reach = 1.0 / texel;
    let side = |own: usize| {
        let mut wall = vec![false; res * res];
        seeds[1 - own].iter().for_each(|s| wall[s.0] = true);
        march(res, &seeds[own], |k| if wall[k] { f32::INFINITY } else { 1.0 }, reach).0
    };
    let (young, old) = (side(0), side(1));
    let mut out: Vec<f32> =
        young.iter().zip(&old).map(|(&y, &o)| if y < o { -y.min(reach) } else { o.min(reach) }).collect();
    // Die Grenze längs glätten. Nachbarn, die um mehr als zwei Texel abweichen,
    // liegen an einer anderen.
    for _ in 0..6 {
        let old = out;
        out = par_map(res * res, |k| {
            if old[k].abs() > 5.0 {
                return old[k];
            }
            let near = map.around(k).filter(|&m| (old[m] - old[k]).abs() < 2.0);
            let (sum, weight) = near.fold((2.0 * old[k], 2.0), |(s, w), m| (s + old[m], w + 1.0));
            sum / weight
        });
    }
    out.iter().map(|d| d * texel).collect()
}

/// Versätze im Kreis mit Radius `r`.
fn disc(r: f32) -> Vec<[i32; 2]> {
    let e = r as i32;
    let square = (-e..=e).flat_map(|b| (-e..=e).map(move |a| [a, b]));
    square.filter(|d| ((d[0] * d[0] + d[1] * d[1]) as f32) <= r * r).collect()
}
