//! Gezeigter Boden im Übergang auf der CPU, für Zeiger, Pinsel und Kamera: dieselbe Rechnung wie
//! `common/lift.wgsl`, auf dem Sim-Raster und ohne die feine Form. Wo ein Fluss wandert oder ein neues Bett
//! aufgeht, steht der Boden anders als die Sim-Höhe des gezeigten Jahrs; der Zeiger träfe sonst daneben.

use std::sync::Arc;

use glam::{Vec2, Vec4};
use scene::channel::opening::DURATION;

/// Boden eines gleitenden Stands zu einer Uhrzeit; billig zu kopieren.
#[derive(Clone)]
pub struct Local {
    pub(super) n: usize,
    pub(super) cell: f32,
    pub(super) origin: Vec2,
    /// Bezugshöhe des Stands (Welt-Y) und V beim Tausch ohne Striche, je Sim-Zelle.
    pub(super) base: Arc<Vec<f32>>,
    pub(super) swap: Arc<Vec<f32>>,
    /// Striche, die ihm fehlen; leer ohne.
    pub(super) strokes: Arc<Vec<f32>>,
    pub(super) opening: Opening,
    /// `frame.settle.x`
    pub t: f32,
}

/// Texel von `opening` und `drift` (Halbfloat-Bits), wie sie auf der GPU liegen.
#[derive(Clone)]
pub struct Opening {
    pub size: usize,
    pub beds: Arc<Vec<[u16; 2]>>,
    pub drift: Arc<Vec<[u16; 4]>>,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn half(bits: u16) -> f32 {
    let (sign, exp, low) = (bits >> 15, (bits >> 10 & 31) as i32, (bits & 1023) as f32);
    let v = if exp == 0 { low * 2f32.powi(-24) } else { (1.0 + low / 1024.0) * 2f32.powi(exp - 15) };
    if sign == 1 { -v } else { v }
}

/// Bilinear auf `n`² bei `p` (Texel, Mitten ganzzahlig), am Rand geklemmt.
fn sample<T>(n: usize, p: Vec2, at: impl Fn(usize) -> T) -> T
where
    T: std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    let p = p.clamp(Vec2::ZERO, Vec2::splat((n - 1) as f32));
    let base = p.floor().min(Vec2::splat((n - 2) as f32));
    let (f, k) = (p - base, base.y as usize * n + base.x as usize);
    let row = |k: usize| at(k) * (1.0 - f.x) + at(k + 1) * f.x;
    row(k) * (1.0 - f.y) + row(k + n) * f.y
}

impl Local {
    /// Überall Boden auf Höhe `y`, gleich was die Sim sagt, für Tests.
    pub fn flat(y: f32) -> Local {
        // Dauer null: Die Stelle gehört ganz dem neuen Bett.
        let opening = Opening { size: 2, beds: vec![[0; 2]; 4].into(), drift: vec![[0; 4]; 4].into() };
        let (base, swap, strokes) = (vec![y; 4].into(), vec![0.0; 4].into(), Arc::default());
        Local { n: 2, cell: 1000.0, origin: Vec2::splat(-500.0), base, swap, strokes, opening, t: 0.5 }
    }

    /// Boden an `xz`; `sim`: Sim-Höhe des gezeigten Jahrs dort samt Strichen (Welt-Y).
    pub fn ground(&self, xz: Vec2, sim: f32) -> f32 {
        let cells = |xz: Vec2| (xz - self.origin) / self.cell;
        let (o, t) = (&self.opening, self.t);
        // Texelmitten decken dieselbe Fläche wie die Zellen (`sim_uv`).
        let fine = o.size as f32 / self.n as f32;
        let p = (cells(xz) + 0.5) * fine - 0.5;
        let bed = sample(o.size, p, |k| Vec2::from_array(o.beds[k].map(half)));
        let drift = sample(o.size, p, |k| Vec4::from_array(o.drift[k].map(half)));
        let share = ((1.0 - bed.y) / (1.0 - DURATION)).clamp(0.0, 1.0);
        let (walk, far) = (Vec2::new(drift.x, drift.y), drift.x.hypot(drift.y));
        if share == 0.0 && far < 0.02 {
            return sim;
        }
        let s = settle_of(bed, share, drift, t);
        let shift = walk * (1.0 - unspoilt(drift, t) * smoothstep(0.1, 0.5, far)) * (1.0 - left_behind(drift, t));
        let read = |f: &Vec<f32>, xz: Vec2| if f.is_empty() { 0.0 } else { sample(self.n, cells(xz), |k| f[k]) };
        let own = smoothstep(0.0, 0.15, share).max(smoothstep(0.02, 0.2, far)) * (1.0 - smoothstep(0.85, 1.0, t));
        let follows = sim - read(&self.base, xz) - (1.0 - t) * read(&self.swap, xz);
        let (was, ahead) = (xz - shift * s, xz + shift * (1.0 - s));
        mix(follows, read(&self.strokes, xz), own)
            + mix(read(&self.base, was) + read(&self.swap, was), read(&self.base, ahead), s)
    }
}

fn unspoilt(drift: Vec4, s: f32) -> f32 {
    smoothstep(0.0, 0.32 / drift.x.hypot(drift.y).max(0.1), drift.z - s)
}

fn left_behind(drift: Vec4, s: f32) -> f32 {
    let far = drift.x.hypot(drift.y);
    smoothstep(0.0, 0.25 / far.max(0.1), s - drift.w) * smoothstep(0.1, 0.5, far)
}

fn settle_of(bed: Vec2, share: f32, drift: Vec4, at: f32) -> f32 {
    let p = ((at - bed.x) / bed.y.min(1.0 - bed.x).max(1e-3)).clamp(0.0, 1.0);
    let opened = p + share * (p * p * (3.0 - 2.0 * p) - p);
    let far = drift.x.hypot(drift.y);
    if far <= 0.1 {
        return opened;
    }
    let start = 1.0 - 0.35 * smoothstep(0.85, 1.0, drift.z) - 0.65 * smoothstep(1.0, 1.7, drift.z);
    let land = ((at - start) / (1.0 - start).max(1e-3)).clamp(0.0, 1.0);
    let ahead = mix(at, land, unspoilt(drift, at) * smoothstep(0.1, 0.5, far));
    let moved = mix(ahead, mix(at, 1.0, smoothstep(0.0, 0.2, drift.w)), left_behind(drift, at));
    mix(moved, opened, smoothstep(0.0, 0.45, share).max(1.0 - smoothstep(0.1, 0.5, far)))
}
