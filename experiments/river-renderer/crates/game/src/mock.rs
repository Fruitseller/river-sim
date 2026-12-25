//! Attrappe der Simulation, zwei Betriebsarten:
//!
//! - Ein Export: Der Zeitraffer hebt und senkt das Relief großräumig über dem
//!   Meeresspiegel (kein Abfluss, keine Erosion), alle übrigen Felder bleiben.
//! - Eine aufgezeichnete Folge (Ordner mit Exporten derselben Welt): Der Zeitraffer
//!   spielt die Stände nach ihrem Jahr ab und hält beim letzten.
//!
//! Der Pinsel wirkt wie `BrushTool.swift` (ohne Gestein, Eis und Tektonik) und liegt auf allen
//! Ständen. Neue Insel, Speichern und Laden kann nur die echte Simulation.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use scene::{Manifest, Scene};

use sim::{Command, Dab, Failed, Packet, Stamp, Tool, Trigger, WorldSource};

/// Genau die Felder des Datenvertrags (LIVE_PLAN.md § 2.2 und § 2.4). Alles andere
/// aus dem Export fällt weg, damit niemand unbemerkt davon abhängt.
const FIELDS: &str = "heights filled bands water color surface cover flow protect forest plume \
    sim_area sim_receiver sim_barAge sim_rain sim_temperature sim_ice sim_veg sim_vegClass \
    sim_flowWeight sim_lithErodeK sim_riparian sim_lithBed sim_lithProvince \
    sim_meander_cell sim_meander_discharge sim_meander_strip_starts sim_meander_width sim_meander_born \
    sim_oxbow_cell sim_oxbow_strip_starts sim_oxbow_age";

/// Takt und Deckel wie im Sim-Thread (`sim::engine`).
const TICK: f64 = 0.25;
const MAX_YEARS: f64 = 240.0;
/// So oft (s) kommt im Strich die neue Höhe.
const STROKE_REFRESH: f64 = 0.15;
/// Höhenänderung je Pinseleinsatz der Stärke 1 (`Terrain.sculpt`).
const SCULPT: f32 = 0.006;
/// Stück eines Zeitsprungs (Jahre) und die vorgetäuschte Rechenzeit dafür.
const CHUNK: f64 = 2000.0;
const CHUNK_TIME: Duration = Duration::from_millis(100);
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
                    Err(e) => packets.send(Packet::Error(Failed::Thread, format!("{e:#}"))).ok(),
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
        let mut jump: Option<f64> = None;
        let (mut last, mut tick, mut refresh) = (Instant::now(), Instant::now(), Instant::now());
        loop {
            let running = rate > 0.0;
            let busy = running || touched || (jump.is_some() && !stroke);
            let wait = if busy { Duration::from_millis(5) } else { Duration::from_secs(3600) };
            let mut next = commands.recv_timeout(wait);
            // Erst alle wartenden Befehle, dann höchstens ein Schritt.
            while let Ok(command) = next {
                match command {
                    Command::Rate(r) => {
                        rate = r;
                        if r == 0.0 {
                            out.send(Packet::Halted).ok()?;
                        }
                    }
                    Command::StrokeBegin => stroke = true,
                    Command::Dab(d) => touched |= stroke && self.dab(&d),
                    Command::StrokeEnd => {
                        (stroke, touched) = (false, false);
                        out.send(self.changed(Trigger::Settled)).ok()?;
                    }
                    Command::RequestFull => wanted = true,
                    Command::Jump(years) => jump = jump.or(Some(years)),
                    Command::CancelJump if jump.take().is_some() => {
                        if std::mem::take(&mut touched) {
                            out.send(self.changed(Trigger::Stroke)).ok()?;
                        }
                        out.send(self.changed(Trigger::JumpEnd)).ok()?;
                    }
                    Command::CancelJump => {}
                    Command::Generate { .. } | Command::Load(_) | Command::Save(_) => {
                        let what = if matches!(command, Command::Save(_)) { Failed::Save } else { Failed::World };
                        let e = "Die Attrappe hat nur ihre eine Welt: keine neue Insel, kein Spielstand";
                        out.send(Packet::Error(what, e.into())).ok()?;
                    }
                }
                next = commands.try_recv().map_err(|_| RecvTimeoutError::Timeout);
            }
            if matches!(next, Err(RecvTimeoutError::Disconnected)) {
                return None;
            }
            let now = Instant::now();
            // Ein Zeitsprung ruht im Strich, der Zeitraffer springt dafür nicht ein.
            let lapsing = running && jump.is_none();
            if lapsing {
                pending += rate * (now - last).as_secs_f64();
            }
            last = now;
            let leap = jump.filter(|_| !stroke);
            let due = lapsing && (now - tick).as_secs_f64() >= TICK;
            // Hiebe gehen für sich hinaus, nie in einem Schritt oder einem vollen Paket.
            let refreshed = (now - refresh).as_secs_f64() >= STROKE_REFRESH;
            if touched && (leap.is_some() || due || wanted || refreshed) {
                (refresh, touched) = (now, false);
                out.send(self.changed(Trigger::Stroke)).ok()?;
            }
            if let Some(left) = leap {
                std::thread::sleep(CHUNK_TIME);
                let whole = self.advance(left.min(CHUNK));
                jump = Some(left - CHUNK).filter(|l| *l > 0.0);
                (pending, last) = (0.0, Instant::now());
                let trigger = if jump.is_some() || !whole { Trigger::JumpChunk } else { Trigger::JumpEnd };
                out.send(self.changed(trigger)).ok()?;
                if !whole {
                    jump = None;
                    let e = format!("Die Aufzeichnung endet im Jahr {:.0}", self.stamp.year);
                    out.send(Packet::Error(Failed::Jump, e)).ok()?;
                }
            } else if due {
                tick = now;
                self.advance(f64::min(pending, MAX_YEARS));
                pending = 0.0;
                out.send(self.changed(Trigger::Timelapse)).ok()?;
            }
            if std::mem::take(&mut wanted) {
                out.send(self.full(Trigger::Settled)).ok()?;
            }
        }
    }

    /// `false`: Eine Aufzeichnung ist vorher zu Ende.
    fn advance(&mut self, years: f64) -> bool {
        let to = self.stamp.year + years;
        let end = if let [_, .., last] = &self.stands[..] { last.scene.manifest.world.year } else { f64::INFINITY };
        self.stamp.year = to.min(end);
        to <= end
    }

    /// Wirkt der Einsatz? Kern (1 − d²)² wie `Terrain.forEachBrushCell`, Formeln wie dort.
    fn dab(&mut self, d: &Dab) -> bool {
        let w = &self.stands[0].scene.manifest.world;
        let n = w.n;
        let r = d.radius / w.cell;
        let r = if d.tool == Tool::Pickaxe { r.min(3.0) } else { r };
        let (gx, gz) = ((d.x - w.grid_origin[0]) / w.cell, (d.z - w.grid_origin[1]) / w.cell);
        if !(gx.is_finite() && gz.is_finite() && d.strength.is_finite() && r > 0.0) {
            return false;
        }
        let relative = matches!(d.tool, Tool::Smooth | Tool::Flatten);
        let h = if relative { self.now().0 } else { Vec::new() };
        let mean = |i: usize, j: usize| {
            let near = |c: usize| c.saturating_sub(1)..=(c + 1).min(n - 1);
            let (sum, count) = near(j)
                .flat_map(|y| near(i).map(move |x| (x, y)))
                .fold((0.0, 0.0), |s, (x, y)| (s.0 + h[y * n + x], s.1 + 1.0));
            sum / count
        };
        let range = |c: f32| (c - r).ceil().max(0.0) as usize..((c + r).floor() + 1.0).clamp(0.0, n as f32) as usize;
        for j in range(gz) {
            for i in range(gx) {
                let (k, x, z) = (j * n + i, i as f32, j as f32);
                let q = ((x - gx).powi(2) + (z - gz).powi(2)) / (r * r);
                let weight = (1.0 - q).max(0.0).powi(2);
                self.edit[k] += match d.tool {
                    Tool::Raise => SCULPT * d.strength * weight,
                    Tool::Lower => -SCULPT * d.strength * weight,
                    Tool::Smooth => (mean(i, j) - h[k]) * (0.30 * d.strength).clamp(0.0, 1.0) * weight,
                    Tool::Flatten => (d.target - h[k]) * (0.18 * d.strength).clamp(0.0, 1.0) * weight,
                    // Statt des Rauschens der Welt drei schräge Wellen.
                    Tool::Roughen => {
                        let wave = (x * 0.9 + z * 0.4).sin() + (z * 1.1 - x * 0.5).sin() + ((x + z) * 0.31).sin();
                        wave / 3.0 * 0.005 * d.strength * weight
                    }
                    Tool::Pickaxe => -0.02 * d.strength * weight * weight,
                };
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

    /// Reicht ein Sprung über die Aufzeichnung hinaus, erfährt das Spiel, dass er zu Ende ist.
    #[test]
    fn a_jump_beyond_the_recording_ends_with_an_error() {
        let dir = std::env::temp_dir().join(format!("riversim-folgenende-{}", std::process::id()));
        let from = dir.clone();
        let mut m = Mock::start(move || {
            ["a", "b"].iter().try_for_each(|d| scene::synth::write(&from.join(d), 32))?;
            let mut scenes = load(&from)?;
            scenes[0].manifest.world.year = 0.0;
            scenes[1].manifest.world.year = 3000.0;
            Ok(scenes)
        });
        next(&mut m);
        m.send(Command::Jump(100_000.0));
        let mut years = Vec::new();
        let error = loop {
            match next(&mut m) {
                Packet::Fast { stamp, trigger: Trigger::JumpChunk, .. } => years.push(stamp.year),
                Packet::Error(what, e) => break (what, e),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!((years, error.0), (vec![2000.0, 3000.0], Failed::Jump), "{}", error.1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Wie die Simulation: Die Zeit läuft im Strich weiter, der Strich wirkt dabei. Ein Paket trägt
    /// entweder Hiebe oder Jahre.
    #[test]
    fn the_timelapse_flows_through_a_stroke() {
        let (mut m, dir) = mock("takt");
        let Packet::Full { scene, .. } = next(&mut m) else { panic!("erst der volle Stand") };
        let w = &scene.manifest.world;
        // Meeresboden hebt der Zeitraffer der Attrappe nicht.
        let h = scene.buffer("heights").unwrap().f32s().unwrap();
        let k = h.iter().position(|h| *h < w.sea_level).unwrap();
        let (x, z) = (w.grid_origin[0] + (k % w.n) as f32 * w.cell, w.grid_origin[1] + (k / w.n) as f32 * w.cell);
        m.send(Command::Rate(60.0));
        let Packet::Fast { stamp, trigger: Trigger::Timelapse, .. } = next(&mut m) else { panic!("Takt") };
        assert!(stamp.year > 0.0 && stamp.year < 60.0, "{}", stamp.year);
        m.send(Command::StrokeBegin);
        let end = Instant::now() + Duration::from_secs(20);
        let (mut ticks, mut strokes, mut before) = (0, 0, (stamp.year, h[k]));
        while ticks < 3 || strokes < 5 {
            assert!(Instant::now() < end, "{ticks} Schritte und {strokes} Nachzüge im Strich");
            m.send(Command::Dab(Dab { tool: Tool::Raise, x, z, radius: 5.0, strength: 0.01, target: 0.0 }));
            std::thread::sleep(Duration::from_millis(10));
            while let Some(p) = m.try_recv() {
                let Packet::Fast { stamp, trigger, heights, .. } = p else { panic!("niemand bat darum") };
                let now = (stamp.year, heights[k]);
                let painted = trigger == Trigger::Stroke;
                assert!(
                    if painted { now.0 == before.0 } else { now.1 == before.1 },
                    "{trigger:?}: {before:?} → {now:?}"
                );
                (ticks, strokes, before) = (ticks + !painted as u32, strokes + painted as u32, now);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Jedes Werkzeug tut, was sein Name sagt.
    #[test]
    fn every_tool_shapes_the_ground() {
        let dir = std::env::temp_dir().join(format!("riversim-werkzeuge-{}", std::process::id()));
        scene::synth::write(&dir, 64).unwrap();
        let scenes = load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let mut w = World::new(scenes).unwrap();
        // Ein Buckel über dem Meer, neben der Mitte.
        let peak = 32 * 64 + 32;
        w.stands[0].heights.fill(0.5);
        w.stands[0].heights[peak] = 0.6;
        let cell = w.stands[0].scene.manifest.world.cell;
        let origin = w.stands[0].scene.manifest.world.grid_origin;
        let mut after = |tool: Tool| {
            w.edit.fill(0.0);
            let (x, z) = (origin[0] + 32.0 * cell, origin[1] + 32.0 * cell);
            assert!(w.dab(&Dab { tool, x, z, radius: 6.0 * cell, strength: 1.0, target: 0.4 }));
            w.now().0
        };
        assert!((after(Tool::Raise)[peak] - 0.606).abs() < 1e-5);
        assert!((after(Tool::Lower)[peak] - 0.594).abs() < 1e-5);
        let smooth = after(Tool::Smooth);
        assert!(smooth[peak] < 0.6 && smooth[peak + 1] > 0.5);
        let flat = after(Tool::Flatten);
        assert!((flat[peak] - 0.564).abs() < 1e-5 && flat[peak + 2] < 0.5);
        let rough = after(Tool::Roughen);
        let shares: Vec<f32> = (1..5).map(|k| rough[peak + k] - 0.5).collect();
        assert!(shares.windows(2).any(|s| s[0] * s[1] < 0.0) || shares[0] != shares[1]);
        let notch = after(Tool::Pickaxe);
        assert!((notch[peak] - 0.58).abs() < 1e-5 && notch[peak + 3] == 0.5);
    }

    #[test]
    fn a_jump_ends_where_it_should() {
        let (mut m, dir) = mock("sprung");
        next(&mut m);
        m.send(Command::Jump(5000.0));
        let mut seen = Vec::new();
        while seen.last().is_none_or(|(t, _)| *t != Trigger::JumpEnd) {
            let Packet::Fast { stamp, trigger, .. } = next(&mut m) else { panic!("Stück") };
            seen.push((trigger, stamp.year));
        }
        let years: Vec<f64> = seen.iter().map(|s| s.1 - seen[0].1 + 2000.0).collect();
        assert_eq!(years, [2000.0, 4000.0, 5000.0]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Wie die Simulation: Im Strich ruht der Sprung, und der Zeitraffer läuft nicht für ihn weiter.
    #[test]
    fn a_jump_waits_for_the_end_of_a_stroke() {
        let (mut m, dir) = mock("sprungstrich");
        let Packet::Full { stamp: start, .. } = next(&mut m) else { panic!("erst der volle Stand") };
        for command in [Command::StrokeBegin, Command::Jump(2000.0), Command::Rate(60.0)] {
            m.send(command);
        }
        std::thread::sleep(Duration::from_secs_f64(3.0 * TICK));
        assert!(m.try_recv().is_none(), "Zeit im Strich");
        m.send(Command::StrokeEnd);
        for (years, end) in [(0.0, Trigger::Settled), (2000.0, Trigger::JumpEnd)] {
            let Packet::Fast { stamp, trigger, .. } = next(&mut m) else { panic!("Strich, Sprung") };
            assert_eq!((trigger, stamp.year), (end, start.year + years));
        }
        let Packet::Fast { trigger: Trigger::Timelapse, .. } = next(&mut m) else { panic!("Takt") };
        std::fs::remove_dir_all(dir).unwrap();
    }
}
