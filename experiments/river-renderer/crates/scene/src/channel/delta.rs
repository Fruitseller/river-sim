//! Form der Deltas (Issue #344). Die Sim schüttet vor einer Mündung eine ebene, ovale Platte knapp über dem Meer auf und
//! verfeinert sie nicht weiter. Hier wird daraus ein Fächer (`Fan`): Eine Hauptrinne setzt den Fluss fort und teilt sich in
//! zwei bis drei Arme, dazwischen liegen Bänke längs zur Strömung, Sandzungen verbinden sie über die flache Rinne vor der
//! Küste mit dem Land.
//!
//! Ergebnis ist eine Höhe über dem Meer samt Deckung (`Relief`), die `delta_relief` (fields/height.wgsl) an die Stelle des
//! Geländes setzt. Platten ohne Fluss haben keinen Fächer, dort bleibt das ortsfeste Muster des Shaders. Alles, was einen
//! Fächer ausmacht, sind wenige Zahlen (`Shape`). Sie gleiten von Stand zu Stand (`Memory`), deshalb springt kein Arm.
//! Verlegt der Fluss seine Mündung, bleibt der alte Fächer liegen und verlandet, der neue wächst. Er vergeht erst, wenn das
//! Meer seine Platte holt oder ein anderer Fluss sie sich nimmt.

use super::march::signed_distance;
use super::network::{around, dist};
use super::station::{Station, runout};
use super::{Input, half_bits, hash, lerp, noise, smoothstep};
use crate::memory::ease;

/// Texel je Zelle der Sim.
const FINE: usize = 2;
/// Kleinster Fluss (Zellen Einzugsgebiet), der einen Fächer hat. Die Sim schüttet ab 4000 auf (`SimConfig.deltaMinCells`),
/// aber ein Fluss, der danach Wasser verliert, sucht sich weiter einen Weg durch seine Platte.
const MIN_Q: f32 = 1500.0;
/// Höhen über dem Meer (Welt), zwischen denen eine Zelle zur Platte gehören kann.
const PLATE: [f32; 2] = [-0.06, 0.12];
/// Kleinste Platte (Zellen).
const PLATE_CELLS: usize = 20;
/// So weit (Zellen) vor der Mündung wird sie gesucht.
const REACH: f32 = 36.0;
/// Höher (Welt) ragt keine Bank aus dem Meer.
const BANK: f32 = 0.085;
/// Rand der Bänke unter Wasser.
const SHOAL: f32 = -0.13;
/// Über Wasser, das tiefer ist (Welt), entsteht kein Land: ganz bis zum ersten Wert, keines ab dem zweiten.
const SHALLOW: [f32; 2] = [0.35, 0.55];
/// Höheres Land (Welt über dem Meer) bleibt, wie es ist: ganz ab dem zweiten Wert.
const LAND: [f32; 2] = [0.12, 0.24];
/// So weit (Halbachsen) deckt ein Fächer seine Platte, ganz bis zum ersten Wert.
const EDGE: [f32; 2] = [1.25, 1.6];
/// So weit (Welt) deckt er neben dem Rand einer Rinne oder Sandzunge, und um die Mündung über ihre Breite hinaus.
const BESIDE: f32 = 0.55;
const BEACH: f32 = 1.1;
/// Weiter (Zellen) verlegt, ist es eine neue Mündung.
const MOVED: f32 = 8.0;
/// Tiefe der Hauptrinne (Welt).
const TRUNK: f32 = 0.18;
/// Zeitmaß (Jahre), in dem ein Fächer seiner Platte und seinem Fluss folgt.
const TAU: f32 = 100.0;
/// Zeitmaß (Jahre), in dem ein neuer Fächer erscheint. Kürzer: Seine Platte ist dann selbst noch klein.
const GROW: f32 = 40.0;
/// Platz von `Shape::grown` in `Shape::values`.
const GROWN: usize = 10;

/// Höhe über dem Meer × Deckung und Deckung (Halbfloat-Bits) über dem Weltquadrat, leer ohne Fächer.
#[derive(Clone, Debug, Default)]
pub struct Relief {
    pub size: usize,
    pub data: Vec<[u16; 2]>,
}

/// Was einen Fächer ausmacht. Längen in Welteinheiten.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// Letzter Punkt des Flusses an Land und seine Richtung dort.
    mouth: [f32; 2],
    heading: [f32; 2],
    /// Mitte der Platte, Halbachsen längs und quer zur Linie Mündung – Mitte.
    centre: [f32; 2],
    half: [f32; 2],
    /// Breite des Flusses.
    width: f32,
    /// 1 führt Wasser … 0 verlassen.
    flow: f32,
    /// 0 neu … 1 ausgewachsen.
    grown: f32,
    /// Sandzunge links und rechts: Winkel zur Achse (Bogenmaß), Länge, Stärke.
    spit: [[f32; 3]; 2],
    /// Arme: Richtung zur Achse (Bogenmaß), Ende in Halbachsen von der Mitte, Stärke.
    arm: [[f32; 3]; 3],
}

const VALUES: usize = 26;

impl Shape {
    fn values(&self) -> [f32; VALUES] {
        let parts: [&[f32]; 10] = [
            &self.mouth,
            &self.heading,
            &self.centre,
            &self.half,
            &[self.width, self.flow, self.grown],
            &self.spit[0],
            &self.spit[1],
            &self.arm[0],
            &self.arm[1],
            &self.arm[2],
        ];
        parts.concat().try_into().expect("alle Werte")
    }

    fn of(v: [f32; VALUES]) -> Shape {
        let two = |k: usize| [v[k], v[k + 1]];
        let three = |k: usize| [v[k], v[k + 1], v[k + 2]];
        Shape {
            mouth: two(0),
            heading: two(2),
            centre: two(4),
            half: two(6),
            width: v[8],
            flow: v[9],
            grown: v[10],
            spit: [11, 14].map(three),
            arm: [17, 20, 23].map(three),
        }
    }
}

/// Die Fächer, wie sie zuletzt gezeigt wurden.
#[derive(Clone, Default)]
pub struct Memory {
    year: Option<f64>,
    fans: Vec<Fan>,
}

#[derive(Clone, Copy)]
struct Fan {
    /// Zufall des Fächers, bleibt sein Leben lang.
    seed: u32,
    shape: Shape,
    rate: [f32; VALUES],
}

impl Memory {
    /// Nimmt den Stand `input` im Jahr `year` auf. `rivers`: was fließt, ausgewachsen.
    pub(crate) fn step(&mut self, input: &Input, year: f64, rivers: &[Vec<Station>]) {
        let mut found = shapes(input, rivers);
        // Läuft die Uhr rückwärts, ist es eine andere Welt. Nach einem Strich kommt dasselbe Jahr noch einmal, dann wartet
        // jeder Fächer, auch ein neuer: Bis die Zeit weiterläuft, liegt der alte da.
        let years = self.year.replace(year).filter(|&was| was <= year).map(|was| (year - was) as f32);
        let Some(years) = years else {
            self.fans = found.into_iter().filter_map(|shape| Fan::new(input, shape)).collect();
            return;
        };
        let stands = |s: &Shape| s.flow > 0.9 && s.grown > 0.9;
        let standing: Vec<_> = self.fans.iter().map(|f| f.shape).enumerate().filter(|(_, s)| stands(s)).collect();
        for (own, fan) in self.fans.iter_mut().enumerate() {
            let near = |s: &Shape| dist(s.mouth, fan.shape.mouth) + 0.25 * dist(s.centre, fan.shape.centre);
            let same = |s: &Shape| {
                let across = fan.shape.half[0] + fan.shape.half[1];
                dist(s.mouth, fan.shape.mouth) < MOVED * input.cell && dist(s.centre, fan.shape.centre) < across
            };
            let its = (0..found.len())
                .filter(|&k| same(&found[k]))
                .min_by(|&a, &b| near(&found[a]).total_cmp(&near(&found[b])));
            let target =
                its.map(|k| found.swap_remove(k)).map(|s| Shape { arm: arms_to_sea(input, fan.seed, &s), ..s });
            // Ohne Fluss bleibt er liegen und verlandet. Hat das Meer seine Platte geholt oder ein anderer Fluss sie sich
            // genommen, vergeht er. Der andere muss dazu schon stehen, sonst läge die Platte dazwischen bloß.
            let taken =
                |&(k, s): &(usize, Shape)| k != own && dist(s.centre, fan.shape.centre) < s.half[0].min(s.half[1]);
            let left = || plate_below(input, &fan.shape) && !standing.iter().any(taken);
            let abandoned = || Shape { flow: 0.0, grown: if left() { fan.shape.grown } else { 0.0 }, ..fan.shape };
            fan.follow(target.unwrap_or_else(abandoned), years);
        }
        let born = found.into_iter().filter_map(|shape| {
            let mut fan = Fan::new(input, shape)?;
            let grown = std::mem::take(&mut fan.shape.grown);
            fan.follow(Shape { grown, ..fan.shape }, years);
            Some(fan)
        });
        self.fans.extend(born);
        self.fans.retain(|f| f.shape.flow > 0.02 || f.shape.grown > 0.02);
    }

    /// Relief der Deltas, wie sie jetzt stehen.
    pub(crate) fn relief(&self, input: &Input) -> Relief {
        relief(input, &self.fans)
    }

    /// Zellen, die ein Fächer unter den Meeresspiegel legen kann, leer ohne Fächer. Dort muss das Meer hinreichen, sonst
    /// blieben seine Rinnen trockene Gruben.
    pub(crate) fn below(&self, input: &Input) -> Vec<bool> {
        let mut out = vec![false; if self.fans.is_empty() { 0 } else { input.n * input.n }];
        for fan in &self.fans {
            let (s, frame) = (&fan.shape, Frame::new(&fan.shape));
            let on = |k: usize| {
                let p = [k % input.n, k / input.n].map(|v| v as f32 * input.cell);
                let e = [0, 1].map(|c| p[c] + input.origin[c] - s.centre[c]);
                let along = (e[0] * frame.along[0] + e[1] * frame.along[1]) / s.half[0];
                along.hypot((e[0] * frame.across[0] + e[1] * frame.across[1]) / s.half[1]) < EDGE[1]
            };
            let wide = EDGE[1] * s.half[0].max(s.half[1]) / input.cell;
            let plate = around(input, cells(input, s.centre), wide).filter(|&k| on(k));
            let beside = Built::new(fan).beside_plate();
            let beside = beside.into_iter().flat_map(|(at, far)| around(input, cells(input, at), far / input.cell));
            plate.chain(beside).filter(|&k| input.h[k] - input.sea < LAND[1]).for_each(|k| out[k] = true);
        }
        out
    }

    /// Ohne Fächer läuft das Bett eines Flusses im Meer aus. Setzt ihn eine Hauptrinne fort, bleibt es offen, sonst läge vor
    /// ihr eine Schwelle.
    pub(crate) fn open(&self, input: &Input, rivers: &mut [Vec<Station>]) {
        for run in rivers {
            let Some((at, ..)) = mouth(input, run) else { continue };
            let fans = self.fans.iter().filter(|f| dist(f.shape.mouth, at) < MOVED * input.cell);
            let on = fans.map(|f| f.shape.flow * f.shape.grown).fold(0.0, f32::max);
            // Nur wo er ausläuft, und nicht tiefer, als er davor schon ist.
            let end = run.last().expect("mit Mündung");
            let from = end.s - runout(end.discharge, input.cell);
            let first = run.partition_point(|s| s.s < from);
            let depth = run[first.saturating_sub(1)].depth.min(TRUNK);
            run[first..].iter_mut().for_each(|s| s.depth = lerp(s.depth, s.depth.max(depth), on));
        }
    }
}

impl Fan {
    /// `None`, wenn kein Arm das offene Wasser erreicht.
    fn new(input: &Input, shape: Shape) -> Option<Fan> {
        // Ein Block von acht Zellen: Die Mündung wandert um ein, zwei, der Fächer bleibt derselbe.
        let block = [0, 1].map(|c| ((shape.mouth[c] - input.origin[c]) / input.cell / 8.0) as u32);
        let seed = 7919 * block[1] + block[0];
        let arm = arms_to_sea(input, seed, &shape);
        let any = arm.iter().any(|a| a[2] > 0.3);
        any.then_some(Fan { seed, shape: Shape { arm, ..shape }, rate: [0.0; VALUES] })
    }

    fn follow(&mut self, target: Shape, years: f32) {
        let (mut now, target) = (self.shape.values(), target.values());
        for (k, (v, to)) in now.iter_mut().zip(target).enumerate() {
            let (off, rate) = ease(*v - to, self.rate[k], years, if k == GROWN { GROW } else { TAU });
            (*v, self.rate[k]) = (to + off, rate);
        }
        self.shape = Shape::of(now);
    }
}

/// Liegt unter dem Fächer noch etwas über dem Meer?
fn plate_below(input: &Input, s: &Shape) -> bool {
    let c = cells(input, s.centre);
    around(input, c, s.half[0].max(s.half[1]) / input.cell).filter(|&k| input.h[k] > input.sea).count()
        >= PLATE_CELLS / 2
}

fn cells(input: &Input, p: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|c| (p[c] - input.origin[c]) / input.cell)
}

fn unit(v: [f32; 2]) -> Option<[f32; 2]> {
    let l = v[0].hypot(v[1]);
    (l > 1e-6).then(|| [v[0] / l, v[1] / l])
}

fn add(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + b[0] * t, a[1] + b[1] * t]
}

/// Quadratischer Bogen von `a` über `b` nach `c`.
fn bow([a, b, c]: [[f32; 2]; 3], t: f32) -> [f32; 2] {
    [0, 1].map(|k| lerp(lerp(a[k], b[k], t), lerp(b[k], c[k], t), t))
}

/// Mündung ins Meer: letzter Punkt an Land, Richtung dort, Breite.
fn mouth(input: &Input, run: &[Station]) -> Option<([f32; 2], [f32; 2], f32)> {
    let end = run.last().filter(|s| s.discharge >= MIN_Q && s.speed > 0.0)?;
    if !around(input, cells(input, end.pos), 3.0).any(|k| input.h[k] < input.sea) {
        return None;
    }
    let last = run.iter().rposition(|s| s.open > 0.5)?;
    let at = &run[last];
    let width = at.half[0] + at.half[1];
    let before = run[..last].iter().rev().find(|s| at.s - s.s > 2.0 * width).unwrap_or(&run[0]);
    Some((at.pos, unit([at.pos[0] - before.pos[0], at.pos[1] - before.pos[1]])?, width))
}

/// Die Fächer, die Flüsse und Platten dieses Stands ergeben, ausgewachsen.
fn shapes(input: &Input, rivers: &[Vec<Station>]) -> Vec<Shape> {
    let mouths: Vec<_> = rivers.iter().filter_map(|run| mouth(input, run)).collect();
    (0..mouths.len()).filter_map(|k| shape(input, &mouths, k)).collect()
}

/// Ragt die Platte aus dem Meer, und liegt es rings um sie? Eine Untiefe ist noch keine Insel, ein Saum am Ufer oder eine
/// verlandete Bucht keine mehr.
fn island(input: &Input, plate: &[usize]) -> bool {
    let up = |k: usize| input.h[k] - input.sea;
    let dry = plate.iter().filter(|&&k| up(k) > 0.0).count();
    let place = |k: usize| [(k % input.n) as f32, (k / input.n) as f32];
    let mut ring: Vec<usize> = plate.iter().flat_map(|&k| around(input, place(k), 2.0)).collect();
    ring.sort_unstable();
    ring.dedup();
    let mut own = vec![false; input.n * input.n];
    plate.iter().for_each(|&k| own[k] = true);
    ring.retain(|&k| !own[k]);
    let open = ring.iter().filter(|&&k| up(k) < PLATE[0]).count();
    2 * dry >= plate.len() && 3 * open >= 2 * ring.len()
}

fn shape(input: &Input, mouths: &[([f32; 2], [f32; 2], f32)], own: usize) -> Option<Shape> {
    let (mouth, heading, width) = mouths[own];
    let at = cells(input, mouth);
    let place = |k: usize| [(k % input.n) as f32, (k / input.n) as f32];
    let up = |k: usize| input.h[k] - input.sea;
    // Seewärts: Lauf und Schwerpunkt des Meers ringsum zu gleichen Teilen, wie die Sim ihre Strahlen richtet.
    let sea = around(input, at, 8.0).filter(|&k| up(k) < PLATE[1]).map(place);
    let sea = sea.fold([0.0; 2], |sum, p| [sum[0] + p[0] - at[0], sum[1] + p[1] - at[1]]);
    let out = add(heading, unit(sea).unwrap_or(heading), 1.0);
    let nearest = |p: [f32; 2]| {
        let far = |m: &([f32; 2], [f32; 2], f32)| dist(cells(input, m.0), p) - 1.5 * m.2 / input.cell;
        (0..mouths.len()).min_by(|&a, &b| far(&mouths[a]).total_cmp(&far(&mouths[b])))
    };
    let mine = |k: &usize| {
        let p = place(*k);
        let ahead = (p[0] - at[0]) * out[0] + (p[1] - at[1]) * out[1] > 0.0;
        // Ein Strand gehört zum Land dahinter.
        let beach = || around(input, p, 3.0).any(|k| up(k) > 0.25);
        (PLATE[0]..PLATE[1]).contains(&up(*k)) && ahead && !beach() && nearest(p) == Some(own)
    };
    let flat: Vec<usize> = around(input, at, REACH).filter(mine).collect();
    let mut left = vec![false; input.n * input.n];
    flat.iter().for_each(|&k| left[k] = true);
    // Zusammenhängende Platten. Die größte zählt, eine ferne weniger.
    let mut best: (f32, Vec<usize>) = (0.0, Vec::new());
    for &start in flat.iter().rev() {
        if !std::mem::take(&mut left[start]) {
            continue;
        }
        let (mut plate, mut next) = (vec![start], 0);
        while next < plate.len() {
            let p = place(plate[next]);
            next += 1;
            plate.extend(around(input, p, 1.5).filter(|&k| std::mem::take(&mut left[k])));
        }
        let size: f32 = plate.iter().map(|&k| (-dist(place(k), at) / 12.0).exp()).sum();
        if plate.len() >= PLATE_CELLS && size > best.0 && island(input, &plate) {
            best = (size, plate);
        }
    }
    let plate = best.1;
    if plate.is_empty() {
        return None;
    }
    let mean = |f: &dyn Fn([f32; 2]) -> f32| plate.iter().map(|&k| f(place(k))).sum::<f32>() / plate.len() as f32;
    let centre = [mean(&|p| p[0]), mean(&|p| p[1])];
    let along = unit([centre[0] - at[0], centre[1] - at[1]])?;
    // Läuft der Fluss von ihr weg, hat ein anderer sie aufgeschüttet.
    if along[0] * heading[0] + along[1] * heading[1] < -0.3 {
        return None;
    }
    let spread = |axis: [f32; 2]| {
        // Halbachse einer gleichmäßig gefüllten Ellipse.
        let far = |p: [f32; 2]| (p[0] - centre[0]) * axis[0] + (p[1] - centre[1]) * axis[1];
        2.0 * mean(&|p| far(p).powi(2)).sqrt() * input.cell
    };
    let half = [spread(along), spread([-along[1], along[0]])];
    // Ein flacher Streifen entlang der Küste ist keine Mündungsplatte.
    if half[0].min(half[1]) < 2.2 * input.cell || half[0].max(half[1]) > 2.8 * half[0].min(half[1]) {
        return None;
    }
    let centre = [0, 1].map(|c| input.origin[c] + centre[c] * input.cell);
    let mut shape = Shape {
        mouth,
        heading,
        centre,
        half,
        width,
        flow: 1.0,
        grown: 1.0,
        spit: [[0.9, 1.0, 0.0]; 2],
        arm: [[0.0, 1.2, 0.0]; 3],
    };
    let frame = Frame::new(&shape);
    shape.spit = [-1.0, 1.0].map(|side| spit(input, &frame, side));
    Some(shape)
}

/// Achsen eines Fächers: `along` zeigt von der Mündung zur Mitte der Platte, `across` nach rechts davon.
struct Frame {
    shape: Shape,
    along: [f32; 2],
    across: [f32; 2],
    /// Abstand der Mitte von der Mündung.
    far: f32,
}

impl Frame {
    fn new(s: &Shape) -> Frame {
        let along = unit([s.centre[0] - s.mouth[0], s.centre[1] - s.mouth[1]]).unwrap_or(s.heading);
        Frame { shape: *s, along, across: [-along[1], along[0]], far: dist(s.centre, s.mouth) }
    }

    /// Ort zu Längs- und Querabstand von der Mitte in Halbachsen.
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let s = &self.shape;
        add(add(s.centre, self.along, x * s.half[0]), self.across, y * s.half[1])
    }

    /// Wo die Sandzunge einer Seite an der Platte beginnt, und wohin sie zeigt.
    fn spit(&self, side: f32, angle: f32) -> ([f32; 2], [f32; 2]) {
        let to = add([-angle.cos() * self.along[0], -angle.cos() * self.along[1]], self.across, side * angle.sin());
        (self.at(-0.40, 0.62 * side), to)
    }
}

/// Der kürzeste flache Weg von der Platte ans Land auf einer Seite: Winkel, Länge, Stärke.
fn spit(input: &Input, frame: &Frame, side: f32) -> [f32; 3] {
    let try_ = |angle: f32| {
        let (from, to) = frame.spit(side, angle);
        let (mut deep, mut wet) = (0.0f32, false);
        for step in 1..50 {
            let length = 0.5 * step as f32 * input.cell;
            let p = cells(input, add(from, to, length));
            let up = input.sample(&input.h, p[0], p[1]) - input.sea;
            wet |= up < -0.03;
            deep = deep.max(-up);
            if wet && up > 0.0 {
                let cost = length / input.cell + 20.0 * (deep - 0.3).max(0.0) + 12.0 * (0.7 - angle).max(0.0);
                return Some((cost, [angle, length, 1.0 - smoothstep(SHALLOW[0], SHALLOW[1] + 0.1, deep)]));
            }
        }
        None
    };
    let angles = (0..10).map(|k| 0.20 + 0.15 * k as f32);
    angles.filter_map(try_).min_by(|a, b| a.0.total_cmp(&b.0)).map_or([0.9, 1.0, 0.0], |best| best.1)
}

/// Rinne oder Sandzunge: Punkte mit Halbbreite und Tiefe.
type Way = Vec<([f32; 2], f32, f32)>;

/// Abstand zum Weg, Halbbreite und Tiefe dort.
fn beside(way: &Way, p: [f32; 2]) -> (f32, f32, f32) {
    let mut best = (f32::MAX, 0.0, 0.0);
    for w in way.windows(2) {
        let (a, b) = (w[0], w[1]);
        let e = [b.0[0] - a.0[0], b.0[1] - a.0[1]];
        let t =
            (((p[0] - a.0[0]) * e[0] + (p[1] - a.0[1]) * e[1]) / (e[0] * e[0] + e[1] * e[1]).max(1e-9)).clamp(0.0, 1.0);
        let d = dist(add(a.0, e, t), p);
        if d < best.0 {
            best = (d, lerp(a.1, b.1, t), lerp(a.2, b.2, t));
        }
    }
    best
}

/// Seite des stärksten Arms, wie weit die Platte für einen dritten Arm reicht (0…1), Richtungen der drei Arme.
///
/// Auf einer kleinen Platte teilt sich der Fluss um eine Bank in der Mitte. Auf einer größeren läuft der stärkste Arm fast
/// geradeaus, der zweite zur einen Seite, der dritte zweigt weiter unten ab.
fn spread(seed: u32, s: &Shape) -> (f32, f32, [f32; 3]) {
    let luck = |k: i32| 2.0 * hash(k, 3, seed) - 1.0;
    let side = if luck(0) > 0.0 { 1.0 } else { -1.0 };
    let third = smoothstep(0.75, 1.2, (s.half[0] * s.half[1]).sqrt());
    let turns = [lerp(0.55, 0.28, third), -lerp(0.65, 0.95, third), 1.25];
    (side, third, [0, 1, 2].map(|k| side * (turns[k] + 0.18 * luck(2 + k as i32))))
}

/// Wo die Arme das offene Wasser erreichen: Richtung, Ende in Halbachsen, Stärke. Durch Land gräbt sich keiner, er weicht aus.
fn arms_to_sea(input: &Input, seed: u32, s: &Shape) -> [[f32; 3]; 3] {
    let frame = Frame::new(s);
    let (_, third, angles) = spread(seed, s);
    let end = |angle: f32| {
        let up = |far: f32| {
            let c = cells(input, frame.at(far * angle.cos(), far * angle.sin()));
            input.sample(&input.h, c[0], c[1]) - input.sea
        };
        let far = (0..26).map(|i| 0.1 * i as f32);
        let end = far.clone().find(|&far| far > 0.6 && up(far) < -0.10)?;
        let free = far.take_while(|&far| far < end).all(|far| up(far) < PLATE[1]);
        free.then_some([angle, end + 0.15])
    };
    [0, 1, 2].map(|k| {
        let on = if k == 2 { third } else { 1.0 };
        let ways = [0.0, 0.2, -0.2, 0.4, -0.4].map(|turn| angles[k] + turn);
        ways.into_iter().find_map(end).map_or([angles[k], 1.2, 0.0], |[angle, far]| [angle, far, on])
    })
}

/// Hauptrinne und Arme eines Fächers.
fn ways(fan: &Fan) -> (Way, Vec<Way>) {
    let (s, frame) = (&fan.shape, Frame::new(&fan.shape));
    let luck = |k: i32| 2.0 * hash(k, 3, fan.seed) - 1.0;
    let (side, third, _) = spread(fan.seed, s);
    let shares: [f32; 3] = std::array::from_fn(|k| [0.5, 0.3, 0.2][k] * s.arm[k][2].max(0.0));
    let all = shares.iter().sum::<f32>().max(1e-3);
    let mut widths = shares.map(|q| s.width * (q / all).sqrt());
    // Mehr als ein gutes Drittel der Platte nehmen sie nicht ein, sonst bliebe kein Land.
    let fit = (lerp(0.55, 0.75, third) * s.half[1] / widths.iter().sum::<f32>()).min(1.0);
    widths.iter_mut().for_each(|w| *w *= fit);
    let start = widths.iter().fold(0.0f32, |a, w| a.hypot(*w)).max(0.4 * s.width);
    let apex = frame.at(-(0.62f32.min(0.8 * frame.far / s.half[0])), 0.12 * luck(1));
    let turn = add(s.mouth, s.heading, 0.45 * dist(s.mouth, apex));
    let trunk = (0..=12).map(|i| {
        let t = i as f32 / 12.0;
        let width = lerp(0.8 * s.width, start, smoothstep(0.0, 0.8, t));
        (bow([s.mouth, turn, apex], t), 0.5 * width, TRUNK * lerp(0.35, 1.0, s.flow))
    });
    let trunk: Way = trunk.collect();
    let arm = |from: [f32; 2], via: [f32; 2], k: usize| -> Way {
        let (width, [angle, far, _]) = (widths[k], s.arm[k]);
        let to = frame.at(far * angle.cos(), far * angle.sin());
        let length = dist(from, to);
        let off = [-(to[1] - from[1]) / length.max(1e-3), (to[0] - from[0]) / length.max(1e-3)];
        (0..=20)
            .map(|i| {
                let t = i as f32 / 20.0;
                let sway = 0.07 * length * (6.0 * t + 3.0 * luck(10 + k as i32)).sin();
                let sway = sway * smoothstep(0.0, 0.3, t) * (1.0 - t);
                // Zum Meer hin wird er breiter und flacher.
                let wide = width * (1.0 + 0.5 * t.powi(3));
                let depth = (0.10 + 0.14 * width) * (1.0 - 0.35 * t) * lerp(0.35, 1.0, s.flow);
                (add(bow([from, via, to], t), off, sway), 0.5 * wide, depth * smoothstep(0.0, 0.12, width))
            })
            .collect()
    };
    let main = arm(apex, frame.at(-0.1, lerp(0.42, 0.10, third) * side), 0);
    let second = arm(apex, frame.at(-0.25, -0.42 * side), 1);
    let last = arm(main[6].0, frame.at(0.05, 0.42 * side), 2);
    (trunk, [main, second, last].into_iter().zip(widths).filter(|(_, w)| *w > 0.01).map(|(arm, _)| arm).collect())
}

/// Stetiges Minimum, Übergang über `soft`.
fn blend_min(a: f32, b: f32, soft: f32) -> f32 {
    let t = (0.5 + 0.5 * (b - a) / soft).clamp(0.0, 1.0);
    lerp(b, a, t) - soft * t * (1.0 - t)
}

/// Umgebung eines Fächers in Zellen der Sim: geglättete Höhe über dem Meer, Abstand zum Rand des Flachen (Welt, + innen),
/// wie sehr dort der Pinsel gewirkt hat (0…1).
struct Patch {
    from: [usize; 2],
    n: usize,
    up: Vec<f32>,
    inside: Vec<f32>,
    touched: Vec<f32>,
}

impl Patch {
    fn new(input: &Input, built: &Built) -> Option<Patch> {
        let s = &built.fan.shape;
        let mut places = built.beside_plate();
        places.push((s.centre, 1.8 * s.half[0].max(s.half[1]) + 1.2));
        let edge = |c: usize, sign: f32| places.iter().map(move |(p, r)| sign * cells(input, *p)[c] + r / input.cell);
        let low = [0, 1].map(|c| (-edge(c, -1.0).fold(f32::MIN, f32::max)).max(0.0) as usize);
        let high = [0, 1].map(|c| edge(c, 1.0).fold(f32::MIN, f32::max).max(0.0) as usize + 2);
        let n = (high[0].checked_sub(low[0])?).max(high[1].checked_sub(low[1])?).min(input.n);
        let from = low.map(|v| v.min(input.n - n));
        let cell = |k: usize| (from[1] + k / n) * input.n + from[0] + k % n;
        let raw: Vec<f32> = (0..n * n).map(|k| (input.h[cell(k)] - input.sea).clamp(-3.0, 1.0)).collect();
        let touched: Vec<f32> = (0..n * n).map(|k| input.disturb.get(cell(k)).copied().unwrap_or(0.0)).collect();
        // Zweimal ein Viertel, ein Halb, ein Viertel je Achse: Die Treppen der Zellen verschwinden.
        let soften = |a: &[f32]| -> Vec<f32> {
            let line = |a: &[f32], k: usize, d: usize, i: usize| {
                0.25 * a[if i > 0 { k - d } else { k }] + 0.5 * a[k] + 0.25 * a[if i + 1 < n { k + d } else { k }]
            };
            let rows: Vec<f32> = (0..n * n).map(|k| line(a, k, 1, k % n)).collect();
            (0..n * n).map(|k| line(&rows, k, n, k / n)).collect()
        };
        let up = soften(&soften(&raw));
        // Neben tiefem Wasser zöge das Glätten den Rand der Platte weit nach innen.
        let shallow: Vec<f32> = raw.iter().map(|up| up.clamp(SHOAL, PLATE[1])).collect();
        let edge: Vec<f32> = soften(&soften(&shallow)).iter().map(|v| v + 0.04).collect();
        let inside = signed_distance(n, &edge, 40.0).into_iter().map(|d| d * input.cell).collect();
        Some(Patch { from, n, up, inside, touched: soften(&touched) })
    }

    fn sample(&self, a: &[f32], c: [f32; 2]) -> f32 {
        let m = self.n as f32 - 1.001;
        let [x, z] = [0, 1].map(|k| (c[k] - self.from[k] as f32).clamp(0.0, m));
        let (i, j, u, v) = (x as usize, z as usize, x.fract(), z.fract());
        let at = |i: usize, j: usize| a[j * self.n + i];
        lerp(lerp(at(i, j), at(i + 1, j), u), lerp(at(i, j + 1), at(i + 1, j + 1), u), v)
    }
}

/// Höhe über dem Meer und Deckung eines Fächers an einem Ort.
struct Built<'a> {
    fan: &'a Fan,
    frame: Frame,
    trunk: Way,
    arms: Vec<Way>,
    spits: [Way; 2],
    size: f32,
}

impl Built<'_> {
    fn new(fan: &Fan) -> Built<'_> {
        let s = &fan.shape;
        let frame = Frame::new(s);
        let (trunk, arms) = ways(fan);
        let spits = [0, 1].map(|k| {
            let ([angle, length, _], side) = (s.spit[k], 2.0 * k as f32 - 1.0);
            let (from, to) = frame.spit(side, angle);
            let end = add(from, to, length + 0.25);
            // Ein flacher Bogen, zum Meer hin gewölbt.
            let via = add(add(from, to, 0.55 * length), add(frame.along, frame.across, side), 0.16 * length);
            (0..=14).map(|i| (bow([from, via, end], i as f32 / 14.0), lerp(0.30, 0.20, i as f32 / 14.0), 0.0)).collect()
        });
        Built { fan, frame, trunk, arms, spits, size: (s.half[0] * s.half[1]).sqrt() }
    }

    /// Orte und Umkreise, die der Fächer neben seiner Platte deckt: Rinnen, Sandzungen, der Strand an der Mündung.
    fn beside_plate(&self) -> Vec<([f32; 2], f32)> {
        let ways = self.arms.iter().chain(&self.spits).chain([&self.trunk]).flatten();
        let mut out: Vec<_> = ways.map(|&(at, half, _)| (at, half + BESIDE)).collect();
        out.push((self.fan.shape.mouth, self.fan.shape.width + BEACH));
        out
    }

    fn at(&self, p: [f32; 2], base: f32, inside: f32, touched: f32) -> (f32, f32) {
        let (s, f) = (&self.fan.shape, &self.frame);
        let e = [p[0] - s.centre[0], p[1] - s.centre[1]];
        let x = (e[0] * f.along[0] + e[1] * f.along[1]) / s.half[0];
        let y = (e[0] * f.across[0] + e[1] * f.across[1]) / s.half[1];
        // Echtes Land und tiefes Wasser bleiben, wie sie sind, ebenso, was der Pinsel geformt hat.
        let gate = (1.0 - smoothstep(LAND[0], LAND[1], base)) * smoothstep(-1.2, -0.8, base);
        let gate = gate * (1.0 - smoothstep(0.1, 0.4, touched));
        if gate <= 0.0 {
            return (0.0, 0.0);
        }
        let plate = 1.0 - smoothstep(EDGE[0], EDGE[1], x.hypot(y));
        let (trunk, trunk_half, trunk_deep) = beside(&self.trunk, p);
        let corridor = 1.0 - smoothstep(trunk_half + 0.2, trunk_half + BESIDE, trunk);
        let tongues = [0, 1].map(|k| {
            let (d, half, _) = beside(&self.spits[k], p);
            (d, half, s.spit[k][2])
        });
        let arms: Vec<_> = self.arms.iter().map(|arm| beside(arm, p)).collect();
        let bank = arms.iter().map(|&(d, half, _)| (d - half).max(0.0)).fold(f32::MAX, f32::min);
        let corridor = corridor.max(1.0 - smoothstep(0.2, BESIDE, bank));
        let near = tongues
            .iter()
            .map(|&(d, half, on)| on * (1.0 - smoothstep(half + 0.15, half + 0.5, d)))
            .fold(0.0, f32::max);
        // Der Sand zu beiden Seiten der Mündung ist in der Sim aus ganzen Zellen gesetzt.
        let beach = 1.0 - smoothstep(s.width + 0.5, s.width + BEACH, dist(p, s.mouth));
        let on = s.grown * plate.max(corridor * s.flow).max(near).max(beach) * gate;
        if on <= 0.0 {
            return (0.0, 0.0);
        }
        // Bänke: Zum Meer hin laufen sie lang und flach aus, an den Flanken kürzer. Das Muster folgt den Stromlinien, die
        // vom ersten Abzweig aus fächern.
        let apex = self.trunk.last().expect("Hauptrinne").0;
        let r = [p[0] - apex[0], p[1] - apex[1]];
        let ahead = r[0] * f.along[0] + r[1] * f.along[1];
        let turn = (r[0] * f.across[0] + r[1] * f.across[1]).atan2(ahead + 0.6 * self.size);
        let far = r[0].hypot(r[1]) / self.size;
        let streak =
            |long: f32, wide: f32, k: u32| noise(far * long + 5.0, turn * wide + 9.0, self.fan.seed.wrapping_add(k));
        let seaward = smoothstep(-0.4, 0.9, x);
        let taper = s.half[0].min(s.half[1]).min(1.0) * lerp(0.20, 0.70, seaward);
        let bays = 0.34 * streak(1.3, 3.2, 1) + 0.20 * streak(3.0, 8.0, 2) + 0.12 * streak(7.0, 19.0, 5);
        // Neben den Armen stößt das Land vor, dazwischen bleiben Buchten.
        let ahead = 0.30 * (1.0 - smoothstep(0.04, 0.22, bank / self.size)) - 0.12;
        let rise = smoothstep(0.0, 1.0, inside / taper + bays * lerp(0.6, 1.0, seaward) + ahead * seaward);
        let bumps = 0.5 + 0.5 * streak(3.6, 11.0, 3);
        let bank = SHOAL + (lerp(0.45, 1.0, bumps) * BANK - SHOAL) * rise;
        // Vor den Bänken fällt der Grund wieder auf den Meeresboden ab.
        let foot = smoothstep(-0.7, -0.1, inside) * smoothstep(-0.9, -0.3, base);
        let mut up = lerp(base, bank, plate * foot);
        for (k, (d, half, strength)) in tongues.into_iter().enumerate() {
            let wavy = 0.35 * streak(2.6, 5.0, 4) + 0.1;
            // Eine der beiden ist nur eine Kette von Bänken.
            let weak = (hash(k as i32, 0, self.fan.seed) < hash(1 - k as i32, 0, self.fan.seed)) as u32 as f32;
            let crest = 0.05 * (1.0 - wavy.abs()) - (0.05 - SHOAL) * (d / (1.5 * half * (1.0 + wavy))).powi(2).min(4.0);
            // Über tieferem Wasser taucht sie ab.
            let crest = crest - 0.4 * smoothstep(SHALLOW[0], SHALLOW[1], -base) - 0.4 * (1.0 - strength);
            let crest = crest - weak * 0.10 * smoothstep(-0.2, 0.35, streak(3.5, 2.0, 6));
            up = up.max(crest);
        }
        // Zuletzt die Rinnen: Nichts sperrt sie.
        let cut = |up: f32, (d, half, deep): (f32, f32, f32)| {
            blend_min(up, deep * ((d / half.max(0.02)).powi(2) - 1.0), 0.02)
        };
        for arm in arms {
            up = lerp(up, cut(up, arm), s.flow.max(plate));
        }
        up = lerp(up, cut(up, (trunk, trunk_half, trunk_deep)), s.flow.max(plate));
        (up, on)
    }
}

fn relief(input: &Input, fans: &[Fan]) -> Relief {
    if fans.is_empty() {
        return Relief::default();
    }
    let size = FINE * input.n;
    let mut out = vec![[0.0f32; 2]; size * size];
    // Verlassene zuerst: Wo zwei sich überdecken, gilt der, der Wasser führt.
    let mut order: Vec<&Fan> = fans.iter().collect();
    order.sort_by(|a, b| a.shape.flow.total_cmp(&b.shape.flow));
    for fan in order {
        let built = Built::new(fan);
        let Some(patch) = Patch::new(input, &built) else { continue };
        for j in 0..FINE * patch.n {
            for i in 0..FINE * patch.n {
                let t = [FINE * patch.from[0] + i, FINE * patch.from[1] + j];
                let c = t.map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
                let p = [0, 1].map(|k| input.origin[k] + c[k] * input.cell);
                let [base, inside, touched] = [&patch.up, &patch.inside, &patch.touched].map(|a| patch.sample(a, c));
                let (up, on) = built.at(p, base, inside, touched);
                if on > 0.0 {
                    let v = &mut out[t[1] * size + t[0]];
                    *v = [lerp(v[0], up, on), lerp(v[1], 1.0, on)];
                }
            }
        }
    }
    Relief { size, data: out.into_iter().map(|v| v.map(half_bits)).collect() }
}

#[cfg(test)]
mod tests {
    use super::super::still::StillWater;
    use super::super::tests::from_half;
    use super::*;

    const N: usize = 200;
    const CELL: f32 = 0.16;
    /// Küste (Spalte) und Lauf des Flusses (Zeile).
    const COAST: f32 = 80.0;
    const ROW: f32 = 100.0;

    /// Mitte und Halbachsen in Zellen.
    type Plate = Option<([f32; 2], [f32; 2])>;

    /// Küste mit Land links und Meer rechts, davor eine Platte. Zwischen ihr und der Küste
    /// ist es `strait` tief.
    fn world(plate: Plate, strait: f32) -> Input {
        let up = |i: usize, j: usize| {
            let (x, z) = (i as f32, j as f32);
            if let Some((c, half)) = plate
                && ((x - c[0]) / half[0]).hypot((z - c[1]) / half[1]) < 1.0
            {
                return 0.02;
            }
            match x - COAST {
                off if off <= 0.0 => 0.03 - 0.06 * off,
                off => -(0.15 * off).min(strait).max(0.12 * (off - 12.0)).min(3.0),
            }
        };
        let h: Vec<f32> = (0..N * N).map(|k| up(k % N, k / N)).collect();
        Input {
            n: N,
            cell: CELL,
            origin: [0.0; 2],
            sea: 0.0,
            filled: h.clone(),
            ice: vec![0.0; N * N],
            h,
            floodplain: vec![false; N * N],
            area: Vec::new(),
            receiver: Vec::new(),
            disturb: Vec::new(),
        }
    }

    /// Fluss, der auf der Zeile `row` ins Meer mündet und dort ausläuft.
    fn river(row: f32, discharge: f32) -> Vec<Station> {
        (0..120)
            .map(|i| {
                let x = COAST - 50.0 + 0.45 * i as f32;
                Station {
                    pos: [x * CELL, row * CELL],
                    tan: [1.0, 0.0],
                    s: 0.45 * CELL * i as f32,
                    discharge,
                    half: [0.35; 2],
                    depth: 0.15,
                    speed: 0.4,
                    open: if x < COAST { 1.0 } else { 0.0 },
                    ..Station::default()
                }
            })
            .collect()
    }

    const PLATE: Plate = Some(([COAST + 17.0, ROW], [9.0, 8.0]));

    /// Höhe über dem Meer mit Fächer, je halbe Zelle.
    fn ground(input: &Input, relief: &Relief) -> Vec<f32> {
        let size = FINE * N;
        let sim = |t: usize| {
            let c = [t % size, t / size].map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
            input.sample(&input.h, c[0], c[1])
        };
        (0..size * size)
            .map(|t| {
                let [up, on] = relief.data.get(t).map_or([0.0; 2], |v| v.map(from_half));
                up + (1.0 - on) * sim(t)
            })
            .collect()
    }

    /// Texel eines Orts.
    fn texel(p: [f32; 2]) -> usize {
        let t = p.map(|v| ((v / CELL + 0.5) * FINE as f32) as usize);
        t[1] * FINE * N + t[0]
    }

    /// Zusammenhängende Flächen, in denen `is` gilt.
    fn areas(is: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
        super::super::still::areas(FINE * N, is)
    }

    /// Ort eines Texels in Halbachsen der Platte.
    fn on_plate(fan: &Fan, t: usize) -> [f32; 2] {
        let size = FINE * N;
        let p = [t % size, t / size].map(|t| ((t as f32 + 0.5) / FINE as f32 - 0.5) * CELL);
        let (s, f) = (&fan.shape, Frame::new(&fan.shape));
        let e = [p[0] - s.centre[0], p[1] - s.centre[1]];
        [(e[0] * f.along[0] + e[1] * f.along[1]) / s.half[0], (e[0] * f.across[0] + e[1] * f.across[1]) / s.half[1]]
    }

    fn fan(row: f32, plate: Plate, strait: f32) -> (Input, Memory, Vec<f32>) {
        let (input, mut memory) = (world(plate, strait), Memory::default());
        let relief = shown(&mut memory, &input, 1000.0, &[river(row, 9000.0)]);
        let up = ground(&input, &relief);
        (input, memory, up)
    }

    fn shown(memory: &mut Memory, input: &Input, year: f64, rivers: &[Vec<Station>]) -> Relief {
        memory.step(input, year, rivers);
        memory.relief(input)
    }

    /// Verschiedene Mündungen, also verschiedener Zufall.
    fn places() -> impl Iterator<Item = (f32, Plate)> {
        (0..12).map(|k| {
            let row = 48.0 + 9.0 * k as f32;
            (row, Some(([COAST + 17.0, row + (k % 5) as f32 - 2.0], [8.0 + (k % 3) as f32, 7.0 + (k % 4) as f32])))
        })
    }

    /// Von der Mündung führt Wasser durch jeden Arm bis ins Meer, und zwischen ihnen liegt Land.
    #[test]
    fn the_river_divides_and_every_arm_reaches_the_sea() {
        for (row, plate) in places() {
            let (_, memory, up) = fan(row, plate, 0.3);
            assert_eq!(memory.fans.len(), 1, "Zeile {row}");
            let fan = &memory.fans[0];
            // Nur über die Platte: Außen herum kommt Wasser immer an.
            let inside = |t: usize| {
                let [x, y] = on_plate(fan, t);
                x < 0.0 && y.abs() < 0.45 || x.hypot(y) < 1.0
            };
            let water = areas(|t| up[t] < -0.04 && inside(t));
            let main = water.iter().find(|a| a.contains(&texel(add(fan.shape.mouth, fan.shape.heading, 0.3))));
            let main = main.unwrap_or_else(|| panic!("Zeile {row}: die Mündung ist gesperrt"));
            let arms = ways(fan).1;
            let open = arms.iter().filter(|arm| {
                let last = arm.iter().rev().map(|w| texel(w.0)).find(|&t| inside(t));
                last.is_some_and(|t| main.contains(&t))
            });
            assert!(arms.len() >= 2 && open.count() == arms.len(), "Zeile {row}: ein Arm ist gesperrt");
            let banks = areas(|t| up[t] > 0.0 && inside(t));
            assert!(banks.iter().filter(|a| a.len() > 15).count() >= 2, "Zeile {row}: keine Bänke");
        }
    }

    /// Die Bänke liegen längs zu dem Wasser, das sie umströmt.
    #[test]
    fn banks_lie_along_the_flow() {
        let mut turned = Vec::new();
        for (row, plate) in places() {
            let (_, memory, up) = fan(row, plate, 0.3);
            let fan = &memory.fans[0];
            let apex = ways(fan).0.last().unwrap().0;
            let ahead = |t: usize| {
                let [x, y] = on_plate(fan, t);
                x > -0.35 && x.hypot(y) < 1.3
            };
            for bank in areas(|t| up[t] > 0.0 && ahead(t)).iter().filter(|a| a.len() > 25) {
                let place = |t: usize| [t % (FINE * N), t / (FINE * N)].map(|t| t as f32);
                let mean =
                    |f: &dyn Fn([f32; 2]) -> f32| bank.iter().map(|&t| f(place(t))).sum::<f32>() / bank.len() as f32;
                let c = [mean(&|p| p[0]), mean(&|p| p[1])];
                let of = |a: usize, b: usize| mean(&|p| (p[a] - c[a]) * (p[b] - c[b]));
                let long = 0.5 * (2.0 * of(0, 1)).atan2(of(0, 0) - of(1, 1));
                let from = apex.map(|v| (v / CELL + 0.5) * FINE as f32 - 0.5);
                let flow = (c[1] - from[1]).atan2(c[0] - from[0]);
                turned.push((long - flow).sin().abs().asin());
            }
        }
        turned.sort_by(f32::total_cmp);
        let middle = turned[turned.len() / 2].to_degrees();
        assert!(turned.len() > 20 && middle < 30.0, "{} Bänke, im Mittel um {middle}° gedreht", turned.len());
    }

    /// Über tiefem Wasser entsteht kein Land, auch nicht als Sandzunge. Wo es zwischen Platte und Küste flach ist, reicht
    /// eine bis ans Land.
    #[test]
    fn spits_cross_the_shallows_but_never_deep_water() {
        let mut joined = 0;
        for (row, plate) in places() {
            let shallow = fan(row, plate, 0.3);
            let deep = fan(row, plate, 1.4);
            for (input, _, up) in [&shallow, &deep] {
                let before = ground(input, &Relief::default());
                let new = (0..up.len()).filter(|&t| up[t] > 0.0 && before[t] < -SHALLOW[1]).count();
                assert_eq!(new, 0, "Zeile {row}: Land über tiefem Wasser");
            }
            // Vom Strand aus zu Fuß auf die Platte.
            let reached = |(input, memory, up): &(Input, Memory, Vec<f32>)| {
                let coast = texel([(COAST - 10.0) * input.cell, 5.0 * input.cell]);
                let land = areas(|t| up[t] > 0.0);
                let land = land.iter().find(|a| a.contains(&coast)).expect("Festland");
                land.iter().any(|&t| on_plate(&memory.fans[0], t).iter().fold(0.0f32, |a, v| a.hypot(*v)) < 0.8)
            };
            joined += reached(&shallow) as u32;
            assert!(!reached(&deep), "Zeile {row}: Sandzunge über tiefem Wasser");
        }
        assert!(joined >= 8, "nur {joined} von 12 Platten hängen an der Küste");
    }

    /// Eine Insel ohne Fluss, ein Fluss ohne Insel, ein Bach vor einer Insel: Alles bleibt dem Muster des Shaders.
    #[test]
    fn only_a_river_with_a_plate_has_a_delta() {
        let relief =
            |plate, rivers: &[Vec<Station>]| shown(&mut Memory::default(), &world(plate, 0.3), 1000.0, rivers).data;
        assert!(relief(PLATE, &[]).is_empty());
        assert!(relief(None, &[river(ROW, 9000.0)]).is_empty());
        assert!(relief(PLATE, &[river(ROW, 700.0)]).is_empty());
        assert!(!relief(PLATE, &[river(ROW, 9000.0)]).is_empty());
        // Neben einem Delta bleibt eine zweite Insel, wie sie ist.
        let far = [COAST + 25.0, ROW + 60.0];
        let mut input = world(PLATE, 0.3);
        (0..N * N).filter(|k| dist([(k % N) as f32, (k / N) as f32], far) < 8.0).for_each(|k| input.h[k] = 0.02);
        let data = shown(&mut Memory::default(), &input, 1000.0, &[river(ROW, 9000.0)]).data;
        assert_eq!(data[texel(far.map(|c| c * CELL))], [0; 2]);
    }

    /// Was der Pinsel auf einem Delta aufschüttet oder abträgt, bleibt zu sehen.
    #[test]
    fn a_stroke_on_a_delta_stays_visible() {
        let mut input = world(PLATE, 0.3);
        let at = [COAST + 20.0, ROW + 2.0];
        let near = |k: usize, r: f32| dist([(k % N) as f32, (k / N) as f32], at) < r;
        input.disturb = (0..N * N).map(|k| near(k, 4.0) as u32 as f32).collect();
        (0..N * N).filter(|&k| near(k, 4.0)).for_each(|k| input.h[k] = 0.09);
        let up = ground(&input, &shown(&mut Memory::default(), &input, 1000.0, &[river(ROW, 9000.0)]));
        let there = up[texel(at.map(|c| c * CELL))];
        assert!((there - 0.09).abs() < 1e-3, "gezeigt {there}");
    }

    /// Größter Unterschied der Höhe zwischen zwei Ständen.
    fn apart(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    /// Die Platte wächst, die Mündung wandert: Von Stand zu Stand ändert sich das Relief nur wenig. Ohne Gedächtnis sprängen
    /// die Arme.
    #[test]
    fn a_delta_changes_little_from_state_to_state() {
        let state = |k: usize| {
            let grown = k as f32 / 30.0;
            let plate = Some(([COAST + 16.0 + 3.0 * grown, ROW + 3.0 * grown], [7.0 + 3.0 * grown, 6.0 + 4.0 * grown]));
            (world(plate, 0.3), river(ROW - 1.0 + (k / 6) as f32, 9000.0))
        };
        let (mut memory, mut was) = (Memory::default(), None::<(Input, [Vec<f32>; 2])>);
        let mut most = [0.0f32; 2];
        for k in 0..=30 {
            let (input, run) = state(k);
            let year = 1000.0 + 20.0 * k as f64;
            let gliding = shown(&mut memory, &input, year, std::slice::from_ref(&run));
            let anew = shown(&mut Memory::default(), &input, year, &[run]);
            assert_eq!(memory.fans.len(), 1);
            let now = [gliding, anew].map(|relief| ground(&input, &relief));
            if let Some((before, was)) = &was {
                // Wo die Sim selbst ganze Zellen aufschüttet, springt sie. Hier zählt nur, was sich daneben tut.
                let moved: Vec<usize> = (0..N * N).filter(|&k| input.h[k] != before.h[k]).collect();
                let still = |t: usize| {
                    let c = [t % (FINE * N), t / (FINE * N)].map(|t| (t / FINE) as f32);
                    moved.iter().all(|&k| dist([(k % N) as f32, (k / N) as f32], c) > 6.0)
                };
                for (most, (was, now)) in most.iter_mut().zip(was.iter().zip(&now)) {
                    let there = (0..now.len()).filter(|&t| (was[t] - now[t]).abs() > *most && still(t));
                    *most = there.map(|t| (was[t] - now[t]).abs()).fold(*most, f32::max);
                }
            }
            was = Some((input, now));
        }
        let [with, without] = most;
        println!("je Stand höchstens {with:.3}, ohne Gedächtnis {without:.3}");
        // 0,1 ist die Flanke einer Sandzunge unter Wasser, die ein Viertel einer Zelle weiterrückt.
        assert!(with < 0.12 && without > 2.5 * with, "je Stand {with}, ohne Gedächtnis {without}");
    }

    /// Verlegt der Fluss seine Mündung, bleibt das alte Delta liegen: Seine Rinnen verlanden, das Land bleibt. Holt sich das
    /// Meer die Platte, verschwindet auch der Rest.
    #[test]
    fn an_abandoned_delta_stays_behind() {
        let (input, mut memory, before) = fan(ROW, PLATE, 0.3);
        let land = |up: &[f32], fan: &Fan| {
            let at = |t: &usize| on_plate(fan, *t).iter().fold(0.0f32, |a, v| a.hypot(*v)) < 1.2;
            (0..up.len()).filter(|t| up[*t] > 0.0 && at(t)).count()
        };
        let old = memory.fans[0];
        let elsewhere = [river(ROW + 60.0, 9000.0)];
        let soon = ground(&input, &shown(&mut memory, &input, 1020.0, &elsewhere));
        assert!(apart(&before, &soon) < 0.05, "es verlandet auf einen Schlag");
        let late = (2..100).map(|k| shown(&mut memory, &input, 1000.0 + 20.0 * k as f64, &elsewhere)).last().unwrap();
        assert_eq!(memory.fans.len(), 1);
        assert!(memory.fans[0].shape.flow < 0.01);
        assert_eq!(memory.fans[0].shape.centre, old.shape.centre);
        let late = ground(&input, &late);
        let (was, is) = (land(&before, &old), land(&late, &old));
        assert!(is as f32 > 0.95 * was as f32, "Land {was} → {is}");
        // Seine Arme sind nur noch flache Rinnen.
        let depth = |up: &[f32]| ways(&old).1.iter().map(|arm| -up[texel(arm[10].0)]).fold(0.0, f32::max);
        assert!(depth(&late) < 0.6 * depth(&before), "Tiefe {} → {}", depth(&before), depth(&late));
        // Das Bett des neuen Flusses hält niemand offen.
        let washed = world(None, 0.3);
        assert!(!shown(&mut memory, &washed, 3000.0, &elsewhere).data.is_empty(), "auf einen Schlag fort");
        let gone = (1..30).map(|k| shown(&mut memory, &washed, 3000.0 + 20.0 * k as f64, &elsewhere)).last().unwrap();
        assert!(gone.data.is_empty());
    }

    /// Die Umgebung, in der ein Fächer gerechnet wird, fasst ihn ganz. Sonst endete er dort an einer geraden Kante.
    #[test]
    fn a_fan_ends_inside_its_patch() {
        let small = [2.6, 3.2, 4.0].map(|half| (ROW, Some(([COAST + 2.0 * half + 3.0, ROW], [half, 0.9 * half]))));
        for (row, plate) in places().chain(small) {
            let (input, memory, _) = fan(row, plate, 0.3);
            for (width, turn) in (0..24).map(|k| (0.5 + 0.7 * (k % 4) as f32, k as f32)) {
                // Dieselbe Platte, von anderswo aus erreicht: Dann bestimmen Mündung und Zungen den Rand.
                let mut fan = memory.fans[0];
                let far = add([0.0; 2], [turn.cos(), turn.sin()], 0.8 * fan.shape.half[0] + 0.3 * turn);
                fan.shape = Shape { mouth: add(fan.shape.centre, far, 1.0), width, ..fan.shape };
                fan.shape.spit.iter_mut().for_each(|s| *s = [s[0], 1.0 + 0.2 * turn, 1.0]);
                let built = Built::new(&fan);
                let patch = Patch::new(&input, &built).expect("Umgebung");
                let last = FINE * patch.n - 1;
                for (i, j) in (0..=last).flat_map(|k| [(k, 0), (k, last), (0, k), (last, k)]) {
                    let t = [FINE * patch.from[0] + i, FINE * patch.from[1] + j];
                    if t.iter().any(|&t| t == 0 || t == FINE * N - 1) {
                        continue; // Dort endet die Welt.
                    }
                    let p = t.map(|t| ((t as f32 + 0.5) / FINE as f32 - 0.5) * CELL);
                    // Flach und ungestört: Nur die Form selbst begrenzt ihn dort.
                    let on = built.at(p, 0.0, 0.0, 0.0).1;
                    assert!(on == 0.0, "Breite {width}, Richtung {turn}: Deckung {on} am Rand");
                }
            }
        }
    }

    /// Unter kleinen Platten fehlte das Meer, ihre Rinnen waren trockene Gruben.
    #[test]
    fn the_sea_fills_the_channels_of_small_plates() {
        for half in [2.6, 3.2, 4.0, 9.0] {
            let plate = Some(([COAST + 2.0 * half + 3.0, ROW], [half, 0.9 * half]));
            let (input, memory, up) = fan(ROW, plate, 0.3);
            let water = StillWater::with_deltas(&input, &memory.below(&input));
            let size = FINE * N;
            let mut wet = 0;
            for t in (0..size * size).filter(|&t| up[t] < -0.02) {
                let c = [t % size, t / size].map(|t| (t as f32 + 0.5) / FINE as f32 - 0.5);
                // Nur Rinnen: Wo die Sim selbst schon Meer hat, ist nichts zu zeigen.
                if input.sample(&input.h, c[0], c[1]) > 0.0 {
                    assert_eq!(
                        water.at(&input, c.map(|c| c * CELL)).level,
                        input.sea,
                        "Platte {half}, {c:?}: {}",
                        up[t]
                    );
                    wet += 1;
                }
            }
            assert!(wet > 20, "Platte {half}: nur {wet} Texel Rinne");
        }
    }

    /// Der neue Fächer wächst erst heran. Bis er steht, bleibt der alte liegen, sonst läge die Platte der Sim bloß.
    #[test]
    fn a_plate_is_handed_over_without_a_gap() {
        let (input, mut memory, _) = fan(ROW, PLATE, 0.3);
        let middle = texel(memory.fans[0].shape.centre);
        let mut most = 0;
        for k in 1..40 {
            let relief = shown(&mut memory, &input, 1000.0 + 20.0 * k as f64, &[river(ROW + 12.0, 9000.0)]);
            most = most.max(memory.fans.len());
            let on = from_half(relief.data[middle][1]);
            assert!(on > 0.95, "Jahr {}: Deckung {on}", 20 * k);
        }
        assert_eq!((most, memory.fans.len()), (2, 1), "der alte geht erst, wenn der neue steht");
    }

    /// Eine Mündung, die vor derselben Platte hin und her springt, hinterlässt keinen Stapel alter Deltas.
    #[test]
    fn a_wandering_mouth_leaves_no_pile() {
        let (input, mut memory, _) = fan(ROW, PLATE, 0.3);
        let mut most = 0;
        for k in 1..200 {
            let row = ROW + [-10.0, 10.0, 0.0][k / 10 % 3];
            memory.step(&input, 1000.0 + 20.0 * k as f64, &[river(row, 9000.0)]);
            most = most.max(memory.fans.len());
        }
        assert!((2..=4).contains(&most), "bis zu {most} Fächer");
    }

    /// Ein neues Delta erscheint nach und nach.
    #[test]
    fn a_new_delta_grows() {
        let (input, mut memory) = (world(PLATE, 0.3), Memory::default());
        shown(&mut memory, &input, 1000.0, &[]);
        let run = [river(ROW, 9000.0)];
        let most = |r: Relief| r.data.iter().map(|v| from_half(v[1])).fold(0.0, f32::max);
        let grown: Vec<f32> =
            (1..=20).map(|k| most(shown(&mut memory, &input, 1000.0 + 20.0 * k as f64, &run))).collect();
        assert!(grown[0] < 0.2 && grown.is_sorted() && grown[19] > 0.98, "{grown:?}");
    }

    /// Im Meer läuft das Bett eines Flusses aus (`station.rs`). Vor seiner Hauptrinne bleibt es so tief wie davor, nicht
    /// tiefer, und weiter oben ändert sich nichts.
    #[test]
    fn no_bar_closes_the_mouth() {
        let (input, memory, _) = fan(ROW, PLATE, 0.3);
        for depth in [0.08, 0.15, 0.3] {
            let whole: Vec<Station> = river(ROW, 9000.0).into_iter().map(|s| Station { depth, ..s }).collect();
            let end = whole.last().unwrap().s;
            let t = |s: &Station| smoothstep(0.3, 1.0, (end - s.s) / runout(s.discharge, input.cell));
            let shoaling: Vec<_> = whole.iter().map(|s| Station { depth: lerp(0.012, depth, t(s)), ..*s }).collect();
            let (mut with, mut without) = (vec![shoaling.clone()], vec![shoaling.clone()]);
            memory.open(&input, &mut with);
            Memory::default().open(&input, &mut without);
            assert!(without[0].last().unwrap().depth < 0.02);
            for ((s, was), whole) in with[0].iter().zip(&shoaling).zip(&whole) {
                assert!(s.depth >= whole.depth.min(TRUNK) - 1e-4 && s.depth <= whole.depth, "{depth}: {}", s.depth);
                assert!(s.depth == was.depth || end - s.s < runout(s.discharge, input.cell), "{depth}: oberhalb");
            }
        }
    }

    /// Dasselbe Jahr noch einmal, nach einem Pinselstrich in der Pause: Nichts bewegt sich, auch wenn der Fluss jetzt
    /// anderswo mündet. Der neue Fächer wächst, sobald die Zeit weiterläuft.
    #[test]
    fn a_stroke_while_paused_moves_no_delta() {
        let (input, mut memory, before) = fan(ROW, PLATE, 0.3);
        let turned = [river(ROW + 12.0, 9000.0)];
        for _ in 0..3 {
            let now = ground(&input, &shown(&mut memory, &input, 1000.0, &turned));
            assert!(apart(&before, &now) < 1e-3);
        }
        assert_eq!(memory.fans.len(), 2);
        (1..40).for_each(|k| memory.step(&input, 1000.0 + 20.0 * k as f64, &turned));
        assert!(memory.fans.len() == 1 && memory.fans[0].shape.grown > 0.95);
    }

    /// Ein früheres Jahr ist eine andere Welt: Dort gibt es kein altes Delta und keines, das erst wächst.
    #[test]
    fn an_earlier_year_is_another_world() {
        let (input, mut memory, before) = fan(ROW, PLATE, 0.3);
        let bare = world(None, 0.3);
        assert!(shown(&mut memory.clone(), &bare, 999.0, &[river(ROW, 9000.0)]).data.is_empty());
        let again = ground(&input, &shown(&mut memory, &input, 500.0, &[river(ROW, 9000.0)]));
        assert!(before == again);
    }
}
