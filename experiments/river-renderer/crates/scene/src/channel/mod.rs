//! Gerinne und Wasser als Felder (Issue #344), ohne GPU gerechnet und geprüft:
//! Mittellinien und Zubringer (`network`),
//! Spiegel, Breite, Kolk/Riffel je Stützpunkt (`station`), Querprofil
//! (`section`), Raster (`raster`), Seen und Küste (`march`).
//!
//! Vertrag Bett ↔ Wasser: das Querprofil liefert je Punkt eine Unter- und eine
//! Obergrenze des Geländes. `common/channel.wgsl::channel_carve` klemmt JEDE
//! Geländehöhe dazwischen. Im Wasser fallen beide zusammen (Bett = Spiegel −
//! Tiefe), am Ufer liegt die Untergrenze über dem Spiegel. Welche Verfeinerung
//! das Gelände darunter hat, spielt damit keine Rolle.

pub mod delta;
mod drift;
pub mod front;
pub(crate) mod march;
mod memory;
pub(crate) mod network;
pub mod opening;
mod oxbow;
mod quality;
mod raster;
mod section;
mod silt;
mod spray;
pub(crate) mod station;
mod still;
mod tiles;
mod wall;

pub use memory::Memory;
pub(crate) use raster::half_bits;
pub use raster::{Coast, WaterFields};
pub use spray::Emitter;
pub use station::Station;
pub use still::{PLATE_HIGH, PLATE_REACH, PLATE_SHARE, held};
pub use tiles::{SimTile, TILE as SIM_TILE};

use crate::floodplain::{Arm, AueFields, Past};
use crate::{Scene, SceneError};

/// Stellgrößen, die der Renderer als Schalter reicht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Kantenlänge der Raster `water_level` und `channel`.
    pub res: usize,
    /// Kleinster gezeichneter Abfluss (Zellen Einzugsgebiet).
    pub min_discharge: f32,
    /// Felsblöcke in Schnellen, 0 = keine, 1 = Vorgabe.
    pub boulders: f32,
}

impl Default for Params {
    fn default() -> Params {
        Params { res: 4096, min_discharge: 160.0, boulders: 1.0 }
    }
}

/// Eingaben aus dem Export, einmal typisiert. Höhen in Welt-Y.
#[derive(Clone)]
pub(crate) struct Input {
    pub n: usize,
    pub cell: f32,
    pub origin: [f32; 2],
    pub sea: f32,
    pub h: Vec<f32>,
    pub filled: Vec<f32>,
    /// Eisdicke über `h` (Welt-Y). Unter Eis zeigt sich kein Wasser.
    pub ice: Vec<f32>,
    /// Aue: Bankzellen und Altarme samt Nachbarzellen.
    pub floodplain: Vec<bool>,
    /// D8-Abfluss in Zellen und Empfänger (leer ohne Sim-Felder).
    pub area: Vec<f32>,
    pub receiver: Vec<i32>,
    /// Störungsgrad 0…1 durch den Pinsel (leer ohne Sim-Feld).
    pub disturb: Vec<f32>,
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
        let ice = match scene.buffers.get("sim_ice") {
            Some(b) if b.len() == h.len() => world(b.f32s()?),
            _ => vec![0.0; h.len()],
        };
        let bar_age = match scene.buffers.get("sim_barAge") {
            Some(b) if b.len() == h.len() => b.f32s()?,
            _ => vec![-1.0; h.len()],
        };
        let area = match scene.buffers.get("sim_area") {
            Some(b) => b.f32s()?.into_iter().map(|a| a / (w.cell * w.cell)).collect(),
            None => Vec::new(),
        };
        let receiver = match scene.buffers.get("sim_receiver") {
            Some(b) if b.dtype == crate::DType::I32 => bytemuck::pod_collect_to_vec(&b.bytes),
            _ => Vec::new(),
        };
        let disturb = match scene.buffers.get("sim_disturb") {
            Some(b) if b.len() == h.len() => b.f32s()?,
            _ => Vec::new(),
        };
        let mut input = Input {
            n: w.n,
            cell: w.cell,
            origin: w.grid_origin,
            sea: w.sea_level * w.height_scale,
            h,
            filled,
            ice,
            floodplain: floodplain(scene, w.n, &bar_age)?,
            area,
            receiver,
            disturb,
        };
        input.drain_plugs();
        Ok(input)
    }

    /// Lässt Pfützen aus, die ein Fluss längst verfüllt oder durchschnitten hätte:
    /// die Sim staut in engen Schluchten Wasser hinter einzelnen Zellen. Maß ist die
    /// Fläche gegen den Durchfluss; ein Bergsee liegt weit darüber. In der Aue
    /// entscheidet `still`.
    fn drain_plugs(&mut self) {
        const LAKE_PER_FLOW: f32 = 0.02;
        if self.area.is_empty() {
            return;
        }
        let wet = |k: usize| self.standing(k) > 0.01 && self.filled[k] > self.sea + 1e-3 && !self.floodplain[k];
        let mut areas = still::areas(self.n, wet);
        areas.retain(|a| {
            let flow = a.iter().map(|&k| self.area[k]).fold(0.0, f32::max);
            (a.len() as f32) < LAKE_PER_FLOW * flow
        });
        for k in areas.concat() {
            self.filled[k] = self.h[k];
        }
    }

    /// Tiefe stehenden Wassers in Zelle k, unter 0 = keines (oder Eis).
    pub fn standing(&self, k: usize) -> f32 {
        self.filled[k] - self.h[k] - self.ice[k]
    }

    /// Bilinear an Zellkoordinaten.
    pub fn sample(&self, a: &[f32], x: f32, z: f32) -> f32 {
        self.sample_at(a, [self.place(x), self.place(z)])
    }

    /// `sample` an einer Lage, die schon ausgerechnet ist.
    #[inline]
    fn sample_at(&self, a: &[f32], [x, z]: [Place; 2]) -> f32 {
        let (k, u, v) = (z.cell * self.n + x.cell, x.part, z.part);
        (a[k] * (1.0 - u) + a[k + 1] * u) * (1.0 - v) + (a[k + self.n] * (1.0 - u) + a[k + self.n + 1] * u) * v
    }

    /// Eine Zellkoordinate als Lage auf ihrer Achse.
    #[inline]
    fn place(&self, v: f32) -> Place {
        let inner = v.clamp(0.0, self.n as f32 - 1.001);
        let near = v.round().clamp(0.0, self.n as f32 - 1.0) as usize;
        Place { near, cell: inner as usize, part: inner - inner as usize as f32 }
    }
}

/// Lage auf einer Achse des Sim-Rasters. Das Raster der Gerinne ist viel feiner und fragt mehrere Felder je Texel: Es
/// rechnet sie je Spalte und Zeile einer Kachel nur einmal aus.
#[derive(Clone, Copy)]
struct Place {
    /// Nächste Zelle.
    near: usize,
    /// Zelle davor und Anteil 0…1 bis zur folgenden, fürs bilineare Lesen.
    cell: usize,
    part: f32,
}

fn floodplain(scene: &Scene, n: usize, bar_age: &[f32]) -> Result<Vec<bool>, SceneError> {
    let mut out: Vec<bool> = bar_age.iter().map(|&a| a >= 0.0).collect();
    if let Some(b) = scene.buffers.get("sim_oxbow_cell") {
        for p in b.f32s()?.as_chunks::<2>().0 {
            let c = p.map(|v| v.round().clamp(1.0, n as f32 - 2.0) as usize);
            for j in c[1] - 1..=c[1] + 1 {
                out[j * n + c[0] - 1..=j * n + c[0] + 1].fill(true);
            }
        }
    }
    Ok(out)
}

/// Alle Gerinne einer Szene als Stützpunkt-Listen: Flüsse mit großem Abfluss
/// zuerst, dahinter die Altarme mit Wasser (`speed` 0).
pub fn rivers(scene: &Scene, params: &Params) -> Result<Vec<Vec<Station>>, SceneError> {
    Ok(build(scene, &mut Input::new(scene)?, params)?.1)
}

/// Nur was fließt: Grundlage der Auengeschichte, die ihrerseits die Altarme bestimmt.
pub(crate) fn flowing(scene: &Scene, input: &Input) -> Result<Vec<Vec<Station>>, SceneError> {
    Ok(running(scene, input, &Params::default(), &mut first(scene, input))?.1)
}

/// Gedächtnis eines einzelnen Stands: wie der erste im Spiel, damit beide Wege dieselben Flüsse zeigen.
fn first(scene: &Scene, input: &Input) -> station::Left {
    let mut left = station::Left::default();
    left.next(scene.manifest.world.year, &input.disturb);
    left
}

/// Die Flüsse und, was ihr Wasser färbt.
fn running(
    scene: &Scene,
    input: &Input,
    params: &Params,
    left: &mut station::Left,
) -> Result<(quality::Quality, Vec<Vec<Station>>), SceneError> {
    let (quality, lines) = std::thread::scope(|scope| {
        let quality = scope.spawn(|| {
            crate::step_back();
            quality::Quality::new(scene, input)
        });
        let lines = network::lines(scene, input, params, left);
        (quality.join().expect("Wassergüte"), lines)
    });
    let mut rivers = station::build(input, &quality, &lines?, left);
    station::mix_confluences(input, &mut rivers);
    Ok((quality, rivers))
}

/// Fließendes und Altarme. Nimmt `input` das Stillwasser der Sim, wo ein Altarm liegt.
fn build(
    scene: &Scene,
    input: &mut Input,
    params: &Params,
) -> Result<(quality::Quality, Vec<Vec<Station>>), SceneError> {
    let (quality, mut rivers) = running(scene, input, params, &mut first(scene, input))?;
    let arms = crate::floodplain::visible_arms(scene, input, &rivers)?;
    add_arms(input, &quality, &mut rivers, &arms);
    Ok((quality, rivers))
}

fn add_arms(input: &mut Input, quality: &quality::Quality, rivers: &mut Vec<Vec<Station>>, arms: &[Arm]) {
    rivers.extend(oxbow::build(input, quality, arms));
    oxbow::drain(input, arms);
}

/// Alle Wasserfelder (`WaterFields`).
pub fn fields(scene: &Scene, params: &Params) -> Result<WaterFields, SceneError> {
    let mut input = Input::new(scene)?;
    let (quality, mut rivers) = running(scene, &input, params, &mut first(scene, &input))?;
    let mut fans = delta::Memory::default();
    fans.step(&input, scene.manifest.world.year, &rivers);
    fans.open(&input, &mut rivers);
    let delta = fans.relief(&input);
    let ground = raster::Ground::new(&input);
    let arms = crate::floodplain::visible_arms(scene, &input, &rivers)?;
    add_arms(&mut input, &quality, &mut rivers, &arms);
    let still = still::StillWater::with_deltas(&input, &fans.below(&input));
    Ok(WaterFields { delta, ..raster::rasterize(&input, &quality, &rivers, params, ground, still) })
}

/// Knoten der Mäander-Läufe (Zelle) mit dem Jahr, in dem die Kopplung sie eingesetzt hat.
fn born(scene: &Scene) -> Result<Vec<([f32; 2], f64)>, SceneError> {
    let (Some(cells), Some(years)) = (scene.buffers.get("sim_meander_cell"), scene.buffers.get("sim_meander_born"))
    else {
        return Ok(Vec::new());
    };
    let cells = cells.f32s()?;
    Ok(cells.as_chunks::<2>().0.iter().copied().zip(years.f32s()?.into_iter().map(f64::from)).collect())
}

/// `fields` und `floodplain::fields` zusammen, bitgleich. Beide brauchen dieselben
/// Flüsse und dieselbe Auengeschichte; hier entstehen sie einmal, der Rest läuft nebeneinander.
/// `memory` kommt vom vorigen Stand derselben Welt, leer ist alles ausgewachsen.
pub fn fields_with_floodplain(
    scene: &Scene,
    params: &Params,
    memory: &mut crate::Memory,
) -> Result<(WaterFields, AueFields), SceneError> {
    // Die Aue rechnet immer mit den Flüssen der Vorgabe.
    if params.min_discharge != Params::default().min_discharge {
        *memory = Default::default();
        return Ok((fields(scene, params)?, crate::floodplain::fields(scene)?));
    }
    let input = &Input::new(scene)?;
    std::thread::scope(|scope| {
        let ground = scope.spawn(|| {
            crate::step_back();
            raster::Ground::new(input)
        });
        memory.channel.left.next(scene.manifest.world.year, &input.disturb);
        let (quality, mut rivers) = running(scene, input, params, &mut memory.channel.left)?;
        let crate::Memory { channel: memory, floodplain, delta: fans } = memory;
        fans.step(input, scene.manifest.world.year, &rivers);
        fans.open(input, &mut rivers);
        let fans = &*fans;
        let delta = scope.spawn(|| {
            crate::step_back();
            fans.relief(input)
        });
        let past = Past::new(scene, input, &rivers, true)?;
        let (year, born) = (scene.manifest.world.year, born(scene)?);
        let strokes = |name| {
            let field = scene.buffers.get(name).filter(|b| b.len() == input.n * input.n);
            field.map(|b| b.f32s()).transpose()
        };
        let (cut, struck) = (strokes("cut")?, strokes("struck")?);
        let (arms, mut water, mut shown) = (past.arms.clone(), input.clone(), rivers.clone());
        let (send, receive) = std::sync::mpsc::channel();
        let aue = scope.spawn(move || {
            crate::step_back();
            let shown = move || receive.recv().expect("gezeigte Läufe");
            crate::floodplain::fields_from(input, &rivers, shown, past, floodplain)
        });
        // `add_arms` nimmt dem Stillwasser Flächen weg, die die Aue daneben noch liest.
        add_arms(&mut water, &quality, &mut shown, &arms);
        let wet = memory.shown(year).map(|runs| opening::Wet::new(&water, runs));
        let was = memory.shown(year).map(|runs| drift::Before::new(&water, runs));
        let mut ground_was = memory.trade_ground(&water, year);
        // Was der Pinsel seither bewegt hat, war kein Fluss.
        ground_was.iter_mut().zip(struck.iter().flatten()).for_each(|(h, by)| *h += by);
        let (still, opened) = std::thread::scope(|scope| {
            let still = scope.spawn(|| {
                crate::step_back();
                still::StillWater::with_deltas(&water, &fans.below(&water))
            });
            // Wer sich zurückzieht und was einwächst, wissen beide Seiten von hier.
            let opened = memory.step(&water, year, &born, &mut shown);
            send.send(shown.clone()).expect("Aue");
            (still.join().expect("Stillwasser"), opened)
        });
        let ground = ground.join().expect("Grund");
        let water = std::thread::scope(|scope| {
            let extra = scope.spawn(|| {
                crate::step_back();
                let silt = cut.map_or(Vec::new(), |cut| silt::source(&water, &cut, &opened));
                let opening = wet.zip(was).map(|(wet, was)| {
                    let moves = drift::moves(&was, &shown);
                    opening::field(&water, &ground_was, &wet, &was, &shown, &moves)
                });
                (silt, opening.unwrap_or_default())
            });
            let fields = raster::rasterize(&water, &quality, &shown, params, ground, still);
            let (silt, opening) = extra.join().expect("Öffnung");
            WaterFields { silt, opening, delta: delta.join().expect("Deltas"), ..fields }
        });
        Ok((water, aue.join().expect("Aue")))
    })
}

pub(crate) fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Zufall 0…1 je Gitterpunkt.
pub(crate) fn hash(i: i32, j: i32, seed: u32) -> f32 {
    let mut h =
        (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32
}

/// Wertrauschen in −1…1 mit stetiger Ableitung, deterministisch. Immer an Ort und Stelle
/// übersetzt, sonst bündelt `section::noises` nichts.
#[inline(always)]
pub(crate) fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let hash = |i: i32, j: i32| hash(i, j, seed) * 2.0 - 1.0;
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let (su, sv) = (u * u * u * (u * (u * 6.0 - 15.0) + 10.0), v * v * v * (v * (v * 6.0 - 15.0) + 10.0));
    let (i, j) = (i as i32, j as i32);
    lerp(lerp(hash(i, j), hash(i + 1, j), su), lerp(hash(i, j + 1), hash(i + 1, j + 1), su), sv)
}

#[cfg(test)]
mod tests;
