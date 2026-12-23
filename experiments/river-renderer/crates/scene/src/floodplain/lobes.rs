//! Bankeinheiten („Lappen") aus `sim_barAge` und ihre früheren Uferlinien.
//!
//! Ein Lappen ist, was EIN Bogen in einem Zug aufgeschüttet hat: das Alter geht
//! stetig durch, an seinen Grenzen springt es. Das Alter der Sim irrt je Zelle um
//! etwa eine Zelle Uferlage (Knoten stempeln entlang ihrer Normalen, Zellen
//! werden später nachgefüllt); Alterslinien im Abstand einer halben Kanalbreite
//! (3 Zellen) zeigten deshalb vor allem diesen Fehler. Darum gleicht `fit` über den
//! ganzen Lappen aus, längs der Linie viel weiter als quer.

use std::thread::JoinHandle;

use super::shores::{Shore, Table, Walls, walls};
use super::{RES_PER_CELL, TexelMap, median, par_map, patches, read};
use crate::channel::march::march;
use crate::channel::{lerp, noise, smoothstep};

pub const NONE: u32 = u32::MAX;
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
/// Weiter als so viele Texel wird nichts fortgesetzt: gelesen wird bis zum Rand der Deckung,
/// Weiter als so viele Texel wird nichts fortgesetzt. Auch neben den Bänken wird das gelesen: im
/// Bett eines Altarms und an seinem Ufer.
const EXTEND: f32 = 48.0;
/// Unter so vielen Jahren je Zelle ist keine Wanderung bekannt (fester Lauf,
/// Narbe): dort entsteht kein Ufer.
pub const MIN_PACE: f32 = 2.0;
/// Streuung der rohen Alter um eine Uferlinie (Kanalbreiten, Median), ab der sie
/// verblasst und verschwindet.
const DOUBT: [f32; 2] = [0.15, 0.3];
/// Kein Ufer liegt auf den Zentimeter fest: so weit (Kanalbreiten, weniger als der
/// Lagefehler der Sim) schwankt der Weg entlang der Linie, damit Nachbarn einander
/// näher kommen und wieder auseinanderlaufen.
const DRIFT: f32 = 0.15;
/// Über so viele Jahre ändert sich das Muster dieser Schwankung.
const DRIFT_YEARS: f32 = 800.0;
/// Länge (`PATCH`), über die ein Wall anschwillt und ausläuft.
const RUN: f32 = 1.8;
/// Maß für Muster am Ort (Zellen), rund eine Kanalbreite. Fest statt gemessen: sonst
/// verschöbe jede Änderung der Breite das Muster der ganzen Welt.
const PATCH: f32 = 6.0;
/// Ein Kamm, dessen Linie höchstens zu diesem Anteil am Rand des Lappens endet,
/// liefe im Kreis.
const OPEN_ENDS: f32 = 0.25;
/// Kleinere Lücken (Texel, vier Quadratbreiten) sind Löcher, keine Betten.
const HOLE: usize = 650;
/// Kürzeste Schnittkante (Texel, 0,8 Kanalbreiten).
const MIN_EDGE: usize = 10;
/// Kleinere (Texel) zählen in der Statistik nicht als Ring.
const RING: usize = 40;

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
    /// Mittleres Alter seiner Fläche (Median) und dessen Lage auf der Altersskala.
    pub age: f32,
    pub age01: f32,
    /// Uferlinien von jung nach alt.
    pub shores: Vec<Shore>,
    /// Streuung von Abstand und Höhe (ln), die allein aus dem Tempo der Sim folgt.
    pub known: [f32; 2],
}

/// Felder auf dem doppelten Sim-Raster.
pub struct Lobes {
    /// Ablagerungsjahr; neben den Bänken das des nächsten Bank-Texels.
    pub year: Vec<f32>,
    /// Weg des Ufers im Lappen als Schritt in `table`, wächst zur älteren Seite.
    pub way: Vec<f32>,
    /// Höhe des nächsten Walls gegenüber seinem Mittel: er schwillt an und läuft aus.
    pub run: Vec<f32>,
    /// Quer zur Alterslinie, zur älteren Seite (Einheit; 0 ohne Richtung).
    pub across: Vec<[f32; 2]>,
    /// `Lobe::age01` des Lappens.
    pub set: Vec<f32>,
    /// Deckung 0…1.
    pub cover: Vec<f32>,
    /// Nummer des Lappens, `NONE` neben jeder Bank.
    pub unit: Vec<u32>,
    pub list: Vec<Lobe>,
    pub table: Table,
    /// Bankzellen der Sim ohne Lappen (Flecken) und aufgefüllte Lücken.
    pub dropped: usize,
    pub closed: usize,
    /// Entfernte Kämme, die im Kreis liefen.
    pub rings: usize,
}

/// Schnittkanten auf demselben Raster.
pub struct Edges {
    /// Abstand zur nächsten (Welt), + ältere Seite, ±1 gekappt.
    pub disc: Vec<f32>,
    /// Ihre Stärke 0…1.
    pub cut: Vec<f32>,
}

/// Umriss der Lappen und ihr geglättetes Alter. Mehr brauchen die Altarme und damit das
/// Gerinne nicht; `lobes`, der längere Rest, läuft daneben.
pub struct Outline {
    n: usize,
    cell: f32,
    now: f32,
    texels: Vec<Texel>,
    plane: Vec<Plane>,
    /// Alter je Zelle, `NAN`, wo sie keines beiträgt.
    value: Vec<f32>,
    /// Je Lappen jüngstes und ältestes Alter; Summe der Orte und Zahl seiner Zellen.
    range: Vec<[f32; 2]>,
    middle: Vec<[f32; 3]>,
    dropped: usize,
    closed: usize,
}

/// Schon unterwegs, lang und auf je einem Kern.
pub struct Ahead {
    /// Zu jedem Texel das nächste in einem Lappen.
    pub origin: JoinHandle<Vec<u32>>,
    /// Texel in kleinen Löchern mitten in der Bank.
    pub hole: JoinHandle<Vec<bool>>,
}

impl Ahead {
    fn start(res: usize, texels: &[Texel]) -> Ahead {
        let bank = |t: &Texel| t.lobe != NONE;
        let seeds: Vec<_> = (0..res * res).filter(|&k| bank(&texels[k])).map(|k| (k, 0.0)).collect();
        let origin = std::thread::spawn(move || {
            crate::step_back();
            march(res, &seeds, |_| 1.0, EXTEND).1
        });
        let inside: Vec<bool> = texels.iter().map(|t| bank(t) && t.cover >= 0.5).collect();
        let hole = std::thread::spawn(move || {
            crate::step_back();
            small_gaps(TexelMap { n: res }, |k| inside[k], HOLE)
        });
        Ahead { origin, hole }
    }
}

/// `wet`: Zellen im heutigen Gerinne. `whole`: `lobes` und `borders` kommen danach.
pub fn outline(n: usize, cell: f32, now: f32, age: &[f32], wet: &[bool], whole: bool) -> (Outline, Option<Ahead>) {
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
    let ahead = whole.then(|| Ahead::start(RES_PER_CELL * n, &texels));
    let mut range = vec![[f32::MAX, f32::MIN]; count];
    let mut middle = vec![[0.0f32; 3]; count];
    for k in (0..n * n).filter(|&k| !value[k].is_nan()) {
        let (r, m) = (&mut range[label[k] as usize], &mut middle[label[k] as usize]);
        *r = [r[0].min(age[k]), r[1].max(age[k])];
        *m = [m[0] + (k % n) as f32, m[1] + (k / n) as f32, m[2] + 1.0];
    }
    let rough = smooth(n, &label, &value, &texels, &range, None);
    let plane = smooth(n, &label, &value, &texels, &range, Some(&rough));
    let plane = smooth(n, &label, &value, &texels, &range, Some(&plane));
    let used = (0..n * n).filter(|&k| age[k] >= 0.0 && label[k] != NONE).count();
    let dropped = age.iter().filter(|a| **a >= 0.0).count() - used;
    let closed = (0..n * n).filter(|&k| age[k] < 0.0 && label[k] != NONE).count();
    (Outline { n, cell, now, texels, plane, value, range, middle, dropped, closed }, ahead)
}

impl Outline {
    /// Alter der Bank an Texel `t`, `None` ohne Bank.
    pub fn age_at(&self, t: usize) -> Option<f32> {
        // Über das Jahr gerechnet wie `Lobes::year`.
        (self.texels[t].cover > 0.5).then(|| self.now - (self.now - self.plane[t].age))
    }
}

/// `origin`: `Ahead`. `width_at`: Kanalbreite (Zellen) nahe einem Ort.
pub fn lobes(outline: &Outline, origin: JoinHandle<Vec<u32>>, width_at: impl Fn([f32; 2]) -> f32 + Sync) -> Lobes {
    let Outline { texels, plane, value, range, middle, .. } = outline;
    let (n, now) = (outline.n, outline.now);
    let (res, count) = (RES_PER_CELL * n, range.len());
    let mut list: Vec<Lobe> = Vec::with_capacity(count);
    let map = TexelMap { n };
    let mut members = vec![Vec::new(); count];
    for (k, t) in texels.iter().enumerate().filter(|(_, t)| t.lobe != NONE) {
        members[t.lobe as usize].push(k);
    }
    let per_cell = (RES_PER_CELL * RES_PER_CELL) as f32;
    let sets = par_map(count, |l| {
        let m = middle[l].map(|v| v / middle[l][2].max(1.0));
        let width = width_at([m[0], m[1]]);
        let covered = || members[l].iter().filter(|&&k| texels[k].cover > 0.5);
        let samples = covered().map(|&k| [plane[k].age, plane[k].slope[0].hypot(plane[k].slope[1])]).collect();
        let mut walls = walls(samples, per_cell, width, now);
        let mut own = vec![[0.0f32, 1.0]; members[l].len()];
        let mut rings = 0;
        if !walls.at.is_empty() {
            let at = |k: usize| [k % res, k / res].map(|c| c as f32 / (RES_PER_CELL as f32 * PATCH));
            let mut way: Vec<f32> = members[l].iter().map(|&k| walls.way_at(plane[k].age)).collect();
            doubt(&mut walls, &members[l], &way, plane, |t| value[map.cell(t).0], width);
            for (w, &k) in way.iter_mut().zip(&members[l]) {
                let ([x, z], layer) = (at(k), (now - plane[k].age) / DRIFT_YEARS);
                let level = |d: i32| noise(x / 2.5, z / 2.5, (layer.floor() as i32 + d) as u32);
                *w += DRIFT * lerp(level(0), level(1), smoothstep(0.0, 1.0, layer - layer.floor()));
            }
            let index = Index::new(res, &members[l]);
            rings = open_rings(&index, &members[l], &walls, &mut way);
            soften(&index, &members[l], &mut way);
            for ((o, w), &k) in own.iter_mut().zip(way).zip(&members[l]) {
                let [x, z] = at(k);
                *o = [w, walls.between(w).into_iter().map(|(i, p)| p * run(&walls.at[i], x, z)).sum()];
            }
        }
        let age = median(covered().map(|&k| plane[k].age).collect()).unwrap_or(0.0);
        (width, walls, own, rings, age)
    });
    let oldest = range.iter().map(|r| now - r[1]).fold(now, f32::min);
    let (mut way, mut run_at) = (vec![0.0f32; res * res], vec![0.0f32; res * res]);
    let mut set = vec![0.0f32; res * res];
    let mut rings = 0;
    let mut all = Vec::with_capacity(count);
    let mut paths = Vec::with_capacity(count);
    for (l, (width, walls, own, found, age)) in sets.into_iter().enumerate() {
        rings += found;
        list.push(Lobe {
            cells: middle[l][2] as usize,
            width,
            years: [now - range[l][0], now - range[l][1]],
            travel: walls.travel,
            age,
            age01: read::age01(age),
            shores: walls.at.iter().map(|s| Shore { year: now - s.year, ..*s }).collect(),
            known: walls.known,
        });
        all.push(walls);
        paths.push(own);
    }
    let table = Table::new(&all, oldest, now);
    for (l, own) in paths.into_iter().enumerate() {
        for (&k, [w, r]) in members[l].iter().zip(own) {
            (way[k], run_at[k], set[k]) = (table.coordinate(l, w), r, list[l].age01);
        }
    }

    let mut across: Vec<[f32; 2]> = plane
        .iter()
        .map(|p| {
            // Das meiste ist keine Bank.
            let len = if p.slope == [0.0; 2] { 0.0 } else { p.slope[0].hypot(p.slope[1]) };
            if len < MIN_PACE { [0.0; 2] } else { p.slope.map(|s| s / len) }
        })
        .collect();
    let mut year: Vec<f32> = plane.iter().map(|p| now - p.age).collect();
    // Neben den Bänken das nächste Bank-Texel fortsetzen: bilineares Lesen am
    // Rand trifft damit auf keine erfundenen Werte.
    let origin = origin.join().expect("Bänke");
    for k in 0..res * res {
        match origin[k] {
            u32::MAX => year[k] = oldest,
            o if o as usize != k => {
                let o = o as usize;
                (year[k], way[k], run_at[k], set[k]) = (year[o], way[o], run_at[o], set[o]);
                across[k] = across[o];
            }
            _ => {}
        }
    }
    Lobes {
        year,
        way,
        run: run_at,
        across,
        set,
        cover: texels.iter().map(|t| t.cover).collect(),
        unit: texels.iter().map(|t| if t.cover >= 0.5 { t.lobe } else { NONE }).collect(),
        list,
        table,
        dropped: outline.dropped,
        closed: outline.closed,
        rings,
    }
}

/// Bankzellen ohne Flecken und die Fläche samt den Lücken dazwischen.
fn close(n: usize, age: &[f32], wet: &[bool]) -> (Vec<bool>, Vec<bool>) {
    let map = TexelMap { n };
    let disc = disc(CLOSE);
    let mut bank: Vec<bool> = age.iter().map(|&a| a >= 0.0).collect();
    let grow =
        |on: &[bool]| -> Vec<bool> { par_map(n * n, |k| disc.iter().any(|d| map.at(k, *d).is_some_and(|m| on[m]))) };
    let wide = grow(&bank);
    for patch in patches(n * n, |k| wide[k], |k, out| out.extend(map.around(k))) {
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
    let linked =
        |k: usize, out: &mut Vec<usize>| out.extend(map.around(k).filter(|&m| (calm[m] - calm[k]).abs() < JUMP));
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
        // Das Fenster ist eine schräge Ellipse: je Zeile nur die Spalten, die sie schneidet.
        let (xx0, xz0, zz0) = (ax * ax + cx * cx, ax * az + cx * cz, az * az + cz * cz);
        for b in -r..=r {
            let z = b as f32 - off[1];
            let inside = (xz0 * z).powi(2) - xx0 * (zz0 * z * z - 1.001);
            if inside < 0.0 {
                continue;
            }
            let (middle, half) = (off[0] - xz0 * z / xx0, inside.sqrt() / xx0);
            let columns = ((middle - half).floor() as i32).max(-r)..=((middle + half).ceil() as i32).min(r);
            for a in columns {
                let x = a as f32 - off[0];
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

/// Wo die rohen Alter weit um die geglättete Linie streuen, ist die Lage des Ufers
/// nicht bekannt: der Wall verflacht.
fn doubt(walls: &mut Walls, members: &[usize], way: &[f32], plane: &[Plane], raw: impl Fn(usize) -> f32, width: f32) {
    let mut off = vec![Vec::new(); walls.at.len()];
    for (&k, &w) in members.iter().zip(way).filter(|(k, _)| !raw(**k).is_nan()) {
        let slope = plane[k].slope[0].hypot(plane[k].slope[1]);
        let nearest = walls.between(w).into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |b| b.0);
        off[nearest].push((raw(k) - plane[k].age).abs() / (slope.max(MIN_PACE) * width));
    }
    for (s, off) in walls.at.iter_mut().zip(off) {
        s.hub *= 1.0 - smoothstep(DOUBT[0], DOUBT[1], median(off).unwrap_or(1.0));
    }
}

/// Wie hoch ein Wall an diesem Ort (`PATCH`) im Vergleich zu seinem Mittel ist: schwache
/// brechen ab und setzen neu an, starke laufen durch.
fn run(wall: &Shore, x: f32, z: f32) -> f32 {
    let seed = (wall.flood as u32).wrapping_mul(977);
    let strong = smoothstep(0.5, 1.5, wall.hub);
    let from = lerp(-0.1, -1.1, strong);
    1.15 * smoothstep(from, from + lerp(0.35, 1.1, strong), noise(x / RUN, z / RUN, seed))
}

/// Texel → Platz in der Liste eines Lappens, über das Rechteck, das er einnimmt.
struct Index {
    res: usize,
    corner: [usize; 2],
    size: [usize; 2],
    place: Vec<u32>,
}

impl Index {
    fn new(res: usize, members: &[usize]) -> Index {
        let at = |k: usize| [k % res, k / res];
        let (mut low, mut high) = ([usize::MAX; 2], [0; 2]);
        for p in members.iter().map(|&k| at(k)) {
            (low, high) = ([low[0].min(p[0]), low[1].min(p[1])], [high[0].max(p[0]), high[1].max(p[1])]);
        }
        let corner = low.map(|v| v.min(res));
        let size = [0, 1].map(|c| (high[c] + 1).saturating_sub(corner[c]));
        let mut place = vec![NONE; size[0] * size[1]];
        for (i, p) in members.iter().map(|&k| at(k)).enumerate() {
            place[(p[1] - corner[1]) * size[0] + p[0] - corner[0]] = i as u32;
        }
        Index { res, corner, size, place }
    }

    fn get(&self, k: usize) -> Option<usize> {
        let x = (k % self.res).wrapping_sub(self.corner[0]);
        let z = (k / self.res).wrapping_sub(self.corner[1]);
        let i = if x < self.size[0] && z < self.size[1] { self.place[z * self.size[0] + x] } else { NONE };
        (i != NONE).then_some(i as usize)
    }

    /// Links und rechts, darüber und darunter.
    fn around(&self, k: usize) -> [Option<usize>; 4] {
        [k.wrapping_sub(1), k + 1, k.wrapping_sub(self.res), k + self.res].map(|m| self.get(m))
    }
}

/// Wo eine Alterslinie im Lappen im Kreis liefe (ältester Kern, spät
/// nachgefüllter Fleck), endet die Folge der Wälle auf einer ebenen Fläche.
fn open_rings(index: &Index, members: &[usize], walls: &Walls, way: &mut [f32]) -> usize {
    let near: Vec<[Option<usize>; 4]> = members.iter().map(|&k| index.around(k)).collect();
    let rim: Vec<bool> = near.iter().map(|n| n.iter().any(Option::is_none)).collect();
    let mut count = 0;
    for older in [true, false] {
        // `beyond`: jenseits des Kamms, vom Rand des Lappens gesehen.
        let beyond = |w: f32, crest: f32| if older { w > crest } else { w < crest };
        let mut order: Vec<usize> = (0..walls.at.len()).collect();
        if !older {
            order.reverse();
        }
        for k in order {
            let crest = walls.at[k].way;
            let outer = if older { k.checked_sub(1) } else { Some(k + 1) };
            let foot = walls.level_beside(outer, older);
            let all = |f: &dyn Fn(usize) -> bool| {
                patches(members.len(), f, |i, out| out.extend(near[i].iter().flatten().copied().filter(|&m| f(m))))
            };
            let inside = |i: usize| beyond(way[i], crest);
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
            let flat: Vec<usize> = all(&|i| closed[i] || (beyond(way[i], foot) && !inside(i)))
                .into_iter()
                .filter(|p| p.iter().any(|&i| closed[i]))
                .flatten()
                .collect();
            flat.iter().for_each(|&i| way[i] = if older { way[i].min(foot) } else { way[i].max(foot) });
        }
    }
    count
}

/// Fünf Runden Binomialglättung im Lappen: nimmt den Kappungen die Knicke.
fn soften(index: &Index, members: &[usize], way: &mut [f32]) {
    let near: Vec<[Option<usize>; 4]> = members.iter().map(|&k| index.around(k)).collect();
    for _ in 0..5 {
        let old = way.to_vec();
        for (i, near) in near.iter().enumerate() {
            // Paarweise gegenüber: ein fehlender Nachbar am Rand verzieht nichts.
            let [left, right, up, down] = *near;
            let (mut sum, mut weight) = (2.0 * old[i], 2.0);
            for pair in [[left, right], [up, down]] {
                if let [Some(a), Some(b)] = pair {
                    (sum, weight) = (sum + old[a] + old[b], weight + 2.0);
                }
            }
            way[i] = sum / weight;
        }
    }
}

/// Schnittkanten: vorzeichenbehafteter Abstand (Welt, + ältere Seite) und Stärke 0…1.
///
/// Zwei Arten. Zwischen zwei Lappen springt das Alter: ein jüngerer Bogen hat den
/// älteren Satz angeschnitten. Und wo die Alterslinien eines Lappens schräg an seinem
/// Rand enden, hat ihn ein späteres Bett gekappt, das selbst keine Bank hinterließ.
/// Läuft der Rand dagegen längs der Linien, ist er das jüngste oder das erste Ufer,
/// keine Kante.
/// `hole`: `Ahead`.
pub fn borders(outline: &Outline, hole: JoinHandle<Vec<bool>>) -> Edges {
    let Outline { texels, plane, .. } = outline;
    let (res, texel) = (RES_PER_CELL * outline.n, outline.cell / RES_PER_CELL as f32);
    let map = TexelMap { n: res };
    let inside = |k: usize| texels[k].lobe != NONE && texels[k].cover >= 0.5;
    // Ein kleines Loch mitten in der Bank hat kein Lauf gerissen: rundum eine Kante gäbe
    // einen Krater.
    let hole = hole.join().expect("Löcher");
    let fresh = |age: f32| lerp(1.0, 0.45, read::age01(age));
    let truncated = |k: usize| {
        let at = |d: [i32; 2]| map.at(k, d).map_or(0.0, |m| texels[m].cover);
        // Verlauf des Rands über gut zwei Zellen, nicht die einzelne Zacke.
        let mut out = [0.0f32; 2];
        for b in -4..=4i32 {
            for a in -4..=4i32 {
                let c = at([a, b]);
                out = [out[0] - a as f32 * c, out[1] - b as f32 * c];
            }
        }
        let slope = plane[k].slope;
        let (a, b) = (out[0].hypot(out[1]), slope[0].hypot(slope[1]));
        if a < 1.0 || b < MIN_PACE {
            return 0.0;
        }
        let along = ((out[0] * slope[0] + out[1] * slope[1]) / (a * b)).abs();
        0.85 * (1.0 - smoothstep(0.7, 0.92, along)) * fresh(plane[k].age)
    };
    // Saaten je Seite: [jünger, älter]; dazu die Stärke.
    let mut seeds = [Vec::new(), Vec::new()];
    let mut force = vec![0.0f32; res * res];
    let found = par_map(res * res, |k| {
        if texels[k].cover <= 0.02 {
            return None;
        }
        let (mut inverse, mut jump, mut strength) = (0.0f32, 0.0f32, 0.0f32);
        for axis in [[[-1, 0], [1, 0]], [[0, -1], [0, 1]]] {
            let mut near = f32::INFINITY;
            for m in axis.into_iter().filter_map(|d| map.at(k, d)) {
                let two = texels[m].lobe != NONE && texels[k].lobe != NONE && texels[m].lobe != texels[k].lobe;
                if two && texels[k].cover >= 0.5 {
                    let (a, b) = (texels[k].lead, texels[m].lead);
                    near = near.min((a / (a + b).max(1e-6)).clamp(0.02, 0.98));
                    let (p, q) = ((plane[k].age + SOFT).ln(), (plane[m].age + SOFT).ln());
                    if (p - q).abs() > jump.abs() {
                        jump = p - q;
                    }
                    let young = plane[k].age.min(plane[m].age);
                    strength = strength.max(smoothstep(0.1, 0.5, (p - q).abs()) * fresh(young));
                } else if !two && inside(k) != inside(m) {
                    let (bank, gap) = if inside(k) { (k, m) } else { (m, k) };
                    let edge = if hole[gap] { 0.0 } else { truncated(bank) };
                    if edge > 0.05 {
                        let (a, b) = ((texels[k].cover - 0.5).abs(), (texels[m].cover - 0.5).abs());
                        near = near.min((a / (a + b).max(1e-6)).clamp(0.02, 0.98));
                        jump = if inside(k) { f32::MAX } else { f32::MIN };
                        strength = strength.max(edge);
                    }
                }
            }
            inverse += 1.0 / (near * near);
        }
        (inverse > 0.0).then(|| (usize::from(jump > 0.0), inverse.sqrt().recip(), strength))
    });
    for (k, (side, distance, strength)) in found.into_iter().enumerate().filter_map(|(k, f)| Some((k, f?))) {
        seeds[side].push((k, distance));
        force[k] = strength;
    }
    // Kurze Stücke sind Zacken des Rands. Die Stärke gleitet längs der Kante.
    for seeds in &mut seeds {
        let mut on = vec![false; res * res];
        seeds.iter().for_each(|s: &(usize, f32)| on[s.0] = true);
        for line in patches(res * res, |k| on[k], |k, out| out.extend(map.around(k).filter(|&m| on[m]))) {
            if line.len() < MIN_EDGE {
                line.into_iter().for_each(|k| on[k] = false);
            }
        }
        seeds.retain(|s| on[s.0]);
        for _ in 0..8 {
            let mean = |&(k, _): &(usize, f32)| {
                let near = map.around(k).filter(|&m| on[m]);
                let (sum, count) = near.fold((force[k], 1.0), |(s, c), m| (s + force[m], c + 1.0));
                sum / count
            };
            let next: Vec<f32> = seeds.iter().map(mean).collect();
            seeds.iter().zip(next).for_each(|(s, v)| force[s.0] = v);
        }
    }
    // Jede Seite für sich, die Saaten der anderen sperren: sonst läuft eine Front
    // über die Grenze und nimmt ihr Vorzeichen mit.
    let reach = 1.0 / texel;
    let side = |own: usize| {
        let mut wall = vec![false; res * res];
        seeds[1 - own].iter().for_each(|s| wall[s.0] = true);
        march(res, &seeds[own], |k| if wall[k] { f32::INFINITY } else { 1.0 }, reach)
    };
    let ((young, from), (old, back)) = std::thread::scope(|scope| {
        let old = scope.spawn(|| side(1));
        (side(0), old.join().expect("Kanten"))
    });
    let mut out: Vec<f32> =
        young.iter().zip(&old).map(|(&y, &o)| if y < o { -y.min(reach) } else { o.min(reach) }).collect();
    let mut cut: Vec<f32> = (0..res * res)
        .map(|k| match if young[k] < old[k] { from[k] } else { back[k] } {
            u32::MAX => 0.0,
            o => force[o as usize],
        })
        .collect();
    // Die Kante längs glätten. Nachbarn, die um mehr als zwei Texel abweichen,
    // liegen an einer anderen. Weiter als sieben ändert sich nichts mehr.
    let close: Vec<usize> = (0..res * res).filter(|&k| out[k].abs() <= 7.0).collect();
    for _ in 0..6 {
        let next = par_map(close.len(), |i| {
            let k = close[i];
            if out[k].abs() > 7.0 {
                return (out[k], cut[k]);
            }
            let near = map.around(k).filter(|&m| (out[m] - out[k]).abs() < 2.0);
            let (d, c, w) =
                near.fold((2.0 * out[k], 2.0 * cut[k], 2.0), |(d, c, w), m| (d + out[m], c + cut[m], w + 1.0));
            (d / w, c / w)
        });
        close.iter().zip(next).for_each(|(&k, v)| (out[k], cut[k]) = v);
    }
    // Hinter dem Ende einer Kante springt das Vorzeichen, ohne dass der Abstand gegen 0
    // ginge: zu solchen Rissen hin läuft sie aus, sonst stünde dort eine Treppe.
    let torn = |k: usize| {
        let far = |m: usize| (1.5..8.0).contains(&out[m].abs());
        cut[k] > 0.02 && far(k) && map.around(k).any(|m| far(m) && out[m] * out[k] < 0.0)
    };
    let tears: Vec<_> = (0..res * res).filter(|&k| torn(k)).map(|k| (k, 0.0)).collect();
    let (away, _) = march(res, &tears, |_| 1.0, 6.0);
    let fading = cut.iter_mut().zip(away).filter(|(_, a)| *a < 6.0);
    fading.for_each(|(c, a)| *c *= smoothstep(0.5, 5.0, a));
    out.iter_mut().for_each(|d| *d *= texel);
    Edges { disc: out, cut }
}

/// Texel in Lücken aus weniger als `limit` Texeln. Sucht nur von den Rändern aus und
/// bricht ab, sobald eine Lücke groß ist: fast das ganze Raster ist EINE.
fn small_gaps(map: TexelMap, inside: impl Fn(usize) -> bool, limit: usize) -> Vec<bool> {
    #[derive(Clone, Copy, PartialEq)]
    enum Gap {
        New,
        Small,
        Large,
    }
    let count = map.n * map.n;
    let mut gap = vec![Gap::New; count];
    let mut seen = vec![false; count];
    for start in (0..count).filter(|&k| inside(k)) {
        for start in map.around(start).filter(|&m| !inside(m)) {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let (mut patch, mut next, mut kind) = (vec![start], 0, Gap::Small);
            while next < patch.len() {
                for m in map.around(patch[next]).filter(|&m| !inside(m)) {
                    if gap[m] == Gap::Large {
                        kind = Gap::Large;
                    } else if !std::mem::replace(&mut seen[m], true) {
                        patch.push(m);
                    }
                }
                if kind == Gap::Large || patch.len() >= limit {
                    kind = Gap::Large;
                    break;
                }
                next += 1;
            }
            patch.into_iter().for_each(|k| gap[k] = kind);
        }
    }
    gap.into_iter().map(|g| g == Gap::Small).collect()
}

/// Versätze im Kreis mit Radius `r`.
fn disc(r: f32) -> Vec<[i32; 2]> {
    let e = r as i32;
    let square = (-e..=e).flat_map(|b| (-e..=e).map(move |a| [a, b]));
    square.filter(|d| ((d[0] * d[0] + d[1] * d[1]) as f32) <= r * r).collect()
}
