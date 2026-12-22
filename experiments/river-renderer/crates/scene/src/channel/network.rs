//! Mittellinien aller Gerinne: Mäander-Läufe der Sim (samt Zubringern) und dort,
//! wo der D8-Abfluss einen Lauf verlässt oder gar keinen hat, Ketten aus dem
//! Empfänger-Baum. Punkte in Zellkoordinaten, Quelle → Mündung.

use super::{Input, Params, noise, smoothstep};
use crate::{Scene, SceneError};

pub struct Line {
    pub pts: Vec<[f32; 2]>,
    /// Abfluss je Punkt (Zellen).
    pub q: Vec<f32>,
}

impl Line {
    fn peak(&self) -> f32 {
        self.q.iter().copied().fold(0.0, f32::max)
    }
}

/// Punktabstand der Linien (Zellen).
pub const STEP: f32 = 0.5;
/// Kürzere Läufe sind Reste der Kopplung, keine Gewässer (Zellen).
const MIN_LENGTH: f32 = 7.0;
/// D8-Ketten erst ab diesem Abfluss: darunter hat jeder Hang eine Rinne.
const BRANCH_MIN_Q: f32 = 900.0;
/// Ein Seitenarm, der einen Lauf verlässt, führt diesen Anteil des Abflusses: im
/// D8-Netz der Sim fließt dort alles, im Mäander-Lauf ebenso.
const BRANCH_SHARE: f32 = 0.6;
/// So weit (Zellen) neben einem Lauf gilt der D8-Abfluss als dessen Wasser: die
/// Rinne der Sim liegt oft ein bis zwei Zellen neben der Mittellinie, in Schluchten auch weiter.
const COVER: f32 = 4.5;

pub fn lines(scene: &Scene, input: &Input, params: &Params) -> Result<Vec<Line>, SceneError> {
    let mut out = meanders(scene, input, params)?;
    if !input.area.is_empty() && !input.receiver.is_empty() {
        let extra = branches(input, &out);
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

/// D8-Ketten, die kein Lauf erklärt: Durchstiche am Mäanderhals, Flüsse ohne
/// Mäander-Lauf. Beide Enden reichen bis in das Gewässer, an dem sie hängen.
fn branches(input: &Input, runs: &[Line]) -> Vec<Line> {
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
        let pts: Vec<[f32; 2]> = chain.iter().map(|&k| [(k % n) as f32, (k / n) as f32]).collect();
        let share = if departs { BRANCH_SHARE } else { 1.0 };
        let q: Vec<f32> = chain.iter().map(|&k| input.area[k] * share).collect();
        let mut line = resample(&pts, &q, 10);
        loosen(input, &mut line);
        out.push(line);
    }
    out
}
