//! Altarme aus `sim_oxbow_*`: Achse, Breite, Resttiefe aus dem Gelände, Grad der
//! Verlandung. Mulden im Gelände ohne Altarm-Linie bleiben, was sie sind.
//!
//! Der Export enthält JEDEN abgeschnürten Bogen seit dem Einlauf, übereinander. In
//! der Natur löscht jedes jüngere Bett das ältere, das es kreuzt; die Sim führt ihre
//! Liste darüber nicht nach. `arms` holt das nach: vom heutigen Fluss rückwärts bleibt
//! von jedem Bogen nur, was kein jüngeres Bett und keine jüngere Bank belegt.

use std::ops::Range;

use super::{disc_texels, median, par_map, read};
use crate::channel::network::{STEP, dist, resample};
use crate::channel::{Input, lerp, smoothstep};
use crate::{Scene, SceneError};

/// Kürzere Linien sind abgeschnürte Knicke (`WaterRender.oxbowMinimumNodes`).
const MIN_NODES: usize = 20;
/// Ein Rest unter so vielen Kanalbreiten Länge liest nicht mehr als Lauf.
const MIN_LENGTH: f32 = 2.5;
/// Enger (Halbmesser in Kanalbreiten, Median) biegt kein Fluss: solche Knäuel sind
/// Reste der Generierung, kein Bett.
const MIN_RADIUS: f32 = 0.9;
/// So weit neben seiner Achse (Kanalbreiten) löscht ein Bett ältere Formen.
const BED: f32 = 0.7;
/// Halbbreite des Altarms in Kanalbreiten bis zur Uferkante: darunter ist das Wasser so
/// breit wie im heutigen Fluss.
pub const HALF: f32 = 0.58;
/// So lange Lücken (Kanalbreiten) unter einer jüngeren Bank oder einem jüngeren Bett
/// zerteilen einen Lauf nicht: einzelne überschüttete Zellen, kein neuer Verlauf.
const BRIDGE: f32 = 1.0;
/// So weit neben der Achse (Halbbreiten) stehen Lage und Verlandung im Feld:
/// der Baumsaum liest bis 1,5, der Uferwall reicht bis 1,8.
const REACH: f32 = 2.5;
/// Mulde einer verlandeten Narbe: frisch und nach Jahrtausenden (Welt-Y). Gestaltet:
/// die Sim ebnet sie ein, in der Natur bleibt der Bogen als feuchte Senke stehen.
const SCAR: [f32; 2] = [0.09, 0.05];
const SCAR_YEARS: f32 = 6000.0;
/// Nach so vielen Jahren liegt eine Narbe, die auch die Sim ganz eingeebnet hat (`fill`
/// darüber), unter Auelehm und ist nicht mehr zu sehen.
const BURIED_YEARS: f32 = 14_000.0;
const BURIED_FILL: f32 = 0.7;
/// Zeugen: an diesen Bögen erkennt man den früheren Lauf (`relict`).
const RELICT_YEARS: [f32; 2] = [9000.0, 13000.0];
const RELICT_FLAT: [f32; 2] = [0.14, 0.3];
const RELICT_LENGTH: f32 = 3.0;
/// Offene Bögen füllt Wasser in Stücken mit je EINEM Spiegel: höchstens so weit fällt das
/// niedrigere Ufer darin (Welt-Y), mindestens so lang ist eines, und so lang ist die
/// Schwelle bis zum nächsten und der Pfropfen am Ende (Kanalbreiten).
const POOL_FALL: f32 = 0.12;
const POOL_LENGTH: f32 = 1.2;
const SILL: f32 = 0.5;
/// Der Spiegel liegt so tief unter dem niedrigen Ufer, einzelne Stellen höchstens
/// `POOL_BANK` darüber hinaus: die schließt das Wasser mit seinem Uferdamm.
const POOL_RIM: f32 = 0.045;
pub(super) const POOL_BANK: f32 = 0.05;
/// So tief liegt der Boden unter dem Spiegel (offen, Sumpf; Welt-Y). Das Bett ist unter
/// dem Ufer am Ort höchstens `POOL_DEPTH` tief, reicht aber überall mindestens
/// `POOL_LEAST` unter den Spiegel.
const POOL_BED: [f32; 2] = [0.1, 0.06];
const POOL_DEPTH: f32 = 0.22;
pub(super) const POOL_LEAST: f32 = 0.05;
/// Ist ein Ufer so viel höher als das andere (Welt-Y), quert der Bogen einen Hang. Ein
/// Tümpel schnitte dort eine Wand hinein; er endet davor, die Rinne läuft als Narbe weiter.
const HIGH_BANK: f32 = 0.38;
/// Steilste Böschung des Betts: je tiefer es liegt, desto breiter läuft das Ufer aus.
const BANK_SLOPE: f32 = 1.0;
/// So weit läuft ein Tümpel höchstens aus, in den ein Fluss einbricht (Welt-Y): läge
/// dessen Spiegel tiefer, fiele er trocken.
const DRAINED: f32 = 0.10;
/// Ab dieser Verlandung steht nirgends mehr Wasser.
const DRY: f32 = 0.6;
/// So hoch über dem Meer (Welt-Y) muss ein Spiegel liegen.
const SEA_MARGIN: f32 = 0.005;
/// Verlandung eines Zeugen: Röhricht am Rand, offenes Wasser in der Mitte.
const RELICT_FILL: f32 = 0.25;
/// Fläche des Querschnitts `Bow::bed_shape` in Halbbreiten: gerade und in der Kurve.
const SECTION_AREA: [f32; 2] = [1.68, 1.54];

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
    /// Bogen: Betrag 0 gerade … 1 enge Kurve, positiv = Prallufer rechts der Achse.
    pub turn: f32,
}

/// Ein Stück eines offenen Altarms unter einem Spiegel. Fällt der alte Lauf, steht das
/// Wasser als Kette solcher Tümpel darin, durch Schwellen getrennt.
///
/// Zugesichert: der Boden liegt in jedem Querschnitt mindestens 0,05 unter `level`, das
/// niedrigere Ufer höchstens 0,05 darunter, und `level` über dem Meer.
#[derive(Clone, Debug)]
pub struct Pool {
    /// Bereich in `Arm::sections`; die Schwellen gehören nicht dazu.
    pub sections: Range<usize>,
    /// Spiegel (Welt-Y).
    pub level: f32,
    /// Verlandung: offen unter 0,3, Sumpf bis 0,6.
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
    /// 1 = Zeuge: das Bett bleibt offen.
    pub relict: f32,
    /// Wo Wasser stehen kann, der Achse nach sortiert und ohne Überlappung; leer, wenn der
    /// Bogen verlandet ist (`fill` ab 0,6). `level` ist der Spiegel des längsten Tümpels.
    pub pools: Vec<Pool>,
    pub level: f32,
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
    /// Lage quer zur Achse mit Vorzeichen, + zum Prallufer, und wie eng der Bogen ist
    /// (0 gerade: beide Ufer gleich).
    pub side: f32,
    pub bend: f32,
    /// Kanalbreite (Welt).
    pub width: f32,
}

impl Bow {
    /// Deckung: das Bett, über den Uferwall auslaufend.
    pub fn cover(&self) -> f32 {
        1.0 - smoothstep(read::ARM_FROM, read::ARM_TO, self.q)
    }

    /// Bett unter Wasser oder Sumpf, nicht die Schwellen dazwischen.
    pub fn pool(&self) -> f32 {
        self.bed() * (1.0 - smoothstep(0.6, 0.9, self.fill)) * f32::from(self.fill >= 0.0)
    }

    /// Anteil des Betts selbst: hier zählt das Alter des Altarms, nicht das der Bank.
    pub fn bed(&self) -> f32 {
        1.0 - smoothstep(0.9, 1.25, self.q)
    }

    /// 1 am Boden des Betts … 0 am Ufer. In der Kurve liegt die tiefste Stelle außen
    /// unter einem Prallufer, das steil genug für einen Schatten ist, innen steigt der
    /// Gleithang flach an.
    fn bed_shape(&self) -> f32 {
        let a = self.bend;
        // Nie schmaler als drei Texel, sonst sägt das Raster auf Diagonalen.
        let bank = (1.5 * self.depth / (BANK_SLOPE * HALF * self.width)).clamp(0.48, 0.95);
        let outer = smoothstep(1.08 - bank, 1.08, self.side);
        let inner = smoothstep(lerp(1.08 - bank, 0.2, a), lerp(1.08, 1.2, a), -self.side);
        1.0 - outer.max(inner)
    }

    /// Höhe über der Umgebung ohne die alte Mulde: Bett und Uferwälle, der äußere höher.
    pub fn profile(&self) -> f32 {
        let wall = smoothstep(0.9, 1.25, self.q) * (1.0 - smoothstep(1.25, 1.9, self.q));
        let height = lerp(0.3, if self.side > 0.0 { 0.55 } else { 0.12 }, self.bend);
        self.depth.min(0.08) * height * wall - self.depth * self.bed_shape()
    }

    /// Für Leser: +1 Prallufer … −1 Gleitufer, 0 an der Achse und auf gerader Strecke.
    pub fn bank(&self) -> f32 {
        self.bend * (1.5 * self.side).clamp(-1.0, 1.0)
    }
}

const FAR: Bow =
    Bow { q: 4.0, fill: -1.0, rim: 0.0, depth: 0.0, age: 0.0, open: 0.0, side: 4.0, bend: 0.0, width: 1.0 };

type Census = Vec<(usize, f32)>;

/// Was die Umgebung über einen Altarm sagt.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    /// Bankfull-Tiefe in Welt-Y je Welteinheit Kanalbreite.
    pub depth_per_width: f32,
    /// Steigung des Geländes je Zelle.
    pub slope: &'a [[f32; 2]],
    /// Kanalbreite der Gürtelflüsse (Zellen, Median).
    pub width: f32,
    /// Spiegel des Flusses, in dessen Bett eine Zelle liegt, sonst unendlich.
    pub flowing: &'a [f32],
}

/// `nodes`: Knoten der heutigen Gürtelflüsse mit Breite. `bank_age`: Alter der Bank
/// an einer Zelle, `None` ohne Bank.
pub fn arms(
    scene: &Scene,
    input: &Input,
    bank_age: impl Fn(usize) -> Option<f32>,
    nodes: &[([f32; 2], f32)],
    ground: Ground,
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
    let clear = || Taken { n: input.n, bed: vec![false; input.n * input.n] };
    let (mut river, mut taken) = (clear(), clear());
    nodes.iter().for_each(|&(p, width)| river.mark(p, BED * width));

    let mut order: Vec<usize> =
        (0..ages.len()).filter(|&k| (starts[k + 1] - starts[k]) as usize >= MIN_NODES).collect();
    order.sort_by(|&a, &b| ages[a].total_cmp(&ages[b]).then(a.cmp(&b)));
    // Breite des nächsten Flussknotens.
    let near = |p: [f32; 2]| {
        let closest = nodes.iter().map(|m| (dist(m.0, p), m.1)).min_by(|a, b| a.0.total_cmp(&b.0));
        closest.map(|m| m.1)
    };
    let lines = par_map(order.len(), |o| {
        let index = order[o];
        let pts: Vec<[f32; 2]> =
            (starts[index] as usize..starts[index + 1] as usize).map(|k| [cells[2 * k], cells[2 * k + 1]]).collect();
        let width = median(pts.iter().filter_map(|&p| near(p)).collect()).unwrap_or(5.0).clamp(3.0, 10.0);
        (width, resample(&pts, &vec![0.0; pts.len()], 1).pts)
    });
    // Der Reihe nach, jung vor alt: jedes Bett löscht, was älter ist. Übrig bleiben Stücke.
    let mut left = Vec::new();
    for (&index, (width, line)) in order.iter().zip(&lines) {
        let (age, width) = (ages[index], *width);
        // Eine Avulsion gibt Narbe und Altarm dasselbe Alter, deshalb die Jahre Spielraum.
        let gone: Vec<Gone> = line
            .iter()
            .map(|&p| {
                let k = taken.cell(p);
                if river.bed[k] {
                    Gone::River
                } else if taken.bed[k] || bank_age(k).is_some_and(|b| b < age - 50.0) {
                    Gone::Buried
                } else {
                    Gone::Visible
                }
            })
            .collect();
        for run in runs(&gone, (MIN_LENGTH * width / STEP) as usize, (BRIDGE * width / STEP) as usize) {
            left.push((index, age, width, &line[run]));
        }
        // Auch was verdeckt ist, war ein Bett und hat Älteres gelöscht.
        line.iter().for_each(|&p| taken.mark(p, BED * width));
    }
    let arms = par_map(left.len(), |k| {
        let (index, age, width, line) = left[k];
        if radius(line, width) < MIN_RADIUS {
            return None;
        }
        Some(measure(input, index, age, width, line, ground)).filter(|a| age < BURIED_YEARS || a.fill < BURIED_FILL)
    });
    // Alte zuerst: beim Rastern überschreibt der jüngere Altarm den älteren.
    Ok((arms.into_iter().rev().flatten().collect(), census))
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

/// Was aus einem Punkt eines alten Laufs wurde.
#[derive(Clone, Copy, PartialEq)]
enum Gone {
    Visible,
    /// Unter einer jüngeren Bank oder einem jüngeren Bett.
    Buried,
    /// Im heutigen Fluss.
    River,
}

/// Zusammenhängende sichtbare Stücke ab `min` Punkten. Die Mehrheit über fünf Punkte
/// entscheidet, und überschüttete Lücken bis `bridge` Punkte gehören dazu.
fn runs(gone: &[Gone], min: usize, bridge: usize) -> Vec<Range<usize>> {
    let hidden = |k: usize| {
        let near = &gone[k.saturating_sub(2)..(k + 3).min(gone.len())];
        2 * near.iter().filter(|g| **g != Gone::Visible).count() > near.len()
    };
    let mut out: Vec<Range<usize>> = Vec::new();
    for k in (0..gone.len()).filter(|&k| !hidden(k)) {
        match out.last_mut() {
            Some(r) if r.end == k || k - r.end <= bridge && !gone[r.end..k].contains(&Gone::River) => r.end = k + 1,
            _ => out.push(k..k + 1),
        }
    }
    out.retain(|r| r.len() >= min.max(4));
    out
}

/// Krümmungsradius einer Linie (Kanalbreiten, Median): Umkreis dreier Punkte im Abstand
/// von anderthalb Breiten.
fn radius(line: &[[f32; 2]], width: f32) -> f32 {
    let span = ((1.5 * width / STEP) as usize).min((line.len() - 1) / 2).max(1);
    let round = line.windows(2 * span + 1).map(|w| {
        let (a, b, c) = (w[0], w[span], w[2 * span]);
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0;
        dist(a, b) * dist(b, c) * dist(a, c) / (4.0 * area).max(1e-3) / width
    });
    median(round.collect()).unwrap_or(f32::MAX)
}

fn measure(input: &Input, index: usize, age: f32, width: f32, line: &[[f32; 2]], ground: Ground) -> Arm {
    let m = line.len();
    let full = 1.5 * ground.depth_per_width * width * input.cell;
    // Ufer: Mittel der Zone 0,55…0,9 Breiten je Seite, nicht das Maximum, sonst
    // mäße jede geneigte Aue eine Mulde. Die Rinne der Sim reicht bis 0,5.
    let zone = [0.55 * width, 0.9 * width];
    let step = 0.5;
    let right = |k: usize| {
        let (a, b) = (line[k.saturating_sub(2)], line[(k + 2).min(m - 1)]);
        let len = dist(a, b).max(1e-6);
        [-(b[1] - a[1]) / len, (b[0] - a[0]) / len]
    };
    let raw: Vec<([f32; 2], f32, f32, f32)> = (0..m)
        .map(|k| {
            let right = right(k);
            let h = |d: f32| input.sample(&input.h, line[k][0] + right[0] * d, line[k][1] + right[1] * d);
            let side = |sign: f32| {
                let count = ((zone[1] - zone[0]) / step).ceil() as usize;
                (0..=count).map(|s| h(sign * lerp(zone[0], zone[1], s as f32 / count as f32))).sum::<f32>()
                    / (count + 1) as f32
            };
            let mut rim = [side(-1.0), side(1.0)];
            // Steht eine Seite am Talhang, zählt das niedrigere Ufer.
            let uneven = (rim[0] - rim[1]).abs();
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
            (rim, rest, area, uneven)
        })
        .collect();
    // Längs glätten: einzelne Zellen der Sim-Rinne schwanken stark.
    let mean = |k: usize, r: usize, f: &dyn Fn(usize) -> f32| {
        let range = k.saturating_sub(r)..(k + r + 1).min(m);
        range.clone().map(f).sum::<f32>() / range.len() as f32
    };
    // Richtungsänderung über anderthalb Breiten beiderseits: die Kurve, nicht der Knick.
    let span = (1.5 * width / STEP) as usize;
    let turn: Vec<f32> = (0..m)
        .map(|k| {
            let (a, b, c) = (line[k.saturating_sub(span)], line[k], line[(k + span).min(m - 1)]);
            let (p, q) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            let sin = (p[0] * q[1] - p[1] * q[0]) / (p[0].hypot(p[1]) * q[0].hypot(q[1])).max(1e-6);
            (-sin / 0.5).clamp(-1.0, 1.0)
        })
        .collect();
    let total = (m - 1) as f32 * STEP;
    let cell = |k: usize| {
        let c = line[k].map(|v| v.round().clamp(0.0, input.n as f32 - 1.0) as usize);
        c[1] * input.n + c[0]
    };
    // Gefälle QUER zur Achse: am Hang stünde Wasser nur an einem Ufer. Längs darf er fallen.
    let tilt = |k: usize| {
        let (s, r) = (ground.slope[cell(k)], right(k));
        (s[0] * r[0] + s[1] * r[1]).abs()
    };
    let across = median((0..m).map(tilt).collect()).unwrap_or(1.0);
    let rim: Vec<[f32; 2]> = (0..m).map(|k| [0, 1].map(|s| mean(k, 12, &|i| raw[i].0[s]))).collect();
    let low: Vec<f32> = rim.iter().map(|r| r[0].min(r[1])).collect();
    // Unter dem Meeresspiegel bleibt kein Altarm stehen.
    let dry_land = median(low.clone()).unwrap_or(0.0) - POOL_RIM > input.sea + SEA_MARGIN;
    let relict = relict(age, width / ground.width, total / width, across) * f32::from(dry_land);
    // Wie weit verlandet, ohne die Pfropfen an den Enden.
    let mut silted: Vec<f32> =
        (0..m).map(|k| lerp(1.0 - (mean(k, 12, &|i| raw[i].1) / full).min(1.0), RELICT_FILL, relict)).collect();
    let sill = (SILL * width / STEP) as usize;
    let mut fill = median(silted[sill.min(m / 3)..m - sill.min(m / 3)].to_vec()).unwrap_or(1.0);
    // Bricht ein Fluss quer durch den Bogen, gilt dort sein Spiegel, kein zweiter. Läuft er
    // nur daneben, trennt ihn der Pfropfen.
    let river: Vec<f32> = (0..m).map(|k| ground.flowing[cell(k)]).collect();
    let calm: Vec<bool> = (0..m).map(|k| river[k].is_infinite() && mean(k, 4, &|i| raw[i].3) < HIGH_BANK).collect();
    let mut pools = if fill < DRY { pools(&low, &calm, width, sill) } else { Vec::new() };
    // Der Tümpel daneben hat Anschluss und läuft auf diesen Spiegel aus.
    let joined = |p: &Pool| {
        let near = p.sections.start.saturating_sub(2)..(p.sections.end + 2).min(m);
        river[near].iter().copied().fold(f32::INFINITY, f32::min)
    };
    pools.retain(|p| joined(p) > p.level - DRAINED);
    pools.iter_mut().for_each(|p| p.level = p.level.min(joined(p)));
    pools.iter_mut().for_each(|p| p.fill = median(silted[p.sections.clone()].to_vec()).unwrap_or(1.0));
    pools.retain(|p| p.level > input.sea + SEA_MARGIN && p.fill < DRY);
    // Fällt der Lauf überall zu steil, hält nirgends Wasser: auch dann ist er Narbe.
    if pools.is_empty() {
        fill = fill.max(DRY);
        silted.iter_mut().for_each(|s| *s = s.max(DRY));
    }
    let longest = pools.iter().max_by_key(|p| p.sections.len());
    let level = longest.map_or(low.iter().sum::<f32>() / m as f32 - POOL_RIM, |p| p.level);
    // Wo die Sim noch eine Mulde hat, zählt vor allem deren Maß.
    let least = lerp(1.0, 0.5, (1.0 - smoothstep(0.7, 0.9, fill)) * (1.0 - relict));
    let sections = (0..m)
        .map(|k| {
            let end = k.min(m - 1 - k) as f32 * STEP;
            // Beide Enden verschließt ein Pfropfen (Holbrook 2011), jeden Tümpel einer Kette
            // eine Schwelle: außerhalb läuft sein Bett über `SILL` aus.
            let beyond = |p: &Pool| p.sections.start.saturating_sub(k).max((k + 1).saturating_sub(p.sections.end));
            let pool = pools.iter().min_by_key(|p| beyond(p));
            let plug = match pool {
                Some(p) => 1.0 - smoothstep(0.0, 1.0, beyond(p) as f32 / sill as f32),
                None => smoothstep(0.2 * width, 0.9 * width, end),
            };
            // Mindestens eine flache Mulde, zu den Enden läuft sie aus: der Bogen bleibt
            // ein durchgehender Lauf, auch wo die Sim ihn stellenweise eingeebnet hat.
            let scar = lerp(SCAR[1], SCAR[0], (-age / SCAR_YEARS).exp()) * smoothstep(0.0, 0.9 * width, end);
            let bed = pool.map_or(0.0, |p| {
                let deep = lerp(POOL_BED[0], POOL_BED[1], smoothstep(RELICT_FILL, DRY, p.fill));
                let above = 0.5 * (rim[k][0] + rim[k][1]) - p.level;
                let least = if beyond(p) == 0 { above + POOL_LEAST } else { 0.0 };
                (above + deep).min(POOL_DEPTH).max(least)
            });
            let turn = mean(k, 12, &|i| turn[i]);
            // Gleicher Querschnitt wie die verwischte Mulde der Sim, nur schmaler.
            let section = lerp(SECTION_AREA[0], SECTION_AREA[1], turn.abs()) * HALF * width;
            let sim = (mean(k, 12, &|i| raw[i].2) / section).min(full);
            let depth = (sim.max(bed) * plug).max(scar * least);
            Section { pos: line[k], rim: rim[k], depth, fill: lerp(1.0, silted[k], plug), turn }
        })
        .collect();
    let expected_fill = 1.0 - (-age / 5500.0).exp();
    Arm { index, age, width, sections, fill, relict, pools, level, expected_fill }
}

/// Zerlegt einen offenen Lauf in Tümpel: erst das längste Stück, dessen niedrigeres Ufer
/// (`low`) auf einer Höhe liegt, dann die Reste daneben. `calm`: hier stehen die Ufer
/// etwa gleich hoch. `sill`: Punkte je Schwelle.
fn pools(low: &[f32], calm: &[bool], width: f32, sill: usize) -> Vec<Pool> {
    let inner = sill..low.len().saturating_sub(sill);
    let (mut out, mut rest) = (Vec::new(), vec![inner]);
    while let Some(part) = rest.pop() {
        let mut best = 0..0;
        for start in part.clone() {
            let (mut least, mut most) = (f32::MAX, f32::MIN);
            let level = |k: &usize| {
                (least, most) = (least.min(low[*k]), most.max(low[*k]));
                calm[*k] && most - least <= POOL_FALL
            };
            let count = (start..part.end).take_while(level).count();
            if count > best.len() {
                best = start..start + count;
            }
        }
        if (best.len() as f32) * STEP < POOL_LENGTH * width {
            continue;
        }
        rest.extend([part.start..best.start.saturating_sub(sill), best.end + sill..part.end]);
        let mut bank = low[best.clone()].to_vec();
        bank.sort_by(f32::total_cmp);
        let level = (bank[bank.len() / 10] - POOL_RIM).min(bank[0] + POOL_BANK);
        out.push(Pool { level, sections: best, fill: 1.0 });
    }
    out.sort_by_key(|p| p.sections.start);
    out
}

/// Wie weit ein Altarm als Zeuge stehen bleibt, 0…1: ein Bogen des Hauptflusses
/// (`width` in Breiten des Gürtelflusses), lang genug (`length` in eigenen Breiten),
/// nicht uralt und auf ebenem Grund (`slope`: Gefälle quer zur Achse, Median).
/// Gestaltet: in der Sim sind auch diese Bögen fast verlandet.
pub fn relict(age: f32, width: f32, length: f32, slope: f32) -> f32 {
    (1.0 - smoothstep(RELICT_YEARS[0], RELICT_YEARS[1], age))
        * (1.0 - smoothstep(RELICT_FLAT[0], RELICT_FLAT[1], slope))
        * f32::from(width > 0.85 && length > RELICT_LENGTH)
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
    let mut out = par_map(res * res, |_| FAR);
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
            let fill = lerp(a.fill, b.fill, u);
            let open = 1.0 - smoothstep(0.7, 0.9, arm.fill);
            let depth = lerp(a.depth, b.depth, u);
            let turn = lerp(a.turn, b.turn, u);
            let side = if turn < 0.0 { -signed } else { signed };
            (k, Bow { q, fill, rim, depth, age: arm.age, open, side, bend: turn.abs(), width: arm.width * input.cell })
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
