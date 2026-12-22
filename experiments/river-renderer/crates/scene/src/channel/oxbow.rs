//! Altarme: abgeschnürte Schlingen mit stehendem Wasser. Wasser steht nur, wo die
//! Sim die Mulde wirklich noch hat: maßgeblich ist die GEMESSENE Resttiefe quer zur
//! alten Mittellinie, nicht das Alter. Was verlandet oder von einer jüngeren Bank
//! überschüttet ist, bleibt trocken; seine Spur zeichnet die Auengeschichte.

use super::network::dist;
use super::quality::Quality;
use super::station::{Station, Taken};
use super::{Input, lerp, smoothstep};
use crate::{Scene, SceneError};

/// Kleinste Resttiefe (Welt-Y), in der Wasser steht.
const REST_MIN: f32 = 0.035;
/// Resttiefe eines frischen Altarms; das Verhältnis dazu ist die Verlandung.
const REST_FRESH: f32 = 0.14;
/// Der Spiegel bleibt so weit unter dem niedrigeren Rand der Mulde.
const RIM: f32 = 0.008;
/// Länge einer Sichel (Punkte im Abstand einer halben Zelle).
const POINTS: std::ops::RangeInclusive<usize> = 16..=120;

/// Querschnitt der alten Rinne an einem Punkt.
#[derive(Clone, Copy)]
struct Trough {
    pos: [f32; 2],
    sole: f32,
    rim: f32,
    /// Breite des Laufs, zu dem die Schlinge gehörte (Zellen).
    width: f32,
}

pub fn build(
    scene: &Scene,
    input: &Input,
    quality: &Quality,
    taken: &mut Taken,
) -> Result<Vec<Vec<Station>>, SceneError> {
    let get = |name: &str| scene.buffers.get(name);
    let (Some(cells), Some(starts), Some(age)) =
        (get("sim_oxbow_cell"), get("sim_oxbow_strip_starts"), get("sim_oxbow_age"))
    else {
        return Ok(Vec::new());
    };
    let (cells, starts, age) = (cells.f32s()?, starts.indices()?, age.f32s()?);
    if starts.len() != age.len() + 1 || !starts.is_sorted() || starts[age.len()] as usize * 2 != cells.len() {
        return Err(SceneError::Invalid {
            what: "sim_oxbow_*".into(),
            why: "Anfänge, Alter und Knoten passen nicht".into(),
        });
    }
    let runs = match (get("sim_meander_cell"), get("sim_meander_width")) {
        (Some(c), Some(w)) => c.f32s()?.as_chunks::<2>().0.iter().copied().zip(w.f32s()?).collect(),
        _ => Vec::new(),
    };
    let mut order: Vec<usize> = (0..age.len()).collect();
    order.sort_by(|&a, &b| age[a].total_cmp(&age[b]).then(a.cmp(&b)));
    let mut out = Vec::new();
    for a in order {
        let pts: Vec<[f32; 2]> =
            (starts[a] as usize..starts[a + 1] as usize).map(|k| [cells[2 * k], cells[2 * k + 1]]).collect();
        // Unter 20 Knoten sind es abgeschnürte Knicke, keine Bögen (`WaterRender.oxbowMinimumNodes`).
        if pts.len() < 20 {
            continue;
        }
        let line = super::network::resample(&pts, &vec![1.0; pts.len()], 2).pts;
        let troughs: Vec<Trough> = (0..line.len()).map(|i| trough(input, &line, i, &runs)).collect();
        let open: Vec<bool> = troughs
            .iter()
            .map(|t| {
                let k = input.cell_at(t.pos);
                let buried = input.bar_age[k] >= 0.0 && input.bar_age[k] < age[a];
                t.rim - t.sole > REST_MIN && t.sole > input.sea + 0.01 && !buried && !taken.near(t.pos, 1.6)
            })
            .collect();
        // Längstes Stück, das EIN Spiegel füllt: über jeder Sohle, unter jedem Rand.
        // Einzelne zu flache Querschnitte (bis drei) trennen es nicht.
        let mut best = (0..0, 0.0);
        for start in (0..line.len()).filter(|&i| open[i]) {
            let (mut sole, mut rim, mut gap, mut last) = (f32::MIN, f32::MAX, 0, start);
            for end in start..line.len().min(start + POINTS.end()) {
                if !open[end] {
                    gap += 1;
                    if gap > 3 {
                        break;
                    }
                    continue;
                }
                let (s, r) = (sole.max(troughs[end].sole), rim.min(troughs[end].rim));
                if s + 0.012 > r - RIM {
                    break;
                }
                (sole, rim, gap, last) = (s, r, 0, end);
            }
            if last + 1 - start > best.0.len() {
                best = (start..last + 1, (rim - RIM).min(sole + 0.07));
            }
        }
        let (range, level) = best;
        if POINTS.contains(&range.len()) {
            let r = sickle(input, quality, &troughs[range], level);
            taken.mark(input, &r);
            out.push(r);
        }
    }
    Ok(out)
}

fn trough(input: &Input, line: &[[f32; 2]], i: usize, runs: &[([f32; 2], f32)]) -> Trough {
    let (a, b) = (line[i.saturating_sub(3)], line[(i + 3).min(line.len() - 1)]);
    let d = dist(a, b).max(1e-6);
    let side = [-(b[1] - a[1]) / d, (b[0] - a[0]) / d];
    let pos = line[i];
    let near = runs.iter().min_by(|x, y| dist(x.0, pos).total_cmp(&dist(y.0, pos)));
    let width = near.map_or(4.0, |n| n.1.clamp(3.0, 10.0));
    let at = |q: f32| input.sample(&input.h, pos[0] + side[0] * q * width, pos[1] + side[1] * q * width);
    let range = |a: i32, b: i32| (a..=b).map(|k| at(k as f32 / 8.0));
    let rim = range(-8, -1).fold(f32::MIN, f32::max).min(range(1, 8).fold(f32::MIN, f32::max));
    Trough { pos, sole: range(-4, 4).fold(f32::MAX, f32::min), rim, width }
}

fn sickle(input: &Input, quality: &Quality, troughs: &[Trough], level: f32) -> Vec<Station> {
    let m = troughs.len();
    let mid = troughs[m / 2].pos;
    let tint = quality.at(input, mid[0], mid[1]);
    let mut s = 0.0;
    (0..m)
        .map(|i| {
            if i > 0 {
                s += dist(troughs[i - 1].pos, troughs[i].pos) * input.cell;
            }
            let (a, b) = (troughs[i.saturating_sub(3)].pos, troughs[(i + 3).min(m - 1)].pos);
            let d = dist(a, b).max(1e-6);
            let t = troughs[i];
            let silted = 1.0 - ((t.rim - t.sole) / REST_FRESH).clamp(0.0, 1.0);
            // An den Enden sitzt der Pfropfen: dort läuft das Wasser spitz aus.
            let taper = smoothstep(0.0, 7.0, i.min(m - 1 - i) as f32 + 0.5);
            let half = 0.40 * t.width * input.cell * lerp(1.0, 0.45, silted) * taper + 0.01;
            let turn = (t.pos[0] - a[0]) * (b[1] - t.pos[1]) - (t.pos[1] - a[1]) * (b[0] - t.pos[0]);
            Station {
                pos: [input.origin[0] + t.pos[0] * input.cell, input.origin[1] + t.pos[1] * input.cell],
                tan: [(b[0] - a[0]) / d, (b[1] - a[1]) / d],
                s,
                discharge: 60.0,
                level,
                half: [half; 2],
                bend: (-0.35 * turn).clamp(-0.6, 0.6),
                // Stehend: −0,05 offen … −1 verlandet (Schilf).
                riffle: -lerp(0.05, 1.0, silted.max(1.0 - taper)),
                depth: (level - t.sole).max(0.012) * lerp(0.4, 1.15, taper),
                bar: [0.10 * half; 2],
                // Stilles Wasser wird braun von Laub und Algen.
                tint: [0.0, 0.3 * tint[1], tint[2].max(0.65)],
                open: 1.0,
                hold: 1.0,
                ..Station::default()
            }
        })
        .collect()
}
