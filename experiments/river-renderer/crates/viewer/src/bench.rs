//! `rr bench` und `rr shot --timings`: Bildzeit bei eingefrorener Szene.
//!
//! Zwei Abschnitte, beide mit überlappenden Bildern (höchstens zwei unterwegs)
//! wie im Betrieb, nie wartet ein Bild auf sein eigenes Ende:
//! 1. `takt`: Wanduhr zwischen zwei fertigen Einreichungen, ohne Zeitstempel.
//!    DAS ist die Bildzeit der Abnahme.
//! 2. `stufen`: GPU-Zeit je Pass aus Zeitstempeln (Zählweise: `renderer::timer`).
//!
//! `--window 1` misst im maximierten Fenster mit Präsentation (`--vsync 1` für
//! den VSync-Fall), sonst offscreen. `--path name` fährt eine Kamerafahrt ab.
//! `--wall 1` gibt dem Renderer die Wanduhr wie im Spiel statt fester 1/60 s je Bild:
//! nur so zeigen sich Hänger, die ein langes Bild selbst auslöst. Das Aufwärmen dauert dann
//! mindestens `WALL_WARMUP`, beginnt im Fenster mit dem ersten sichtbaren Bild und steht als
//! eigene Zeile da; Bilder über `SLOW` nennen CPU-Abschnitte und Ereignisse.
//! `--json datei` schreibt alles maschinenlesbar.
//!
//! Läuft nebenher ein zweites `rr` oder das Spiel, trägt die Ausgabe den Zusatz
//! „UNTER FREMDLAST" (JSON: `foreign_load`).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use renderer::orbit::Orbit;
use renderer::pace::Pace;
use renderer::{Camera, Gpu, Offscreen, Renderer};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::Args;
use crate::path::Fahrt;

const IN_FLIGHT: usize = 2;
/// Kürzestes Aufwärmen mit Wanduhr (s).
const WALL_WARMUP: f64 = 2.0;
/// Ab hier (ms) bekommt ein Bild mit Wanduhr eine eigene Zeile.
const SLOW: f64 = 50.0;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    if args.num("window", 0)? != 0 {
        return window::run(args);
    }
    let (gpu, mut renderer, offscreen, lens) = crate::offscreen_renderer(args)?;
    // Gemessen wird der Betrieb, also mit den Deckeln, die das Standbild weglässt.
    renderer.switches = args.switches()?;
    let mut meter = Meter::new(args, &renderer, lens)?;
    while !meter.frame(&gpu, &mut renderer, &offscreen.view) {}
    meter.report(&gpu, &renderer, "offscreen, kein VSync", args.opt("json"))
}

/// Kurzfassung nach `rr shot --timings`.
pub fn after_shot(gpu: &Gpu, renderer: &mut Renderer, target: &Offscreen, lens: Camera) -> anyhow::Result<()> {
    renderer.stop_accumulation();
    let mut meter = Meter { warmup: 60, seconds: 1.0, ..Meter::idle(lens) };
    while !meter.frame(gpu, renderer, &target.view) {}
    meter.report(gpu, renderer, "offscreen, kein VSync", None)
}

/// Fremde GPU-Last: ein anderes `rr`, `rc` oder das Spiel.
fn foreign_load() -> bool {
    crate::lock::foreign(std::process::id()) > 0
}

/// Millisekunden je Name, in Aufzeichnungsreihenfolge.
type Series = Vec<(&'static str, Vec<f64>)>;

fn push(series: &mut Series, name: &'static str, ms: f64) {
    match series.iter_mut().find(|(n, _)| *n == name) {
        Some((_, v)) => v.push(ms),
        None => series.push((name, vec![ms])),
    }
}

#[derive(PartialEq)]
enum Section {
    Warmup,
    Pace,
    Stages,
}

struct Meter {
    lens: Camera,
    fahrt: Option<Fahrt>,
    /// `--sun von:bis`: die Sonne wandert je Abschnitt einmal, die Lichtfelder rechnen mit.
    sun: Option<[f32; 2]>,
    /// `--wall 1`: Start und letztes Bild der Wanduhr.
    wall: Option<[Instant; 2]>,
    warmup: u32,
    seconds: f64,
    section: Section,
    frame: u32,
    /// Bildnummer über alle Abschnitte: die Bildzeit läuft durch. Spränge sie zurück,
    /// liefe die Strömungssimulation neu ein, ein Bild von fast 2 s mitten in der Messung.
    clock: u32,
    started: Instant,
    last: Option<Instant>,
    in_flight: VecDeque<wgpu::SubmissionIndex>,
    /// Was die letzten Bilder getan haben, für `SLOW`: die GPU läuft bis zu zwei Bilder nach.
    recent: VecDeque<String>,
    pace: Vec<f64>,
    /// Bildzeiten im Aufwärmen, ab dem zweiten Bild.
    start: Vec<f64>,
    /// Je Bild der Bildzeit-Messung: vergangene Zeit (s) und was die Strömung davon rechnete.
    water: Vec<(f64, renderer::passes::water::sim::SimWork)>,
    fields: Series,
    stages: Series,
    /// Im Fenster mit VSync: Bildtakt und geregelte Auflösung wie im Spiel (`dyn_scale`).
    pacer: Option<Pace>,
    /// Wie lange die Bilder des Abschnitts `takt` zu sehen waren.
    shown: Option<String>,
    busy: bool,
    /// Strom zu Beginn; bei leerem Akku taugt keine Zahl.
    power: crate::lock::Power,
}

impl Meter {
    fn idle(lens: Camera) -> Meter {
        Meter {
            lens,
            fahrt: None,
            sun: None,
            wall: None,
            warmup: 120,
            seconds: 10.0,
            section: Section::Warmup,
            frame: 0,
            clock: 0,
            started: Instant::now(),
            last: None,
            in_flight: VecDeque::new(),
            recent: VecDeque::new(),
            pace: Vec::new(),
            start: Vec::new(),
            water: Vec::new(),
            fields: Series::new(),
            stages: Series::new(),
            pacer: None,
            shown: None,
            busy: foreign_load(),
            power: crate::lock::Power::now(),
        }
    }

    fn new(args: &Args, renderer: &Renderer, lens: Camera) -> anyhow::Result<Meter> {
        let fahrt = args.opt("path").map(|_| Fahrt::load(args, renderer.scene())).transpose()?;
        // Eine Fahrt wird je Abschnitt einmal ganz abgefahren (Bildzahl fest).
        let seconds = args.num("seconds", 10.0)?;
        let wall = (args.num("wall", 0)? != 0).then(|| [Instant::now(); 2]);
        Ok(Meter { fahrt, sun: args.sun_path()?, wall, warmup: args.num("warmup", 120)?, seconds, ..Meter::idle(lens) })
    }

    fn done(&self) -> bool {
        match &self.fahrt {
            Some(f) => self.frame as usize >= f.frames.len(),
            None => self.started.elapsed().as_secs_f64() >= self.seconds && self.frame >= 20,
        }
    }

    fn enter(&mut self, section: Section) {
        self.section = section;
        self.frame = 0;
        self.started = Instant::now();
        self.last = None;
    }

    /// Zeichnet ein Bild mit der Uhr der Messung; Ergebnis: seine Dauer (s) und der Abstand zum vorigen (ms).
    fn draw(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        camera: &Camera,
        view: &wgpu::TextureView,
    ) -> (f32, Option<f64>) {
        let (time, dt) = match &mut self.wall {
            Some([start, last]) => {
                let now = Instant::now();
                ((now - *start).as_secs_f32(), (now - std::mem::replace(last, now)).as_secs_f32())
            }
            None => (self.clock as f32 / 60.0, 1.0 / 60.0),
        };
        self.clock += 1;
        let submission = renderer.render(gpu, camera, time, dt, view);
        self.in_flight.extend(submission);
        if self.in_flight.len() >= IN_FLIGHT {
            let oldest = self.in_flight.pop_front();
            let _ = gpu.device.poll(wgpu::PollType::Wait { submission_index: oldest, timeout: None });
        }
        let now = Instant::now();
        let interval = self.last.replace(now).map(|t| (now - t).as_secs_f64() * 1e3);
        let (stages, events) = renderer.trace.take();
        if self.wall.is_some() {
            let stages: Vec<_> = stages.iter().filter(|s| s.1 >= 0.5).map(|(n, t)| format!("{n} {t:.1}")).collect();
            self.recent.push_back(format!("[CPU {}; {}]", stages.join(", "), events.join("; ")));
            if self.recent.len() > IN_FLIGHT + 1 {
                self.recent.pop_front();
            }
            if let Some(ms) = interval.filter(|ms| *ms > SLOW) {
                println!("  LANGSAM {ms:.0} ms, Bilder bis dahin: {}", Vec::from(self.recent.clone()).join(" "));
            }
        }
        (dt, interval)
    }

    /// Rendert ein Bild; `true`, wenn die Messung fertig ist.
    fn frame(&mut self, gpu: &Gpu, renderer: &mut Renderer, view: &wgpu::TextureView) -> bool {
        if self.section == Section::Warmup && self.frame == 0 {
            // Die Feld-Stufen laufen nur im ersten Bild: gleich mitmessen.
            renderer.timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue);
            // Mit Wanduhr nicht: dort zählt der Start, wie er zu sehen ist.
            if self.wall.is_none() {
                renderer.mark_fields_dirty();
            }
        }
        let orbit: Option<Orbit> = self.fahrt.as_ref().map(|f| match self.section {
            Section::Warmup => f.frames[0],
            _ => f.frames[(self.frame as usize).min(f.frames.len() - 1)],
        });
        let camera = orbit.map_or(self.lens, |o| o.camera(&self.lens));
        if let Some(o) = orbit {
            renderer.focus = o.dist;
        }
        if let Some([from, to]) = self.sun {
            let t = match (&self.section, &self.fahrt) {
                (Section::Warmup, _) => 0.0,
                (_, Some(f)) => self.frame as f32 / f.frames.len() as f32,
                _ => (self.started.elapsed().as_secs_f64() / self.seconds) as f32,
            };
            let _ = renderer.switches.set("sun_elevation", from + (to - from) * t.min(1.0));
        }
        renderer.set_scale(self.pacer.as_ref().and_then(Pace::scale));
        let (dt, interval) = self.draw(gpu, renderer, &camera, view);
        match self.section {
            Section::Warmup => self.start.extend(interval),
            Section::Pace => {
                self.pace.extend(interval);
                self.water.push((dt as f64, renderer.water_sim_work()));
            }
            Section::Stages => {}
        }
        if let Some(t) = &renderer.timer {
            for (name, ms) in t.collect(&gpu.device, &gpu.queue).into_iter().flatten() {
                match (name.starts_with("fields/"), &self.section) {
                    (true, _) => push(&mut self.fields, name, ms),
                    (false, Section::Stages) => push(&mut self.stages, name, ms),
                    _ => {}
                }
            }
        }
        if let (Some(p), Some(t)) = (&mut self.pacer, &renderer.timer) {
            p.begun(t.serial());
            if p.measured(t.take_ends()) {
                println!(
                    "  {:6.2} s: Auflösung {}, Takt {:.1} ms (GPU {:.1} ms)",
                    self.started.elapsed().as_secs_f64(),
                    p.governor().scale(),
                    p.governor().interval(),
                    p.governor().mean().unwrap_or(0.0)
                );
            }
        }
        self.frame += 1;
        match self.section {
            Section::Warmup
                if self.frame >= self.warmup.max(10)
                    && self.wall.is_none_or(|[start, _]| start.elapsed().as_secs_f64() >= WALL_WARMUP) =>
            {
                match &mut self.pacer {
                    Some(p) => p.restart(),
                    None => renderer.timer = None,
                }
                self.enter(Section::Pace);
            }
            Section::Pace if self.done() => {
                match &mut self.pacer {
                    Some(p) => self.shown = Some(p.describe()),
                    None => renderer.timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue),
                }
                self.busy |= foreign_load();
                self.enter(Section::Stages);
            }
            Section::Stages if self.done() || renderer.timer.is_none() => {
                renderer.timer = None;
                self.busy |= foreign_load();
                return true;
            }
            _ => {}
        }
        false
    }

    fn report(&self, gpu: &Gpu, renderer: &Renderer, mode: &str, json: Option<&str>) -> anyhow::Result<()> {
        let ([w, h], [iw, ih]) = (renderer.size(), renderer.internal_size());
        let taa = renderer::passes::taa::active(&renderer.switches, false);
        let upscaler = match (taa, w == iw) {
            (true, false) => "TAAU (eigenes, Schärfung im Komposit)",
            (true, true) => "TAA nativ",
            (false, true) => "keine, nativ",
            (false, false) => "bilinear",
        };
        println!(
            "{} | Ausgabe {w}×{h}, intern {iw}×{ih}, {upscaler} | {mode}{}{}",
            gpu.describe(),
            self.fahrt.as_ref().map_or(String::new(), |f| format!(" | Fahrt `{}`", f.name)),
            if self.busy { " | UNTER FREMDLAST (zweiter Renderer), nicht zur Bewertung" } else { "" }
        );
        println!("Schalter: {}", renderer.switches.describe());
        println!("Vegetation: {}", renderer.vegetation_stats(gpu).describe());
        let pace = Stats::of(&self.pace);
        println!(
            "  {:<18} {}  ({} Bilder nach {} Aufwärmbildern)",
            "Bildzeit (Takt)",
            pace.line(),
            self.pace.len(),
            self.warmup
        );
        if self.wall.is_some() {
            println!("  {:<18} {}  ({} Bilder)", "Anlauf", Stats::of(&self.start).line(), self.start.len());
        }
        if let Some(shown) = &self.shown {
            println!("  Bildtakt: {shown}");
        }
        let hitches = hitches(&self.pace, pace.median);
        if !hitches.is_empty() {
            let list: Vec<String> = hitches.iter().take(12).map(|(f, ms)| format!("Bild {f}: {ms:.0} ms")).collect();
            println!("  Hänger (> 3 × Median): {} | {}", hitches.len(), list.join(", "));
        }
        let of = |f: fn(&renderer::passes::water::sim::SimWork) -> u32| {
            Stats::of(&self.water.iter().map(|w| f(&w.1) as f64).collect::<Vec<_>>())
        };
        let (steps, tiles) = (of(|w| w.steps), of(|w| w.tiles));
        let passed: f64 = self.water.iter().map(|w| w.0).sum();
        let done: f64 = self.water.iter().map(|w| w.1.seconds()).sum();
        println!(
            "  Strömung           Median {} Schritte × {} Kacheln, höchstens {} Schritte, {:.0} % Echtzeit",
            steps.median,
            tiles.median,
            steps.max,
            100.0 * done / passed.max(1e-9)
        );
        for (name, v) in &self.fields {
            println!("  {name:<18} {}  (einmalig, nur bei neuem Stand)", Stats::of(v).line());
        }
        println!("  Strom: {}", self.power.describe());
        if self.stages.is_empty() {
            println!("  GPU-Zeitstempel nicht verfügbar");
        }
        let mut sum = 0.0;
        for (name, v) in &self.stages {
            let s = Stats::of(v);
            if *name == "gesamt" {
                println!("  {:<18} Mittel {:7.3} ms  (gesamt − Summe: Kopien und Lücken)", "Rest", s.mean - sum);
            }
            sum += s.mean;
            println!("  {name:<18} {}", s.line());
        }
        if let Some(file) = json {
            let series = |s: &Series| {
                s.iter().map(|(n, v)| (n.to_string(), Stats::of(v).json())).collect::<serde_json::Map<_, _>>()
            };
            let doc = serde_json::json!({
                "renderer": "rr", "adapter": gpu.describe(), "mode": mode,
                "output": [w, h], "internal": [iw, ih], "render_scale": iw as f64 / w as f64, "upscaler": upscaler,
                "path": self.fahrt.as_ref().map(|f| &f.name), "foreign_load": self.busy, "power": self.power.json(), "warmup_frames": self.warmup,
                "frame_ms": pace.json(), "hitches": hitches, "shown": self.shown, "start_ms": Stats::of(&self.start).json(), "gpu_ms": series(&self.stages), "fields_once_ms": series(&self.fields),
                "switches": crate::switch_json(&renderer.switches),
            });
            std::fs::write(file, serde_json::to_string_pretty(&doc)?)?;
            println!("{file}");
        }
        Ok(())
    }
}

/// Einzelne lange Bilder: (Bildnummer im Abschnitt, ms). Mittel und p95 verstecken sie.
fn hitches(pace: &[f64], median: f64) -> Vec<(usize, f64)> {
    pace.iter().enumerate().filter(|(_, ms)| **ms > 3.0 * median).map(|(k, ms)| (k + 1, *ms)).collect()
}

struct Stats {
    count: usize,
    mean: f64,
    median: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

impl Stats {
    fn of(v: &[f64]) -> Stats {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v.get(((v.len() as f64 * q) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0);
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        Stats { count: v.len(), mean, median: at(0.5), p95: at(0.95), p99: at(0.99), max: at(1.0) }
    }

    fn line(&self) -> String {
        format!(
            "Mittel {:7.3} ms  Median {:7.3}  p95 {:7.3}  p99 {:7.3}  max {:7.3}",
            self.mean, self.median, self.p95, self.p99, self.max
        )
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "count": self.count, "mean": self.mean, "median": self.median,
            "p95": self.p95, "p99": self.p99, "max": self.max,
        })
    }
}

/// Messung im maximierten Fenster, mit Präsentation.
mod window {
    use super::*;

    /// So lange muss die Fenstergröße stehen, bevor gemessen wird.
    const STEADY: u32 = 30;

    /// Kennung und Bildrate des Schirms, auf dem das Fenster liegt, für `renderer::pace`.
    fn display(window: &Window) -> (Option<u32>, f64) {
        let monitor = window.current_monitor();
        let hertz = monitor.as_ref().and_then(|m| m.refresh_rate_millihertz()).map_or(60.0, |h| h as f64 / 1e3);
        #[cfg(target_os = "macos")]
        let id = monitor.map(|m| winit::platform::macos::MonitorHandleExtMacOS::native_id(&m));
        #[cfg(not(target_os = "macos"))]
        let id = None;
        (id, hertz)
    }

    pub fn run(args: &Args) -> anyhow::Result<()> {
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        let mut app = App { args, state: None, result: Ok(()) };
        event_loop.run_app(&mut app)?;
        app.result
    }

    struct App<'a> {
        args: &'a Args,
        state: Option<State>,
        result: anyhow::Result<()>,
    }

    struct State {
        window: Arc<Window>,
        screen: renderer::Screen,
        gpu: Gpu,
        renderer: Renderer,
        meter: Meter,
        steady: u32,
        missed: u32,
    }

    impl State {
        fn new(el: &ActiveEventLoop, args: &Args) -> anyhow::Result<State> {
            let window =
                Arc::new(el.create_window(Window::default_attributes().with_title("rr bench").with_maximized(true))?);
            let vsync = args.num("vsync", 0)? != 0;
            let (gpu, screen) = renderer::Screen::new(window.clone(), window.inner_size().into(), vsync)?;
            let scene = args.scene()?;
            let lens = Camera::from_scene(&scene.manifest.camera);
            let lens = crate::orbit(args, &scene)?.map_or(lens, |o| o.camera(&lens));
            let mut renderer =
                Renderer::new(&gpu, scene, args.switches()?, &args.shader_dir(), screen.format(), screen.size())?;
            renderer.first_frame(&gpu, &lens);
            let mut meter = Meter::new(args, &renderer, lens)?;
            if vsync {
                let (display, hertz) = display(&window);
                let set = &renderer.switches;
                meter.pacer = Some(Pace::new(display, hertz, set.on("dyn_scale"), set.get("dyn_min")));
            }
            Ok(State { window, screen, gpu, renderer, meter, steady: 0, missed: 0 })
        }

        /// `true`, wenn fertig.
        fn redraw(&mut self) -> bool {
            if let Some(p) = self.meter.pacer.as_mut().filter(|_| self.steady >= STEADY) {
                p.wait();
            }
            let Some((frame, view)) = self.screen.acquire(&self.gpu) else {
                self.missed += 1;
                return false;
            };
            let mut done = false;
            if self.steady < STEADY {
                self.steady += 1;
                if self.meter.wall.is_some() {
                    let lens = self.meter.lens;
                    let (_, interval) = self.meter.draw(&self.gpu, &mut self.renderer, &lens, &view);
                    self.meter.start.extend(interval);
                } else {
                    self.renderer.render(&self.gpu, &self.meter.lens, 0.0, 0.0, &view);
                }
            } else {
                done = self.meter.frame(&self.gpu, &mut self.renderer, &view);
            }
            self.screen.present(&self.gpu, frame);
            done
        }
    }

    impl ApplicationHandler for App<'_> {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.state.is_none() {
                match State::new(el, self.args) {
                    Ok(s) => self.state = Some(s),
                    Err(e) => {
                        self.result = Err(e);
                        el.exit();
                    }
                }
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            let Some(s) = self.state.as_mut() else { return };
            match event {
                WindowEvent::CloseRequested => {
                    self.result = Err(anyhow::anyhow!("Fenster vor dem Ende der Messung geschlossen"));
                    el.exit();
                }
                WindowEvent::Resized(size) => {
                    if s.steady >= STEADY {
                        self.result = Err(anyhow::anyhow!("Fenstergröße während der Messung geändert"));
                        el.exit();
                    }
                    s.screen.resize(&s.gpu, [size.width, size.height]);
                    s.renderer.resize(&s.gpu, [size.width, size.height]);
                    s.steady = 0;
                }
                WindowEvent::RedrawRequested if s.redraw() => {
                    let maximized = if s.window.is_maximized() { "maximiert" } else { "NICHT maximiert" };
                    let missed =
                        if s.missed > 0 { format!(", {} Bilder ohne Fläche", s.missed) } else { String::new() };
                    // macOS gibt einem Fenster auch ohne VSync nur so viele Bilder ab, wie der
                    // Schirm zeigt: der Takt hat dann diese Untergrenze, die GPU-Zeit nicht.
                    let hertz = s.window.current_monitor().and_then(|m| m.refresh_rate_millihertz());
                    let screen = hertz.map_or(String::new(), |h| format!(", Schirm {} Hz", h / 1000));
                    let mode = format!("Fenster {maximized}, {}{screen}{missed}", s.screen.describe());
                    self.result = s.meter.report(&s.gpu, &s.renderer, &mode, self.args.opt("json"));
                    el.exit();
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, _: &ActiveEventLoop) {
            if let Some(s) = &self.state {
                s.window.request_redraw();
            }
        }
    }
}
