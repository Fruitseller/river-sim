//! Stehendes Wasser in Altarmen. WELCHER Bogen Wasser führt, entscheidet allein die
//! Auengeschichte (`floodplain::visible_arms`): offen unter `OPEN`, Sumpf bis `MARSH`,
//! darüber ist er verlandet und bleibt trocken, auch wenn die Sim dort eine Pfütze hat.

use super::network::{STEP, dist};
use super::quality::Quality;
use super::station::Station;
use super::{Input, lerp, smoothstep};
use crate::floodplain::Arm;

/// Verlandung, bis zu der ein Bogen offenes Wasser bzw. Sumpf ist.
pub const OPEN: f32 = 0.3;
pub const MARSH: f32 = 0.6;
/// Halbbreite des Wassers in Kanalbreiten: das Bett der Auengeschichte reicht bis 0,5, sein
/// Rand steht über dem Spiegel.
const HALF: f32 = 0.41;
/// Ein Bogen hat EINEN Spiegel. Fällt das Ufer entlang der Achse weiter als das, füllt
/// er nur das längste Stück.
const FALL: f32 = 0.10;
/// Bei gegebenem Spiegel darf ein Ufer so viel tiefer liegen: der Damm am Wasser schließt es.
const LOW_BANK: f32 = 0.05;
/// So weit bleibt der Spiegel unter dem niedrigsten Ufer: offen, Sumpf.
const FREEBOARD: [f32; 2] = [0.012, 0.022];
/// Wohin der Wind weht, Gegenstück `fields::wind::DIR` im Renderer.
const WIND: [f32; 2] = [0.976_645, 0.214_862];

/// Läufe ohne Strömung (`speed` 0) für die Bögen mit Wasser.
pub fn build(input: &Input, quality: &Quality, arms: &[Arm]) -> Vec<Vec<Station>> {
    arms.iter().filter(|a| a.fill < MARSH).filter_map(|a| water(input, quality, a)).collect()
}

/// Entzieht der Aue das Stillwasser der Sim, wo ein Altarm liegt: der offene bekommt
/// seines aus `build`, der verlandete keines.
pub fn drain(input: &mut Input, arms: &[Arm]) {
    for arm in arms {
        let r = 0.55 * arm.width;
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

fn water(input: &Input, quality: &Quality, arm: &Arm) -> Option<Vec<Station>> {
    let rim: Vec<f32> = arm.sections.iter().map(|s| s.rim[0].min(s.rim[1])).collect();
    // Bei einem Zeugen steht der Spiegel fest, das Bett liegt passend darunter. Sonst
    // bestimmt ihn das Ufer, und nur so weit, wie es nicht zu stark fällt.
    let given = (arm.relict > 0.5).then_some(arm.level);
    let mut best = 0..0;
    for start in 0..rim.len() {
        let (mut lo, mut hi, mut end) = (f32::MAX, f32::MIN, start);
        for (k, &r) in rim.iter().enumerate().skip(start) {
            (lo, hi) = (lo.min(r), hi.max(r));
            if given.map_or(hi - lo > FALL, |level| r < level - LOW_BANK) {
                break;
            }
            end = k + 1;
        }
        if end - start > best.len() {
            best = start..end;
        }
    }
    let line = &arm.sections[best.clone()];
    let m = line.len();
    if (m as f32) * STEP < 2.0 * arm.width {
        return None;
    }
    let marsh = smoothstep(0.8 * OPEN, 1.2 * OPEN, arm.fill);
    let lowest = rim[best].iter().copied().fold(f32::MAX, f32::min);
    let level = given.unwrap_or(lowest - lerp(FREEBOARD[0], FREEBOARD[1], marsh));
    if level < input.sea + 0.005 {
        return None;
    }
    // Lage entlang des Winds: ans Lee-Ende treiben Wasserlinsen.
    let along: Vec<f32> = line.iter().map(|s| s.pos[0] * WIND[0] + s.pos[1] * WIND[1]).collect();
    let (near, far) = along.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let mid = line[m / 2].pos;
    let tint = quality.at(input, mid[0], mid[1]);
    let mut s = 0.0;
    let stations = (0..m)
        .map(|i| {
            if i > 0 {
                s += dist(line[i - 1].pos, line[i].pos) * input.cell;
            }
            let (a, b) = (line[i.saturating_sub(3)].pos, line[(i + 3).min(m - 1)].pos);
            let d = dist(a, b).max(1e-6);
            // Zu den Enden schließt der Pfropfen das Wasser spitz ab.
            let end = i.min(m - 1 - i) as f32 * STEP / arm.width;
            let taper = smoothstep(-0.1, 1.6, end);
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
                veil: [2.0 * (along[i] - near) / (far - near).max(1.0) - 1.0, 0.0, 0.0],
                open: 1.0,
                hold: 1.0,
                ..Station::default()
            }
        })
        .collect();
    Some(stations)
}
