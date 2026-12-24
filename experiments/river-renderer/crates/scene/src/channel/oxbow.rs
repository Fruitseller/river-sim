//! Stehendes Wasser in Altarmen. WO es steht, entscheidet allein die Auengeschichte
//! (`floodplain::visible_arms`, `Arm::pools`): jeder Tümpel hat seinen Abschnitt und einen
//! Spiegel. Verlandete Bögen bleiben trocken, auch wenn die Sim dort eine Pfütze hat.

use super::network::{STEP, dist};
use super::quality::Quality;
use super::station::Station;
use super::{Input, lerp, smoothstep};
use crate::floodplain::{Arm, Pool};

/// Verlandung, bis zu der ein Bogen offenes Wasser bzw. Sumpf ist.
pub const OPEN: f32 = 0.3;
#[cfg(test)]
pub const MARSH: f32 = 0.6;
/// Halbbreite des Wassers in Kanalbreiten: das Bett der Auengeschichte reicht bis 0,58, sein
/// Rand steht über dem Spiegel.
const HALF: f32 = 0.48;
/// Wohin der Wind weht, Gegenstück `fields::wind::DIR` im Renderer.
const WIND: [f32; 2] = [0.976_645, 0.214_862];

/// Läufe ohne Strömung (`speed` 0) für die Bögen mit Wasser.
pub fn build(input: &Input, quality: &Quality, arms: &[Arm]) -> Vec<Vec<Station>> {
    arms.iter().flat_map(|a| a.pools.iter().map(move |p| water(input, quality, a, p))).collect()
}

/// Entzieht der Aue das Stillwasser der Sim, wo ein Altarm liegt: der offene bekommt
/// seines aus `build`, der verlandete keines.
pub fn drain(input: &mut Input, arms: &[Arm]) {
    for arm in arms {
        let r = 0.65 * arm.width;
        for s in &arm.sections {
            let range = |c: usize| {
                let last = input.n as f32 - 1.0;
                ((s.pos[c] - r).ceil().clamp(0.0, last) as usize)..=((s.pos[c] + r).floor().clamp(0.0, last) as usize)
            };
            for j in range(1) {
                for i in range(0) {
                    if dist([i as f32, j as f32], s.pos) <= r {
                        input.filled[j * input.n + i] = input.h[j * input.n + i];
                    }
                }
            }
        }
    }
}

/// Lage der Orte `line` (Zellen) entlang des Winds, −1 Luv … +1 Lee: An dieses Ende treiben Wasserlinsen.
pub(super) fn lee(line: impl Iterator<Item = [f32; 2]>) -> Vec<f32> {
    let along: Vec<f32> = line.map(|p| p[0] * WIND[0] + p[1] * WIND[1]).collect();
    let (near, far) = along.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    along.iter().map(|v| 2.0 * (v - near) / (far - near).max(1.0) - 1.0).collect()
}

fn water(input: &Input, quality: &Quality, arm: &Arm, pool: &Pool) -> Vec<Station> {
    let line = &arm.sections[pool.sections.clone()];
    let (m, level) = (line.len(), pool.level);
    let marsh = smoothstep(0.8 * OPEN, 1.2 * OPEN, pool.fill);
    let lee = lee(line.iter().map(|s| s.pos));
    let mid = line[m / 2].pos;
    let tint = quality.at(input, mid[0], mid[1]);
    let mut s = 0.0;
    (0..m)
        .map(|i| {
            if i > 0 {
                s += dist(line[i - 1].pos, line[i].pos) * input.cell;
            }
            let (a, b) = (line[i.saturating_sub(3)].pos, line[(i + 3).min(m - 1)].pos);
            let d = dist(a, b).max(1e-6);
            // Zu den Enden schließt der Pfropfen das Wasser spitz ab.
            let end = i.min(m - 1 - i) as f32 * STEP / arm.width;
            let taper = smoothstep(-0.1, 0.6, end);
            let sole = 0.5 * (line[i].rim[0] + line[i].rim[1]) - line[i].depth;
            let half = HALF * arm.width * input.cell * lerp(1.0, 0.72, marsh) * taper + 0.006;
            Station {
                pos: [input.origin[0] + line[i].pos[0] * input.cell, input.origin[1] + line[i].pos[1] * input.cell],
                tan: [(b[0] - a[0]) / d, (b[1] - a[1]) / d],
                s,
                discharge: 60.0,
                level,
                half: [half; 2],
                // Stehend: −0,05 offen … −1 verlandet (Schilf).
                riffle: -lerp(0.05, 1.0, (0.75 * marsh).max(0.8 * (1.0 - taper))),
                // Mindestens knietief: eine flachere Mulde wird ausgeräumt.
                depth: (level - sole).clamp(lerp(0.045, 0.014, marsh), 0.12) * lerp(0.35, 1.0, taper),
                bar: [0.15 * half; 2],
                // Klar, aber braun von Laub: dunkel, sobald es knietief ist.
                tint: [0.0, 0.0, tint[2].max(0.8)],
                veil: [lee[i], 0.0, 0.0],
                open: 1.0,
                hold: 1.0,
                ..Station::default()
            }
        })
        .collect()
}
