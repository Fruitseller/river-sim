//! Mittellinien aller Gerinne: Mäander-Läufe der Sim (samt Zubringern) und dort,
//! wo der D8-Abfluss einen Lauf verlässt oder gar keinen hat, Ketten aus dem
//! Empfänger-Baum. Punkte in Zellkoordinaten, Quelle → Mündung.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::station::{Left, at_sea, clear_between, width_cells};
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
}

/// Der Punkt aus `range`, der `p` am nächsten liegt.
pub fn nearest(pts: &[[f32; 2]], p: [f32; 2], range: Range<usize>) -> usize {
    range.min_by(|&a, &b| dist(pts[a], p).total_cmp(&dist(pts[b], p))).unwrap()
}

/// Punktabstand der Linien (Zellen).
pub const STEP: f32 = 0.5;
/// Kürzere Läufe sind Reste der Kopplung, keine Gewässer (Zellen).
const MIN_LENGTH: f32 = 7.0;
/// Eine Falte der Mäanderlinie umschließt weniger als so viele Flussbreiten und ist höchstens `FOLD_WAY` Breiten lang.
/// Gemessen an 208 Stellen in 192 Ständen aus acht Welten: Falten bis 0,5 breit und 8 lang, echte Schleifen ab 0,75.
const FOLD_WIDTH: f32 = 0.6;
const FOLD_WAY: f32 = 12.0;
/// D8-Ketten erst ab diesem Abfluss: darunter hat jeder Hang eine Rinne.
pub const BRANCH_MIN_Q: f32 = 900.0;
/// So weit (Zellen Einzugsgebiet) reicht er stromauf, sonst käme er mitten im Hang aus dem Nichts.
const SPRING: f32 = 200.0;
/// Ein Seitenarm, der einen Lauf verlässt, führt diesen Anteil des Abflusses: im
/// D8-Netz der Sim fließt dort alles, im Mäander-Lauf ebenso. Wird er größer als der Lauf, nimmt er alles mit.
const BRANCH_SHARE: f32 = 0.6;
/// Abfluss in einem tiefen Durchbruch, dem der Lauf der Sim noch nicht folgt: ein schmaler Arm,
/// zwei Fünftel so breit wie der Fluss, der daneben durch die Schleife zieht.
const BREACH_Q: f32 = 900.0;
/// So weit (Zellen) neben einem Lauf gilt der D8-Abfluss als dessen Wasser: die
/// Rinne der Sim liegt oft ein bis zwei Zellen neben der Mittellinie, in Schluchten auch weiter.
pub const COVER: f32 = 4.5;
/// Liegt sie so weit daneben, kreuzt sie ihn höchstens so viele Punkte davor oder dahinter.
const ASIDE: usize = (2.0 * COVER / STEP) as usize;
/// So hoch (Welt je Zelle Flussbreite) über dem Spiegel am Abzweig muss das alte Bett liegen, damit nichts mehr
/// hineinläuft, bei einem großen Fluss 0,4. Gemessen an 36 Ständen mit Läufen ab 900 Zellen: Wo das D8-Netz nur neben
/// dem Lauf pendelt, sind es bis 0,045 und in einem Fall 0,06; darüber beginnt es bei 0,073.
const LEFT_DRY: f32 = 0.063;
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

pub(super) fn lines(scene: &Scene, input: &Input, params: &Params, past: &mut Left) -> Result<Vec<Line>, SceneError> {
    let (mut out, folds) = meanders(scene, input, params)?;
    if !input.area.is_empty() && !input.receiver.is_empty() {
        // Bäche, die in eine herausgeschnittene Falte mündeten und dort keinen Lauf mehr finden, gehen weiter bis in den
        // Fluss. Endet dort ein Fluss, führt ihn `close_gaps` weiter.
        for k in 0..out.len() {
            let end = *out[k].pts.last().unwrap();
            let apart = |(o, l): (usize, &Line)| o == k || l.pts.iter().all(|&p| dist(p, end) > COVER);
            if lies_dry(&folds, end) && out[k].peak() < BRANCH_MIN_Q && out.iter().enumerate().all(apart) {
                follow(input, &mut out, k);
            }
        }
        let (runs, breaches) = captured(input, out, past);
        out = runs;
        let extra = branches(input, &out, &breaches);
        out.extend(extra);
    }
    out.sort_by(|a, b| b.peak().total_cmp(&a.peak()));
    Ok(out)
}

/// Zweites Ergebnis: Punkte der herausgeschnittenen Falten (`unfold`) und wie weit das Wasser dort um sich reichte.
fn meanders(scene: &Scene, input: &Input, params: &Params) -> Result<(Vec<Line>, Dry), SceneError> {
    let (Some(cells), Some(starts), Some(q)) = (
        scene.buffers.get("sim_meander_cell"),
        scene.buffers.get("sim_meander_strip_starts"),
        scene.buffers.get("sim_meander_discharge"),
    ) else {
        return Ok((Vec::new(), Dry::new()));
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
    let (mut out, mut folds) = (Vec::new(), Dry::new());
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
        q.truncate(end);
        let (kept, flows) = unfold(&pts[..end], &q);
        if kept.len() < end {
            let cut = pts[..end].iter().zip(&q).filter(|(p, _)| !kept.contains(p));
            folds.extend(cut.map(|(&p, &q)| (p, 0.5 * width_cells(q) + 1.0)));
        }
        if kept.len() < 4 {
            continue;
        }
        let mut line = resample(&kept, &flows, 3);
        loosen(input, &mut line, kept[0]);
        out.push(line);
    }
    Ok((out, folds))
}

/// Schneidet Falten aus der Mäanderlinie der Sim: Stellen, an denen sie näher als eine Flussbreite zu sich zurückkehrt
/// und dazwischen kein Land umschließt. Gezeichnet liefe der Bach in eine Spitze und im eigenen Wasser zurück.
fn unfold(pts: &[[f32; 2]], q: &[f32]) -> (Vec<[f32; 2]>, Vec<f32>) {
    let (mut out, mut flows) = (Vec::with_capacity(pts.len()), Vec::with_capacity(q.len()));
    let mut i = 0;
    while i < pts.len() {
        let a = pts[i];
        out.push(a);
        flows.push(q[i]);
        let width = width_cells(q[i]).max(1.0);
        let (mut way, mut area, mut back) = (0.0, 0.0, i + 1);
        for j in i + 1..pts.len() {
            let (p, b) = (pts[j - 1], pts[j]);
            way += dist(p, b);
            if way > FOLD_WAY * width {
                break;
            }
            // Doppelte Fläche zwischen Hin- und Rückweg; durch den Weg geteilt ist sie der Abstand der Schenkel.
            area += (p[0] - a[0]) * (b[1] - a[1]) - (b[0] - a[0]) * (p[1] - a[1]);
            let gap = dist(a, b);
            if gap < width && way > 2.0 * width + gap && area.abs() < FOLD_WIDTH * width * way {
                back = j;
            }
        }
        i = back;
    }
    (out, flows)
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
/// in ihrer Rinne; Enden bleiben fest. Das Muster hängt an `place`: Wandert der Ort, springt es.
fn loosen(input: &Input, line: &mut Line, place: [f32; 2]) {
    let m = line.pts.len();
    let old = line.pts.clone();
    let seed = (place[0] * 8.0) as u32 ^ ((place[1] * 8.0) as u32) << 12;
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

/// Läufe, deren Wasser fort ist. Sie folgen ab dem Abzweig dem D8-Netz bis in den nächsten Lauf, und ihr altes
/// Bett bleibt leer, bis es wieder Wasser bekommt: sofort, wo der Pinsel es ihnen abgegraben hat, sonst erst, wenn es
/// lange genug fort ist (`Left::run_dry`). Dafür muss das alte Bett auch hoch genug liegen (`LEFT_DRY`), sonst bleibt
/// der Fluss darin, bis eine Kopplung ihn verlegt, auch ohne Wasser: Ohne diese Schwelle wären drei von vier Wechseln nur
/// Besuche, das Wasser käme binnen 200 Jahren zurück.
///
/// Die Sim koppelt ihre Mäander nur alle 1000 Jahre ans Flussnetz, in einem Sprung nur einmal je Stück (bis 2000
/// Jahre). Bis der Fluss seinem Durchbruch folgt, ist der ein schmaler Arm (`branches`), danach versiegt die Schleife
/// im Gedächtnis (`memory`). Zweites Ergebnis: Zellen, an denen solche Arme abzweigen.
fn captured(input: &Input, mut runs: Vec<Line>, past: &mut Left) -> (Vec<Line>, Vec<usize>) {
    // Der größte zuerst: Nähme ein Bach denselben Weg vor ihm, mündete der Fluss in den Bach.
    runs.sort_by(|a, b| b.peak().total_cmp(&a.peak()));
    let (mut dry, mut breaches) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < runs.len() {
        let mut from = 0;
        while let Some((fork, leaves, back)) = left_dry(input, &runs[k], from, past) {
            if past.run_dry(cell(input, fork), runs[k].q[leaves]) || dug(input, fork, &runs[k].pts[back..]) {
                leave_bed(input, &mut runs, k, leaves, back, &mut dry);
                break;
            }
            if runs[k].q[leaves] >= BRANCH_MIN_Q {
                breaches.push(fork);
            }
            from = back;
        }
        k += 1;
    }
    // Zubringer der trockenen Schleife laufen weiter bis in den nächsten Fluss.
    for k in 0..runs.len() {
        if lies_dry(&dry, *runs[k].pts.last().unwrap()) {
            follow(input, &mut runs, k);
        }
    }
    runs.retain(|l| length(&l.pts) >= MIN_LENGTH);
    (runs, breaches)
}

/// Punkte verlassener Betten (Zellen) und wie weit sie um sich reichen.
type Dry = Vec<([f32; 2], f32)>;

fn lies_dry(dry: &[([f32; 2], f32)], end: [f32; 2]) -> bool {
    dry.iter().any(|&(p, reach)| dist(p, end) < reach)
}

/// Legt den Lauf `k` ab Punkt `leaves` auf den D8-Weg. Ab `back` fließt sein Bett wieder, von da an als eigener Lauf.
/// Das trockene Bett kommt zu `dry`.
fn leave_bed(input: &Input, runs: &mut Vec<Line>, k: usize, leaves: usize, back: usize, dry: &mut Dry) {
    let old = &mut runs[k];
    let reach = 0.5 * width_cells(old.q[leaves]) + 1.0;
    // `left_dry` sieht die Rinne, die es wieder speist, schon bis zu `COVER` davor: Dort begänne der Rest stumpf in der
    // Wiese.
    let end = (back + ASIDE).min(old.pts.len());
    let back = if back < end { at_channel(input, old, back, back..end) } else { back };
    let rest = Line { pts: old.pts.split_off(back), q: old.q.split_off(back) };
    dry.extend(old.pts.split_off(leaves).into_iter().map(|p| (p, reach)));
    old.q.truncate(leaves);
    let rest_at = runs.len();
    if length(&rest.pts) >= MIN_LENGTH {
        runs.push(rest);
    }
    let (mut ahead, joins) = way(input, runs, k, dry);
    if let Some((_, i)) = joins.filter(|&(run, _)| run == rest_at) {
        // Davor bringt höchstens ein Zubringer noch Wasser, sonst ist es ein Stummel.
        split(runs, rest_at, i);
        // Das Stück danach, jetzt der letzte Lauf, ist oft zu kurz für einen eigenen. Ein Fluss findet trotzdem weiter
        // (`close_gaps`), ein Bach endete kurz vor dem Meer: Er nimmt es mit, wenn sein Wasser darin bis ans Ende läuft.
        // Kreuzt es das alte Bett nur, folgt er ihm weiter (`captured`).
        let brook = *runs[k].q.last().unwrap() < BRANCH_MIN_Q;
        let short = |tail: &Line| length(&tail.pts) < MIN_LENGTH + COVER;
        let stays = |tail: &Line| {
            let end = *tail.pts.last().unwrap();
            let mut path = downstream(input, channel(input, tail.pts[0])).take(2 * (MIN_LENGTH + COVER) as usize);
            path.any(|c| dist(cell(input, c), end) < COVER)
        };
        if let Some(tail) = runs.pop_if(|tail| brook && short(tail) && stays(tail)) {
            ahead.extend(&tail.pts[1..]);
        }
    }
    dry.extend(turn_sooner(input, &mut runs[k], &mut ahead).into_iter().map(|p| (p, reach)));
    lead_on(input, &mut runs[k], ahead);
}

/// Führt der Weg `ahead` im eigenen Bett des Laufs zurück, fließt dort nur noch ein Zubringer, dem Fluss entgegen: Er
/// biegt schon da ab, wo der Weg das Bett verlässt. Sonst liefe er hinab, kehrte um und endete breit in der Wiese.
/// Ergebnis: das Stück Bett, das er damit aufgibt.
fn turn_sooner(input: &Input, line: &mut Line, ahead: &mut Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let reach = 0.5 * width_cells(*line.q.last().unwrap()) + 1.0;
    // Gleich hinter dem Abzweig liegen Weg und Lauf immer beieinander.
    let above = line.pts.len().saturating_sub(ASIDE);
    let meets = |p: &[f32; 2]| line.pts[..above].iter().position(|&o| dist(o, *p) < reach);
    let near: BTreeSet<usize> = ahead.iter().filter_map(meets).collect();
    // Er führt auch an einer Schleife vorbei, die der Fluss davor noch durchläuft. Die bleibt: Ihr Wasser fließt mit
    // ihm. Zurück läuft er erst, wenn ihm das Wasser auf mehr als der Hälfte der Punkte entgegenkommt. `ASIDE` davon
    // zählen nicht: An beiden Enden liegt das andere Wasser zu nah.
    let returns = |&turn: &usize| {
        let back = (turn..line.pts.len()).filter(|&i| against(input, line, i)).count();
        2 * back + ASIDE > line.pts.len() - turn
    };
    let Some(turn) = near.into_iter().find(returns) else { return Vec::new() };
    ahead.drain(..nearest(ahead, line.pts[turn], 0..ahead.len()));
    line.q.truncate(turn + 1);
    line.pts.split_off(turn + 1)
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
    let at = nearest(&line.pts, end, 0..line.pts.len());
    let fed = (0..=at).rev().find(|&i| flows[i] >= FED * line.q[i] && !against(input, line, i));
    let leaves = fed.map_or(0, |i| at_channel(input, line, i, i.saturating_sub(ASIDE)..i + 1) + 1);
    Leaving { at, leaves, flows }
}

/// Fließt das Wasser der Sim bei Punkt `i` dem Lauf entgegen? Dann speist es ihn nicht: Ein Zubringer läuft in dessen
/// altem Bett zurück bis dorthin, wo der Fluss es verlassen hat.
fn against(input: &Input, line: &Line, i: usize) -> bool {
    let Some(from) = channel(input, line.pts[i]) else { return false };
    let (a, b) = (cell(input, from), cell(input, downstream(input, Some(from)).take(6).last().unwrap()));
    let (c, d) = (line.pts[i.saturating_sub(6)], line.pts[(i + 6).min(line.pts.len() - 1)]);
    let along = (b[0] - a[0]) * (d[0] - c[0]) + (b[1] - a[1]) * (d[1] - c[1]);
    along < -0.5 * dist(a, b) * dist(c, d)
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
    let away = downstream(input, channel(input, line.pts[leaves.saturating_sub(1)])).take(FED_AGAIN);
    bed.iter().any(|&p| touched(p)) || away.map(|c| cell(input, c)).any(touched)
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
        let again = |i: &usize| (*i..i + FED_AGAIN).all(|i| fed(&i));
        let back = (at + 1..line.pts.len().saturating_sub(FED_AGAIN)).find(again);
        let back = back.map(|i| at_channel(input, &line, i, i..i + ASIDE));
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
        let (mut ahead, joins) = way(input, &runs, k, &[]);
        // Beginnt hier ein Lauf, meist der schmale Arm von `branches`, ist es sein eigenes Wasser.
        if let Some((arm, i)) = joins.filter(|&(_, i)| i < FED_AGAIN) {
            ahead.extend(&runs[arm].pts[i + 1..]);
            gone.push(arm);
        } else {
            ahead = way(input, &runs, k, &dry).0;
        }
        lead_on(input, &mut runs[k], ahead);
    }
    let mut k = 0..;
    runs.retain(|_| !gone.contains(&k.next().unwrap()));
    // Bäche, die in das alte Bett mündeten. Flüsse kommen in der nächsten Runde.
    for k in 0..runs.len() {
        let end = *runs[k].pts.last().unwrap();
        if runs[k].peak() < BRANCH_MIN_Q && !at_sea(input, end) && lies_dry(&dry, end) {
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

/// Punkt aus `range`, an dem der Lauf der Rinne am nächsten kommt, in der das Wasser bei Punkt `i` fließt. Sie liegt
/// bis zu `COVER` neben ihm, und erst dort wechselt es zwischen beiden.
fn at_channel(input: &Input, line: &Line, i: usize, range: Range<usize>) -> usize {
    let p = line.pts[i];
    nearest(&line.pts, channel(input, p).map_or(p, |c| cell(input, c)), range)
}

/// Der D8-Weg ab Zelle `from`, sie selbst zuerst.
fn downstream(input: &Input, from: Option<usize>) -> impl Iterator<Item = usize> {
    std::iter::successors(from, |&c| usize::try_from(input.receiver[c]).ok().filter(|&r| r != c))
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
            let (ahead, _) = way(input, runs, k, &[]);
            let there = ahead.last().is_some_and(|p| input.sample(&input.h, p[0], p[1]) < input.sea);
            if there && length(&ahead) < BEACH {
                lead_on(input, &mut runs[k], ahead);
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
    let (ahead, _) = way(input, runs, k, &[]);
    lead_on(input, &mut runs[k], ahead);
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

/// Hängt den Weg `ahead` an einen Lauf. Dessen letztes Stück biegt mit ein, je breiter er ist, desto weiter.
fn lead_on(input: &Input, line: &mut Line, ahead: Vec<[f32; 2]>) {
    // Er führt, was die Sim dort führt. Was am Abzweig fehlt, verteilt sich auf den Anfang; was unterwegs zufließt, führt
    // er sofort, sonst wäre er schmaler als sein Zufluss. Am Ende steht schon der Abfluss des Gewässers, in das er mündet.
    let own = *line.q.last().unwrap();
    let mouth = ahead.iter().rposition(|&p| dist(p, ahead[ahead.len() - 1]) > COVER).unwrap_or(0);
    let area = |i: usize| around(input, ahead[i], 1.5).map(|c| input.area[c]).fold(own, f32::max);
    let flow = |i: usize| area(i) - (area(0) - own) * (1.0 - i as f32 / FED_AGAIN as f32).max(0.0);
    let ahead_q: Vec<f32> = (0..ahead.len()).map(|i| flow(i.min(mouth)).max(own)).collect();
    let turn = line.pts.len().saturating_sub(24);
    let mut pts = line.pts[turn..].to_vec();
    pts.truncate(pts.len().saturating_sub(6).max(1));
    let mut q = vec![own; pts.len()];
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
/// Punkt, an dem wieder welches fließt. Gilt sie schon als trocken (`Left::was_dry`), zählt die Höhe nicht: Im Gefälle
/// hängt sie daran, wo genau das Wasser abzweigt, und das wechselt um bis zu acht Zellen hin und her.
fn left_dry(input: &Input, line: &Line, from: usize, past: &Left) -> Option<(usize, usize, usize)> {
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
            && (past.was_dry(cell(input, fork), line.q[leaves])
                || sill > water + LEFT_DRY * width_cells(line.q[leaves]))
        {
            return Some((fork, leaves, back));
        }
        i = back;
    }
    None
}

/// Führt der D8-Weg ab Zelle `k` durch Grabung des Spielers, bevor er `rest` wieder erreicht?
fn dug(input: &Input, k: usize, rest: &[[f32; 2]]) -> bool {
    downstream(input, Some(k))
        .take(4 * input.n)
        .take_while(|&c| input.h[c] >= input.sea && !rest.iter().any(|&o| dist(o, cell(input, c)) < COVER))
        .any(|c| input.disturb.get(c).is_some_and(|&d| d > BY_HAND))
}

/// Der D8-Weg vom Ende des Laufs `from` bis in den nächsten Lauf, ins Meer oder in die Senke, und
/// wo er einmündet: Lauf und Punkt.
fn way(input: &Input, runs: &[Line], from: usize, dry: &[([f32; 2], f32)]) -> (Vec<[f32; 2]>, Option<(usize, usize)>) {
    // Wer gleich selbst an Land endet, führt nichts weiter. Wer in diesen Lauf mündet oder in dessen verlassenem Bett
    // endet (`dry`), auch nicht: Ihr Wasser liefe im Kreis.
    let own =
        |end| runs[from].pts.iter().zip(&runs[from].q).any(|(&p, &q)| dist(p, end) < (0.5 * width_cells(q)).max(1.0));
    let far = runs.iter().map(|l| match l.pts.last() {
        Some(&end) if at_sea(input, end) => l.pts.len(),
        Some(&end) if !lies_dry(dry, end) && !own(end) => l.pts.len().saturating_sub(FED_AGAIN / 2),
        _ => 0,
    });
    let far: Vec<usize> = far.collect();
    // Ein Bach mündet auch in einen anderen, der so viel führt wie er, vor allem wieder in sein eigenes altes Bett.
    let least = BRANCH_MIN_Q.min(0.9 * *runs[from].q.last().unwrap());
    // Vorab gesammelt und erst grob verglichen: Der Weg sucht je Zelle über alle Punkte aller Läufe.
    let others = runs.iter().zip(&far).enumerate().filter(|&(run, _)| run != from);
    let near = others.flat_map(|(run, (l, &far))| (0..far).filter(|&i| l.q[i] >= least).map(move |i| (run, i)));
    let near: Vec<_> =
        near.map(|(run, i)| (runs[run].pts[i], (0.5 * width_cells(runs[run].q[i])).max(1.0), run, i)).collect();
    let mut out = Vec::new();
    let start = channel(input, *runs[from].pts.last().unwrap());
    for c in downstream(input, start).take(4 * input.n) {
        let p = cell(input, c);
        out.push(p);
        if input.h[c] < input.sea {
            break;
        }
        let into = near.iter().filter(|&&(o, reach, ..)| (o[0] - p[0]).abs() < reach && dist(o, p) < reach);
        let into = into.filter(|&&(o, ..)| clear_between(input, p, o, input.h[c]));
        if let Some(&(o, _, run, i)) = into.min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p))) {
            out.push(o);
            return (out, Some((run, i)));
        }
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

/// Mitte des Laufs, aus dem ein Seitenarm bei `p` kommt, ein Stück stromauf, damit er schräg abzweigt. Die Rinne der
/// Sim liegt neben dem gezeichneten Lauf, ohne dieses Stück begänne der Arm stumpf am Ufer. `least`: Abfluss des Laufs
/// mindestens. Dazu der größte Abfluss dieses Laufs.
fn fork(runs: &[Line], p: [f32; 2], least: f32) -> Option<([f32; 2], f32)> {
    let points = runs.iter().flat_map(|l| (0..l.pts.len()).filter(|&i| l.q[i] >= least).map(move |i| (l, i)));
    let (line, i) = points.min_by(|(a, i), (b, j)| dist(a.pts[*i], p).total_cmp(&dist(b.pts[*j], p)))?;
    let aside = dist(line.pts[i], p);
    (aside < 2.0 * COVER).then(|| (line.pts[i.saturating_sub((aside / STEP) as usize)], line.peak()))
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
        // Kommt er unter dem Gletscher hervor, ist es sein eigenes Wasser.
        let departs = departs && input.ice[chain[0]] < 0.05;
        let mut pts: Vec<[f32; 2]> = chain.iter().map(|&k| [(k % n) as f32, (k / n) as f32]).collect();
        // Der Abzweig liegt höchstens `COVER` neben dem Lauf, `head` ebenso weit davon entfernt.
        let from = |&b: &usize| dist(pts[0], [(b % n) as f32, (b / n) as f32]) < 2.0 * COVER;
        let breach = departs && breaches.iter().any(from);
        let fork = if departs { fork(runs, pts[0], 0.25 * input.area[chain[0]]) } else { None };
        // Führt der Arm weiter unten mehr als der Lauf, wird er vor ihm gezeichnet und schneidet ihn am Abzweig durch:
        // Dann ist der Arm der Fluss und nimmt das ganze Wasser mit.
        let most = BRANCH_SHARE * chain.iter().map(|&k| input.area[k]).fold(0.0, f32::max);
        let takes_all = !breach && fork.is_some_and(|(_, river)| most > river);
        let share = if departs && !takes_all { BRANCH_SHARE } else { 1.0 };
        let mut q: Vec<f32> =
            chain.iter().map(|&k| (input.area[k] * share).min(if breach { BREACH_Q } else { f32::MAX })).collect();
        let place = pts[0];
        if let Some((fork, _)) = fork {
            pts.insert(0, fork);
            q.insert(0, q[0]);
        }
        let mut line = resample(&pts, &q, 10);
        // Der Abzweig wandert mit dem Lauf, die Zelle bleibt.
        loosen(input, &mut line, place);
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests::{exported, from_half};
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

    /// Kehrt die Linie der Sim in einer Spitze um, fließt der Bach daran vorbei. Eine Schleife mit Land darin bleibt,
    /// auch wenn ihr Hals schon schmaler ist als der Fluss.
    #[test]
    fn a_fold_is_cut_and_a_loop_with_land_stays() {
        let bend = |wide: f32| {
            let mut pts: Vec<[f32; 2]> = (0..20).map(|i| [i as f32, 0.0]).collect();
            pts.extend((1..15).map(|j| [19.0 - wide * (j as f32 / 4.0).min(1.0), j as f32]));
            pts.extend((1..15).rev().map(|j| [20.0 + wide * (j as f32 / 4.0).min(1.0), j as f32]));
            pts.extend((20..40).map(|i| [i as f32, 0.0]));
            pts
        };
        let kept = |wide: f32| {
            let pts = bend(wide);
            let (out, q) = unfold(&pts, &vec![2000.0; pts.len()]);
            assert_eq!(out.len(), q.len());
            assert_eq!((out[0], out.last()), (pts[0], pts.last()));
            (out.iter().map(|p| p[1]).fold(0.0, f32::max), length(&out))
        };
        assert!(kept(0.0).0 < 4.0, "die Falte bleibt {:?} Zellen tief", kept(0.0));
        assert_eq!(kept(3.0), (14.0, length(&bend(3.0))), "die Schleife ist angeschnitten");
    }

    /// So kommen die Läufe schon aus der Sim: Schenkel eine halbe Flussbreite auseinander sind eine Falte, mit fast
    /// einer ganzen ist es eine Schleife.
    #[test]
    fn a_fold_of_the_simulation_is_not_drawn() {
        // Das Wasser geht geradeaus, sonst zeichnete ein Arm den Bogen noch einmal.
        let (input, _) = world(Some(0.2));
        let deep = |gap: f32| {
            let mut pts: Vec<[f32; 2]> = (5..60).map(|i| [i as f32, 40.0]).collect();
            pts.extend((41..56).map(|j| [59.0, j as f32]));
            pts.extend((41..56).rev().map(|j| [59.0 + gap, j as f32]));
            pts.extend((60 + gap as i32..115).map(|i| [i as f32, 40.0]));
            // Bei diesem Abfluss ist er vier Zellen breit.
            let line = Line { q: vec![2000.0; pts.len()], pts };
            let runs = lines(&exported(&input, &line), &input, &Params::default(), &mut Left::default()).unwrap();
            runs.iter().flat_map(|l| &l.pts).map(|p| p[1]).fold(0.0, f32::max)
        };
        let deep = [2.0, 3.4].map(deep);
        assert!(deep[0] < 48.0 && deep[1] > 50.0, "{deep:?}");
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
        let (input, _) = world(None);
        for (points, ahead) in [(1, vec![]), (1, vec![[0.0, 0.1]]), (4, vec![]), (40, vec![]), (40, vec![[45.0, 0.0]])]
        {
            let mut line = Line { pts: (0..points).map(|k| [k as f32, 0.0]).collect(), q: vec![1.0; points] };
            lead_on(&input, &mut line, ahead);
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
        let (runs, _) = captured(&input, vec![line], &mut waiting());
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

    /// Auf seinem neuen Weg führt der Fluss auch das Wasser, das die Sim ihm dort zufließen lässt.
    #[test]
    fn a_river_grows_on_its_new_way() {
        let (mut input, line) = world(Some(2.0));
        for i in 45..115 {
            input.area[40 * input.n + i] = 9000.0;
        }
        let mut past = Left::default();
        past.next(0.0, &[]);
        let (runs, _) = captured(&input, vec![line], &mut past);
        let q = |x: f32| runs[0].q[nearest_to(&runs[0], [x, 40.0])];
        assert!(q(40.0) < 6500.0 && q(64.0) > 8900.0, "{} und {}", q(40.0), q(64.0));
    }

    /// Fließt ihm kurz nach dem Abzweig ein größerer Fluss zu, ist er gleich dahinter so breit wie dieser. Sonst mündete
    /// der größere in einen Bach.
    #[test]
    fn a_river_takes_an_inflow_at_once() {
        let (mut input, line) = world(Some(2.0));
        for i in 45..115 {
            input.area[40 * input.n + i] = if i < 50 { 5000.0 } else { 15_000.0 };
        }
        let mut past = Left::default();
        past.next(0.0, &[]);
        let (runs, _) = captured(&input, vec![line], &mut past);
        let q = |x: f32| runs[0].q[nearest_to(&runs[0], [x, 40.0])];
        assert!(q(44.0) < 6500.0 && q(54.0) > 14_000.0, "{} und {}", q(44.0), q(54.0));
    }

    /// Folgen ein Fluss und ein Bach demselben neuen Weg, liegt dort der Fluss, und der Bach mündet in ihn.
    #[test]
    fn a_brook_does_not_take_the_way_of_a_river() {
        let (mut input, line) = dug_world(2.0);
        let n = input.n;
        // Beide mündeten unten in die Schleife, die jetzt trocken liegt. Der Bach erreicht den Weg des Flusses bei x = 55.
        for i in 45..55 {
            (input.area[80 * n + i], input.receiver[80 * n + i]) = (300.0, (80 * n + i) as i32 + 1);
        }
        for j in 41..=110 {
            let k = j * n + 55;
            (input.area[k], input.receiver[k]) = (if j > 80 { 1100.0 } else { 1400.0 }, (k - n) as i32);
        }
        let straight = |from: [f32; 2], to, q| resample(&[from, to], &[q; 2], 0);
        let river = straight([55.0, 110.0], [55.0, 80.0], 1100.0);
        let brook = straight([35.0, 110.0], [45.0, 80.0], 300.0);
        let (runs, _) = captured(&input, vec![line, brook, river], &mut waiting());
        for j in 45..80 {
            let near = runs.iter().filter(|l| dist(l.pts[nearest_to(l, [55.0, j as f32])], [55.0, j as f32]) < 1.0);
            let most = near.map(|l| l.q[nearest_to(l, [55.0, j as f32])]).fold(0.0, f32::max);
            assert!(most >= 1100.0, "bei {j} nur {most}");
        }
        let there = runs.iter().find(|l| dist(l.pts[nearest_to(l, [55.0, 60.0])], [55.0, 60.0]) < 1.0).unwrap();
        assert_eq!(there.pts[0], [55.0, 110.0], "der Bach liegt auf dem Weg des Flusses");
    }

    fn nearest_to(line: &Line, p: [f32; 2]) -> usize {
        (0..line.pts.len()).min_by(|&a, &b| dist(line.pts[a], p).total_cmp(&dist(line.pts[b], p))).unwrap()
    }

    /// Ein Gedächtnis, in dem noch nirgends etwas trocken lag.
    fn waiting() -> Left {
        let mut past = Left::default();
        past.next(1000.0, &[]);
        past.next(1015.0, &[]);
        past
    }

    /// Gräbt sich der Fluss selbst durch, führt die Schleife ihn zunächst weiter, der Durchbruch ist ein Seitenarm.
    #[test]
    fn a_fresh_breach_of_the_sim_is_a_narrow_arm() {
        let (input, line) = world(Some(2.0));
        let before = line.pts.clone();
        let (runs, breaches) = captured(&input, vec![line], &mut waiting());
        assert!(runs.len() == 1 && runs[0].pts == before);
        let arms = branches(&input, &runs, &breaches);
        assert!(arms.len() == 1 && nearest(&arms, [55.0, 40.0]) < 1.0);
        assert!(width_cells(arms[0].peak()) < 0.5 * width_cells(runs[0].peak()), "kein schmaler Arm");
    }

    /// Ein Seitenarm beginnt in dem Fluss, aus dem er kommt, auch wenn dessen Rinne in der Sim neben dem Lauf liegt.
    #[test]
    fn an_arm_starts_in_the_river_it_leaves() {
        let (mut input, line) = world(None);
        // Die Rinne liegt drei Zellen neben dem Lauf, ein Arm verlässt sie bei x = 90 nach oben.
        for i in 71..115 {
            let (old, new) = (40 * input.n + i, 37 * input.n + i);
            (input.area[old], input.area[new], input.receiver[old]) = (1.0, 5000.0, -1);
            input.receiver[new] = new as i32 + 1;
        }
        for j in (5..37).rev() {
            let k = j * input.n + 90;
            (input.area[k], input.receiver[k]) = (4000.0, (k - input.n) as i32);
        }
        input.receiver[37 * input.n + 90] = (36 * input.n + 90) as i32;
        let arms = branches(&input, std::slice::from_ref(&line), &[]);
        assert_eq!(arms.len(), 1);
        let start = arms[0].pts[0];
        assert!(nearest(std::slice::from_ref(&line), start) < 0.1, "beginnt daneben: {start:?}");
        assert!(start[0] < 90.0 && nearest(&arms, [90.0, 20.0]) < 1.0, "{start:?}");
        assert!(arms[0].pts.windows(2).all(|w| dist(w[0], w[1]) < 3.0 * STEP), "Sprung");
        assert!((arms[0].q[0] - 0.6 * 4000.0).abs() < 700.0, "Anteil {}", arms[0].q[0]);

        // Rückt der Lauf ein wenig zur Seite, bleibt der Arm liegen.
        let moved = Line { pts: line.pts.iter().map(|p| [p[0] - 0.15, p[1]]).collect(), q: line.q.clone() };
        let same = branches(&input, &[moved], &[]);
        for j in 10..30 {
            let [a, b] = [&arms, &same].map(|l| l[0].pts[nearest_to(&l[0], [90.0, j as f32])]);
            assert!(dist(a, b) < 0.4, "bei {j}: {a:?} und {b:?}");
        }

        // Kommt sein Wasser unter dem Eis hervor, gehört es nicht zum Lauf daneben.
        let mut frozen = input.clone();
        (37 * input.n..38 * input.n).for_each(|k| frozen.ice[k] = 1.0);
        let brook = &branches(&frozen, std::slice::from_ref(&line), &[])[0];
        let start = brook.pts[0];
        assert!(nearest(std::slice::from_ref(&line), start) > 2.0, "beginnt im Lauf: {start:?}");
        assert!(brook.q[0] > 3900.0, "führt nur einen Teil: {}", brook.q[0]);

        // Nimmt der Arm weiter oben einen größeren Fluss auf, endet der alte Lauf am Abzweig. Alles Wasser geht in den
        // Arm.
        for j in 5..20 {
            input.area[j * input.n + 90] = 12000.0;
        }
        let arms = branches(&input, std::slice::from_ref(&line), &[]);
        assert!(arms[0].q[0] >= 4000.0, "Am Abzweig fehlt Wasser: {}", arms[0].q[0]);
    }

    /// Verlässt der Fluss sein Bett und läuft ein Zubringer darin zurück, endet das Bett am Abzweig, nicht am
    /// Zubringer.
    #[test]
    fn a_tributary_running_back_does_not_feed_the_old_bed() {
        let (mut input, line) = world(None);
        // Bei x = 85 geht alles Wasser nach oben; von x = 110 kommt halb so viel im alten Bett zurück.
        let up = 40 * input.n + 85;
        input.receiver[up] = (up - input.n) as i32;
        for j in 5..40 {
            let k = j * input.n + 85;
            (input.area[k], input.receiver[k]) = (5000.0, (k - input.n) as i32);
        }
        for i in 86..115 {
            let k = 40 * input.n + i;
            (input.area[k], input.receiver[k]) = (2500.0, k as i32 - 1);
        }
        let leaves = leaving(&input, &line, [114.0, 40.0]).leaves;
        let at = line.pts[leaves];
        assert!((at[0] - 85.0).abs() < 3.0 && (at[1] - 40.0).abs() < 1.0, "endet bei {at:?}");
    }

    /// Läuft ein Zubringer im verlassenen Bett zurück, der halb so viel führt wie der Fluss, sah es aus wie gespeist:
    /// Der Fluss lief hinab bis zum Zubringer, kehrte dort um und kam im selben Bett zurück, im Bild ein breites Ende
    /// in der Wiese.
    #[test]
    fn a_river_never_runs_back_in_its_own_bed() {
        let (mut input, line) = world(None);
        let n = input.n;
        // Bei x = 85 geht alles Wasser nach oben; von x = 100 kommt im alten Bett ein Bach zurück.
        for j in 5..=40 {
            let k = j * n + 85;
            (input.area[k], input.receiver[k]) = (5000.0, (k - n) as i32);
        }
        for i in 86..115 {
            let k = 40 * n + i;
            (input.area[k], input.receiver[k]) = if i < 100 { (2600.0, k as i32 - 1) } else { (1.0, -1) };
        }
        let mut past = Left::default();
        past.next(0.0, &[]);
        let (runs, breaches) = captured(&input, vec![line], &mut past);
        assert!(nearest(&runs, [85.0, 20.0]) < 1.5, "der Fluss folgt seinem Wasser nicht");
        assert!(nearest(&runs, [95.0, 40.0]) > 5.0, "der Fluss liegt noch im Bett des Bachs");
        let brook = branches(&input, &runs, &breaches);
        // Schmale Arme schwingen bis zu zwei Zellen neben ihrer Rinne (`loosen`).
        let beside = nearest(&brook, [95.0, 40.0]);
        assert!(beside < 3.0, "der Bach fehlt, nächster Lauf {beside} Zellen weiter");
    }

    /// Führt der neue Weg nah an einer Schleife vorbei, die der Fluss davor noch durchläuft, bleibt sie: Ihr Wasser
    /// fließt mit ihm, nicht zurück.
    #[test]
    fn a_river_keeps_a_loop_its_new_way_passes() {
        let (mut input, line) = world(None);
        let n = input.n;
        for i in 71..115 {
            (input.area[40 * n + i], input.receiver[40 * n + i]) = (1.0, -1);
        }
        // Hinter der Schleife geht das Wasser vier Zellen neben dem Lauf zurück bis über deren Anfang hinaus.
        let mut away: Vec<[usize; 2]> = (36..=40).rev().map(|j| [70, j]).collect();
        away.extend((20..70).rev().map(|i| [i, 36]));
        away.extend((5..36).rev().map(|j| [20, j]));
        for w in away.windows(2) {
            let [a, b] = [w[0], w[1]].map(|c| c[1] * n + c[0]);
            (input.area[a], input.receiver[a]) = (5000.0, b as i32);
        }
        let mut past = Left::default();
        past.next(0.0, &[]);
        let (runs, _) = captured(&input, vec![line], &mut past);
        assert!(nearest(&runs, [20.0, 10.0]) < 1.5, "der Fluss folgt seinem Wasser nicht");
        for p in [[40.0, 60.0], [55.0, 80.0], [70.0, 60.0]] {
            assert!(nearest(&runs, p) < 1.0, "die Schleife fehlt bei {p:?}");
        }
    }

    /// Kreuzt der neue Weg eines Flusses einen Bach, der weiter oben in ihn mündet oder noch in seinem alten Bett
    /// endet, mündet er nicht in ihn: Ihr Wasser liefe im Kreis.
    #[test]
    fn a_river_does_not_join_its_own_brook() {
        let (mut input, line) = world(None);
        let n = input.n;
        for i in 86..115 {
            (input.area[40 * n + i], input.receiver[40 * n + i]) = (1.0, -1);
        }
        for j in 5..=40 {
            let k = j * n + 85;
            (input.area[k], input.receiver[k]) = (5000.0, (k - n) as i32);
        }
        // Der Bach kommt von links oben und kreuzt den neuen Weg bei x = 85.
        for [bend, end] in [[[85.0, 25.0], [95.0, 40.0]], [[90.0, 20.0], [78.0, 40.0]]] {
            let brook = resample(&[[65.0, 15.0], bend, end], &[1200.0; 3], 0);
            let mut past = Left::default();
            past.next(0.0, &[]);
            let (runs, _) = captured(&input, vec![line.clone(), brook], &mut past);
            assert!(nearest(&runs[..1], [85.0, 10.0]) < 1.5, "{end:?}: Fluss endet bei {:?}", runs[0].pts.last());
        }
    }

    /// Biegen zwei Flüsse ab, und dem ersten läuft das Wasser schon an der Quelle entgegen, ist er keiner mehr. Der
    /// zweite biegt trotzdem ab.
    #[test]
    fn a_river_without_a_fed_point_vanishes() {
        let (mut input, _) = world(None);
        let n = input.n;
        (input.area, input.receiver) = (vec![1.0; n * n], vec![-1; n * n]);
        for i in 6..=40 {
            (input.area[20 * n + i], input.receiver[20 * n + i]) = (2000.0, (20 * n + i) as i32 - 1);
        }
        for i in 5..40 {
            (input.area[90 * n + i], input.receiver[90 * n + i]) = (4000.0, (90 * n + i) as i32 + 1);
        }
        for j in 90..115 {
            (input.area[j * n + 40], input.receiver[j * n + 40]) = (4000.0, ((j + 1) * n + 40) as i32);
        }
        let straight = |from: [f32; 2], to, q| resample(&[from, to], &[q; 2], 0);
        let runs = vec![straight([20.0, 20.0], [80.0, 20.0], 5000.0), straight([10.0, 90.0], [80.0, 90.0], 4000.0)];
        let runs = turn_off(&input, runs, &[(0, [80.0, 20.0]), (1, [80.0, 90.0])]);
        assert_eq!(runs.len(), 1);
        assert!(nearest(&runs, [40.0, 110.0]) < 1.5, "endet bei {:?}", runs[0].pts.last());
    }

    /// Bleibt das Wasser fort, folgt der Fluss ihm. Kommt es zwischendurch zurück, wartet er entsprechend länger, und
    /// einmal gewechselt, wechselt er nicht bei jedem Zucken.
    #[test]
    fn a_river_follows_a_lasting_breach_and_ignores_a_flicker() {
        let ((dry, line), (wet, _)) = (world(Some(2.0)), world(None));
        // Je Stand, ob das Wasser durch den Hals geht; wahr im Ergebnis: Der Fluss tut es auch.
        let follows = |cut: &[bool]| -> Vec<bool> {
            let mut past = waiting();
            let states = cut.iter().enumerate().map(|(i, &cut)| {
                past.next(1030.0 + 30.0 * i as f64, &[]);
                let (runs, _) = captured(if cut { &dry } else { &wet }, vec![line.clone()], &mut past);
                nearest(&runs, [55.0, 80.0]) > 20.0
            });
            states.collect()
        };
        let lasting = follows(&[true; 8]);
        assert_eq!(lasting, [false, false, false, false, false, true, true, true]);
        // Jeder zweite oder dritte Stand anders: Er bleibt in seinem Bett.
        for every in [2, 3] {
            let flicker: Vec<bool> = (0..40).map(|i| i % every != every - 1).collect();
            assert!(follows(&flicker).iter().all(|f| !f), "jeder {every}.");
        }
    }

    /// Derselbe Durchbruch durch den ganzen Weg des Spiels: Auf einer neuen Insel folgt der Fluss ihm sofort, in einer
    /// geladenen Welt erst, wenn sich deren Stände 150 trockene Jahre gemerkt haben.
    #[test]
    fn the_game_remembers_how_long_a_bed_is_dry() {
        // Tiefer gegraben gälte das alte Bett als verschüttet.
        let (input, line) = world(Some(0.8));
        let mut scene = exported(&input, &line);
        let params = Params { res: 480, boulders: 0.0, ..Params::default() };
        // Strömung in der Mitte der Schleife und im Hals, je Stand.
        let mut currents = |years: &[f64]| -> Vec<[f32; 2]> {
            let mut memory = crate::Memory::default();
            let states = years.iter().map(|&year| {
                scene.manifest.world.year = year;
                let (water, _) = super::super::fields_with_floodplain(&scene, &params, &mut memory).unwrap();
                [[55, 80], [55, 40]].map(|[i, j]| {
                    // Zwei Texel je Zelle, die Strömung liegt halb so fein.
                    let near = (j * 2 - 3..=j * 2 + 3).map(|z| water.flow[z * 240 + i * 2].map(from_half));
                    near.map(|v| v[0].hypot(v[1])).fold(0.0, f32::max)
                })
            });
            states.collect()
        };
        let island = currents(&[0.0])[0];
        assert!(island[0] < 0.01 && island[1] > 0.1, "neue Insel: {island:?}");
        let loaded = currents(&[1000.0, 1075.0, 1150.0, 1225.0, 1300.0]);
        assert!(loaded[..2].iter().all(|v| v[0] > 0.1), "folgt sofort: {loaded:?}");
        assert!(loaded[4][0] < 0.1 * loaded[0][0] && loaded[4][1] > 0.1, "folgt nicht: {loaded:?}");
    }

    /// Auch ein Bach kehrt hinter seinem Durchstich in sein eigenes Bett zurück, statt neben ihm noch einmal zu
    /// fließen.
    #[test]
    fn a_brook_returns_to_its_old_bed() {
        let (mut input, mut line) = world(Some(0.8));
        input.area.iter_mut().filter(|a| **a > 1.0).for_each(|a| *a = 300.0);
        line.q.fill(300.0);
        let mut past = Left::default();
        past.next(0.0, &[]);
        let rivers = super::super::running(&exported(&input, &line), &input, &Params::default(), &mut past).unwrap().1;
        let near = rivers.iter().filter(|r| r.iter().any(|s| dist(s.pos, [100.0, 40.0].map(|v| v * input.cell)) < 1.0));
        assert_eq!(near.count(), 1);
    }

    /// Ob das alte Bett hoch genug über dem Wasser liegt, schwankt mit der Stelle, an der es abzweigt. Einmal trocken
    /// bleibt es, bis das Wasser zurück ist: Der Arm pumpt nicht, und der Fluss folgt nach 150 Jahren.
    #[test]
    fn a_dry_loop_stays_dry_until_its_water_returns() {
        let ((deep, line), (shallow, _)) = (world(Some(2.0)), world(Some(0.2)));
        let follows = |cut: &dyn Fn(usize) -> bool| -> Vec<(bool, usize)> {
            let mut past = waiting();
            let states = (0..8).map(|i| {
                past.next(1030.0 + 30.0 * i as f64, &[]);
                let (runs, breaches) = captured(if cut(i) { &deep } else { &shallow }, vec![line.clone()], &mut past);
                (nearest(&runs, [55.0, 80.0]) > 20.0, breaches.len())
            });
            states.collect()
        };
        let lasting = follows(&|_| true);
        assert_eq!(lasting[4..6], [(false, 1), (true, 0)]);
        assert_eq!(follows(&|i| i % 2 == 0), lasting);
        assert_eq!(follows(&|_| false), [(false, 0); 8]);
    }

    /// Kommt der Fluss nicht in sein altes Bett zurück, beginnt dessen Rest dort, wo ein anderer ihn speist, und nicht
    /// davor.
    #[test]
    fn the_rest_of_a_river_starts_where_water_comes_in() {
        let (mut input, line) = world(Some(2.0));
        for i in 56..90 {
            (input.area[40 * input.n + i], input.receiver[40 * input.n + i]) = (1.0, -1);
        }
        // Bei x = 55 geht der Fluss nach oben fort, bei x = 90 kommt von unten ein anderer herein.
        for (i, rows, q) in [(55, 6..41, 5000.0), (90, 41..110, 4000.0)] {
            for k in rows.map(|j| j * input.n + i) {
                (input.area[k], input.receiver[k]) = (q, (k - input.n) as i32);
            }
        }
        let mut past = Left::default();
        past.next(0.0, &[]);
        let (runs, _) = captured(&input, vec![line], &mut past);
        assert_eq!(runs.len(), 2);
        assert!(nearest(&runs[..1], [55.0, 10.0]) < 1.0, "folgt nicht");
        assert!(dist(runs[1].pts[0], [90.0, 40.0]) < 1.0, "{:?}", runs[1].pts[0]);
    }

    /// Ein Bach, der unten in die Schleife mündete, folgt nach dem Durchstich seinem Wasser weiter.
    #[test]
    fn a_tributary_of_the_dry_loop_reaches_the_river() {
        let (mut input, line) = dug_world(2.0);
        for q in [1200.0, 3000.0] {
            for j in 41..=110 {
                let k = j * input.n + 55;
                input.area[k] = q + (110 - j) as f32;
                input.receiver[k] = (k - input.n) as i32;
            }
            let creek = resample(&[[55.0, 110.0], [55.0, 80.0]], &[q; 2], 0);
            let (runs, _) = captured(&input, vec![line.clone(), creek], &mut waiting());
            for j in 41..108 {
                assert!(nearest(&runs, [55.0, j as f32]) < 1.0, "Lücke bei {j}");
            }
            // Und trägt dabei sein eigenes, nicht schon das des Flusses.
            let creek = runs.iter().find(|l| l.pts[0][1] > 100.0).unwrap();
            assert!((q..q + 100.0).contains(&creek.peak()), "{q}: {}", creek.peak());
            assert!(branches(&input, &runs, &[]).is_empty(), "derselbe Weg noch einmal als Seitenarm");
        }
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
            let (runs, _) = captured(&input, vec![line], &mut waiting());
            assert!(runs.len() == 1 && runs[0].pts == before, "{cut:?}");
        }
    }

    /// Auf einer neuen Insel und nach einem Sprung hat der Fluss keine Vorgeschichte: Er liegt, wo die Sim ihr Wasser
    /// hat, auch wenn sein altes Bett ebenso tief ist, und nicht in beiden Betten zugleich. Im nächsten Stand bleibt er
    /// dort.
    #[test]
    fn without_a_past_a_river_lies_where_its_water_is() {
        let (input, line) = world(Some(0.2));
        let mut past = Left::default();
        for year in [0.0, 15.0, 2000.0, 2015.0] {
            past.next(year, &[]);
            let (runs, breaches) = captured(&input, vec![line.clone()], &mut past);
            assert!(breaches.is_empty() && nearest(&runs, [55.0, 80.0]) > 20.0, "J. {year}: noch im alten Bett");
            assert!((10..110).all(|i| nearest(&runs, [i as f32, 40.0]) < 1.0), "J. {year}: Lücke");
            assert!(branches(&input, &runs, &breaches).is_empty(), "J. {year}: derselbe Weg zweimal");
        }
    }
}
