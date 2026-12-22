//! Das Spiel ohne Fenster: gezeigter Stand, Kamera, Werkzeug, Zeitraffer. `frame`
//! zeichnet ein Bild und wartet dabei nie auf Simulation oder Feldarbeit.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use renderer::timer::GpuTimer;
use renderer::{Gpu, Renderer};

use crate::brush::Dome;
use crate::camera::{Drive, GameCamera, PRESETS};
use crate::journal::Journal;
use crate::source::{Command, Dab, Packet, Stamp, Tool, WorldSource};
use crate::takeover::{Log, Worker};

/// Jahre je Sekunde (`Main.gd` SPEEDS).
const SPEEDS: [f64; 3] = [10.0, 30.0, 60.0];
const RADIUS: std::ops::RangeInclusive<f32> = 3.0..=30.0;
/// Größter Zeitschritt der Bewegungen (s). Die Strömungssimulation läuft bei Lücken ab
/// 1 s neu ein; ungekappt zöge ein Ruck damit den nächsten nach sich.
const MAX_DT: f32 = 0.1;

/// Was gerade zu sehen ist.
struct Shown {
    stamp: Stamp,
    renderer: Renderer,
    ground: Ground,
}

pub struct Game {
    gpu: Arc<Gpu>,
    source: Box<dyn WorldSource>,
    worker: Worker,
    log: Log,
    pub journal: Journal,
    dome: Dome,
    shown: Option<Shown>,
    /// Neuester bekannter Stand der Simulation.
    latest: Option<Stamp>,
    /// Aufträge beim Worker, dazu ein angefordertes, noch nicht eingetroffenes Paket.
    building: usize,
    requested: bool,
    /// Erste Fehlermeldung.
    failed: Option<String>,

    pub camera: GameCamera,
    pub drive: Drive,
    size: [u32; 2],
    /// Bildschirm-Pixel je logischem Pixel.
    pub scale: f32,
    time: f32,

    /// Mauszeiger (Pixel), `None` außerhalb des Fensters.
    pub cursor: Option<Vec2>,
    /// Shift: Anheben wird Absenken.
    pub invert: bool,
    stroke: bool,
    radius: f32,
    speed: usize,
    running: bool,
    /// Schalterwert der Strömungssimulation bei stehender Welt.
    water_sim: f32,
}

impl Game {
    pub fn new(
        gpu: Arc<Gpu>,
        source: Box<dyn WorldSource>,
        worker: Worker,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        scale: f32,
        journal: Journal,
    ) -> Game {
        Game {
            dome: Dome::new(&gpu, format),
            gpu,
            source,
            worker,
            log: Log::default(),
            journal,
            shown: None,
            latest: None,
            building: 0,
            // Das erste Paket einer Welt kommt von selbst.
            requested: true,
            failed: None,
            camera: GameCamera::new(),
            drive: Drive::default(),
            size,
            scale,
            time: 0.0,
            cursor: None,
            invert: false,
            stroke: false,
            radius: 10.0,
            speed: 1,
            running: false,
            water_sim: 0.0,
        }
    }

    pub fn resize(&mut self, size: [u32; 2]) {
        if size[0] > 0 && size[1] > 0 {
            self.size = size;
            self.journal.event(format!("Fenster {}×{}", size[0], size[1]));
            if let Some(s) = &mut self.shown {
                s.renderer.resize(&self.gpu, size);
            }
        }
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn ready(&self) -> bool {
        self.shown.is_some()
    }

    /// Zeigt das Bild den neuesten Stand, und rechnet niemand mehr?
    pub fn settled(&self) -> bool {
        !self.busy() && self.shown.as_ref().map(|s| s.stamp) == self.latest
    }

    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    fn busy(&self) -> bool {
        self.requested || self.building > 0
    }

    pub fn set_running(&mut self, on: bool) {
        self.running = on;
        self.source.send(Command::Rate(if on { SPEEDS[self.speed] } else { 0.0 }));
    }

    pub fn toggle_running(&mut self) {
        self.set_running(!self.running);
    }

    pub fn change_speed(&mut self, by: isize) {
        self.speed = self.speed.saturating_add_signed(by).min(SPEEDS.len() - 1);
        self.set_running(self.running);
    }

    pub fn change_radius(&mut self, by: f32) {
        self.radius = (self.radius + by).clamp(*RADIUS.start(), *RADIUS.end());
    }

    pub fn toggle_fly(&mut self) {
        if let Some(s) = &self.shown {
            self.camera.toggle_fly(&s.ground);
        }
    }

    pub fn preset(&mut self, index: usize, jump: bool) {
        let Some(s) = &self.shown else { return };
        let aspect = self.size[0] as f32 / self.size[1] as f32;
        if let Err(e) = self.camera.preset(&PRESETS[index], s.renderer.scene(), &s.ground, aspect, jump) {
            eprintln!("Ansicht F{}: {e:#}", index + 1);
        }
    }

    pub fn reload_shaders(&mut self) {
        let Some(s) = &mut self.shown else { return };
        self.journal.event("Shader neu geladen");
        match s.renderer.reload_shaders(&self.gpu) {
            Ok(()) => eprintln!("Shader neu geladen"),
            Err(e) => eprintln!("Shader-Fehler (alter Stand bleibt):\n{e:#}"),
        }
    }

    pub fn begin_stroke(&mut self) {
        if self.shown.is_some() && !self.stroke {
            self.stroke = true;
            self.source.send(Command::StrokeBegin);
            // Auch ein Klick, der kürzer als ein Bild ist, wirkt.
            self.dab(1.0 / 60.0);
        }
    }

    pub fn end_stroke(&mut self) {
        if std::mem::take(&mut self.stroke) {
            self.source.send(Command::StrokeEnd);
        }
    }

    fn dab(&mut self, dt: f32) {
        let Some(p) = self.pointer() else { return };
        let tool = if self.invert { Tool::Lower } else { Tool::Raise };
        let strength = dt.min(0.05) * 60.0;
        self.source.send(Command::Dab(Dab { tool, x: p.x, z: p.z, radius: self.radius, strength, target: 0.0 }));
    }

    /// Punkt der gezeigten Fläche unter dem Mauszeiger.
    pub fn pointer(&self) -> Option<Vec3> {
        let (s, cursor) = (self.shown.as_ref()?, self.cursor?);
        let camera = self.camera.camera(&s.ground);
        let ray = camera.ray(cursor.into(), self.size);
        let world = &s.renderer.scene().manifest.world;
        let p = camera.position() + ray * s.ground.trace(camera.position(), ray, world.world_size * 6.0)?;
        // Neben dem Gitter liegt nur Meer.
        let edge = world.world_size * 0.5;
        (p.x.abs() <= edge && p.z.abs() <= edge).then_some(p)
    }

    pub fn title(&self, frame_ms: f32) -> String {
        let Some(s) = &self.shown else {
            return match &self.failed {
                Some(e) => format!("RiverSim | Fehler: {e}"),
                None => "RiverSim | Welt entsteht …".into(),
            };
        };
        let year = self.latest.map_or(s.stamp.year, |l| l.year);
        let speed = SPEEDS[self.speed];
        let state = if self.running { format!("{speed} J./s") } else { format!("Pause ({speed} J./s)") };
        let behind = if self.busy() { ", neuer Stand entsteht" } else { "" };
        format!(
            "RiverSim | Jahr {year:.0} (Bild: {:.0}{behind}) | {state} | Pinsel {:.0} | {frame_ms:.1} ms",
            s.stamp.year, self.radius
        )
    }

    /// Das Fenster ist verdeckt, es gibt kein Bild.
    pub fn suspend(&mut self) {
        self.journal.suspend();
    }

    /// Ein Bild, begonnen bei `now`; davon ging `waited` für die Fensterfläche drauf.
    pub fn frame(&mut self, now: Instant, waited: Duration, view: &wgpu::TextureView) {
        let gap = self.journal.begin(now).unwrap_or(Duration::from_millis(16));
        self.journal.stage("Warten auf die Bildfläche", waited);
        self.log.frame(gap, self.building > 0);
        let since = Instant::now();
        self.receive();
        self.journal.stage("Pakete und Tausch", since.elapsed());
        self.write_log();
        let dt = gap.as_secs_f32().min(MAX_DT);
        if self.stroke {
            self.dab(gap.as_secs_f32());
        }
        let Some(s) = &mut self.shown else {
            self.time += dt;
            self.dome.loading(&self.gpu, view, self.size, self.scale, self.time);
            return;
        };
        self.time += dt;
        self.camera.step(self.drive, &s.ground, dt);
        let camera = self.camera.camera(&s.ground);
        // Wie Godot: im Zeitraffer nur während des Strichs.
        let show = self.stroke || !self.running;
        let pointer = if show { self.pointer() } else { None };
        let s = self.shown.as_mut().expect("eben geprüft");

        // Scharf ist der Pinsel, sonst die Bildmitte; geglättet wie in Atmosphere.gd.
        let focus = match pointer {
            Some(p) => (p - camera.position()).dot(camera.forward()),
            None if self.camera.flying() => s.ground.hit(camera.position(), camera.forward(), 400.0),
            None => self.camera.orbit.dist,
        };
        s.renderer.focus += (focus - s.renderer.focus) * (1.0 - (-dt / 0.15).exp());

        // Ändert sich die Welt, fließt das Wasser analytisch: Die Strömungssimulation
        // müsste nach jeder Übernahme neu beginnen (LIVE_PLAN.md § 3.6).
        let still = !self.running && !self.stroke && Some(s.stamp) == self.latest;
        let _ = s.renderer.switches.set("water_sim", if still { self.water_sim } else { 0.0 });

        let started = Instant::now();
        s.renderer.render(&self.gpu, &camera, self.time, dt, view);
        self.log.submitted(&self.gpu, started);
        let timer = s.renderer.timer.as_ref();
        self.journal.rendered(&s.renderer.trace, timer.map(|t| t.serial()));
        if let Some(t) = timer {
            self.journal.gpu(t.collect_numbered(&self.gpu.device, &self.gpu.queue));
        }
        if let Some(p) = pointer {
            self.dome.draw(&self.gpu, view, &camera, self.size, self.scale, &s.ground, p, self.radius);
        }
    }

    /// Pakete und fertige Stände abholen, nie warten.
    fn receive(&mut self) {
        while let Some(packet) = self.source.try_recv() {
            match packet {
                Packet::Fast { stamp, .. } => self.latest = Some(stamp),
                Packet::Full { stamp, scene, .. } => {
                    self.latest = Some(stamp);
                    self.requested = false;
                    self.building += 1;
                    self.worker.build(stamp, scene, self.size);
                }
                Packet::Error(e) => self.fail(e),
            }
        }
        while let Some(built) = self.worker.try_recv() {
            self.building = self.building.saturating_sub(1);
            match built {
                // Eine neue Welt ist schon unterwegs: das hier ist die alte.
                Ok(b) if self.latest.is_some_and(|l| l.world != b.stamp.world) => self.worker.retire(b.renderer),
                Ok(b) => self.install(b),
                Err(e) => {
                    self.fail(format!("{e:#}"));
                    return;
                }
            }
        }
        let behind = self.shown.as_ref().is_some_and(|s| Some(s.stamp) != self.latest);
        if behind && !self.busy() && self.failed.is_none() {
            self.requested = true;
            self.source.send(Command::RequestFull);
        }
    }

    fn install(&mut self, mut b: crate::takeover::Built) {
        let started = Instant::now();
        b.renderer.resize(&self.gpu, self.size);
        self.journal.event(format!("Weltstand {}.{} übernommen", b.stamp.world, b.stamp.state));
        let first = self.shown.is_none();
        // Der Timer zieht um, seine Bildnummern laufen über die Übernahmen weiter.
        b.renderer.timer = match &mut self.shown {
            Some(old) => old.renderer.timer.take(),
            // Abschaltbar, um seine eigenen Kosten zu messen.
            None if std::env::var_os("RR_GPU_TIMES").is_some_and(|v| v == "0") => None,
            None => GpuTimer::new(&self.gpu.device, &self.gpu.queue),
        };
        if let Some(old) = self.shown.take() {
            b.renderer.focus = old.renderer.focus;
            self.worker.retire(old.renderer);
        }
        self.log.installed(&b, started.elapsed());
        self.camera.set_world(b.renderer.scene().manifest.world.world_size);
        self.shown = Some(Shown { stamp: b.stamp, renderer: b.renderer, ground: b.ground });
        if first {
            self.water_sim = self.shown.as_ref().map_or(0.0, |s| s.renderer.switches.get("water_sim"));
            self.preset(0, true);
        }
    }

    fn write_log(&mut self) {
        for line in self.log.lines.drain(..) {
            eprintln!("{line}");
            self.journal.write(&line);
        }
    }

    /// Zusammenfassung der Sitzung nach stderr und ins Protokoll.
    pub fn finish(&mut self) {
        self.log.summary();
        self.write_log();
        self.journal.close();
    }

    /// Meldung zeigen; der alte Stand bleibt stehen, neue werden nicht mehr angefordert.
    fn fail(&mut self, e: String) {
        eprintln!("Fehler: {e}");
        self.journal.write(&format!("FEHLER {e}"));
        self.failed.get_or_insert(e);
    }
}
