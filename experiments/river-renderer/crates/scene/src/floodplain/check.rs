//! Prüfung ohne Bewerter (`research/konzept-auengeschichte.md` §6): Lässt sich der
//! frühere Lauf aus der HÖHE ablesen? Gemessen wird nur an `Shape`, dem Relief, wie
//! es im Bild steht, gegen die Rohdaten der Sim (`sim_barAge`, `sim_oxbow_*`), nie
//! gegen die eigenen Zwischenfelder. Deshalb gilt dasselbe Maß für jede Fassung.

use super::{AueFields, TexelMap, bank_age, belt_nodes, blur, filtered_heights, median, par_map, read};
use crate::channel::Input;
use crate::channel::network::dist;
use crate::{Scene, SceneError};

/// Relief der Aue auf einem Raster über dem Weltquadrat.
pub struct Shape {
    pub res: usize,
    /// Kante eines Rasterpunkts und Ecke (Welt).
    pub step: f32,
    pub origin: [f32; 2],
    /// `aue_relief` (Welt-Y).
    pub relief: Vec<f32>,
}

impl Shape {
    /// Zwei Punkte je Texel der Felder.
    pub fn new(f: &AueFields) -> Shape {
        let res = 2 * f.res;
        let step = f.rect[3] / res as f32;
        let at = |k: usize, c: usize| f.rect[c] + ([k % res, k / res][c] as f32 + 0.5) * step;
        let relief = par_map(res * res, |k| read::aue_relief(f, [at(k, 0), at(k, 1)]));
        Shape { res, step, origin: [f.rect[0], f.rect[1]], relief }
    }
}

#[derive(Debug)]
pub struct Report {
    /// Punkte auf Kamm- und Senkenlinien ab einer Kanalbreite Länge.
    pub points: usize,
    /// (a) Anteil davon, der höchstens 20° neben der Richtung gleichen Alters der
    /// Rohdaten läuft (Zufall 0,22), und Median der Abweichung (Grad, Zufall 45).
    pub along: f32,
    pub angle: f32,
    /// (a) Median von |Δ ln Alter| eine halbe Breite längs der Linie durch das quer
    /// dazu, aus den rohen Zellen (Zufall 1).
    pub drift: f32,
    /// (b) Anteil der Aue, der höchstens 0,4 Breiten neben einer solchen Linie liegt:
    /// Bänke der Sim allein, und samt den Betten ALLER Altarme (auch derer, die ein
    /// jüngeres Bett gelöscht hat).
    pub legible: [f32; 2],
    /// (b) Länge der Linien: Median und Summe (Kanalbreiten).
    pub length: [f32; 2],
    /// (c) Abstand zweier Kämme (Kanalbreiten): Quantile 25/50/75.
    pub spacing: [f32; 3],
    /// (c) Variationskoeffizient von Abstand und Höhe der Kämme je Bankeinheit, Median
    /// über die `units` Einheiten mit genug Kämmen, nach Fläche gewichtet.
    pub uneven: [f32; 2],
    pub units: usize,
    /// (c) Anteil der Kämme, hinter denen das GELÄNDE nach beiden Seiten wieder fällt. Der
    /// Rest sind Treppenstufen am Hang.
    pub waves: f32,
    /// (d) Geschlossene Ringe, ihre Mitten (Welt).
    pub rings: Vec<[f32; 2]>,
    /// (e) „Welcher von zwei Punkten ist jünger?“ Anteil richtiger Antworten aus der
    /// Höhe allein über `pairs` Paare mit Altersverhältnis über 3.
    pub younger: f32,
    pub pairs: usize,
    /// (e) Bewegtheit (Streuung der Höhe, Welt-Y) junger (< 1600 J.) und alter Bänke
    /// (> 5900 J.).
    pub fresh: [f32; 2],
    /// (g) Schnittkanten: Zahl der Linien ab einer halben Kanalbreite, ihre Länge
    /// (Kanalbreiten) und die Höhe des Absatzes (Median, Welt-Y).
    pub edges: (usize, f32, f32),
    /// (f) Anteil des Reliefs, der neben jeder Bank und jedem Altarm der Sim liegt.
    pub invented: f32,
}

/// Ab diesem Hub (Welt-Y) nach beiden Seiten zählt ein Kamm als lesbar.
const PROMINENCE: f32 = 0.004;

/// `f` liefert nur die Gruppierung: welcher Punkt zu welcher Bankeinheit gehört und wo
/// die Schnittkanten liegen. Alle Höhen kommen aus `shape`.
pub fn check(scene: &Scene, shape: &Shape, f: &AueFields) -> Result<Report, SceneError> {
    let input = Input::new(scene)?;
    let n = input.n;
    let age = bank_age(scene, n)?;
    let nodes = belt_nodes(scene)?;
    let width = median(nodes.iter().map(|m| m.1).collect()).unwrap_or(5.0);
    let b = width * input.cell / shape.step;
    let map = TexelMap { n: shape.res };
    let scale = shape.step / input.cell;
    // Rasterpunkt → Zellkoordinaten.
    let cell = |p: [f32; 2]| p.map(|v| (v + 0.5) * scale - 0.5);
    let texel = |k: usize| [(k % shape.res) as f32, (k / shape.res) as f32];

    // Nur Formen bis etwa eine Kanalbreite: Mittelform und Stufen fallen heraus.
    let fine = blur(&shape.relief, shape.res, 2);
    let broad = blur(&fine, shape.res, (0.35 * b) as usize);
    let form: Vec<f32> = fine.iter().zip(&broad).map(|(a, b)| a - b).collect();
    let crests = lines(&form, shape.res, b, 1.0);
    let floors = lines(&form, shape.res, b, -1.0);

    // Aue nach den Rohdaten, s. `plain`.
    let plain = plain(scene, &input, &age, &nodes)?;
    let bank = |p: [f32; 2]| -> Option<f32> {
        let c = cell(p).map(|v| v.round().clamp(0.0, n as f32 - 1.0) as i32);
        let near = [[0, 0], [1, 0], [0, 1], [-1, 0], [0, -1]];
        let cells = TexelMap { n };
        let k = c[1] as usize * n + c[0] as usize;
        near.into_iter().filter_map(|d| cells.at(k, d)).find(|&m| age[m] >= 0.0).map(|m| (age[m] + 200.0).ln())
    };

    let all: Vec<&Line> = crests.iter().chain(&floors).collect();
    // Schnittkanten und Altarme laufen quer zu den Uferlinien: sie zählen für sich.
    let wall = |k: usize| {
        let t = k / shape.res * f.res / shape.res * f.res + k % shape.res * f.res / shape.res;
        let cut = read::from_half(f.form[f.res * f.res + t][3]) > 0.1 && f.time[t][2].abs() < 0.45;
        !cut && read::from_half(f.form[t][1]) > 2.2
    };
    let points: Vec<([f32; 2], [f32; 2])> = all
        .iter()
        .flat_map(|l| l.points.iter().step_by(3))
        .filter(|p| wall(p.0))
        .map(|&(k, normal)| (texel(k), normal))
        .collect();
    let mut angles: Vec<f32> = points
        .iter()
        .filter_map(|&(p, normal)| {
            let g = raw_gradient(&age, n, cell(p))?;
            let cos = (g[0] * normal[0] + g[1] * normal[1]).abs() / g[0].hypot(g[1]);
            Some(cos.clamp(0.0, 1.0).acos().to_degrees())
        })
        .collect();
    let drift = points
        .iter()
        .filter_map(|&(p, m)| {
            let jump = |d: [f32; 2]| {
                let at = |s: f32| bank([p[0] + s * 0.5 * b * d[0], p[1] + s * 0.5 * b * d[1]]);
                Some((at(1.0)? - at(-1.0)?).abs())
            };
            let (across, along) = (jump(m)?, jump([-m[1], m[0]])?);
            (across + along > 0.02).then(|| along / across.max(1e-3))
        })
        .collect();

    let around = |lines: &[&Line], reach: i32| {
        let mut near = vec![false; shape.res * shape.res];
        for &(k, _) in lines.iter().flat_map(|l| &l.points) {
            for d in (-reach..=reach).flat_map(|j| (-reach..=reach).map(move |i| [i, j])) {
                if d[0] * d[0] + d[1] * d[1] <= reach * reach
                    && let Some(m) = map.at(k, d)
                {
                    near[m] = true;
                }
            }
        }
        near
    };
    let near = around(&all, (0.4 * b) as i32);
    let walls = around(&crests.iter().collect::<Vec<_>>(), (0.25 * b) as i32);
    let class = |k: usize| {
        let c = cell(texel(k)).map(|v| v.round().clamp(0.0, n as f32 - 1.0) as usize);
        plain[c[1] * n + c[0]]
    };
    let (mut area, mut seen, mut volume, mut stray) = ([0u32; 2], [0u32; 2], 0.0f64, 0.0f64);
    for k in 0..shape.res * shape.res {
        let c = class(k);
        for (s, min) in [3, 2].into_iter().enumerate() {
            area[s] += (c >= min) as u32;
            seen[s] += (c >= min && near[k]) as u32;
        }
        volume += shape.relief[k].abs() as f64;
        stray += if c == 0 { shape.relief[k].abs() as f64 } else { 0.0 };
    }

    let on_crest: std::collections::HashSet<usize> = crests.iter().flat_map(|l| &l.points).map(|p| p.0).collect();
    let unit = |k: usize| f.info.unit[k / shape.res * f.res / shape.res * f.res + k % shape.res * f.res / shape.res];
    let gaps: Vec<(u32, f32)> = crests
        .iter()
        .flat_map(|l| l.points.iter().step_by(5))
        .filter(|p| wall(p.0))
        .flat_map(|&(k, m)| [(k, m), (k, m.map(|v| -v))])
        .filter_map(|(k, m)| {
            let from = unit(k);
            let hit = |s: usize| {
                let d = m.map(|v| (v * s as f32).round() as i32);
                let q = map.at(k, d)?;
                let found = std::iter::once(q).chain(map.around(q)).any(|q| on_crest.contains(&q));
                (found && unit(q) == from).then_some((from, s as f32 / b))
            };
            ((0.18 * b) as usize..(3.0 * b) as usize).find_map(hit)
        })
        .collect();
    let heights: Vec<(u32, f32)> = crests
        .iter()
        .flat_map(|l| l.points.iter().zip(&l.heights))
        .filter(|(p, _)| wall(p.0))
        .map(|(p, h)| (unit(p.0), *h))
        .collect();
    let (uneven, units) = uneven(&gaps, &heights);
    let base = filtered_heights(scene)?;
    let ground = |x: f32, y: f32| {
        let c = cell([x, y]);
        let k = (y.max(0.0) as usize).min(shape.res - 1) * shape.res + (x.max(0.0) as usize).min(shape.res - 1);
        input.sample(&base, c[0], c[1]) + shape.relief[k]
    };
    let wave = |&(k, m): &(usize, [f32; 2])| {
        let p = texel(k);
        let top = ground(p[0], p[1]);
        let fall = |side: f32| {
            (1..(0.5 * b) as usize)
                .map(|s| top - ground(p[0] + side * s as f32 * m[0], p[1] + side * s as f32 * m[1]))
                .fold(0.0, f32::max)
        };
        fall(1.0).min(fall(-1.0)) > 0.25 * PROMINENCE
    };
    let tops: Vec<_> = crests.iter().flat_map(|l| l.points.iter().step_by(3)).filter(|p| wall(p.0)).collect();
    let waves = tops.iter().filter(|p| wave(p)).count() as f32 / tops.len().max(1) as f32;
    let fresh = [0.0..1600.0f32, 5900.0..f32::MAX].map(|range| {
        let on = (0..shape.res * shape.res).filter(|&k| unit(k) != u32::MAX && wall(k));
        let on = on.filter(|&k| bank(texel(k)).is_some_and(|a| range.contains(&(a.exp() - 200.0))));
        let (sum, count) = on.fold((0.0f64, 0u32), |(s, c), k| (s + (form[k] as f64).powi(2), c + 1));
        (sum / count.max(1) as f64).sqrt() as f32
    });
    let mut gaps: Vec<f32> = gaps.into_iter().map(|g| g.1).collect();
    let mut lengths: Vec<f32> = all.iter().map(|l| l.length / b).collect();
    let (younger, pairs) = younger(&form, shape.res, b, &age, n, scale, &wall);
    Ok(Report {
        points: points.len(),
        along: angles.iter().filter(|a| **a <= 20.0).count() as f32 / angles.len().max(1) as f32,
        angle: quantile(&mut angles, 0.5),
        drift: median(drift).unwrap_or(1.0),
        legible: [0, 1].map(|s| seen[s] as f32 / area[s].max(1) as f32),
        length: [quantile(&mut lengths, 0.5), lengths.iter().sum()],
        spacing: [0.25, 0.5, 0.75].map(|q| quantile(&mut gaps, q)),
        uneven,
        units,
        waves,
        fresh,
        edges: edges(shape, f, b),
        rings: rings(&form, &walls, shape.res, b)
            .into_iter()
            .filter(|c| wall(c[1] as usize * shape.res + c[0] as usize))
            .map(|c| [0, 1].map(|k| shape.origin[k] + (c[k] + 0.5) * shape.step))
            .collect(),
        younger,
        pairs,
        invented: (stray / volume.max(1e-9)) as f32,
    })
}

fn quantile(v: &mut [f32], q: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(((v.len().max(1) - 1) as f32 * q) as usize).copied().unwrap_or(0.0)
}

/// Variationskoeffizienten von Abstand und Höhe je Einheit, Median nach Punktzahl.
fn uneven(gaps: &[(u32, f32)], heights: &[(u32, f32)]) -> ([f32; 2], usize) {
    let group = |v: &[(u32, f32)]| {
        let mut out = std::collections::BTreeMap::<u32, Vec<f32>>::new();
        v.iter().filter(|p| p.0 != u32::MAX).for_each(|p| out.entry(p.0).or_default().push(p.1));
        out
    };
    let spread = |v: &[f32]| {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt() / mean
    };
    let (gaps, heights) = (group(gaps), group(heights));
    // Unter zwei Breiten Kammlinie ist keine Streuung zu messen.
    let units: Vec<_> =
        heights.iter().filter(|(l, h)| h.len() > 60 && gaps.get(l).is_some_and(|g| g.len() > 20)).collect();
    let weighted = |of: &dyn Fn(u32, &[f32]) -> f32| {
        let mut v: Vec<(f32, usize)> = units.iter().map(|(l, h)| (of(**l, h), h.len())).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = v.iter().map(|x| x.1).sum::<usize>() / 2;
        let mut sum = 0;
        v.iter()
            .find(|x| {
                sum += x.1;
                sum >= half
            })
            .map_or(0.0, |x| x.0)
    };
    ([weighted(&|l, _| spread(&gaps[&l])), weighted(&|_, h| spread(h))], units.len())
}

/// Schnittkanten der Felder, gemessen am Relief: oben 0,1 Welt hinter der Kante gegen
/// 0,15 davor.
fn edges(shape: &Shape, f: &AueFields, b: f32) -> (usize, f32, f32) {
    let map = TexelMap { n: f.res };
    let texel = f.rect[3] / f.res as f32;
    let at = |k: usize| f.time[k][2];
    let on =
        |k: usize| read::from_half(f.form[f.res * f.res + k][3]) > 0.2 && at(k).abs() < 0.6 * texel && at(k) >= 0.0;
    let lines = super::patches(f.res * f.res, on, |k, out| out.extend(map.around(k).filter(|&m| on(m))));
    let per_width = b * shape.step / texel;
    let lines: Vec<_> = lines.into_iter().filter(|l| l.len() as f32 >= 0.5 * per_width).collect();
    let height = |k: usize| {
        let of = |d: [i32; 2]| map.at(k, d).map(at);
        let g = [of([1, 0])? - of([-1, 0])?, of([0, 1])? - of([0, -1])?];
        let len = g[0].hypot(g[1]);
        let sample = |d: f32| {
            let c = [k % f.res, k / f.res];
            let p = [0, 1].map(|a| ((c[a] as f32 + 0.5) * texel + d * g[a] / len) / shape.step);
            shape.relief.get(p[1] as usize * shape.res + p[0] as usize).copied()
        };
        (len > 0.5 * texel).then(|| Some(sample(0.1)? - sample(-0.15)?))?
    };
    let count = lines.iter().map(Vec::len).sum::<usize>() as f32;
    let step = median(lines.iter().flatten().filter_map(|&k| height(k)).collect()).unwrap_or(0.0);
    (lines.len(), count / per_width, step)
}

/// Eine Kamm- oder Senkenlinie: Rasterpunkte mit ihrer Quernormalen und der Höhe über
/// der höheren der beiden Senken daneben.
struct Line {
    points: Vec<(usize, [f32; 2])>,
    heights: Vec<f32>,
    length: f32,
}

/// Linien, auf denen `sign · form` quer ein Maximum hat und nach beiden Seiten um
/// `PROMINENCE` fällt, ab einer Kanalbreite `b` Länge.
fn lines(form: &[f32], n: usize, b: f32, sign: f32) -> Vec<Line> {
    let map = TexelMap { n };
    let reach = (0.5 * b) as usize;
    let sample = |x: f32, y: f32| {
        let (x, y) = (x.clamp(0.0, n as f32 - 1.001), y.clamp(0.0, n as f32 - 1.001));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let k = j * n + i;
        sign * ((form[k] * (1.0 - u) + form[k + 1] * u) * (1.0 - v)
            + (form[k + n] * (1.0 - u) + form[k + n + 1] * u) * v)
    };
    let crest = par_map(n * n, |k| {
        let (i, j) = (k % n, k / n);
        if i < 2 || j < 2 || i + 2 >= n || j + 2 >= n || sign * form[k] < 0.25 * PROMINENCE {
            return None;
        }
        let h = |a: i32, b: i32| sign * form[(j as i32 + 2 * b) as usize * n + (i as i32 + 2 * a) as usize];
        let c = h(0, 0);
        let (xx, yy) = (h(1, 0) + h(-1, 0) - 2.0 * c, h(0, 1) + h(0, -1) - 2.0 * c);
        let xy = 0.25 * (h(1, 1) + h(-1, -1) - h(1, -1) - h(-1, 1));
        // Richtung der stärksten Krümmung nach unten.
        let angle = 0.5 * (2.0 * xy).atan2(xx - yy) + std::f32::consts::FRAC_PI_2;
        let m = [angle.cos(), angle.sin()];
        let at = |s: f32| sample(i as f32 + s * m[0], j as f32 + s * m[1]);
        if at(1.0) > c || at(-1.0) >= c {
            return None;
        }
        let drop = |side: f32| (1..=reach).map(|s| c - at(side * s as f32)).fold(0.0, f32::max);
        let height = drop(1.0).min(drop(-1.0));
        (height >= PROMINENCE).then_some((m, height))
    });
    let mut seen: Vec<bool> = crest.iter().map(Option::is_none).collect();
    let mut out = Vec::new();
    for start in 0..n * n {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut line = vec![start];
        let mut next = 0;
        while next < line.len() {
            for m in map.around(line[next]) {
                if !std::mem::replace(&mut seen[m], true) {
                    line.push(m);
                }
            }
            next += 1;
        }
        // Eine schräge Linie hat ~√2 weniger Punkte als Länge; der Median reicht hier.
        let length = 1.15 * line.len() as f32;
        if length >= b {
            let (points, heights) =
                line.into_iter().map(|k| (k, crest[k].expect("Kamm"))).map(|(k, c)| ((k, c.0), c.1)).unzip();
            out.push(Line { points, heights, length });
        }
    }
    out
}

/// Gefälle von ln(Alter) aus den rohen Bankzellen im 7×7 um `c`, wo sie eine
/// Richtung hergeben (Ebene erklärt die Hälfte der Streuung).
fn raw_gradient(age: &[f32], n: usize, c: [f32; 2]) -> Option<[f32; 2]> {
    let (ci, cj) = (c[0].round() as i32, c[1].round() as i32);
    let mut v: Vec<[f32; 3]> = Vec::new();
    for j in (cj - 3).max(0)..=(cj + 3).min(n as i32 - 1) {
        for i in (ci - 3).max(0)..=(ci + 3).min(n as i32 - 1) {
            let a = age[j as usize * n + i as usize];
            if a >= 0.0 {
                v.push([i as f32 - c[0], j as f32 - c[1], (a + 200.0).ln()]);
            }
        }
    }
    if v.len() < 14 {
        return None;
    }
    let count = v.len() as f32;
    let mean = [0, 1, 2].map(|k| v.iter().map(|p| p[k]).sum::<f32>() / count);
    let cov = |a: usize, b: usize| v.iter().map(|p| (p[a] - mean[a]) * (p[b] - mean[b])).sum::<f32>() / count;
    let (xx, xy, yy, xz, yz, zz) = (cov(0, 0), cov(0, 1), cov(1, 1), cov(0, 2), cov(1, 2), cov(2, 2));
    let det = xx * yy - xy * xy;
    if det < 0.3 || zz < 1e-5 {
        return None;
    }
    let g = [(xz * yy - yz * xy) / det, (yz * xx - xz * xy) / det];
    (g[0] * xz + g[1] * yz > 0.5 * zz).then_some(g)
}

/// Aue nach den Rohdaten je Zelle: 3 = Bank, 2 = Bett eines Altarms, 1 = deren
/// Umkreis (bis dahin darf Relief reichen), 0 = keine Aue.
fn plain(scene: &Scene, input: &Input, age: &[f32], nodes: &[([f32; 2], f32)]) -> Result<Vec<u8>, SceneError> {
    let n = input.n;
    let mut out = vec![0u8; n * n];
    let mut mark = |p: [f32; 2], r: f32, value: u8| {
        for [i, j] in super::disc_texels(p, r, n) {
            if (i as f32 - p[0]).hypot(j as f32 - p[1]) <= r {
                let v = &mut out[j * n + i];
                *v = (*v).max(value);
            }
        }
    };
    for k in (0..n * n).filter(|&k| age[k] >= 0.0) {
        let p = [(k % n) as f32, (k / n) as f32];
        mark(p, 3.7, 1);
        mark(p, 0.5, 3);
    }
    if let (Some(cells), Some(starts)) =
        (scene.buffers.get("sim_oxbow_cell"), scene.buffers.get("sim_oxbow_strip_starts"))
    {
        let (cells, starts) = (cells.f32s()?, starts.indices()?);
        for line in starts.windows(2).filter(|s| s[1] - s[0] >= 20) {
            for k in line[0] as usize..line[1] as usize {
                let p = [cells[2 * k], cells[2 * k + 1]];
                let near = nodes.iter().min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p)));
                let width = near.map_or(5.0, |m| m.1).clamp(3.0, 10.0);
                mark(p, 0.76 * width + 1.0, 1);
                mark(p, 0.4 * width, 2);
            }
        }
    }
    // Der heutige Fluss gehört nicht dazu.
    for (p, width) in nodes {
        for [i, j] in super::disc_texels(*p, 0.5 * width, n) {
            let v = &mut out[j * n + i];
            if (i as f32 - p[0]).hypot(j as f32 - p[1]) <= 0.5 * width {
                *v = (*v).min(1);
            }
        }
    }
    Ok(out)
}

/// Baumscheiben: rundliche Senken bis zwei Quadratbreiten, um die ein Kamm (`walls`:
/// Umkreis der Kammlinien) zu mindestens vier Fünfteln läuft. Eine lange, spitz auslaufende Senke zwischen zwei Wällen, die
/// sich am Bogenende treffen, ist keine.
fn rings(form: &[f32], walls: &[bool], n: usize, b: f32) -> Vec<[f32; 2]> {
    let map = TexelMap { n };
    let mut seen: Vec<bool> = form.iter().map(|&v| v >= 0.25 * PROMINENCE).collect();
    let mut out = Vec::new();
    for start in 0..n * n {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut patch = vec![start];
        let mut next = 0;
        while next < patch.len() {
            for d in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                if let Some(m) = map.at(patch[next], d)
                    && !std::mem::replace(&mut seen[m], true)
                {
                    patch.push(m);
                }
            }
            next += 1;
        }
        let size = patch.len() as f32;
        let deepest = patch.iter().map(|&k| form[k]).fold(0.0, f32::min);
        if size < 0.05 * b * b || size > 2.0 * b * b || deepest > -0.5 * PROMINENCE {
            continue;
        }
        let mut own = patch.clone();
        own.sort_unstable();
        let edge: Vec<usize> =
            patch.iter().copied().filter(|&k| map.around(k).any(|m| own.binary_search(&m).is_err())).collect();
        if (edge.iter().filter(|&&k| walls[k]).count() as f32) < 0.8 * edge.len() as f32 {
            continue;
        }
        let mean =
            |f: &dyn Fn(f32, f32) -> f32| patch.iter().map(|&k| f((k % n) as f32, (k / n) as f32)).sum::<f32>() / size;
        let c = [mean(&|x, _| x), mean(&|_, y| y)];
        let (xx, yy) = (mean(&|x, _| (x - c[0]).powi(2)), mean(&|_, y| (y - c[1]).powi(2)));
        let xy = mean(&|x, y| (x - c[0]) * (y - c[1]));
        let (half, root) = (0.5 * (xx + yy), (0.25 * (xx - yy).powi(2) + xy * xy).sqrt());
        // Halbachsen im Verhältnis unter 2,5.
        if half + root < 6.25 * (half - root) {
            out.push(c);
        }
    }
    out
}

/// Paare roher Bankzellen mit Altersverhältnis über 3, abseits von Schnittkanten und
/// Altarmen (`wall`). Die Antwort kommt nur aus der Höhe im Umkreis einer halben
/// Kanalbreite: junge Flächen haben schärfere Wälle.
fn younger(
    form: &[f32],
    n: usize,
    b: f32,
    age: &[f32],
    cells: usize,
    scale: f32,
    wall: &dyn Fn(usize) -> bool,
) -> (f32, usize) {
    let energy = blur(&form.iter().map(|v| v * v).collect::<Vec<_>>(), n, (0.35 * b) as usize);
    let at = |c: usize| (((c as f32 + 0.5) / scale) as usize).min(n - 1);
    let place = |k: usize| at(k / cells) * n + at(k % cells);
    let banks: Vec<usize> = (0..age.len()).filter(|&k| age[k] >= 0.0 && wall(place(k))).collect();
    let (mut right, mut count) = (0.0f32, 0);
    for s in 0..20_000u64 {
        let pick = |p: u64| banks[(s.wrapping_mul(p) % 1_000_003 % banks.len() as u64) as usize];
        let (p, q) = (pick(0x9E37_79B1), pick(0x85EB_CA77));
        let (a, c) = (age[p] + 100.0, age[q] + 100.0);
        if a.max(c) < 3.0 * a.min(c) {
            continue;
        }
        count += 1;
        let (x, y) = (energy[place(p)], energy[place(q)]);
        right += if x == y { 0.5 } else { f32::from((x > y) == (a < c)) };
    }
    (right / count.max(1) as f32, count)
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let pct = |v: f32| 100.0 * v;
        writeln!(f, "Prüfung am Relief gegen die Rohdaten der Sim ({} Linienpunkte)", self.points)?;
        writeln!(
            f,
            "  (a) längs gleichen Alters ±20°: {:.0} % (Zufall 22) · Abweichung Median {:.0}° (45) · Alterssprung längs/quer {:.2} (1)",
            pct(self.along),
            self.angle,
            self.drift
        )?;
        writeln!(
            f,
            "  (b) mit lesbaren Linien: {:.0} % der Bänke, {:.0} % der Aue samt allen Betten · Linien Median {:.1} b, zusammen {:.0} b",
            pct(self.legible[0]),
            pct(self.legible[1]),
            self.length[0],
            self.length[1]
        )?;
        let [lo, mid, hi] = self.spacing;
        writeln!(
            f,
            "  (c) Abstand der Kämme: {mid:.2} b (Viertel {lo:.2}–{hi:.2}; Natur 0,5) · Streuung je Bankeinheit: Abstand {:.2}, Höhe {:.2} ({} Einheiten)",
            self.uneven[0], self.uneven[1], self.units
        )?;
        writeln!(
            f,
            "      Wellen statt Stufen: hinter {:.0} % der Kämme fällt das Gelände nach beiden Seiten",
            pct(self.waves)
        )?;
        writeln!(f, "  (d) geschlossene Ringe: {} {:.0?}", self.rings.len(), self.rings)?;
        writeln!(f, "  (e) jünger/älter richtig: {:.0} % von {} Paaren (Zufall 50)", pct(self.younger), self.pairs)?;
        writeln!(f, "      Bewegtheit jung {:.4}, alt {:.4} Welt", self.fresh[0], self.fresh[1])?;
        writeln!(
            f,
            "  (g) Schnittkanten: {} Linien, {:.0} b, Absatz {:.4} Welt",
            self.edges.0, self.edges.1, self.edges.2
        )?;
        write!(f, "  (f) Relief neben jeder Bank und jedem Altarm der Sim: {:.2} %", pct(self.invented))
    }
}
