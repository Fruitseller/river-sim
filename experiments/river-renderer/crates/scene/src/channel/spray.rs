//! Quellen der Gischt: Fälle, ihr Aufschlag und Felsküsten. Aus denselben
//! Stützpunkten wie Bett und Wasser, nicht von Hand gesetzt.

use super::station::Station;
use super::{Input, smoothstep};

pub const FALL: f32 = 0.0;
pub const PLUNGE: f32 = 1.0;
pub const CLIFF: f32 = 2.0;

/// Gegenstück `Emitter` in passes/water/spray.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Emitter {
    pub pos: [f32; 3],
    pub kind: f32,
    /// Fließrichtung bzw. von der Küste weg (Einheit).
    pub dir: [f32; 2],
    pub width: f32,
    /// 0…1.
    pub strength: f32,
}

pub fn emitters(input: &Input, rivers: &[Vec<Station>]) -> Vec<Emitter> {
    let mut out = Vec::new();
    for river in rivers {
        let mut drop = 0.0;
        for w in river.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let width = b.half[0] + b.half[1];
            let steep = smoothstep(0.35, 1.1, b.slope) * b.open;
            let size = (width / 0.6).clamp(0.0, 1.0);
            if width < 0.09 {
                continue;
            }
            let emit =
                |kind, strength| Emitter { pos: [b.pos[0], b.level, b.pos[1]], kind, dir: b.tan, width, strength };
            if steep > 0.05 {
                drop += (a.level - b.level).max(0.0);
                out.push(emit(FALL, steep * (0.25 + 0.75 * size)));
            } else {
                if drop > 0.25 {
                    out.push(emit(PLUNGE, smoothstep(0.1, 2.5, drop) * (0.3 + 0.7 * size)));
                }
                drop = 0.0;
            }
        }
    }
    cliffs(input, &mut out);
    out
}

/// Küstenzellen, hinter denen Fels steil aufsteigt.
fn cliffs(input: &Input, out: &mut Vec<Emitter>) {
    let n = input.n;
    for j in 3..n - 3 {
        for i in 3..n - 3 {
            let k = j * n + i;
            let sea = |k: usize| input.h[k] < input.sea;
            if !sea(k) || [k - 1, k + 1, k - n, k + n].iter().all(|&m| sea(m)) {
                continue;
            }
            let at = |di: i32, dj: i32| input.h[((j as i32 + dj) * n as i32 + i as i32 + di) as usize];
            let g = [at(2, 0) - at(-2, 0), at(0, 2) - at(0, -2)];
            let len = g[0].hypot(g[1]);
            let rise = len / (4.0 * input.cell);
            if rise < 0.9 {
                continue;
            }
            let dir = [-g[0] / len, -g[1] / len];
            out.push(Emitter {
                pos: [input.origin[0] + i as f32 * input.cell, input.sea, input.origin[1] + j as f32 * input.cell],
                kind: CLIFF,
                dir,
                width: input.cell,
                strength: smoothstep(0.9, 2.2, rise),
            });
        }
    }
}
