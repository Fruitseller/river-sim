//! Stützpunkte der Gerinne: aus Mittellinie, Abfluss und Sim-Höhe werden
//! Spiegel (stromab nicht steigend), Breite, Tiefe, Bogen, Kolk/Riffel, Bank und
//! Fließgeschwindigkeit. Alle Längen in Welteinheiten.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Range;

use super::network::{self, BRANCH_MIN_Q, COVER, FED, Line, STEP, around, dist, resample};
use super::quality::{Quality, Tint};
use super::{Input, lerp, smoothstep};

/// Ein Querschnitt. Quer: `n` > 0 liegt RECHTS der Fließrichtung.
#[derive(Clone, Copy, Debug, Default)]
pub struct Station {
    pub pos: [f32; 2],
    /// Fließrichtung (Einheit); rechts davon liegt (−t.z, t.x).
    pub tan: [f32; 2],
    /// Bogenlänge ab der Quelle.
    pub s: f32,
    pub discharge: f32,
    /// Wasserspiegel (Welt-Y).
    pub level: f32,
    /// Halbbreite des Wassers links und rechts.
    pub half: [f32; 2],
    /// Bogen −1…1, positiv = Prallhang rechts.
    pub bend: f32,
    /// 0 Kolk … 1 Riffel; negativ = stehendes Wasser (−0,05 offen … −1 verlandet).
    pub riffle: f32,
    /// Wassertiefe im Stromstrich.
    pub depth: f32,
    /// Breite der Kiesbank links und rechts.
    pub bar: [f32; 2],
    /// Spiegelgefälle.
    pub slope: f32,
    /// Oberflächengeschwindigkeit im Stromstrich (Welt/s, Bildmaßstab).
    pub speed: f32,
    /// Weißwasser 0…1 aus der Froude-Zahl.
    pub foam: f32,
    /// 1 Fluss auf Land, 0 in See oder Meer (dort keine Ufer).
    pub open: f32,
    /// Fracht, Gletschermilch, Huminstoffe (0…1), quer durchmischt.
    pub tint: Tint,
    /// Dieselben Stoffe des letzten Zuflusses, solange er am Ufer entlang zieht.
    pub trib: Tint,
    /// Dessen Seite (−1 links, +1 rechts), Anteil am Querschnitt, Durchmischung 0…1. Im Altarm
    /// und im verlassenen Bett ist das erste die Lage im Wind: −1 Luv-Ende … +1 Lee-Ende.
    pub veil: [f32; 3],
    /// Wie fest die Strömungssimulation hier dem analytischen Feld folgt (0…1).
    pub hold: f32,
    /// Becken unter einem Fall: Abstand stromab vom Aufprall (Welt) und Stärke 0…1.
    pub pool: [f32; 2],
}

impl Station {
    /// Wie sehr das Wasser hier steht: 0 im Fluss, 1 im Altarm, dazwischen, wo ein verlassener Arm zur Ruhe kommt.
    pub fn still(&self) -> f32 {
        if self.speed > 0.0 { super::smoothstep(0.0, -0.04, self.riffle) } else { 1.0 }
    }
}

/// Wasserbreite des größten Laufs (Zellen × `WATER_SHARE`), für Verhältnisse.
pub(super) const WIDTH_CAP_CELLS: f32 = 6.4;
/// Anteil der Sim-Kanalbreite, den das Wasser füllt; der Rest ist Bank. Godots
/// Uferlinie liegt bei 0,65, dort verdeckt aber keine Uferkante das Wasser.
const WATER_SHARE: f32 = 0.74;
const DEPTH_MAX: f32 = 0.2;
/// Der Spiegel liegt so weit unter der Rinnensohle der Sim (klein, groß).
pub(super) const INCISION: [f32; 2] = [0.015, 0.09];

/// Kürzere Stücke (Stützpunkte) sind kein eigener Lauf.
const SHORTEST: usize = 12;

/// `past` weiß, wen das Wasser schon in früheren Ständen verlassen hatte.
pub(super) fn build(input: &Input, quality: &Quality, lines: &[Line], past: &mut Left) -> Vec<Vec<Station>> {
    let mut lines = lines.to_vec();
    network::reach_the_sea(input, &mut lines);
    // Biegt einer ab, liegt frei, wer in seinem alten Bett mündete. An jedem Ende biegt höchstens einmal einer ab.
    let mut turned = Vec::new();
    loop {
        match rivers(input, quality, &lines, &turned) {
            Ok(rivers) => return rivers,
            Err(left) => {
                turned.extend(left.iter().map(|l| l.1));
                let for_good = |l: &(usize, [f32; 2])| {
                    let by_hand = network::by_hand(input, &lines[l.0], l.1, &past.fresh);
                    past.for_good(l.1, by_hand)
                };
                let left: Vec<_> = left.into_iter().filter(for_good).collect();
                if !left.is_empty() {
                    lines = network::turn_off(input, lines, &left);
                }
            }
        }
    }
}

/// Orte, an denen das Wasser der Sim einen Fluss verlassen hat. Von Stand zu Stand schickt sie es manchmal nur kurz einen
/// anderen Weg: Bög jeder Fluss sofort mit ab, läge er für hundert Jahre quer über einer Wiese und wäre dann wieder weg.
#[derive(Clone, Default)]
pub(super) struct Left {
    /// Jahr dieses Stands.
    year: Option<f64>,
    /// Folgt er dem vorigen in kurzem Abstand? Sonst gilt, was die Sim jetzt zeigt.
    follows: bool,
    /// Ende (Zellen) und seit welchem Jahr, aus dem vorigen Stand und aus diesem.
    was: Vec<([f32; 2], f64)>,
    now: Vec<([f32; 2], f64)>,
    /// `sim_disturb` dieses Stands, leer = nirgends etwas, und Zellen mit dem Jahr, in dem der Spieler sie zuletzt
    /// verändert hat, bis `FOR_GOOD` zurück.
    disturb: Vec<f32>,
    fresh: BTreeMap<usize, f64>,
}

/// So lange (Sim-Jahre) muss das Wasser fort sein, damit der Fluss ihm folgt.
const FOR_GOOD: f64 = 150.0;
/// Nach einem größeren Sprung sagt der vorige Stand nichts mehr.
const LEAP: f64 = 400.0;
/// So weit (Zellen) wandert das Ende von einem Stand zum nächsten höchstens.
const SAME_END: f32 = 12.0;
/// Zeitkonstante (Jahre), mit der die Störung eines Strichs abklingt, `SimConfig.disturbanceRecoveryYears`, und so weit
/// muss sie über den Rest der alten steigen, damit es ein neuer war.
const FADES: f64 = 1200.0;
const STRUCK: f32 = 0.02;

impl Left {
    /// Beginnt den Stand des Jahrs `year`. Nach einem Pinselstrich kommt dasselbe Jahr noch einmal, dann wartet jeder weiter.
    /// `disturb`: `sim_disturb` dieses Stands. Eine alte Spur zählt nicht als Strich, sie ist noch nach Jahrhunderten da.
    pub fn next(&mut self, year: f64, disturb: &[f32]) {
        let years = self.year.map_or(f64::INFINITY, |last| year - last);
        self.follows = (0.0..=LEAP).contains(&years);
        self.was = std::mem::take(&mut self.now);
        self.year = Some(year);
        self.fresh.retain(|_, struck| self.follows && year - *struck < FOR_GOOD);
        let rest = (-years / FADES).exp() as f32;
        let more = |k: usize, d: f32| self.follows && d > self.disturb.get(k).map_or(0.0, |d| d * rest) + STRUCK;
        // Bei 1 ist Schluss, ein weiterer Strich hebt sie nicht mehr. So hoch steht sie aber höchstens 25 Jahre lang.
        let struck = |&(k, &d): &(usize, &f32)| d >= 1.0 - STRUCK || more(k, d);
        self.fresh.extend(disturb.iter().enumerate().filter(struck).map(|(k, _)| (k, year)));
        self.disturb.clear();
        if disturb.iter().any(|&d| d > 0.0) {
            self.disturb.extend(disturb);
        }
    }

    pub fn bytes(&self) -> usize {
        // Je Eintrag der Karte rund das Doppelte seines Inhalts.
        self.disturb.capacity() * size_of::<f32>() + 2 * self.fresh.len() * size_of::<(usize, f64)>()
    }

    /// `by_hand`: Der Spieler hat das Wasser umgeleitet, das gilt sofort.
    fn for_good(&mut self, end: [f32; 2], by_hand: bool) -> bool {
        let Some(year) = self.year.filter(|_| self.follows && !by_hand) else {
            self.now.push((end, f64::NEG_INFINITY));
            return true;
        };
        let since = self.was.iter().filter(|w| dist(w.0, end) < SAME_END).map(|w| w.1).fold(year, f64::min);
        self.now.push((end, since));
        year - since >= FOR_GOOD
    }
}

/// Läufe aus den Mittellinien. Hat das Wasser einen Fluss verlassen, der an Land endet, stattdessen alle solchen: Nummer
/// der Mittellinie und Ende (Zellen). Wer an einem der Orte `turned` endet, bleibt.
type Rivers = Result<Vec<Vec<Station>>, Vec<(usize, [f32; 2])>>;

fn rivers(input: &Input, quality: &Quality, lines: &[Line], turned: &[[f32; 2]]) -> Rivers {
    let mut from: Vec<usize> = Vec::new();
    let mut out: Vec<Vec<Station>> = Vec::with_capacity(lines.len());
    let mut taken = Taken { n: input.n * 4, mask: vec![false; input.n * input.n * 16] };
    // Erst die Flüsse und ihre Anschlüsse: Bäche, die sonst in deren Bett lägen, enden dann an ihnen.
    let brooks = lines.iter().position(|l| l.peak() < BRANCH_MIN_Q).unwrap_or(lines.len());
    for (k, l) in lines.iter().enumerate() {
        if k == brooks {
            finish(input, quality, &mut out, &mut taken, &from, turned)?;
        }
        // Fremde Läufe, die im Stück `between` enden, ohne dass sie einer weiterführt: Ort (Zellen) und Abfluss.
        let dead_ends = |between: &[[f32; 2]]| -> Vec<([f32; 2], f32)> {
            let last = out.iter().enumerate().map(|(k, r)| (k, r.last().unwrap()));
            last.map(|(k, s)| (k, in_cells(input, s), s.discharge))
                .filter(|(_, end, _)| between.iter().any(|&p| dist(p, *end) < 2.0))
                .filter(|&(k, end, _)| !at_sea(input, end) && !leads_on(input, &out, k, end))
                // Wo die Sim kein Wasser hat, ist auch keines weiterzuführen: Der Fluss biegt gleich weiter oben ab.
                .filter(|&(k, ..)| !left_dry(input, &out[k], turned))
                .map(|(_, end, q)| (end, q))
                .collect()
        };
        let parts = taken.free_parts(l, dead_ends);
        for l in parts.into_iter().flat_map(|l| unburied(input, l)) {
            if let Some(r) = river(input, quality, &l, &out) {
                taken.mark(input, &r);
                out.push(r);
                from.push(k);
            }
        }
    }
    if brooks == lines.len() {
        finish(input, quality, &mut out, &mut taken, &from, turned)?;
    }
    Ok(out)
}

/// Schließt die Flüsse ab, bevor die Bäche kommen. `from`: Nummer der Mittellinie je Lauf.
fn finish(
    input: &Input,
    quality: &Quality,
    out: &mut Vec<Vec<Station>>,
    taken: &mut Taken,
    from: &[usize],
    turned: &[[f32; 2]],
) -> Result<(), Vec<(usize, [f32; 2])>> {
    let left = |k: usize| {
        let last = out[k].last()?;
        let end = in_cells(input, last);
        let beach =
            last.discharge >= BRANCH_MIN_Q && network::on_the_beach(input, end) && !leads_on(input, out, k, end);
        if !beach {
            lost(input, out, k)?;
        }
        // Auch wo ein schmaler Arm sein Wasser übernimmt (`network::branches`): Den Fluss ganz führt nur er selbst weiter.
        let arm =
            |r: &Vec<Station>| r[0].discharge < 0.5 * last.discharge && dist(in_cells(input, &r[0]), end) < 2.0 * COVER;
        let arm = out.iter().enumerate().any(|(o, r)| o != k && arm(r));
        (arm && turns(input, &out[k], turned) || left_dry(input, &out[k], turned)).then_some((from[k], end))
    };
    let mut left: Vec<_> = (0..out.len()).filter_map(left).collect();
    // Enden mehrere Stücke derselben Mittellinie, zuerst das oberste: Danach ist sie eine andere.
    left.dedup_by_key(|l| l.0);
    if !left.is_empty() {
        return Err(left);
    }
    close_gaps(input, quality, out, taken);
    Ok(())
}

/// Ende (Zellen) des Flusses `k`, wenn er dort an Land aufhört, ohne dass ihn einer weiterführt.
fn lost(input: &Input, rivers: &[Vec<Station>], k: usize) -> Option<[f32; 2]> {
    let last = rivers[k].last()?;
    let end = in_cells(input, last);
    let lake = around(input, end, 2.0).any(|c| input.standing(c) > 0.05);
    let lost = last.discharge >= BRANCH_MIN_Q && !lake && !at_sea(input, end) && !leads_on(input, rivers, k, end);
    lost.then_some(end)
}

/// Hat das Wasser der Sim diesen Lauf vor seinem Ende verlassen?
fn left_dry(input: &Input, run: &[Station], turned: &[[f32; 2]]) -> bool {
    run.last().is_some_and(|s| !fed(input, s)) && turns(input, run, turned)
}

/// Kann der Lauf abbiegen? Nicht, wenn die Sim ihn nirgends speist: Dann gibt es keine Stelle dafür. Wer an einem der
/// Orte `turned` endet, ist schon abgebogen.
fn turns(input: &Input, run: &[Station], turned: &[[f32; 2]]) -> bool {
    run.last().is_some_and(|s| may_turn(turned, in_cells(input, s))) && run.iter().rev().any(|s| fed(input, s))
}

fn fed(input: &Input, s: &Station) -> bool {
    network::water(input, in_cells(input, s), s.level) >= FED * s.discharge
}

/// Höchstens einmal je Ort, und nicht endlos: Jede Runde baut alle Flüsse neu.
fn may_turn(turned: &[[f32; 2]], end: [f32; 2]) -> bool {
    turned.len() < 64 && turned.iter().all(|&t| dist(t, end) > 1.0)
}

/// Führt vom Ende (Zellen) des Laufs `k` ein anderer das Wasser weiter? Einer, der dort selbst bald endet, nicht. Der
/// Anfang zählt immer: Ein Anschluss ist oft kaum länger.
fn leads_on(input: &Input, rivers: &[Vec<Station>], k: usize, end: [f32; 2]) -> bool {
    let others = rivers.iter().enumerate().filter(|(o, _)| *o != k);
    others
        .flat_map(|(_, r)| &r[..r.len().saturating_sub(SHORTEST).max(1)])
        .any(|s| dist(in_cells(input, s), end) < reach(input, s))
}

/// So weit (Zellen) um seine Mittellinie gilt der D8-Abfluss als Wasser dieses Laufs.
fn reach(input: &Input, s: &Station) -> f32 {
    1.0 + s.half[0].max(s.half[1]) / input.cell
}

pub(super) fn at_sea(input: &Input, end: [f32; 2]) -> bool {
    around(input, end, 2.0).any(|c| input.h[c] < input.sea + 0.25)
}

fn in_cells(input: &Input, s: &Station) -> [f32; 2] {
    [0, 1].map(|c| (s.pos[c] - input.origin[c]) / input.cell)
}

/// Flüsse, die an Land enden, ohne dass einer sie weiterführt, folgen dem D8-Weg der Sim bis in den nächsten: Der
/// Lauf der Mäander hinkt dem Flussnetz bis zu 1000 Jahre nach, dazwischen klafft sonst ein Stück ohne Wasser.
fn close_gaps(input: &Input, quality: &Quality, rivers: &mut Vec<Vec<Station>>, taken: &mut Taken) {
    let mut ways: Vec<Way> = Vec::new();
    for k in 0..rivers.len() {
        let Some(end) = lost(input, rivers, k) else { continue };
        let last = *rivers[k].last().unwrap();
        // Enden mehrere am selben Ort, führt ein Weg alle weiter.
        if ways.iter().any(|w| dist(w.line.pts[0], end) < 1.0) {
            continue;
        }
        let Some((pts, into)) = way_on(input, rivers, &ways, k, end, last.level) else { continue };
        let q = rivers.iter().map(|r| r.last().unwrap()).filter(|s| dist(in_cells(input, s), end) < 1.0);
        let q: f32 = q.map(|s| s.discharge).sum();
        // Mündet er in einen anderen Weg, trägt ihn der ab dort mit, und alle, in die er weiterläuft.
        let mut next = into;
        while let Some((w, at)) = next {
            ways[w].line.q[at..].iter_mut().for_each(|v| *v += q);
            next = ways[w].into;
        }
        ways.push(Way { line: Line { q: vec![q; pts.len()], pts }, into });
    }
    for Way { line, .. } in ways {
        if let Some(r) = river(input, quality, &resample(&line.pts, &line.q, 10), rivers) {
            taken.mark(input, &r);
            rivers.push(r);
        }
    }
}

/// Anschluss eines Flusses an den nächsten, und wo er in einen früheren mündet.
struct Way {
    line: Line,
    into: Option<OnWay>,
}

/// Nummer eines Wegs und Punkt darauf.
type OnWay = (usize, usize);

/// Ragt zwischen zwei Orten (Zellen) kein Rücken über das Wasser auf Höhe `level` (Welt)?
pub(super) fn clear_between(input: &Input, a: [f32; 2], b: [f32; 2], level: f32) -> bool {
    let steps = (2.0 * dist(a, b)).ceil() as usize;
    (1..=steps).map(|i| i as f32 / steps as f32).all(|t| {
        let [x, z] = [0, 1].map(|c| lerp(a[c], b[c], t));
        input.sample(&input.h, x, z) < level + FOOT
    })
}

/// D8-Weg vom Ende `end` des Laufs `k` mit dem Spiegel `level` bis in einen anderen Fluss, ins Meer oder in die Senke.
/// Mündet er in einen von `ways`, dazu die Stelle.
fn way_on(
    input: &Input,
    rivers: &[Vec<Station>],
    ways: &[Way],
    k: usize,
    end: [f32; 2],
    level: f32,
) -> Option<(Vec<[f32; 2]>, Option<OnWay>)> {
    let mut pts = vec![end];
    let others = rivers.iter().enumerate().filter(|(o, _)| *o != k).flat_map(|(_, r)| &r[..r.len() - 1]);
    // Nicht in den Oberlauf eines anderen: Der führte sein Wasser nicht weiter.
    let others = others.filter(|s| s.discharge >= BRANCH_MIN_Q);
    let others = others.map(|s| (in_cells(input, s), reach(input, s).max(COVER), None));
    let earlier = ways
        .iter()
        .enumerate()
        .flat_map(|(w, way)| way.line.pts.iter().enumerate().map(move |(i, &at)| (at, COVER, Some((w, i)))));
    let joins: Vec<_> = others.chain(earlier).filter(|&(at, ..)| dist(at, end) > 2.0).collect();
    // Was hinter einem Rücken fließt, ist das Wasser eines anderen Tals.
    let open = |c: &usize| clear_between(input, end, [(c % input.n) as f32, (c / input.n) as f32], level);
    let mut cell = around(input, end, COVER).filter(open).max_by(|&a, &b| input.area[a].total_cmp(&input.area[b]))?;
    loop {
        let p = [(cell % input.n) as f32, (cell / input.n) as f32];
        pts.push(p);
        // Die Rinne der Sim liegt oft neben dem Fluss, in den sie führt.
        let near = joins.iter().filter(|&&(at, reach, _)| dist(at, p) < reach);
        let near = near.filter(|&&(at, ..)| clear_between(input, p, at, input.h[cell]));
        if let Some(&(at, _, way)) = near.min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p))) {
            pts.push(at);
            return Some((pts, way));
        }
        if input.h[cell] < input.sea || pts.len() > 4 * input.n {
            return Some((pts, None));
        }
        match usize::try_from(input.receiver[cell]) {
            Ok(next) if next != cell => cell = next,
            // Ohne Weg weiß die Sim hier von keinem Abfluss.
            _ => return (pts.len() > SHORTEST).then_some((pts, None)),
        }
    }
}

/// Schneidet ein Lauf durch einen Rücken, der so hoch über seinem Spiegel aufragt (Welt), dann hat
/// der Pinsel dort Land auf ihn geworfen. Von selbst ragt in `1337` nichts höher als 0,83 auf.
const BURIED: f32 = 1.2;
/// Ab hier (Welt) über dem Spiegel beginnt ein Berg. Erst höher angesetzt, bliebe an seinem Rand eine Kerbe.
const FOOT: f32 = 0.3;

/// Stücke eines Laufs vor und hinter dem Land, das ihn verschüttet: seine Mittellinie folgt dem
/// neuen Gelände erst mit der nächsten Kopplung der Sim. Durchgeschnitten stünde im Berg ein Schacht.
fn unburied(input: &Input, line: Line) -> Vec<Line> {
    let mut lowest = f32::MAX;
    let over = line.pts.iter().map(|p| {
        let h = input.sample(&input.h, p[0], p[1]);
        lowest = lowest.min(h.max(input.sample(&input.filled, p[0], p[1])).max(input.sea));
        h - lowest
    });
    let over: Vec<f32> = over.collect();
    let (mut parts, mut start, mut free) = (Vec::new(), 0, 0..0);
    for part in over.chunk_by(|a, b| (*a > FOOT) == (*b > FOOT)) {
        let end = start + part.len();
        if part.iter().any(|&o| o > BURIED) {
            parts.push(free);
            free = end..end;
        } else {
            free.end = end;
        }
        start = end;
    }
    parts.push(free);
    if let [_] = parts[..] {
        return vec![line];
    }
    let long = parts.into_iter().filter(|r| r.len() >= SHORTEST);
    long.map(|r| Line { pts: line.pts[r.clone()].to_vec(), q: line.q[r].to_vec() }).collect()
}

/// An jedem Zusammenfluss zieht das Wasser des Zuflusses erst als eigenes Band am
/// Ufer entlang und mischt sich über rund zwanzig Flussbreiten ein.
pub(super) fn mix_confluences(input: &Input, rivers: &mut [Vec<Station>]) {
    for r in 0..rivers.len() {
        let m = rivers[r].len();
        let (end, before) = (rivers[r][m - 1], rivers[r][m.saturating_sub(12)]);
        // Nächster Punkt eines größeren Laufs, an dem dieser endet.
        let mut best = (0.6 * input.cell, 0, 0);
        for (k, other) in rivers.iter().enumerate().filter(|(k, o)| *k != r && o[0].speed > 0.0) {
            for (i, s) in other.iter().enumerate().filter(|(_, s)| s.discharge > end.discharge) {
                let d = dist(s.pos, end.pos);
                if d < best.0 {
                    best = (d, k, i);
                }
            }
        }
        let (d, k, at) = best;
        if d >= 0.6 * input.cell {
            continue;
        }
        let p = rivers[k][at];
        let from = [before.pos[0] - p.pos[0], before.pos[1] - p.pos[1]];
        let side = if -p.tan[1] * from[0] + p.tan[0] * from[1] >= 0.0 { 1.0 } else { -1.0 };
        let share = (end.discharge / p.discharge).clamp(0.04, 0.6);
        let trib = rivers[r][m.saturating_sub(8)].tint;
        let length = 22.0 * (p.half[0] + p.half[1]);
        for s in rivers[k][at..].iter_mut() {
            let t = (s.s - p.s) / length;
            if t >= 1.0 {
                break;
            }
            // Mehrere Zuflüsse: der stärkere, frischere zählt.
            if share * (1.0 - t) > s.veil[1] * (1.0 - s.veil[2]) {
                (s.trib, s.veil) = (trib, [side, share, t]);
            }
        }
    }
}

/// Wo schon das Wasser eines größeren Gerinnes steht (Viertelzellen). Läufe, die
/// darin weiterlaufen, sind keine eigenen: zwei Spiegel im selben Bett ergäben
/// Kanten in der Wasserfläche.
struct Taken {
    n: usize,
    mask: Vec<bool>,
}

impl Taken {
    fn at(&self, p: [f32; 2]) -> bool {
        let c = |v: f32| ((v + 0.5) * 4.0).clamp(0.0, self.n as f32 - 1.0) as usize;
        self.mask[c(p[1]) * self.n + c(p[0])]
    }

    fn mark(&mut self, input: &Input, river: &[Station]) {
        for s in river.iter().filter(|s| s.half[0] > 0.6 * input.cell) {
            let c = [0, 1].map(|k| ((s.pos[k] - input.origin[k]) / input.cell + 0.5) * 4.0);
            let r = 0.9 * s.half[0].min(s.half[1]) / input.cell * 4.0;
            let range = |k: usize| (c[k] - r).max(0.0) as usize..=((c[k] + r) as usize).min(self.n - 1);
            for j in range(1) {
                for i in range(0) {
                    if (i as f32 + 0.5 - c[0]).hypot(j as f32 + 0.5 - c[1]) < r {
                        self.mask[j * self.n + i] = true;
                    }
                }
            }
        }
    }

    /// Längstes Stück außerhalb fremden Wassers, mit einem Punkt Überlappung. Endet das fremde Wasser, durch das es
    /// läuft, dort (`dead_ends`: Orte und Abflüsse), gehört auch das Stück auf der anderen Seite dazu: Nur der Lauf selbst
    /// führt dann beides weiter, ohne ihn hätte der Fluss keinen Auslass.
    fn free_parts(&self, l: &Line, dead_ends: impl Fn(&[[f32; 2]]) -> Vec<([f32; 2], f32)>) -> Vec<Line> {
        let inside: Vec<bool> = l.pts.iter().map(|&p| self.at(p)).collect();
        let mut free: Vec<Range<usize>> = Vec::new();
        let mut start = 0;
        for part in inside.chunk_by(|a, b| a == b) {
            let range = start..start + part.len();
            start = range.end;
            if !part[0] {
                free.push(range);
            }
        }
        let Some(best) = (0..free.len()).max_by_key(|&k| (free[k].len(), Reverse(k))) else { return Vec::new() };
        if free[best].len() < SHORTEST {
            return Vec::new();
        }
        let gap = |k: usize| free[k].end..free[k + 1].start;
        let ends: Vec<_> = (0..free.len() - 1).map(|k| dead_ends(&l.pts[gap(k)])).collect();
        let first = (0..best).rev().take_while(|&k| !ends[k].is_empty()).last().unwrap_or(best);
        let mut out = Vec::new();
        let mut part = Line { pts: Vec::new(), q: Vec::new() };
        let (mut from, mut brought) = (free[first].start.saturating_sub(1), 0.0);
        for (k, piece) in free.iter().enumerate().skip(first) {
            let mut add = |range: Range<usize>, brought: f32| {
                part.pts.extend(&l.pts[range.clone()]);
                part.q.extend(l.q[range].iter().map(|q| q + brought));
            };
            add(from..(piece.end + 1).min(l.pts.len()), brought);
            let ends = ends.get(k).filter(|ends| !ends.is_empty());
            // Dahinter beginnt er, wo der erste andere endet.
            let start = ends.map(|ends| {
                let near = |end: [f32; 2]| {
                    gap(k).min_by(|&a, &b| dist(l.pts[a], end).total_cmp(&dist(l.pts[b], end))).unwrap()
                };
                ends.iter().map(|e| near(e.0)).min().unwrap()
            });
            // Ein kurzes Stück zwischen zwei Enden geht im nächsten auf, sonst bliebe das erste ohne Anschluss.
            match start.filter(|_| piece.len() < SHORTEST) {
                Some(start) if start > piece.end => add(piece.end + 1..start, brought),
                Some(_) => {}
                None => out.push(std::mem::replace(&mut part, Line { pts: Vec::new(), q: Vec::new() })),
            }
            let (Some(start), Some(ends)) = (start, ends) else { break };
            // Geht `part` weiter, steht der Punkt am Ende des Stücks schon darin.
            from = if part.pts.is_empty() { start } else { start.max(piece.end + 1) };
            brought += ends.iter().map(|e| e.1).sum::<f32>();
        }
        out
    }
}

/// Strecke, auf der ein Lauf vor seiner Einmündung um `drop` auf deren Spiegel fällt. `above`: je
/// Punkt Abstand zur Einmündung und Höhe des eigenen Spiegels über ihrem.
fn ramp(drop: f32, above: impl Iterator<Item = (f32, f32)> + Clone, discharge: f32) -> f32 {
    const SHORT: f32 = 0.8;
    // In der Ebene ein langer Übergang: auf kurzer Strecke wäre schon ein kleiner
    // Unterschied der Spiegel eine Schnelle. Ein steiler Seitenbach behält seine Stufe.
    let mut ramp = lerp((9.0 * drop).clamp(SHORT, 4.5), SHORT, smoothstep(0.4, 0.9, drop));
    // Liegt das Land bis kurz vor die Einmündung hoch, etwa am Hals einer durchgebrochenen
    // Schleife, bleibt ein Fluss oben und fällt erst dort: Sonst läge er im Graben, vom nahen
    // Ufer verdeckt.
    let cut = |ramp: f32| {
        let far = above.clone().filter(|v| v.0 > SHORT);
        far.map(|(left, high)| high * (1.0 - smoothstep(0.0, ramp, left))).fold(0.0, f32::max)
    };
    while discharge > 5000.0 && ramp > SHORT && cut(ramp) > 0.1 {
        ramp = (0.9 * ramp).max(SHORT);
    }
    ramp
}

/// Spiegel stromab nicht steigend (Pool Adjacent Violators): Buckel der Sohle
/// werden zu ebenem Wasser vor einer Stufe, echte Stufen bleiben.
pub fn monotone_downstream(h: &[f32]) -> Vec<f32> {
    let mut b: Vec<(f64, usize)> = Vec::new();
    for &x in h {
        b.push((x as f64, 1));
        while b.len() > 1 && b[b.len() - 2].0 < b[b.len() - 1].0 {
            let (m2, l2) = b.pop().unwrap();
            let a = b.last_mut().unwrap();
            a.0 = (a.0 * a.1 as f64 + m2 * l2 as f64) / (a.1 + l2) as f64;
            a.1 += l2;
        }
    }
    b.iter().flat_map(|&(m, l)| std::iter::repeat_n(m as f32, l)).collect()
}

/// Kastenmittel mit Radius je Punkt.
fn smooth(v: &[f32], radius: impl Fn(usize) -> usize) -> Vec<f32> {
    let mut sum = Vec::with_capacity(v.len() + 1);
    sum.push(0.0f64);
    for &x in v {
        sum.push(sum[sum.len() - 1] + x as f64);
    }
    (0..v.len())
        .map(|i| {
            // Symmetrisch gekappt: monotone Reihen bleiben monoton.
            let r = radius(i).min(i).min(v.len() - 1 - i);
            ((sum[i + r + 1] - sum[i - r]) / (2 * r + 1) as f64) as f32
        })
        .collect()
}

fn min_filter(v: &[f32], r: usize) -> Vec<f32> {
    (0..v.len())
        .map(|i| v[i.saturating_sub(r)..(i + r + 1).min(v.len())].iter().copied().fold(f32::MAX, f32::min))
        .collect()
}

/// Nächster Stützpunkt eines größeren Gerinnes im Umkreis (Zellen).
fn parent<'a>(input: &Input, p: [f32; 2], within: f32, rivers: &'a [Vec<Station>]) -> Option<&'a Station> {
    let w = [input.origin[0] + p[0] * input.cell, input.origin[1] + p[1] * input.cell];
    let within = within * input.cell;
    let mut best: Option<(&Station, f32)> = None;
    for r in rivers {
        let mut i = 0;
        while let Some(s) = r.get(i) {
            let d = dist(s.pos, w);
            i += 1;
            if d >= within {
                // Schneller als seine Bogenlänge kommt ein Lauf nicht näher. Der Abzug fängt deren Rundung auf.
                let next = s.s + d - within - 0.01;
                i += r[i..].partition_point(|t| t.s < next);
            } else if best.is_none_or(|b| d < b.1) {
                best = Some((s, d));
            }
        }
    }
    best.map(|b| b.0)
}

fn river(input: &Input, quality: &Quality, line: &Line, rivers: &[Vec<Station>]) -> Option<Vec<Station>> {
    let cell = input.cell;
    let (mut pts, mut q) = (line.pts.clone(), line.q.clone());
    let to_cell = |s: &Station| [(s.pos[0] - input.origin[0]) / cell, (s.pos[1] - input.origin[1]) / cell];

    // Beide Enden an das Gewässer hängen, in das sie laufen.
    let head = parent(input, pts[0], 5.0, rivers).copied();
    let mut joint = parent(input, *pts.last()?, 5.0, rivers).copied();
    let mut extend = |to: [f32; 2]| {
        let from = *pts.last().unwrap();
        let m = (dist(from, to) / STEP).round() as usize;
        for k in 1..=m {
            let t = k as f32 / m as f32;
            pts.push([lerp(from[0], to[0], t), lerp(from[1], to[1], t)]);
            q.push(*q.last().unwrap());
        }
    };
    let last = *line.pts.last()?;
    let mut mouth = false;
    if let Some(j) = &joint {
        extend(to_cell(j));
    } else if input.sample(&input.h, last[0], last[1]) < input.sea + 0.25 {
        // Mündung: ein Stück ins Meer hinaus, damit die Rinne den Strand schneidet.
        let back = line.pts[line.pts.len().saturating_sub(9)];
        let d = dist(back, last).max(1e-3);
        let reach = 1.0 + 0.8 * width_cells(*line.q.last()?);
        extend([last[0] + (last[0] - back[0]) / d * reach, last[1] + (last[1] - back[1]) / d * reach]);
        mouth = true;
    }
    if joint.is_some_and(|j| j.discharge < 0.5 * q[q.len() - 1]) {
        joint = None;
    }
    let m = pts.len();
    if m < 10 {
        return None;
    }
    // Übergang am angehängten Ende runden (Enden fest).
    for _ in 0..12 {
        let old = pts.clone();
        for i in m.saturating_sub(24).max(1)..m - 1 {
            for c in 0..2 {
                pts[i][c] = 0.25 * old[i - 1][c] + 0.5 * old[i][c] + 0.25 * old[i + 1][c];
            }
        }
    }

    let mut out = vec![Station::default(); m];
    let mut s = 0.0;
    for i in 0..m {
        if i > 0 {
            s += dist(pts[i - 1], pts[i]) * cell;
        }
        let (a, b) = (pts[i.saturating_sub(2)], pts[(i + 2).min(m - 1)]);
        let d = dist(a, b).max(1e-6);
        out[i].s = s;
        out[i].pos = [input.origin[0] + pts[i][0] * cell, input.origin[1] + pts[i][1] * cell];
        out[i].tan = [(b[0] - a[0]) / d, (b[1] - a[1]) / d];
        out[i].discharge = q[i];
    }
    // Quer-Stichprobe der Sim-Höhe, `n` in Zellen, rechts positiv.
    let across =
        |i: usize, n: f32| input.sample(&input.h, pts[i][0] - out[i].tan[1] * n, pts[i][1] + out[i].tan[0] * n);

    // Wasserbreite aus dem Abfluss; Bäche schmaler als die Rinne der Sim.
    let ds = STEP * cell;
    let width: Vec<f32> = (0..m)
        .map(|i| {
            let w = width_cells(q[i]) * cell * lerp(0.42, WATER_SHARE, smoothstep(200.0, 2000.0, q[i]));
            // Ohne Quellgewässer beginnt der Bach als Faden, am Gletschertor gleich breit.
            let full = smoothstep(400.0, 1500.0, q[0]);
            let grow = if head.is_some() { 1.0 } else { ((i as f32 + 1.0) / 40.0).min(1.0).sqrt().max(full) };
            w * grow
        })
        .collect();
    let size = |i: usize| (width[i] / (WIDTH_CAP_CELLS * cell * WATER_SHARE)).min(1.0);

    // Spiegel: Sohle der Sim bzw. Seespiegel, stromab monoton, eingetieft.
    let bottom: Vec<f32> = (0..m).map(|i| across(i, 0.0)).collect();
    let pond: Vec<f32> = pts.iter().map(|p| input.sample(&input.filled, p[0], p[1])).collect();
    let raw: Vec<f32> = (0..m).map(|i| bottom[i].max(pond[i]).max(input.sea)).collect();
    let open: Vec<f32> = (0..m)
        .map(|i| {
            (1.0 - smoothstep(0.03, 0.12, pond[i] - bottom[i])) * (1.0 - smoothstep(0.0, 0.1, input.sea - bottom[i]))
        })
        .collect();
    let open = smooth(&min_filter(&open, 1), |_| 3);
    // Rücken quer zum Lauf schneidet der Fluss durch, statt sich davor aufzustauen:
    // höchstens `POND` über dem tiefsten Punkt stromauf.
    const POND: f32 = 0.05;
    let mut lowest = f32::MAX;
    let through: Vec<f32> = monotone_downstream(&raw)
        .iter()
        .zip(&raw)
        .map(|(&even, &h)| {
            lowest = lowest.min(h);
            even.min(lowest + POND)
        })
        .collect();
    // Ausgleichsgefälle: ein großer Fluss hat seine Schwellen abgeschliffen, sonst
    // stünde er als Stau vor einer Kante und schösse dahinter hinab.
    const GRADE: f32 = 0.12;
    let span = |_| (1.3 / ds) as usize;
    let graded = smooth(&smooth(&through, span), span);
    let through: Vec<f32> = (0..m)
        .map(|i| through[i] - (through[i] - graded[i]).clamp(0.0, GRADE) * open[i] * smoothstep(0.4, 0.9, size(i)))
        .collect();
    let mut level = smooth(&through, |_| 4);
    for i in 0..m {
        level[i] = (level[i] - lerp(INCISION[0], INCISION[1], size(i)) * open[i]).max(input.sea);
    }
    // Enden auf den Spiegel des Gewässers ziehen, in das sie laufen.
    let total = s;
    if let Some(j) = &joint {
        let reach = j.half[0].max(j.half[1]) + 0.1;
        let up = (0..m).rev().find(|&i| total - out[i].s > reach + 2.0).map_or(j.level, |i| level[i]);
        let above = (0..m).map(|i| (total - out[i].s - reach, level[i] - j.level));
        let ramp = ramp((up - j.level).max(0.0), above, q[m - 1]);
        for i in 0..m {
            let t = smoothstep(reach, reach + ramp, total - out[i].s);
            level[i] = lerp(j.level, level[i].max(j.level), t);
        }
    }
    if let Some(h) = &head {
        let reach = h.half[0].max(h.half[1]) + 0.1;
        for i in 0..m {
            let t = smoothstep(reach, reach + 0.8, out[i].s);
            level[i] = lerp(h.level, level[i].min(h.level), t);
        }
    }
    for i in (0..m - 1).rev() {
        level[i] = level[i].max(level[i + 1]);
    }

    // Bogen: Krümmung × Breite, geglättet und stromab versetzt (der stärkste
    // Angriff liegt hinter dem Scheitel).
    let mut kappa = vec![0.0; m];
    for i in 1..m - 1 {
        let (a, b) = (out[i - 1].tan, out[i + 1].tan);
        // Kreuzprodukt > 0: Lauf dreht nach rechts, Prallhang liegt links.
        kappa[i] =
            -(a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]) / (out[i + 1].s - out[i - 1].s).max(1e-6);
    }
    let span = |i: usize| (1.3 * width[i] / ds).ceil() as usize + 2;
    let kappa = smooth(&smooth(&kappa, span), span);
    // Zur Mündung hin laufen Prallhang und Schwellen aus: der Strand hat keine Wand.
    let inland: Vec<f32> = (0..m)
        .map(|i| if mouth { smoothstep(2.0, 7.0, (total - out[i].s) / width[m - 1].max(0.08)) } else { 1.0 })
        .collect();
    let bend: Vec<f32> = (0..m)
        .map(|i| {
            (4.2 * kappa[i.saturating_sub((0.7 * width[i] / ds) as usize)] * width[i]).tanh() * open[i] * inland[i]
        })
        .collect();

    let slope: Vec<f32> = (0..m)
        .map(|i| {
            let (a, b) = (i.saturating_sub(5), (i + 5).min(m - 1));
            (level[a] - level[b]) / (out[b].s - out[a].s).max(1e-6)
        })
        .collect();
    // Talboden je Seite: Abstand bis zur Wand. Er begrenzt Wasser und Bank.
    let mut half = [vec![0.0; m], vec![0.0; m]];
    let mut bar = [vec![0.0; m], vec![0.0; m]];
    for side in 0..2 {
        let sign = [-1.0, 1.0][side];
        let floor: Vec<f32> = (0..m)
            .map(|i| {
                let limit = 0.10 + 0.12 * size(i);
                let mut y = 0.0;
                while y < 14.0 && across(i, sign * y) - level[i] < limit + 0.02 * y {
                    y += 0.25;
                }
                y * cell
            })
            .collect();
        let floor = smooth(&min_filter(&floor, 2), |_| 5);
        for i in 0..m {
            let hw = 0.5 * width[i];
            // Bäche zwängen sich durch Engstellen, ein großer Fluss hat sie geweitet.
            half[side][i] = hw.min(floor[i] + 0.3 * cell).max(lerp(0.45, 0.85, size(i)) * hw);
            let inner = (-sign * bend[i]).max(0.0);
            let want = width[i] * (0.18 + 1.25 * inner * inner);
            bar[side][i] = want.min((floor[i] - half[side][i]).max(0.0)) * open[i];
        }
        bar[side] = smooth(&bar[side], |_| 4);
        // Im Fall schießt das Wasser gebündelt, Weitungen der Schlucht bleiben Fels.
        let steep: Vec<f32> = slope.iter().map(|&s| smoothstep(0.35, 0.8, s)).collect();
        for i in 0..m {
            half[side][i] = lerp(half[side][i], half[side][i].min(0.33 * width[i]), steep[i]);
            bar[side][i] *= 1.0 - steep[i];
        }
        half[side] = smooth(&half[side], |_| 3);
    }

    for i in 0..m {
        let st = &mut out[i];
        let b = bend[i].abs();
        // Kolke im Bogen, Riffel am Übergang dazwischen; auf geraden Strecken im
        // Abstand von fünf bis sechs Breiten.
        let beat = 0.5
            + 0.5
                * (std::f32::consts::TAU * st.s / (5.5 * width[i].max(0.05)) + 2.0 * super::noise(st.s * 0.7, 0.5, 11))
                    .cos();
        let crossing = 1.0 - smoothstep(0.12, 0.55, b);
        let riffle = (crossing * lerp(0.25, 1.0, beat)).max(smoothstep(0.12, 0.45, slope[i]))
            * open[i]
            * lerp(0.3, 1.0, inland[i]);
        let w = half[0][i] + half[1][i];
        // Eingeengt fließt derselbe Abfluss tiefer.
        let squeeze = (width[i] / w.max(1e-4)).sqrt();
        let depth = (0.020 + 0.29 * width[i]).min(DEPTH_MAX)
            * squeeze
            * (1.0 - 0.6 * riffle)
            * (1.0 + 0.35 * b * (1.0 - riffle));
        let speed =
            0.36 * (depth / 0.19).powf(2.0 / 3.0) * (slope[i].max(lerp(0.004, 0.018, size(i))) / 0.06).sqrt() * squeeze;
        let froude = speed / (2.2 * depth.max(0.01)).sqrt();
        st.level = level[i];
        st.half = [half[0][i], half[1][i]];
        st.bar = [bar[0][i], bar[1][i]];
        st.bend = bend[i];
        st.riffle = riffle;
        st.depth = depth;
        st.slope = slope[i];
        st.speed = speed.clamp(0.08, 0.95) * lerp(0.25, 1.0, open[i]);
        // Ein Bach schäumt erst, wo er stürzt.
        let creek = 1.0 - smoothstep(0.08, 0.3, width[i]);
        st.foam =
            smoothstep(0.62, 1.7, froude) * open[i] * (1.0 - creek * (1.0 - smoothstep(0.5, 1.6, slope[i])) * 0.6);
        // Fälle und Rutschen sind weiß, gleich wie breit der Lauf ist.
        st.foam = st.foam.max(smoothstep(0.45, 1.1, slope[i]) * open[i] * lerp(0.6, 1.0, 1.0 - creek));
        st.open = open[i];
        // Im fremden Wasser gräbt der Lauf keinen eigenen Kolk mehr.
        let inside =
            |p: &Option<Station>, d: f32| p.map_or(1.0, |p| smoothstep(0.3, 1.2, d / p.half[0].max(p.half[1])));
        st.depth *= lerp(0.25, 1.0, inside(&joint, total - st.s) * inside(&head, st.s));
        // Quellen geben der Simulation den Zufluss vor, See und Meer den Spiegel.
        let source = if head.is_some() { 0.25 } else { 1.0 - smoothstep(4.0, 12.0, st.s / width[i].max(0.05)) };
        st.hold = source.max(0.7 * (1.0 - open[i]));
        if mouth {
            // Ins Meer hinaus läuft die Rinne aus.
            let t = smoothstep(0.3, 1.0, (total - st.s) / runout(st.discharge, cell));
            st.depth = lerp(0.012, st.depth, t);
        }
    }
    plunge_pools(&mut out);
    // Stoffe ändern sich nur über lange Strecken; an der Mündung zählt der Lauf.
    let raw: Vec<Tint> = pts.iter().map(|p| quality.at(input, p[0], p[1])).collect();
    for c in 0..3 {
        let v: Vec<f32> = raw.iter().map(|t| t[c]).collect();
        for (st, t) in out.iter_mut().zip(smooth(&smooth(&v, |_| 12), |_| 12)) {
            st.tint[c] = t;
        }
    }
    let near_end = m.saturating_sub((2.0 * out[m - 1].half[0] / ds) as usize + 6);
    let at_end = out[near_end].tint;
    out[near_end..].iter_mut().for_each(|s| s.tint = at_end);
    Some(out)
}

/// So weit (Welt) vor seinem Ende im Meer läuft das Bett eines Flusses aus.
pub(super) fn runout(discharge: f32, cell: f32) -> f32 {
    (2.5 + 2.0 * width_cells(discharge)) * cell
}

/// Wo ein Fall endet, brodelt das Becken. Dieselben Stellen wie der Aufschlag in `spray`.
fn plunge_pools(river: &mut [Station]) {
    let mut drop = 0.0;
    for k in 1..river.len() {
        let (a, b) = (river[k - 1], river[k]);
        let width = b.half[0] + b.half[1];
        if smoothstep(0.35, 1.1, b.slope) * b.open > 0.05 {
            drop += (a.level - b.level).max(0.0);
            continue;
        }
        if drop > 0.25 && width >= 0.09 {
            let strength = smoothstep(0.1, 2.5, drop) * (0.3 + 0.7 * (width / 0.6).min(1.0));
            for s in river.iter_mut().filter(|s| (s.s - b.s).abs() < 4.0 * width) {
                if strength > s.pool[1] {
                    s.pool = [s.s - b.s, strength];
                }
            }
        }
        drop = 0.0;
    }
}

/// Kanalbreite der Sim (`MeanderState.beltWidthCells`, an `sim_meander_width`
/// geprüft): ∝ √Q nach Leopold/Maddock, gedeckelt.
pub fn width_cells(q: f32) -> f32 {
    (0.0894 * q.max(0.0).sqrt()).min(WIDTH_CAP_CELLS)
}

#[cfg(test)]
mod tests {
    use super::{FADES, Left, Line, Taken, ramp};

    /// Schickt die Sim ihr Wasser nur für einen Stand woandershin, folgt der Fluss nicht. Bleibt es fort, folgt er und
    /// bleibt dort. Ohne Vorgänger, nach einem großen Sprung und wo der Spieler es umgeleitet hat, folgt er sofort.
    #[test]
    fn a_river_follows_its_water_only_for_good() {
        let mut left = Left::default();
        let mut state = |year: f64, ends: &[(f32, bool)]| -> Vec<bool> {
            left.next(year, &[]);
            ends.iter().map(|&(x, by_hand)| left.for_good([x, 50.0], by_hand)).collect()
        };
        assert!(state(500.0, &[]).is_empty());
        assert_eq!(state(600.0, &[(20.0, false)]), [false], "nur kurz");
        assert!(state(700.0, &[]).is_empty());
        let years = [800.0, 900.0, 1000.0, 1100.0].map(|year| state(year, &[(20.0 + 0.01 * year as f32, false)])[0]);
        assert_eq!(years, [false, false, true, true], "wandert langsam mit");
        // Ein Strich an einem Fluss gibt den anderen nicht frei, auch nicht beim zweiten Mal.
        assert_eq!(state(1200.0, &[(60.0, false)]), [false]);
        assert_eq!(state(1200.0, &[(60.0, false), (90.0, true)]), [false, true], "Strich nebenan");
        assert_eq!(state(1200.0, &[(60.0, false), (90.0, false)]), [false, true], "und bleibt");
        assert_eq!(state(1350.0, &[(60.0, false)]), [true], "gezählt ab dem ersten Mal");
        assert_eq!(state(2200.0, &[(30.0, false)]), [true], "Sprung");
        assert!(Left::default().for_good([1.0; 2], false), "einzelner Stand");
    }

    /// Als Strich zählt, wo die Störung zunimmt, 150 Jahre lang. Eine alte Spur klingt über Jahrhunderte ab, ohne je
    /// wieder einer zu werden, ein neuer Strich auf ihr ist einer.
    #[test]
    fn an_old_trace_is_no_stroke() {
        let mut left = Left::default();
        let mut struck = |year: f64, disturb: [f32; 3]| {
            left.next(year, &disturb);
            left.fresh.keys().copied().collect::<Vec<_>>()
        };
        let old = |years: f64| 0.9 * (-years / FADES).exp() as f32;
        assert!(struck(1000.0, [0.9, 0.0, 0.0]).is_empty(), "von vor dem Laden");
        assert!(struck(1107.0, [old(107.0), 0.0, 0.0]).is_empty());
        assert_eq!(struck(1107.0, [old(107.0), 0.3, 0.0]), [1], "Strich nebenan");
        assert_eq!(struck(1200.0, [old(200.0), 0.3 * (-93.0f32 / 1200.0).exp(), 0.0]), [1], "wirkt noch nach");
        assert!(struck(1300.0, [old(300.0), 0.3 * (-193.0f32 / 1200.0).exp(), 0.0]).is_empty());
        assert_eq!(struck(1300.0, [1.0, 0.0, 0.0]), [0], "auf der alten Spur");
        assert!(struck(3000.0, [0.5, 0.0, 0.5]).is_empty(), "nach einem Sprung unbekannt");
        assert_eq!(struck(4000.0, [0.2, 0.0, 1.0]), [2], "aber gesättigt ist er frisch");
        assert_eq!(struck(4000.0, [0.2, 0.0, 1.0]), [2], "auch beim nächsten Strich auf dieselbe Zelle");
    }

    /// Hinter jedem Ende eines anderen beginnt ein Lauf genau dort, auch wenn die Lücke nur einen Punkt lang ist. Geht er
    /// weiter, weil das Stück dazwischen zu kurz ist, steht kein Punkt zweimal darin.
    #[test]
    fn a_run_behind_a_dead_end_overlaps_by_one_point() {
        let line = Line { pts: (0..80).map(|i| [2.0 + 0.5 * i as f32, 10.0]).collect(), q: vec![1000.0; 80] };
        let parts = |gaps: &[[usize; 2]]| {
            let mut taken = Taken { n: 200, mask: vec![false; 200 * 200] };
            for p in gaps.iter().flat_map(|&[from, to]| &line.pts[from..to]) {
                let c = p.map(|v| ((v + 0.5) * 4.0) as usize);
                taken.mask[c[1] * 200 + c[0]] = true;
            }
            // In jeder Lücke endet gleich am Anfang ein anderer.
            taken.free_parts(&line, |between| vec![(between[0], 500.0)])
        };
        let one = parts(&[[20, 21]]);
        assert_eq!([one.len(), one[0].pts.len(), one[1].pts.len()], [2, 21, 60]);
        assert_eq!([one[0].pts[20], one[1].pts[0]], [line.pts[20]; 2]);
        let on = parts(&[[20, 23], [28, 30]]);
        assert!(on.iter().all(|l| l.pts.is_sorted_by(|a, b| a[0] < b[0])), "ein Punkt doppelt");
        assert_eq!(on.last().unwrap().pts[0], line.pts[20]);
    }

    #[test]
    fn a_river_stays_up_on_the_neck_of_a_loop_and_falls_at_its_end() {
        let points = |high: fn(f32) -> f32| (0..60).map(move |i| (0.1 * i as f32, high(0.1 * i as f32)));
        let long = 9.0 * 0.35;
        assert!(ramp(0.35, points(|_| 0.35), 15000.0) < 1.4, "Graben durch den Hals");
        assert_eq!(ramp(0.35, points(|left| 0.05 * left), 15000.0), long, "fällt mit dem Land");
        assert_eq!(ramp(0.35, points(|_| 0.35), 1200.0), long, "Bäche wie bisher");
    }
}
