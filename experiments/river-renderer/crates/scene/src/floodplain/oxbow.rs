//! Altarme aus `sim_oxbow_*`: Achse, Breite, Resttiefe aus dem Gelände, Grad der
//! Verlandung. Mulden im Gelände ohne Altarm-Linie bleiben, was sie sind.
//!
//! Der Export enthält JEDEN abgeschnürten Bogen seit dem Einlauf, übereinander. In
//! der Natur löscht jedes jüngere Bett das ältere, das es kreuzt; die Sim führt ihre
//! Liste darüber nicht nach. `arms` holt das nach: vom heutigen Fluss rückwärts bleibt
//! von jedem Bogen nur, was kein jüngeres Bett und keine jüngere Bank belegt.

use super::{disc_texels, median, par_map, read};
use crate::channel::network::{STEP, dist, resample};
use crate::channel::{Input, lerp, smoothstep};
use crate::{Scene, SceneError};

/// Kürzere Linien sind abgeschnürte Knicke (`WaterRender.oxbowMinimumNodes`).
const MIN_NODES: usize = 20;
/// Ein Rest unter so vielen Kanalbreiten Länge liest nicht mehr als Lauf.
const MIN_LENGTH: f32 = 2.5;
/// So weit neben seiner Achse (Kanalbreiten) löscht ein Bett ältere Formen.
const BED: f32 = 0.7;
/// Halbbreite des Altarms in Kanalbreiten: das Wasser füllte die Rinne nicht ganz.
const HALF: f32 = 0.4;
/// So weit neben der Achse (Halbbreiten) stehen Lage und Verlandung im Feld:
/// der Baumsaum liest bis 1,5, der Uferwall reicht bis 1,8.
const REACH: f32 = 2.5;
/// Mulde einer verlandeten Narbe: frisch und nach Jahrtausenden (Welt-Y). Gestaltet:
/// die Sim ebnet sie ein, in der Natur bleibt der Bogen als feuchte Senke stehen.
const SCAR: [f32; 2] = [0.07, 0.035];
const SCAR_YEARS: f32 = 6000.0;
/// Fläche unter (1 − q²)^1,5 zwischen −1 und 1.
const SECTION_AREA: f32 = 1.178;

/// Querschnitt an einem Punkt der Achse. Höhen in Welt-Y.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    /// Zellkoordinaten.
    pub pos: [f32; 2],
    /// Ufer links und rechts der Achse.
    pub rim: [f32; 2],
    /// Tiefe des nachgeschärften Profils unter dem Ufer.
    pub depth: f32,
    /// 0 offen … 1 verlandet.
    pub fill: f32,
}

/// Ein sichtbares Stück eines Altarms.
#[derive(Clone, Debug)]
pub struct Arm {
    /// Nummer in `sim_oxbow_age`.
    pub index: usize,
    /// Jahre seit dem Abschnüren.
    pub age: f32,
    /// Kanalbreite (Zellen).
    pub width: f32,
    pub sections: Vec<Section>,
    /// Median der Verlandung ohne die Pfropfen an den Enden, gemessen am Gelände.
    pub fill: f32,
    /// Was die Verlandungszeit der Sim (τ = 5500 Jahre) erwarten ließe; nur zum
    /// Vergleich.
    pub expected_fill: f32,
}

/// Altarm am Texel.
#[derive(Clone, Copy, Debug)]
pub struct Bow {
    /// 0 Achse, 1 Rand, 4 fern.
    pub q: f32,
    /// −1 = kein Altarm.
    pub fill: f32,
    /// Ufer-Ebene an diesem Punkt und Tiefe des Profils.
    pub rim: f32,
    pub depth: f32,
    /// Jahre seit dem Abschnüren.
    pub age: f32,
    /// 1 = Wasser oder Sumpf in einer echten Mulde, 0 = verlandete Narbe; ein Wert für
    /// den ganzen Bogen.
    pub open: f32,
}

impl Bow {
    /// Deckung: das Bett, über den Uferwall auslaufend.
    pub fn cover(&self) -> f32 {
        1.0 - smoothstep(read::ARM_FROM, read::ARM_TO, self.q)
    }

    /// Anteil des Betts selbst: hier zählt das Alter des Altarms, nicht das der Bank.
    pub fn bed(&self) -> f32 {
        1.0 - smoothstep(0.9, 1.25, self.q)
    }

    /// Höhe über der Umgebung ohne die alte Mulde: Rinne und Uferwälle.
    pub fn profile(&self) -> f32 {
        let q = self.q;
        let wall = smoothstep(0.85, 1.25, q) * (1.0 - smoothstep(1.25, 1.9, q));
        // Offen eine Schüssel mit der Fläche der Sim-Rinne, verlandet ein ebener Boden
        // zwischen zwei Uferböschungen.
        let bowl = (1.0 - q * q).max(0.0).powf(1.5);
        let floor = 1.0 - smoothstep(0.35, 1.05, q);
        self.depth.min(0.04) * 0.3 * wall - self.depth * lerp(floor, bowl, self.open)
    }
}

const FAR: Bow = Bow { q: 4.0, fill: -1.0, rim: 0.0, depth: 0.0, age: 0.0, open: 0.0 };

type Census = Vec<(usize, f32)>;

/// `nodes`: Knoten der heutigen Gürtelflüsse mit Breite. `bank_age`: Alter der Bank
/// an einer Zelle, `None` ohne Bank. `depth_per_width`: Bankfull-Tiefe in Welt-Y je
/// Welteinheit Kanalbreite.
pub fn arms(
    scene: &Scene,
    input: &Input,
    bank_age: impl Fn(usize) -> Option<f32>,
    nodes: &[([f32; 2], f32)],
    depth_per_width: f32,
) -> Result<(Vec<Arm>, Census), SceneError> {
    let get = |name: &str| scene.buffers.get(name);
    let (Some(cells), Some(starts), Some(ages)) =
        (get("sim_oxbow_cell"), get("sim_oxbow_strip_starts"), get("sim_oxbow_age"))
    else {
        return Ok((Vec::new(), Vec::new()));
    };
    let (cells, starts, ages) = (cells.f32s()?, starts.indices()?, ages.f32s()?);
    if starts.len() != ages.len() + 1 || !starts.is_sorted() || 2 * starts[ages.len()] as usize != cells.len() {
        return Err(SceneError::Invalid {
            what: "sim_oxbow_*".into(),
            why: format!("{} Anfänge, {} Alter, {} Koordinaten", starts.len(), ages.len(), cells.len()),
        });
    }
    let census = (0..ages.len()).map(|a| ((starts[a + 1] - starts[a]) as usize, ages[a])).collect();
    let mut taken = Taken { n: input.n, bed: vec![false; input.n * input.n] };
    nodes.iter().for_each(|&(p, width)| taken.mark(p, BED * width));

    let mut order: Vec<usize> =
        (0..ages.len()).filter(|&k| (starts[k + 1] - starts[k]) as usize >= MIN_NODES).collect();
    order.sort_by(|&a, &b| ages[a].total_cmp(&ages[b]).then(a.cmp(&b)));
    let mut out = Vec::new();
    for index in order {
        let age = ages[index];
        let pts: Vec<[f32; 2]> =
            (starts[index] as usize..starts[index + 1] as usize).map(|k| [cells[2 * k], cells[2 * k + 1]]).collect();
        let near = |p: [f32; 2]| nodes.iter().min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p))).map(|m| m.1);
        let width = median(pts.iter().filter_map(|&p| near(p)).collect()).unwrap_or(5.0).clamp(3.0, 10.0);
        let line = resample(&pts, &vec![0.0; pts.len()], 1).pts;
        // Eine Avulsion gibt Narbe und Altarm dasselbe Alter, deshalb die Jahre Spielraum.
        let gone: Vec<bool> = line
            .iter()
            .map(|&p| {
                let k = taken.cell(p);
                taken.bed[k] || bank_age(k).is_some_and(|b| b < age - 50.0)
            })
            .collect();
        for run in runs(&gone, (MIN_LENGTH * width / STEP) as usize) {
            out.push(measure(input, index, age, width, &line[run], depth_per_width));
        }
        // Auch was verdeckt ist, war ein Bett und hat Älteres gelöscht.
        line.iter().for_each(|&p| taken.mark(p, BED * width));
    }
    // Alte zuerst: beim Rastern überschreibt der jüngere Altarm den älteren.
    out.reverse();
    Ok((out, census))
}

/// Zellen, die ein jüngeres Bett belegt hat.
struct Taken {
    n: usize,
    bed: Vec<bool>,
}

impl Taken {
    fn cell(&self, p: [f32; 2]) -> usize {
        let c = p.map(|v| v.round().clamp(0.0, self.n as f32 - 1.0) as usize);
        c[1] * self.n + c[0]
    }

    fn mark(&mut self, p: [f32; 2], r: f32) {
        for [i, j] in disc_texels(p, r, self.n) {
            if (i as f32 - p[0]).hypot(j as f32 - p[1]) <= r {
                self.bed[j * self.n + i] = true;
            }
        }
    }
}

/// Zusammenhängende sichtbare Stücke ab `min` Punkten. Die Mehrheit über fünf
/// Punkte entscheidet: eine einzelne Zelle zerlegt keinen Bogen.
fn runs(gone: &[bool], min: usize) -> Vec<std::ops::Range<usize>> {
    let hidden = |k: usize| {
        let near = &gone[k.saturating_sub(2)..(k + 3).min(gone.len())];
        2 * near.iter().filter(|b| **b).count() > near.len()
    };
    let (mut out, mut start) = (Vec::new(), 0);
    for k in 0..=gone.len() {
        if k == gone.len() || hidden(k) {
            if k - start >= min.max(4) {
                out.push(start..k);
            }
            start = k + 1;
        }
    }
    out
}

fn measure(input: &Input, index: usize, age: f32, width: f32, line: &[[f32; 2]], depth_per_width: f32) -> Arm {
    let m = line.len();
    let full = 1.5 * depth_per_width * width * input.cell;
    // Ufer: Mittel der Zone 0,55…0,9 Breiten je Seite, nicht das Maximum, sonst
    // mäße jede geneigte Aue eine Mulde. Die Rinne der Sim reicht bis 0,5.
    let zone = [0.55 * width, 0.9 * width];
    let step = 0.5;
    let raw: Vec<([f32; 2], f32, f32)> = (0..m)
        .map(|k| {
            let (a, b) = (line[k.saturating_sub(2)], line[(k + 2).min(m - 1)]);
            let len = dist(a, b).max(1e-6);
            let right = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
            let h = |d: f32| input.sample(&input.h, line[k][0] + right[0] * d, line[k][1] + right[1] * d);
            let side = |sign: f32| {
                let count = ((zone[1] - zone[0]) / step).ceil() as usize;
                (0..=count).map(|s| h(sign * lerp(zone[0], zone[1], s as f32 / count as f32))).sum::<f32>()
                    / (count + 1) as f32
            };
            let mut rim = [side(-1.0), side(1.0)];
            // Steht eine Seite am Talhang, zählt das niedrigere Ufer.
            let cap = rim[0].min(rim[1]) + full;
            rim = rim.map(|r| r.min(cap));
            let (mut rest, mut area) = (0.0f32, 0.0);
            let half = (zone[0] / step).round() as i32;
            for s in -half..=half {
                let d = s as f32 * step;
                let below = (plane(rim, d / (HALF * width)) - h(d)).max(0.0);
                rest = rest.max(below);
                area += below * step;
            }
            (rim, rest, area)
        })
        .collect();
    // Längs glätten: einzelne Zellen der Sim-Rinne schwanken stark.
    let mean = |k: usize, r: usize, f: &dyn Fn(usize) -> f32| {
        let range = k.saturating_sub(r)..(k + r + 1).min(m);
        range.clone().map(f).sum::<f32>() / range.len() as f32
    };
    let total = (m - 1) as f32 * STEP;
    let mut open = Vec::new();
    let sections = (0..m)
        .map(|k| {
            let rim = [0, 1].map(|s| mean(k, 12, &|i| raw[i].0[s]));
            let rest = mean(k, 12, &|i| raw[i].1);
            let area = mean(k, 12, &|i| raw[i].2);
            // Beide Enden verschließt ein Pfropfen (Holbrook 2011).
            let end = (k as f32 * STEP).min(total - k as f32 * STEP);
            let plug = smoothstep(0.5 * width, 1.5 * width, end);
            let fill = 1.0 - (rest / full).clamp(0.0, 1.0);
            if plug > 0.99 {
                open.push(fill);
            }
            // Gleicher Querschnitt wie die verwischte Mulde der Sim, nur schmaler.
            // Mindestens eine flache Mulde, zu den Enden läuft sie aus: der Bogen bleibt
            // ein durchgehender Lauf, auch wo die Sim ihn stellenweise eingeebnet hat.
            let scar = lerp(SCAR[1], SCAR[0], (-age / SCAR_YEARS).exp()) * smoothstep(0.0, 1.2 * width, end);
            let depth = ((area / (SECTION_AREA * HALF * width)).min(full) * plug).max(scar);
            Section { pos: line[k], rim, depth, fill: lerp(1.0, fill, plug) }
        })
        .collect();
    let expected_fill = 1.0 - (-age / 5500.0).exp();
    Arm { index, age, width, sections, fill: median(open).unwrap_or(1.0), expected_fill }
}

/// Ufer-Ebene bei der Lage `q` (Halbbreiten, rechts positiv): die Ufer sind in
/// 0,725 Breiten Abstand gemessen.
fn plane(rim: [f32; 2], q: f32) -> f32 {
    let t = (q * HALF / 0.725).clamp(-1.0, 1.0);
    lerp(rim[0], rim[1], 0.5 + 0.5 * t)
}

/// Altarme auf ein Raster mit `res` Texeln Kante.
pub fn rasterize(input: &Input, res: usize, arms: &[Arm]) -> Vec<Bow> {
    let scale = res as f32 / input.n as f32;
    let to_texel = |p: [f32; 2]| p.map(|v| (v + 0.5) * scale - 0.5);
    let mut out = vec![FAR; res * res];
    // Je Altarm Texel → nächster Punkt, dann der Reihe nach übereinander.
    let layers = par_map(arms.len(), |a| {
        let arm = &arms[a];
        let half = HALF * arm.width * scale;
        let mut best = std::collections::BTreeMap::new();
        for (s, w) in arm.sections.windows(2).enumerate() {
            let (p, q) = (to_texel(w[0].pos), to_texel(w[1].pos));
            let d = [q[0] - p[0], q[1] - p[1]];
            let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
            for [i, j] in disc_texels([0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1])], REACH * half + scale, res) {
                let v = [i as f32 - p[0], j as f32 - p[1]];
                let u = ((v[0] * d[0] + v[1] * d[1]) / len2).clamp(0.0, 1.0);
                let e = [v[0] - u * d[0], v[1] - u * d[1]];
                let r = e[0].hypot(e[1]) / half;
                if r < REACH {
                    let slot = best.entry(j * res + i).or_insert((f32::MAX, 0, 0.0, 0.0));
                    if r < slot.0 {
                        *slot = (r, s, u, r * (d[0] * e[1] - d[1] * e[0]).signum());
                    }
                }
            }
        }
        let bow = |(k, (q, s, u, signed)): (usize, (f32, usize, f32, f32))| {
            let (a, b) = (&arm.sections[s], &arm.sections[s + 1]);
            let rim = lerp(plane(a.rim, signed), plane(b.rim, signed), u);
            let (fill, depth) = (lerp(a.fill, b.fill, u), lerp(a.depth, b.depth, u));
            (k, Bow { q, fill, rim, depth, age: arm.age, open: 1.0 - smoothstep(0.7, 0.9, arm.fill) })
        };
        best.into_iter().map(bow).collect::<Vec<_>>()
    });
    for (k, bow) in layers.into_iter().flatten() {
        if bow.q < 1.3 || bow.q < out[k].q {
            out[k] = bow;
        }
    }
    out
}
