//! Attrappe der Simulation, zwei Betriebsarten:
//!
//! - Ein Export: Der Zeitraffer hebt und senkt das Relief großräumig über dem
//!   Meeresspiegel (kein Abfluss, keine Erosion), alle übrigen Felder bleiben.
//! - Eine aufgezeichnete Folge (Ordner mit Exporten derselben Welt): Der Zeitraffer
//!   spielt die Stände nach ihrem Jahr ab und hält beim letzten.
//!
//! Der Pinsel wirkt wie `Terrain.sculpt` und liegt auf allen Ständen.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use scene::{Manifest, Scene};

use sim::{Command, Dab, Packet, Stamp, Tool, Trigger, WorldSource};

/// Genau die Felder des Datenvertrags (LIVE_PLAN.md § 2.2 und § 2.4). Alles andere
/// aus dem Export fällt weg, damit niemand unbemerkt davon abhängt.
const FIELDS: &str = "heights filled bands water color surface cover flow protect forest plume \
    sim_area sim_receiver sim_barAge sim_rain sim_temperature sim_ice sim_veg sim_vegClass \
    sim_flowWeight sim_lithErodeK sim_riparian sim_lithBed sim_lithProvince \
    sim_meander_cell sim_meander_discharge sim_meander_strip_starts sim_meander_width sim_meander_born \
    sim_oxbow_cell sim_oxbow_strip_starts sim_oxbow_age";

/// Takt, Deckel und Nachzug im Strich wie in `Main.gd`.
const TICK: f64 = 0.25;
const MAX_YEARS: f64 = 240.0;
const STROKE_REFRESH: f64 = 0.15;
/// Höhenänderung je Pinseleinsatz der Stärke 1 (`Terrain.sculpt`).
const SCULPT: f32 = 0.006;
/// Vorgetäuschter Zeitraffer: Jahre bis zur vollen Hebung, ihr größter Anteil.
const SWELL_YEARS: f64 = 1000.0;
const SWELL: f32 = 0.35;

pub struct Mock {
    to: Sender<Command>,
    from: Receiver<Packet>,
}

/// Ein Export oder eine Folge: Unterordner mit `manifest.json`.
pub fn load(dir: &Path) -> anyhow::Result<Vec<Scene>> {
    let mut dirs = vec![dir.to_path_buf()];
    if !dir.join("manifest.json").exists() {
        let entries = std::fs::read_dir(dir).with_context(|| format!("Ordner {}", dir.display()))?;
        dirs = entries.flatten().map(|e| e.path()).filter(|d| d.join("manifest.json").exists()).collect();
        ensure!(!dirs.is_empty(), "{}: weder ein Export noch eine Folge von Exporten", dir.display());
    }
    dirs.iter()
        .map(|d| {
            let mut s = Scene::load(d).with_context(|| format!("Export {} nicht ladbar", d.display()))?;
            s.buffers.retain(|name, _| FIELDS.split_whitespace().any(|f| f == name));
            s.manifest.meshes.clear();
            s.manifest.buffers.clear();
            Ok(s)
        })
        .collect()
}

impl Mock {
    /// Lädt im eigenen Faden; auch ein Ladefehler kommt als Paket.
    pub fn start(load: impl FnOnce() -> anyhow::Result<Vec<Scene>> + Send + 'static) -> Mock {
        let (to, commands) = channel();
        let (packets, from) = channel();
        std::thread::Builder::new()
            .name("sim".into())
            .spawn(move || {
                match load().and_then(World::new) {
                    Ok(world) => world.run(&commands, &packets),
                    Err(e) => packets.send(Packet::Error(format!("{e:#}"))).ok(),
                };
            })
            .expect("Sim-Faden");
        Mock { to, from }
    }
}

impl WorldSource for Mock {
    fn send(&mut self, command: Command) {
        // Fehler heißt: der Faden ist nach einem gemeldeten Ladefehler zu Ende.
        let _ = self.to.send(command);
    }

    fn try_recv(&mut self) -> Option<Packet> {
        self.from.try_recv().ok()
    }
}

struct Stand {
    scene: Scene,
    heights: Vec<f32>,
    filled: Vec<f32>,
}

struct World {
    /// Nach Jahren geordnet, mindestens einer.
    stands: Vec<Stand>,
    /// Was der Pinsel je Zelle aufgetragen hat (Sim-Einheiten).
    edit: Vec<f32>,
    start_year: f64,
    stamp: Stamp,
}

impl World {
    fn new(mut scenes: Vec<Scene>) -> anyhow::Result<World> {
        scenes.sort_by(|a, b| a.manifest.world.year.total_cmp(&b.manifest.world.year));
        let mut stands = Vec::new();
        for scene in scenes {
            let heights = scene.buffer("heights")?.f32s()?;
            let filled = scene.buffer("filled")?.f32s()?;
            stands.push(Stand { scene, heights, filled });
        }
        let first = stands.first().context("keine Welt")?;
        let cells = first.heights.len();
        ensure!(stands.iter().all(|s| s.heights.len() == cells), "Stände mit verschiedenen Gittern");
        let bytes = |s: &Stand| s.scene.buffers.values().map(|b| b.bytes.len()).sum::<usize>() + cells * 8;
        renderer::memory::cpu("Welt der Attrappe", stands.iter().map(bytes).sum());
        let start_year = first.scene.manifest.world.year;
        let stamp = Stamp { world: 1, state: 0, year: start_year };
        Ok(World { edit: vec![0.0; cells], start_year, stamp, stands })
    }

    /// Letzter Stand, dessen Jahr erreicht ist.
    fn stand(&self) -> &Stand {
        let reached = self.stands.partition_point(|s| s.scene.manifest.world.year <= self.stamp.year);
        &self.stands[reached.max(1) - 1]
    }

    /// `None`, sobald niemand mehr zuhört.
    fn run(mut self, commands: &Receiver<Command>, out: &Sender<Packet>) -> Option<()> {
        out.send(self.full(Trigger::Settled)).ok()?;
        let (mut rate, mut pending) = (0.0, 0.0);
        let (mut stroke, mut touched, mut wanted) = (false, false, false);
        let (mut last, mut tick) = (Instant::now(), Instant::now());
        loop {
            let running = rate > 0.0 && !stroke;
            let wait = if running || touched { Duration::from_millis(5) } else { Duration::from_secs(3600) };
            let mut next = commands.recv_timeout(wait);
            // Erst alle wartenden Befehle, dann höchstens ein Schritt.
            while let Ok(command) = next {
                match command {
                    Command::Rate(r) => rate = r,
                    Command::StrokeBegin => stroke = true,
                    Command::Dab(d) => touched |= self.dab(&d),
                    Command::StrokeEnd => {
                        stroke = false;
                        touched = false;
                        out.send(self.changed(Trigger::Settled)).ok()?;
                    }
                    Command::RequestFull => wanted = true,
                    other => out.send(Packet::Error(format!("kann die Attrappe nicht: {other:?}"))).ok()?,
                }
                next = commands.try_recv().map_err(|_| RecvTimeoutError::Timeout);
            }
            if matches!(next, Err(RecvTimeoutError::Disconnected)) {
                return None;
            }
            let now = Instant::now();
            if running {
                pending += rate * (now - last).as_secs_f64();
            }
            last = now;
            if touched && (now - tick).as_secs_f64() >= STROKE_REFRESH {
                (tick, touched) = (now, false);
                out.send(self.changed(Trigger::Stroke)).ok()?;
            } else if running && (now - tick).as_secs_f64() >= TICK {
                tick = now;
                self.stamp.year += f64::min(pending, MAX_YEARS);
                if let [_, .., last] = &self.stands[..] {
                    self.stamp.year = self.stamp.year.min(last.scene.manifest.world.year);
                }
                pending = 0.0;
                out.send(self.changed(Trigger::Timelapse)).ok()?;
            }
            if std::mem::take(&mut wanted) {
                out.send(self.full(Trigger::Settled)).ok()?;
            }
        }
    }

    /// Wirkt der Einsatz? Kern (1 − d²)² wie `Terrain.forEachBrushCell`.
    fn dab(&mut self, d: &Dab) -> bool {
        let sign = match d.tool {
            Tool::Raise => 1.0,
            Tool::Lower => -1.0,
            _ => return false,
        };
        let w = &self.stands[0].scene.manifest.world;
        let r = d.radius / w.cell;
        let (gx, gz) = ((d.x - w.grid_origin[0]) / w.cell, (d.z - w.grid_origin[1]) / w.cell);
        if !(gx.is_finite() && gz.is_finite() && d.strength.is_finite() && r > 0.0) {
            return false;
        }
        let range = |c: f32| (c - r).ceil().max(0.0) as usize..((c + r).floor() + 1.0).clamp(0.0, w.n as f32) as usize;
        for j in range(gz) {
            for i in range(gx) {
                let q = ((i as f32 - gx).powi(2) + (j as f32 - gz).powi(2)) / (r * r);
                self.edit[j * w.n + i] += sign * SCULPT * d.strength * (1.0 - q).max(0.0).powi(2);
            }
        }
        true
    }

    fn changed(&mut self, trigger: Trigger) -> Packet {
        self.stamp.state += 1;
        Packet::Fast { stamp: self.stamp, trigger, heights: self.now().0.into(), filled: None, fields: Vec::new() }
    }

    fn full(&self, trigger: Trigger) -> Packet {
        let (heights, filled) = self.now();
        let base = &self.stand().scene;
        let mut buffers = base.buffers.clone();
        for (name, data) in [("heights", heights), ("filled", filled)] {
            buffers.get_mut(name).expect("in `new` geprüft").bytes = bytemuck::cast_slice(&data).to_vec();
        }
        let mut manifest: Manifest = base.manifest.clone();
        manifest.world.year = self.stamp.year;
        Packet::Full { stamp: self.stamp, trigger, scene: Scene { dir: base.dir.clone(), manifest, buffers } }
    }

    /// Höhe und Wasserspiegel des Stands: Land wächst über dem Meeresspiegel um einen
    /// langsam wandernden Anteil, der Spiegel geht mit, also bleiben Tiefen und Gefälle.
    fn now(&self) -> (Vec<f32>, Vec<f32>) {
        let stand = self.stand();
        let w = &stand.scene.manifest.world;
        let phase = (self.stamp.year - self.start_year) / SWELL_YEARS * std::f64::consts::PI;
        let swell = if self.stands.len() > 1 { 0.0 } else { SWELL * 0.5 * (1.0 - phase.cos()) as f32 };
        let mut filled = stand.filled.clone();
        let heights = (0..stand.heights.len())
            .map(|k| {
                let h = stand.heights[k];
                let (x, z) = ((k % w.n) as f32 * w.cell, (k / w.n) as f32 * w.cell);
                let share = 0.5 + 0.5 * (x * 0.09).sin() * (z * 0.07 + 1.0).sin();
                let to = (h + (h - w.sea_level).max(0.0) * swell * share + self.edit[k]).max(w.height_floor);
                filled[k] = (filled[k] + to - h).max(to);
                to
            })
            .collect();
        (heights, filled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(m: &mut Mock) -> Packet {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some(p) = m.try_recv() {
                return p;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("kein Paket")
    }

    fn mock(name: &str) -> (Mock, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("riversim-{name}-{}", std::process::id()));
        scene::synth::write(&dir, 64).unwrap();
        let from = dir.clone();
        (Mock::start(move || load(&from)), dir)
    }

    #[test]
    fn a_stroke_raises_the_ground_and_a_full_packet_shows_it() {
        let (mut m, dir) = mock("strich");
        let Packet::Full { stamp, scene: before, .. } = next(&mut m) else { panic!("erst der volle Stand") };
        assert_eq!((stamp.world, stamp.state), (1, 0));
        let w = before.manifest.world.clone();
        let k = 20 * w.n + 30;
        let at = |i: usize| w.grid_origin[i] + [30.0, 20.0][i] * w.cell;
        m.send(Command::StrokeBegin);
        let dab = Dab { tool: Tool::Raise, x: at(0), z: at(1), radius: 5.0, strength: 10.0, target: 0.0 };
        m.send(Command::Dab(dab));
        m.send(Command::StrokeEnd);
        m.send(Command::RequestFull);
        m.send(Command::RequestFull);
        // Ein langsamer Rechner darf vorher noch einen Nachzug im Strich schicken.
        let (settled, heights) = loop {
            match next(&mut m) {
                Packet::Fast { stamp, trigger: Trigger::Settled, heights, .. } => break (stamp, heights),
                Packet::Fast { trigger: Trigger::Stroke, .. } => {}
                _ => panic!("Strichende"),
            }
        };
        let Packet::Full { stamp, scene: after, .. } = next(&mut m) else { panic!("angefordert") };
        assert_eq!(stamp, settled);
        let h = |s: &Scene| s.buffer("heights").unwrap().f32s().unwrap();
        assert!((heights[k] - h(&before)[k] - 0.06).abs() < 1e-4);
        assert_eq!(&h(&after)[..], &heights[..]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Eine Folge springt mit den Jahren von Stand zu Stand; die Dateinamen zählen nicht.
    #[test]
    fn a_recorded_series_plays_by_year() {
        let dir = std::env::temp_dir().join(format!("riversim-folge-{}", std::process::id()));
        scene::synth::write(&dir.join("a"), 32).unwrap();
        scene::synth::write(&dir.join("b"), 32).unwrap();
        let mut scenes = load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(scenes.len(), 2);
        scenes[0].manifest.world.year = 160.0;
        scenes[1].manifest.world.year = 100.0;
        let mut w = World::new(scenes).unwrap();
        assert_eq!(w.stamp.year, 100.0);
        w.stands[1].heights.fill(0.9);
        w.stamp.year = 159.0;
        assert_ne!(w.now().0[0], 0.9);
        w.stamp.year = 160.0;
        assert_eq!(w.now().0[0], 0.9);
    }

    #[test]
    fn the_timelapse_pauses_during_a_stroke() {
        let (mut m, dir) = mock("takt");
        next(&mut m);
        m.send(Command::Rate(60.0));
        let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut m) else { panic!("Takt") };
        assert!(stamp.year > 0.0 && stamp.year < 60.0, "{}", stamp.year);
        m.send(Command::StrokeBegin);
        std::thread::sleep(Duration::from_millis(50));
        while m.try_recv().is_some() {}
        std::thread::sleep(Duration::from_millis(600));
        assert!(m.try_recv().is_none(), "Schritt während des Strichs");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
