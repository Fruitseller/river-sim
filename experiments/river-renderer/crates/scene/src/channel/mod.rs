//! Gerinne und Wasser als Felder (Issue #344, `research/design-water.md` §2),
//! ohne GPU gerechnet und geprüft: Mittellinien und Zubringer (`network`),
//! Spiegel, Breite, Kolk/Riffel je Stützpunkt (`station`), Querprofil
//! (`section`), Raster (`raster`), Seen und Küste (`march`).
//!
//! Vertrag Bett ↔ Wasser: das Querprofil liefert je Punkt eine Unter- und eine
//! Obergrenze des Geländes. `common/channel.wgsl::channel_carve` klemmt JEDE
//! Geländehöhe dazwischen. Im Wasser fallen beide zusammen (Bett = Spiegel −
//! Tiefe), am Ufer liegt die Untergrenze über dem Spiegel. Welche Verfeinerung
//! das Gelände darunter hat, spielt damit keine Rolle.

pub(crate) mod march;
pub(crate) mod network;
mod raster;
mod section;
pub(crate) mod station;

pub(crate) use raster::half_bits;
pub use raster::{Coast, WaterFields};
pub use station::Station;

use crate::{Scene, SceneError};

/// Stellgrößen, die der Renderer als Schalter reicht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Kantenlänge der Raster `water_level` und `channel`.
    pub res: usize,
    /// Kleinster gezeichneter Abfluss (Zellen Einzugsgebiet).
    pub min_discharge: f32,
}

impl Default for Params {
    fn default() -> Params {
        Params { res: 4096, min_discharge: 160.0 }
    }
}

/// Eingaben aus dem Export, einmal typisiert. Höhen in Welt-Y.
pub(crate) struct Input {
    pub n: usize,
    pub cell: f32,
    pub origin: [f32; 2],
    pub sea: f32,
    pub h: Vec<f32>,
    pub filled: Vec<f32>,
    /// D8-Abfluss in Zellen und Empfänger (leer ohne Sim-Felder).
    pub area: Vec<f32>,
    pub receiver: Vec<i32>,
}

impl Input {
    pub fn new(scene: &Scene) -> Result<Input, SceneError> {
        let w = &scene.manifest.world;
        let world = |v: Vec<f32>| v.into_iter().map(|h| h * w.height_scale).collect::<Vec<f32>>();
        let h = world(scene.buffer("heights")?.f32s()?);
        let filled = match scene.buffers.get("filled") {
            Some(b) => world(b.f32s()?),
            None => h.clone(),
        };
        let area = match scene.buffers.get("sim_area") {
            Some(b) => b.f32s()?.into_iter().map(|a| a / (w.cell * w.cell)).collect(),
            None => Vec::new(),
        };
        let receiver = match scene.buffers.get("sim_receiver") {
            Some(b) if b.dtype == crate::DType::I32 => bytemuck::pod_collect_to_vec(&b.bytes),
            _ => Vec::new(),
        };
        Ok(Input {
            n: w.n,
            cell: w.cell,
            origin: w.grid_origin,
            sea: w.sea_level * w.height_scale,
            h,
            filled,
            area,
            receiver,
        })
    }

    /// Bilinear an Zellkoordinaten.
    pub fn sample(&self, a: &[f32], x: f32, z: f32) -> f32 {
        let m = self.n as f32 - 1.001;
        let (x, z) = (x.clamp(0.0, m), z.clamp(0.0, m));
        let (i, j) = (x as usize, z as usize);
        let (u, v) = (x - i as f32, z - j as f32);
        let k = j * self.n + i;
        (a[k] * (1.0 - u) + a[k + 1] * u) * (1.0 - v) + (a[k + self.n] * (1.0 - u) + a[k + self.n + 1] * u) * v
    }
}

/// Alle Gerinne einer Szene als Stützpunkt-Listen, großer Abfluss zuerst.
pub fn rivers(scene: &Scene, params: &Params) -> Result<Vec<Vec<Station>>, SceneError> {
    let input = Input::new(scene)?;
    let lines = network::lines(scene, &input, params)?;
    Ok(station::build(&input, &lines))
}

/// Die Felder `water_level`, `channel`, `flow` und `coast`.
pub fn fields(scene: &Scene, params: &Params) -> Result<WaterFields, SceneError> {
    let input = Input::new(scene)?;
    let lines = network::lines(scene, &input, params)?;
    let rivers = station::build(&input, &lines);
    Ok(raster::rasterize(scene, &input, &rivers, params))
}

pub(crate) fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Wertrauschen in −1…1 mit stetiger Ableitung, deterministisch.
pub(crate) fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let hash = |i: i32, j: i32| -> f32 {
        let mut h = (i as u32).wrapping_mul(0x9E37_79B1)
            ^ (j as u32).wrapping_mul(0x85EB_CA77)
            ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        h ^= h >> 15;
        h as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let (su, sv) = (u * u * u * (u * (u * 6.0 - 15.0) + 10.0), v * v * v * (v * (v * 6.0 - 15.0) + 10.0));
    let (i, j) = (i as i32, j as i32);
    lerp(lerp(hash(i, j), hash(i + 1, j), su), lerp(hash(i, j + 1), hash(i + 1, j + 1), su), sv)
}

#[cfg(test)]
mod tests;
