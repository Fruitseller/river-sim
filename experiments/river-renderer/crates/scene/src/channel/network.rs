//! Mittellinien aller Gerinne: Mäander-Läufe der Sim (samt Zubringern) und dort,
//! wo der D8-Abfluss einen Lauf verlässt oder gar keinen hat, Ketten aus dem
//! Empfänger-Baum. Punkte in Zellkoordinaten, Quelle → Mündung.

use std::collections::BTreeMap;
use std::ops::Range;

use super::station::{at_sea, clear_between, width_cells};
use super::{Input, Params, noise, smoothstep};
use crate::{Scene, SceneError};

#[derive(Clone)]
pub struct Line {
    pub pts: Vec<[f32; 2]>,
    /// Abfluss je Punkt (Zellen).
    pub q: Vec<f32>,
}

impl Line {
    pub fn peak(&self) -> f32 {
        self.q.iter().copied().fold(0.0, f32::max)
    }

    /// Der Punkt aus `range`, der `p` am nächsten liegt.
    fn nearest(&self, p: [f32; 2], range: Range<usize>) -> usize {
        range.min_by(|&a, &b| dist(self.pts[a], p).total_cmp(&dist(self.pts[b], p))).unwrap()
    }
}

/// Punktabstand der Linien (Zellen).
pub const STEP: f32 = 0.5;
/// Kürzere Läufe sind Reste der Kopplung, keine Gewässer (Zellen).
const MIN_LENGTH: f32 = 7.0;
/// D8-Ketten erst ab diesem Abfluss: darunter hat jeder Hang eine Rinne.
pub const BRANCH_MIN_Q: f32 = 900.0;
/// So weit (Zellen Einzugsgebiet) reicht er stromauf, sonst käme er mitten im Hang aus dem Nichts.
const SPRING: f32 = 200.0;
/// Ein Seitenarm, der einen Lauf verlässt, führt diesen Anteil des Abflusses: im
/// D8-Netz der Sim fließt dort alles, im Mäander-Lauf ebenso.
const BRANCH_SHARE: f32 = 0.6;
/// Abfluss in einem tiefen Durchbruch, dem der Lauf der Sim noch nicht folgt: ein schmaler Arm,
/// zwei Fünftel so breit wie der Fluss, der daneben durch die Schleife zieht.
const BREACH_Q: f32 = 900.0;
/// So weit (Zellen) neben einem Lauf gilt der D8-Abfluss als dessen Wasser: die
/// Rinne der Sim liegt oft ein bis zwei Zellen neben der Mittellinie, in Schluchten auch weiter.
pub const COVER: f32 = 4.5;
/// So viele Wassertiefen über dem Spiegel am Abzweig muss das alte Bett liegen, damit nichts mehr
/// hineinläuft. Gemessen an 36 Ständen mit Läufen ab 900 Zellen: Wo das D8-Netz nur neben dem
/// Lauf pendelt, sind es bis 0,9 und in einem Fall 1,2; darüber beginnt es bei 1,45.
const LEFT_DRY: f32 = 1.25;
/// Ab so viel Störung (`sim_disturb`, voll ab 0,04 Sim-Höhe je Strich, klingt über 1200 Jahre ab)
/// gilt ein Durchstich als vom Spieler gegraben.
const BY_HAND: f32 = 0.05;
/// Von diesem Anteil seines Abflusses an gilt ein Fluss als gespeist. An den 76 Enden an Land in 43 Ständen aus sieben
/// Welten führt die Sim entweder höchstens das 0,06-fache (einmal 0,28) oder mindestens das 0,88-fache.
pub const FED: f32 = 0.3;
/// So viele Punkte (zwölf Zellen) am Stück muss die Sim einen Lauf wieder speisen, damit er von da an weiterfließt: Ein
/// Fluss, der sein trockenes Bett nur kreuzt, speist es auf neun.
const FED_AGAIN: usize = 24;
/// Breiter (Zellen) ist kein Strand, den ein Fluss seit der letzten Kopplung vor sich abgelagert hat.
const BEACH: f32 = 16.0;
/// Wassertiefe je Zelle Breite (Welt), `SimConfig.meanderBeltDepthPerWidth` × Überhöhung.
const DEPTH_PER_WIDTH: f32 = 0.0021 * 24.0;

pub fn lines(scene: &Scene, input: &Input, params: &Params) -> Result<Vec<Line>, SceneError> {
    let mut out = meanders(scene, input, params)?;
    if !input.area.is_empty() && !input.receiver.is_empty() {
        let (runs, breaches) = captured(input, out);
        out = runs;
        let extra = branches(input, &out, &breaches);
        out.extend(extra);
    }
    out.sort_by(|a, b| b.peak().total_cmp(&a.peak()));
    Ok(out)
}

fn meanders(scene: &Scene, input: &Input, params: &Params) -> Result<Vec<Line>, SceneError> {
    let (Some(cells), Some(starts), Some(q)) = (
        scene.buffers.get("sim_meander_cell"),
        scene.buffers.get("sim_meander_strip_starts"),
        scene.buffers.get("sim_meander_discharge"),
    ) else {
        return Ok(Vec::new());
    };
    let (cells, starts, q) = (cells.f32s()?, starts.indices()?, q.f32s()?);
    let nodes = q.len();
    if cells.len() != 2 * nodes || starts.last().is_some_and(|&e| e as usize > nodes) || !starts.is_sorted() {
        return Err(SceneError::Invalid {
            what: "sim_meander_*".into(),
            why: format!(
                "{} Koordinaten und {:?} als letzter Anfang passen nicht zu {nodes} Knoten",
                cells.len(),
                starts.last()
            ),
        });
    }
    let mut out = Vec::new();
    for w in starts.windows(2) {
        let (a, b) = (w[0] as usize, w[1] as usize);
        if b < a + 3 {
            continue;
        }
        let pts: Vec<[f32; 2]> = (a..b).map(|k| [cells[2 * k], cells[2 * k + 1]]).collect();
        let mut q = q[a..b].to_vec();
        let mut mid = q.clone();
        mid.sort_by(f32::total_cmp);
        if mid[mid.len() / 2] < params.min_discharge || length(&pts) < MIN_LENGTH {
            continue;
        }
        // Unter dem Gletscher fließt es verborgen: der Bach beginnt am Eisrand.
        let ice = |p: &[f32; 2]| input.sample(&input.ice, p[0], p[1]) > 0.05;
        let start = pts.iter().rposition(ice).map_or(0, |i| i + 1);
        let (pts, mut q) = (pts[start..].to_vec(), q.split_off(start));
        // Ein Lauf im Meer ist keiner: am ersten Meerespunkt enden.
        let end = pts.iter().position(|p| input.sample(&input.h, p[0], p[1]) < input.sea).map_or(pts.len(), |e| e + 1);
        if end < 4 {
            continue;
        }
        q.truncate(end);
        let mut line = resample(&pts[..end], &q, 3);
        loosen(input, &mut line);
        out.push(line);
    }
    Ok(out)
}

fn length(p: &[[f32; 2]]) -> f32 {
    p.windows(2).map(|w| dist(w[0], w[1])).sum()
}

pub fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Gleichmäßiger Abstand `STEP`, dann `rounds` Glättungen (Enden fest): nimmt
/// den Zubringern die Treppen des D8-Rasters, aus denen sie entstanden sind.
pub fn resample(p: &[[f32; 2]], q: &[f32], rounds: usize) -> Line {
    let total = length(p);
    let m = (total / STEP).round().max(2.0) as usize;
    let (mut pts, mut qs) = (Vec::with_capacity(m + 1), Vec::with_capacity(m + 1));
    let (mut k, mut done) = (0, 0.0);
    for s in 0..=m {
        let at = total * s as f32 / m as f32;
        while k + 2 < p.len() && done + dist(p[k], p[k + 1]) < at {
            done += dist(p[k], p[k + 1]);
            k += 1;
        }
        let t = ((at - done) / dist(p[k], p[k + 1]).max(1e-6)).clamp(0.0, 1.0);
        pts.push([p[k][0] + (p[k + 1][0] - p[k][0]) * t, p[k][1] + (p[k + 1][1] - p[k][1]) * t]);
        qs.push(q[k] + (q[k + 1] - q[k]) * t);
    }
    for _ in 0..rounds * 4 {
        let old = pts.clone();
        for i in 1..m {
            for c in 0..2 {
                pts[i][c] = 0.25 * old[i - 1][c] + 0.5 * old[i][c] + 0.25 * old[i + 1][c];
            }
        }
    }
    Line { pts, q: qs }
}

/// Bäche folgen dem Achtwege-Raster der Sim in schnurgeraden Stücken. Auf
/// flachem Grund pendeln sie hier um diese Linie, an steilen Hängen bleiben sie
/// in ihrer Rinne; Enden bleiben fest.
fn loosen(input: &Input, line: &mut Line) {
    let m = line.pts.len();
    let old = line.pts.clone();
    let seed = (old[0][0] * 8.0) as u32 ^ ((old[0][1] * 8.0) as u32) << 12;
    for i in 1..m - 1 {
        let (a, b) = (old[i.saturating_sub(4)], old[(i + 4).min(m - 1)]);
        let d = dist(a, b).max(1e-6);
        let side = [-(b[1] - a[1]) / d, (b[0] - a[0]) / d];
        // Quergefälle: im eingeschnittenen Tal bleibt kein Platz zum Pendeln.
        let at = |n: f32| input.sample(&input.h, old[i][0] + side[0] * n, old[i][1] + side[1] * n);
        let wall = (at(2.5) - at(0.0)).max(at(-2.5) - at(0.0)).max(0.0);
        let room = 1.0 - smoothstep(0.10, 0.45, wall);
        let small = 1.0 - smoothstep(1500.0, 5000.0, line.q[i]);
        let ends = smoothstep(0.0, 14.0, i.min(m - 1 - i) as f32);
        let s = i as f32 * STEP;
        let sway = 1.5 * noise(s / 6.5, 0.5, seed) + 0.6 * noise(s / 2.6, 0.5, seed + 1);
        for c in 0..2 {
            line.pts[i][c] += side[c] * sway * room * small * ends;
        }
    }
}

/// Läufe, denen der Pinsel das Wasser abgegraben hat. Sie folgen ab dem Abzweig sofort dem D8-Netz
/// bis in den nächsten Lauf, und ihr altes Bett bleibt leer, bis es wieder Wasser bekommt.
///
/// Gräbt sich der Fluss selbst durch den Hals, führt die Schleife ihn weiter: Die Sim koppelt ihre
/// Mäander nur alle 1000 Jahre ans Flussnetz, und erst dann verlässt sie die Schleife. Gezeigt wird
/// der Stand der Sim; bis dahin ist der Durchbruch ein schmaler Arm (`branches`), danach versiegt
/// die Schleife im Gedächtnis (`memory`). Zweites Ergebnis: Zellen, an denen solche Arme abzweigen.
fn captured(input: &Input, mut runs: Vec<Line>) -> (Vec<Line>, Vec<usize>) {
    let (mut dry, mut breaches) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < runs.len() {
        let mut from = 0;
        while let Some((fork, leaves, back)) = left_dry(input, &runs[k], from) {
            if !dug(input, fork, &runs[k].pts[back..]) {
                if runs[k].q[leaves] >= BRANCH_MIN_Q {
                    breaches.push(fork);
                }
                from = back;
                continue;
            }
            let old = &mut runs[k];
            let reach = 0.5 * width_cells(old.q[leaves]) + 1.0;
            dry.extend(old.pts[leaves..back].iter().map(|&p| (p, reach)));
            let rest = Line { pts: old.pts.split_off(back), q: old.q.split_off(back) };
            old.pts.truncate(leaves);
            old.q.truncate(leaves);
            let rest_at = runs.len();
            if length(&rest.pts) >= MIN_LENGTH {
                runs.push(rest);
            }
            let (ahead, joins) = way(input, &runs, k);
            if let Some((_, i)) = joins.filter(|&(run, _)| run == rest_at) {
                // Davor bringt höchstens ein Zubringer noch Wasser, sonst ist es ein Stummel.
                split(&mut runs, rest_at, i);
            }
            let q = vec![*runs[k].q.last().unwrap(); ahead.len()];
            lead_on(&mut runs[k], ahead, q);
            break;
        }
        k += 1;
    }
    // Zubringer der trockenen Schleife laufen weiter bis in den nächsten Fluss.
    for k in 0..runs.len() {
        let end = *runs[k].pts.last().unwrap();
        if dry.iter().any(|&(p, reach)| dist(p, end) < reach) {
            follow(input, &mut runs, k);
        }
    }
    runs.retain(|l| length(&l.pts) >= MIN_LENGTH);
    (runs, breaches)
}

/// Wo das Wasser der Sim einen Lauf verlässt, der bei `end` (Zellen) an Land aufhört.
struct Leaving {
    /// Punkt des Endes und erster Punkt des trockenen Betts.
    at: usize,
    leaves: usize,
    /// Wasser der Sim je Punkt.
    flows: Vec<f32>,
}

fn leaving(input: &Input, line: &Line, end: [f32; 2]) -> Leaving {
    let mut level = f32::MAX;
    let flows = line.pts.iter().map(|&p| {
        let here = input.sample(&input.h, p[0], p[1]).max(input.sample(&input.filled, p[0], p[1]));
        level = level.min(here.max(input.sea));
        water(input, p, level)
    });
    let flows: Vec<f32> = flows.collect();
    // Das Wasser liegt bis zu `COVER` neben dem Lauf: Es wechselt, wo er der Rinne am nächsten kommt.
    let reach = (2.0 * COVER / STEP) as usize;
    let channel = |i: usize| channel(input, line.pts[i]).map_or(line.pts[i], |c| cell(input, c));
    let at = line.nearest(end, 0..line.pts.len());
    let fed = (0..=at).rev().find(|&i| flows[i] >= FED * line.q[i]);
    let leaves = fed.map_or(0, |i| line.nearest(channel(i), i.saturating_sub(reach)..i + 1) + 1);
    Leaving { at, leaves, flows }
}

/// Hat der Spieler das Wasser umgeleitet: gegraben, wo es den Lauf verlässt, oder dessen Bett verschüttet? `fresh`:
/// Zellen, die er gerade erst verändert hat.
pub fn by_hand(input: &Input, line: &Line, end: [f32; 2], fresh: &BTreeMap<usize, f64>) -> bool {
    if fresh.is_empty() {
        return false;
    }
    let touched = |p: [f32; 2]| around(input, p, 1.5).any(|c| fresh.contains_key(&c));
    let Leaving { at, leaves, .. } = leaving(input, line, end);
    let bed = &line.pts[leaves.saturating_sub(4)..=at.max(leaves).min(line.pts.len() - 1)];
    let next = |&c: &usize| usize::try_from(input.receiver[c]).ok().filter(|&r| r != c);
    let away = std::iter::successors(channel(input, line.pts[leaves.saturating_sub(1)]), next).take(FED_AGAIN);
    bed.iter().any(|&p| touched(p)) || away.into_iter().any(|c| touched(cell(input, c)))
}

/// Flüsse, die das Wasser der Sim verlassen hat und die deshalb an Land enden (`left`: Nummer und Ende in Zellen),
/// biegen dort ab, wo es sie verlässt, und folgen dem D8-Weg bis in den nächsten Fluss oder ins Meer. Das alte Bett
/// fällt trocken. Speist die Sim es weiter unten wieder, fließt von da an ein eigener Fluss mit dem Wasser, das sie dort hat.
pub fn turn_off(input: &Input, mut runs: Vec<Line>, left: &[(usize, [f32; 2])]) -> Vec<Line> {
    let (mut gone, mut dry) = (Vec::new(), Vec::new());
    for &(k, end) in left {
        if gone.contains(&k) {
            continue;
        }
        let line = runs[k].clone();
        let Leaving { at, leaves, flows } = leaving(input, &line, end);
        let fed = |i: &usize| flows[*i] >= FED * line.q[*i];
        let channel = |i: usize| channel(input, line.pts[i]).map_or(line.pts[i], |c| cell(input, c));
        let again = |i: &usize| (*i..i + FED_AGAIN).all(|i| fed(&i));
        let back = (at + 1..line.pts.len().saturating_sub(FED_AGAIN)).find(again);
        let back = back.map(|i| line.nearest(channel(i), i..i + (2.0 * COVER / STEP) as usize));
        let bed = &line.pts[leaves..back.unwrap_or(line.pts.len())];
        dry.extend(bed.iter().map(|&p| (p, 0.5 * width_cells(line.q[at]) + 1.0)));
        if let Some(back) = back {
            let mut q = 0.0f32;
            let q = flows[back..].iter().zip(&line.q[back..]).map(|(flows, own)| {
                q = q.max(flows.min(*own));
                q
            });
            runs.push(Line { q: q.collect(), pts: line.pts[back..].to_vec() });
        }
        runs[k].pts.truncate(leaves);
        runs[k].q.truncate(leaves);
        // Nur an der Quelle Wasser: Da ist kein Fluss.
        if length(&runs[k].pts) < MIN_LENGTH {
            gone.push(k);
            continue;
        }
        let (mut ahead, joins) = way(input, &runs, k);
        // Beginnt hier ein Lauf, meist der schmale Arm von `branches`, ist es sein eigenes Wasser.
        if let Some((arm, i)) = joins.filter(|&(_, i)| i < FED_AGAIN) {
            ahead.extend(&runs[arm].pts[i + 1..]);
            gone.push(arm);
        }
        // Er führt, was die Sim dort führt; der Unterschied zum Lauf verteilt sich auf den Anfang.
        let own = runs[k].q[leaves - 1];
        let q = ahead.iter().enumerate().map(|(i, &p)| {
            let area = around(input, p, 1.5).map(|c| input.area[c]).fold(own, f32::max);
            own + (area - own) * (i as f32 / FED_AGAIN as f32).min(1.0)
        });
        let q = q.collect();
        lead_on(&mut runs[k], ahead, q);
    }
    let mut k = 0..;
    runs.retain(|_| !gone.contains(&k.next().unwrap()));
    // Bäche, die in das alte Bett mündeten. Flüsse kommen in der nächsten Runde.
    for k in 0..runs.len() {
        let end = *runs[k].pts.last().unwrap();
        if runs[k].peak() < BRANCH_MIN_Q && !at_sea(input, end) && dry.iter().any(|&(p, reach)| dist(p, end) < reach) {
            follow(input, &mut runs, k);
        }
    }
    runs.sort_by(|a, b| b.peak().total_cmp(&a.peak()));
    runs
}

/// Größter D8-Abfluss im Umkreis `COVER`, den kein Rücken von einem Wasser auf Höhe `level` (Welt) trennt.
pub fn water(input: &Input, p: [f32; 2], level: f32) -> f32 {
    channel_at(input, p, level).map_or(0.0, |c| input.area[c])
}

/// Zelle, in der das Wasser an diesem Ort fließt. Hinter einem Rücken fließt das eines anderen Tals.
fn channel(input: &Input, p: [f32; 2]) -> Option<usize> {
    channel_at(input, p, input.sample(&input.h, p[0], p[1]).max(input.sample(&input.filled, p[0], p[1])))
}

fn channel_at(input: &Input, p: [f32; 2], level: f32) -> Option<usize> {
    let cells = around(input, p, COVER).take_while(|_| !input.area.is_empty());
    cells.fold(None, |best, c| {
        // Der Blick über das Gelände ist teuer, nötig nur für eine stärkere Zelle.
        let stronger = best.is_none_or(|b: usize| input.area[c] > input.area[b]);
        if stronger && clear_between(input, p, cell(input, c), level) { Some(c) } else { best }
    })
}

fn cell(input: &Input, k: usize) -> [f32; 2] {
    [(k % input.n) as f32, (k / input.n) as f32]
}

/// Flüsse, deren Lauf auf dem Strand endet, den die Sim seit der letzten Kopplung davor abgelagert hat, laufen bis ins Meer.
pub fn reach_the_sea(input: &Input, runs: &mut [Line]) {
    for k in 0..runs.len() {
        let (end, q) = (*runs[k].pts.last().unwrap(), *runs[k].q.last().unwrap());
        let level = input.sample(&input.h, end[0], end[1]);
        if q >= BRANCH_MIN_Q && on_the_beach(input, end) && water(input, end, level) >= FED * q {
            let (ahead, _) = way(input, runs, k);
            let there = ahead.last().is_some_and(|p| input.sample(&input.h, p[0], p[1]) < input.sea);
            if there && length(&ahead) < BEACH {
                let q = vec![q; ahead.len()];
                lead_on(&mut runs[k], ahead, q);
            }
        }
    }
}

/// Flaches Land am Meer, aber noch nicht das Meer.
pub fn on_the_beach(input: &Input, p: [f32; 2]) -> bool {
    at_sea(input, p) && !around(input, p, 2.0).any(|c| input.h[c] < input.sea)
}

/// Führt den Lauf `k` von seinem Ende auf dem D8-Weg weiter.
fn follow(input: &Input, runs: &mut [Line], k: usize) {
    let (ahead, _) = way(input, runs, k);
    let q = vec![*runs[k].q.last().unwrap(); ahead.len()];
    lead_on(&mut runs[k], ahead, q);
}

/// Teilt den Lauf `at` vor Punkt `i`, der hintere Teil kommt ans Ende. Vor dem ersten Punkt gibt
/// es nichts zu teilen: Ein Lauf ohne Punkte bliebe übrig, an dem jeder scheitert, der sein Ende sucht.
fn split(runs: &mut Vec<Line>, at: usize, i: usize) {
    let old = &mut runs[at];
    let i = i.min(old.pts.len() - 1);
    if i > 0 {
        let (pts, q) = (old.pts.split_off(i), old.q.split_off(i));
        runs.push(Line { pts, q });
    }
}

/// Hängt den Weg `ahead` mit dem Abfluss `ahead_q` an einen Lauf. Dessen letztes Stück biegt mit ein, je breiter er ist,
/// desto weiter.
fn lead_on(line: &mut Line, ahead: Vec<[f32; 2]>, ahead_q: Vec<f32>) {
    let turn = line.pts.len().saturating_sub(24);
    let mut pts = line.pts[turn..].to_vec();
    pts.truncate(pts.len().saturating_sub(6).max(1));
    let mut q = vec![*line.q.last().unwrap(); pts.len()];
    pts.extend(ahead);
    q.extend(ahead_q);
    // Nichts zu biegen: Ein kurzer Lauf, der gleich mündet, verlöre sonst alle Punkte.
    if length(&pts) <= STEP {
        return;
    }
    let bend = resample(&pts, &q, (0.5 * width_cells(q[0]).powi(2)) as usize + 3);
    line.pts.splice(turn.., bend.pts);
    line.q.splice(turn.., bend.q);
}

/// Erste Strecke eines Laufs ab Punkt `from`, neben der kein D8-Abfluss mehr liegt und deren Bett zu
/// hoch für das Wasser am Abzweig ist: die Zelle, an der es abzweigt, ihr Anfang und der nächste
/// Punkt, an dem wieder welches fließt.
fn left_dry(input: &Input, line: &Line, from: usize) -> Option<(usize, usize, usize)> {
    let m = line.pts.len();
    let fed: Vec<Option<usize>> =
        (0..m).map(|i| strongest(input, line.pts[i]).filter(|&k| input.area[k] >= 0.5 * line.q[i])).collect();
    let mut i = from;
    while let Some(leaves) = (i + 1..m).find(|&i| fed[i].is_none() && fed[i - 1].is_some()) {
        let back = (leaves..m).find(|&i| fed[i].is_some()).unwrap_or(m);
        let fork = fed[leaves - 1].unwrap();
        let water = input.filled[fork];
        let bed = |p: &[f32; 2]| around(input, *p, 1.5).map(|k| input.h[k]).fold(f32::MAX, f32::min);
        let sill = line.pts[leaves..back].iter().map(bed).fold(f32::MIN, f32::max);
        if length(&line.pts[leaves..back]) > COVER
            && sill > water + LEFT_DRY * DEPTH_PER_WIDTH * width_cells(line.q[leaves])
        {
            return Some((fork, leaves, back));
        }
        i = back;
    }
    None
}

/// Führt der D8-Weg ab Zelle `k` durch Grabung des Spielers, bevor er `rest` wieder erreicht?
fn dug(input: &Input, k: usize, rest: &[[f32; 2]]) -> bool {
    let n = input.n;
    let next = |&cell: &usize| usize::try_from(input.receiver[cell]).ok().filter(|&r| r != cell);
    std::iter::successors(Some(k), next)
        .take(4 * n)
        .take_while(|&cell| {
            let p = [(cell % n) as f32, (cell / n) as f32];
            input.h[cell] >= input.sea && !rest.iter().any(|&o| dist(o, p) < COVER)
        })
        .any(|cell| input.disturb.get(cell).is_some_and(|&d| d > BY_HAND))
}

/// Der D8-Weg vom Ende des Laufs `from` bis in den nächsten Lauf, ins Meer oder in die Senke, und
/// wo er einmündet: Lauf und Punkt.
fn way(input: &Input, runs: &[Line], from: usize) -> (Vec<[f32; 2]>, Option<(usize, usize)>) {
    let n = input.n;
    // Wer gleich selbst an Land endet, führt nichts weiter.
    let last = |l: &Line| if at_sea(input, *l.pts.last().unwrap()) { 0 } else { FED_AGAIN / 2 };
    let far: Vec<usize> = runs.iter().map(|l| l.pts.len().saturating_sub(last(l))).collect();
    let mut out = Vec::new();
    let mut k = channel(input, *runs[from].pts.last().unwrap());
    while let Some(cell) = k.filter(|_| out.len() < 4 * n) {
        let p = [(cell % n) as f32, (cell / n) as f32];
        out.push(p);
        if input.h[cell] < input.sea {
            break;
        }
        let others = runs.iter().zip(&far).enumerate().filter(|&(run, _)| run != from);
        let near = others
            .flat_map(|(run, (l, &far))| l.pts[..far].iter().zip(&l.q).enumerate().map(move |(i, v)| (run, i, v)));
        let into = near
            .filter(|(.., (o, q))| **q >= BRANCH_MIN_Q && dist(**o, p) < 0.5 * width_cells(**q))
            .filter(|(.., (o, _))| clear_between(input, p, **o, input.h[cell]))
            .min_by(|a, b| dist(*a.2.0, p).total_cmp(&dist(*b.2.0, p)));
        if let Some((run, i, (o, _))) = into {
            out.push(*o);
            return (out, Some((run, i)));
        }
        k = usize::try_from(input.receiver[cell]).ok().filter(|&r| r != cell);
    }
    (out, None)
}

/// Zelle mit dem größten D8-Abfluss im Umkreis `COVER`.
fn strongest(input: &Input, p: [f32; 2]) -> Option<usize> {
    around(input, p, COVER).max_by(|&a, &b| input.area[a].total_cmp(&input.area[b]))
}

pub fn around(input: &Input, p: [f32; 2], reach: f32) -> impl Iterator<Item = usize> {
    let n = input.n;
    let range = move |c: f32| (c - reach).ceil().max(0.0) as usize..((c + reach).floor().max(0.0) as usize + 1).min(n);
    let cells = range(p[1]).flat_map(move |j| range(p[0]).map(move |i| (i, j)));
    cells.filter(move |&(i, j)| dist([i as f32, j as f32], p) <= reach).map(move |(i, j)| j * n + i)
}

/// D8-Ketten, die kein Lauf erklärt: Durchstiche am Mäanderhals, Flüsse ohne
/// Mäander-Lauf. Beide Enden reichen bis in das Gewässer, an dem sie hängen.
/// `breaches`: Zellen aus `captured`.
fn branches(input: &Input, runs: &[Line], breaches: &[usize]) -> Vec<Line> {
    let n = input.n;
    // Größter Abfluss eines Laufs im Umkreis `COVER`.
    let mut cover = vec![0.0f32; n * n];
    for l in runs {
        for (p, &q) in l.pts.iter().zip(&l.q) {
            let r = COVER.ceil() as i32;
            let (ci, cj) = (p[0].round() as i32, p[1].round() as i32);
            for j in (cj - r).max(0)..=(cj + r).min(n as i32 - 1) {
                for i in (ci - r).max(0)..=(ci + r).min(n as i32 - 1) {
                    if dist([i as f32, j as f32], *p) <= COVER {
                        let c = &mut cover[j as usize * n + i as usize];
                        *c = c.max(q);
                    }
                }
            }
        }
    }
    let land = |k: usize| input.h[k] > input.sea;
    let free =
        |k: usize| land(k) && input.ice[k] < 0.05 && input.area[k] >= BRANCH_MIN_Q && cover[k] < 0.25 * input.area[k];
    let mut donor = vec![usize::MAX; n * n]; // stärkster Zufluss je Zelle
    let mut free_donors = vec![0u8; n * n];
    for k in 0..n * n {
        let r = input.receiver[k];
        if r < 0 || r as usize == k || !land(k) {
            continue;
        }
        let r = r as usize;
        if donor[r] == usize::MAX || input.area[k] > input.area[donor[r]] {
            donor[r] = k;
        }
        free_donors[r] += free(k) as u8;
    }
    let mut heads: Vec<usize> = (0..n * n).filter(|&k| free(k) && free_donors[k] == 0).collect();
    heads.sort_by(|&a, &b| input.area[b].total_cmp(&input.area[a]));
    let mut used = vec![false; n * n];
    let mut out = Vec::new();
    for head in heads {
        let mut chain = vec![head];
        // Stromauf bis in den Lauf, aus dem der Arm abzweigt.
        let mut up = donor[head];
        for _ in 0..4 {
            if up == usize::MAX || input.area[up] < BRANCH_MIN_Q {
                break;
            }
            chain.insert(0, up);
            up = donor[up];
        }
        let departs = chain.len() > 1;
        let (mut k, mut tail) = (head, 0);
        while !used[k] && tail < 4 && land(k) {
            used[k] = free(k);
            let r = input.receiver[k];
            if r < 0 {
                break;
            }
            k = r as usize;
            chain.push(k);
            tail = if free(k) { 0 } else { tail + 1 };
        }
        if chain.len() < 12 {
            continue;
        }
        // Führt ein anderer Lauf dieses Wasser heran, nur noch bis in ihn hinein.
        let (mut up, mut into) = (donor[head], 0);
        while !departs && into < 4 && up != usize::MAX && input.area[up] >= SPRING && input.ice[up] < 0.05 {
            chain.insert(0, up);
            into = if cover[up] > 0.8 * input.area[up] { into + 1 } else { 0 };
            up = donor[up];
        }
        let pts: Vec<[f32; 2]> = chain.iter().map(|&k| [(k % n) as f32, (k / n) as f32]).collect();
        // Der Abzweig liegt höchstens `COVER` neben dem Lauf, `head` ebenso weit davon entfernt.
        let from = |&b: &usize| dist(pts[0], [(b % n) as f32, (b / n) as f32]) < 2.0 * COVER;
        let breach = departs && breaches.iter().any(from);
        let share = if departs { BRANCH_SHARE } else { 1.0 };
        let q: Vec<f32> =
            chain.iter().map(|&k| (input.area[k] * share).min(if breach { BREACH_Q } else { f32::MAX })).collect();
        let mut line = resample(&pts, &q, 10);
        loosen(input, &mut line);
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ebene mit 0,002 Gefälle je Zelle nach rechts. Der Lauf kommt links herein, macht einen Bogen
    /// nach unten und läuft rechts weiter; die Entwässerung folgt ihm oder, `cut` tief gegraben,
    /// geradeaus durch den Hals.
    fn world(cut: Option<f32>) -> (Input, Line) {
        let n = 120;
        let mut pts: Vec<[f32; 2]> = (5..40).map(|i| [i as f32, 40.0]).collect();
        pts.extend((41..80).map(|j| [40.0, j as f32]));
        pts.extend((40..70).map(|i| [i as f32, 80.0]));
        pts.extend((40..80).rev().map(|j| [70.0, j as f32]));
        pts.extend((71..115).map(|i| [i as f32, 40.0]));
        let line = resample(&pts, &vec![5000.0; pts.len()], 0);
        let mut h: Vec<f32> = (0..n * n).map(|k| 10.0 - 0.002 * (k % n) as f32).collect();
        let cell = |p: &[f32; 2]| p[1] as usize * n + p[0] as usize;
        let neck: Vec<[f32; 2]> = (5..115).map(|i| [i as f32, 40.0]).collect();
        // Der Pinsel senkt auch den Fluss ein Stück oberhalb.
        for p in neck[30..].iter().take(if cut.is_some() { 80 } else { 0 }) {
            h[cell(p)] -= cut.unwrap();
        }
        let flows = if cut.is_some() { &neck } else { &pts };
        let (mut area, mut receiver) = (vec![1.0; n * n], vec![-1; n * n]);
        for (a, b) in flows.iter().zip(&flows[1..]) {
            area[cell(a)] = 5000.0;
            receiver[cell(a)] = cell(b) as i32;
        }
        area[cell(flows.last().unwrap())] = 5000.0;
        let input = Input {
            n,
            cell: 0.16,
            origin: [0.0; 2],
            sea: -1.0,
            filled: h.clone(),
            h,
            ice: vec![0.0; n * n],
            floodplain: vec![false; n * n],
            area,
            receiver,
            disturb: Vec::new(),
        };
        (input, line)
    }

    /// Mündet ein Durchstich genau am ersten Punkt des alten Laufs, bleibt der ganz. Im Spiel
    /// stürzte daran der Feld-Faden ab, nach einem Strich im Zeitraffer.
    #[test]
    fn splitting_never_leaves_an_empty_run() {
        let line = || Line { pts: (0..5).map(|k| [k as f32, 0.0]).collect(), q: vec![1.0; 5] };
        for (i, parts) in [(0, &[5][..]), (1, &[1, 4]), (4, &[4, 1]), (9, &[4, 1])] {
            let mut runs = vec![line()];
            split(&mut runs, 0, i);
            assert_eq!(runs.iter().map(|l| l.pts.len()).collect::<Vec<_>>(), parts, "vor Punkt {i}");
            assert!(runs.iter().all(|l| l.pts.len() == l.q.len()));
        }
    }

    /// Wie `world`, der Hals vom Spieler gegraben.
    fn dug_world(cut: f32) -> (Input, Line) {
        let (mut input, line) = world(Some(cut));
        input.disturb = input.h.iter().map(|&h| if h < 9.0 { 1.0 } else { 0.0 }).collect();
        (input, line)
    }

    /// Ein Lauf aus wenigen Punkten, der gleich an seinem Ende mündet, behält sie.
    #[test]
    fn a_short_run_that_joins_at_once_keeps_its_points() {
        for (points, ahead) in [(1, vec![]), (1, vec![[0.0, 0.1]]), (4, vec![]), (40, vec![]), (40, vec![[45.0, 0.0]])]
        {
            let mut line = Line { pts: (0..points).map(|k| [k as f32, 0.0]).collect(), q: vec![1.0; points] };
            let q = vec![1000.0; ahead.len()];
            lead_on(&mut line, ahead, q);
            assert!(!line.pts.is_empty() && line.pts.len() == line.q.len(), "{points} Punkte: {:?}", line.pts);
        }
    }

    /// Wie nah (Zellen) ein Lauf an `p` vorbeikommt.
    fn nearest(runs: &[Line], p: [f32; 2]) -> f32 {
        runs.iter().flat_map(|l| &l.pts).map(|o| dist(*o, p)).fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_deep_cut_takes_the_whole_river_and_leaves_the_loop_dry() {
        let (input, line) = dug_world(2.0);
        let (runs, _) = captured(&input, vec![line]);
        assert!(nearest(&runs, [55.0, 80.0]) > 20.0, "die Schleife führt noch Wasser");
        // Ein durchgehender Lauf durch den Hals, ohne Lücke und ohne Sprung.
        for i in 10..110 {
            assert!(nearest(&runs, [i as f32, 40.0]) < 1.0, "Lücke bei {i}");
        }
        for l in &runs {
            assert!(l.pts.windows(2).all(|w| dist(w[0], w[1]) < 3.0 * STEP), "Sprung");
            assert_eq!(l.pts.len(), l.q.len());
        }
        assert!(branches(&input, &runs, &[]).is_empty(), "derselbe Weg noch einmal als Seitenarm");
    }

    /// Gräbt sich der Fluss selbst durch, führt die Schleife ihn bis zur Kopplung, der Durchbruch
    /// ist ein Seitenarm.
    #[test]
    fn a_breach_of_the_sim_waits_for_the_coupling() {
        let (input, line) = world(Some(2.0));
        let before = line.pts.clone();
        let (runs, breaches) = captured(&input, vec![line]);
        assert!(runs.len() == 1 && runs[0].pts == before);
        let arms = branches(&input, &runs, &breaches);
        assert!(arms.len() == 1 && nearest(&arms, [55.0, 40.0]) < 1.0);
        assert!(width_cells(arms[0].peak()) < 0.5 * width_cells(runs[0].peak()), "kein schmaler Arm");
    }

    /// Ein Bach, der unten in die Schleife mündete, folgt nach dem Durchstich seinem Wasser weiter.
    #[test]
    fn a_tributary_of_the_dry_loop_reaches_the_river() {
        let (mut input, line) = dug_world(2.0);
        for j in 41..=110 {
            let k = j * input.n + 55;
            input.area[k] = 1200.0 + (110 - j) as f32;
            input.receiver[k] = (k - input.n) as i32;
        }
        let creek: Vec<[f32; 2]> = (80..=110).rev().map(|j| [55.0, j as f32]).collect();
        let creek = resample(&creek, &vec![1200.0; creek.len()], 0);
        let (runs, _) = captured(&input, vec![line, creek]);
        for j in 41..108 {
            assert!(nearest(&runs, [55.0, j as f32]) < 1.0, "Lücke bei {j}");
        }
        assert!(branches(&input, &runs, &[]).is_empty(), "derselbe Weg noch einmal als Seitenarm");
    }

    /// Ein Seitenarm beginnt nicht dort, wo sein Abfluss die Schwelle nimmt, sondern an der Quelle.
    #[test]
    fn a_creek_without_a_run_starts_at_its_spring() {
        let (mut input, line) = world(None);
        for j in 5..38 {
            let k = j * input.n + 90;
            input.area[k] = 50.0 * j as f32;
            input.receiver[k] = (k + input.n) as i32;
        }
        let creeks = branches(&input, &[line], &[]);
        assert_eq!(creeks.len(), 1);
        let top = creeks[0].pts[0];
        assert!((3.0..6.0).contains(&top[1]), "{top:?}");
        assert!(creeks[0].q[0] < 300.0 && nearest(&creeks, [90.0, 37.0]) < 2.0);
    }

    /// Solange das alte Bett kaum höher liegt, führen bis zur Kopplung beide Wege Wasser.
    #[test]
    fn a_shallow_neck_keeps_the_loop_running() {
        for cut in [None, Some(0.2)] {
            let (input, line) = world(cut);
            let before = line.pts.clone();
            let (runs, _) = captured(&input, vec![line]);
            assert!(runs.len() == 1 && runs[0].pts == before, "{cut:?}");
        }
    }
}
