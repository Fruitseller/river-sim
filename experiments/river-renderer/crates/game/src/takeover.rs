//! Übernahme eines neuen Weltstands (M1): Der Feld-Worker baut aus der Szene im
//! Hintergrund einen kompletten neuen Renderer, der Hauptthread tauscht ihn nur ein.
//! Das erste Bild danach rechnet Synthese, Relief und den Einlauf des Wassers auf der
//! GPU; dieser Ruck wird hier gemessen.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use renderer::orbit::Ground;
use renderer::{Carry, Gpu, Renderer, Switches};

use sim::Stamp;

use crate::journal::{describe, ms, quantile};

/// So viele Bilder nach dem Tausch zählen zum Ruck.
const WATCHED: u32 = 12;

pub struct Built {
    pub stamp: Stamp,
    pub renderer: Renderer,
    /// Gezeigte Fläche des Stands, für Zeiger und Kamera.
    pub ground: Ground,
    /// Wann das volle Paket zum Worker ging und wie lange er rechnete.
    since: Instant,
    worker: Duration,
}

enum Job {
    Build {
        stamp: Stamp,
        scene: Box<scene::Scene>,
        size: [u32; 2],
        /// GPU-Zustand des gezeigten Stands, wenn es dieselbe Welt ist.
        carry: Option<Box<Carry>>,
        since: Instant,
    },
    /// Abgelöster Renderer: seine Texturen freigeben kostet auch Zeit.
    Drop(#[allow(dead_code, reason = "nur zum Freigeben")] Box<Renderer>),
}

/// Meldung der letzten Panik, mit Ort.
static LAST_PANIC: Mutex<String> = Mutex::new(String::new());

pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<anyhow::Result<Built>>,
    freed: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Worker {
    pub fn start(gpu: Arc<Gpu>, switches: Switches, shaders: PathBuf, format: wgpu::TextureFormat) -> Worker {
        let (jobs, todo) = channel();
        let (out, done) = channel();
        let freed = Arc::new(AtomicBool::new(false));
        let mark = freed.clone();
        // Aus dem Bundle gestartet liest niemand stderr: Die Meldung samt Ort muss ins Protokoll.
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            *LAST_PANIC.lock().unwrap() = info.to_string().replace('\n', " ");
            print(info);
        }));
        let thread = std::thread::Builder::new()
            .name("felder".into())
            .spawn(move || {
                // Vor der ersten Welt steht noch ein Ladebild: deren Felder rechnet er samt GPU
                // fertig. Später liefe das nur in die Bilder des alten Stands hinein.
                let mut first = true;
                // Das Bild zeichnet weiter, während hier gerechnet wird.
                scene::reserve_cores(3);
                scene::step_back();
                let pool = renderer::pool::Pool::default();
                // Was an Flüssen von Stand zu Stand wächst und vergeht; mit jeder neuen Welt leer.
                let mut memory = scene::Memory::default();
                let mut world = None;
                for job in todo {
                    let Job::Build { stamp, scene, size, carry, since } = job else {
                        drop(job);
                        renderer::memory::release_free_pages();
                        mark.store(true, Ordering::Relaxed);
                        continue;
                    };
                    if world.replace(stamp.world) != Some(stamp.world) {
                        pool.forget();
                        memory = Default::default();
                    }
                    let started = Instant::now();
                    let build = || {
                        Ground::new(&scene).and_then(|ground| {
                            let camera = renderer::Camera::from_scene(&scene.manifest.camera);
                            let (switches, carry) = (switches.clone(), carry.map(|c| *c));
                            let memory = &mut memory;
                            let mut renderer = pool.scope(|| {
                                Renderer::following(&gpu, *scene, switches, &shaders, format, size, carry, memory)
                            })?;
                            if std::mem::take(&mut first) {
                                renderer.first_frame(&gpu, &camera);
                            }
                            Ok(Built { stamp, renderer, ground, since, worker: started.elapsed() })
                        })
                    };
                    // Scheitert EIN Stand an seiner Welt, geht das Spiel mit dem nächsten weiter.
                    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)).unwrap_or_else(|_| {
                        let (Stamp { world, state, year }, what) = (stamp, LAST_PANIC.lock().unwrap());
                        Err(anyhow::anyhow!("Weltstand {world}.{state} (Jahr {year:.0}) ausgefallen: {what}"))
                    });
                    if built.is_err() {
                        // Was halb gerechnet ist, erbt niemand.
                        memory = Default::default();
                        pool.forget();
                    }
                    renderer::memory::release_free_pages();
                    if out.send(built).is_err() {
                        return;
                    }
                }
            })
            .expect("Feld-Faden");
        Worker { jobs, done, freed, thread }
    }

    pub fn build(&self, stamp: Stamp, scene: scene::Scene, size: [u32; 2], carry: Option<Carry>) {
        let job = Job::Build { stamp, scene: Box::new(scene), size, carry: carry.map(Box::new), since: Instant::now() };
        self.jobs.send(job).expect("Feld-Faden läuft");
    }

    pub fn retire(&self, old: Renderer) {
        let _ = self.jobs.send(Job::Drop(Box::new(old)));
    }

    /// Hat er seit der letzten Frage einen abgelösten Renderer freigegeben?
    pub fn freed(&self) -> bool {
        self.freed.swap(false, Ordering::Relaxed)
    }

    /// Läuft der Faden noch?
    pub fn alive(&self) -> bool {
        !self.thread.is_finished()
    }

    pub fn try_recv(&self) -> Option<anyhow::Result<Built>> {
        match self.done.try_recv() {
            Ok(built) => Some(built),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("Feld-Faden abgestürzt"))),
        }
    }
}

/// Eine laufende Beobachtung nach dem Tausch.
struct Watch {
    line: String,
    first: Instant,
    /// Aufzeichnen und Einreichen des ersten Bilds (ms).
    record: f64,
    /// Meldet, wann die GPU mit dem ersten Bild fertig war.
    gpu: Receiver<Instant>,
    gpu_ms: Option<f64>,
    /// Beginn und Ende des Strichs, der mit diesem Stand sichtbar wird.
    stroke: Option<(Instant, Instant)>,
    /// Ist das erste Bild eingereicht? Der Tausch kann schon zwischen zwei Bildern geschehen.
    sent: bool,
    frames: u32,
    gap: f64,
}

/// Protokoll aller Übernahmen und der Bildabstände dazwischen.
#[derive(Default)]
pub struct Log {
    watch: Option<Watch>,
    worker: Vec<f64>,
    first_gpu: Vec<f64>,
    gap: Vec<f64>,
    /// Loslassen bis sichtbar.
    stroke: Vec<f64>,
    /// Bildabstände außerhalb der Übernahmen: ohne und mit rechnendem Worker.
    calm: [Vec<f64>; 2],
    /// Beginn eines Strichs, dessen erste Höhe das nächste Bild zeigt.
    pub touched: Option<Instant>,
    touch: Option<(Instant, Receiver<Instant>)>,
    /// Drücken bis zur ersten sichtbaren Änderung.
    first_seen: Vec<f64>,
    /// Fertige Zeilen, der Aufrufer schreibt sie weg.
    pub lines: Vec<String>,
}

impl Log {
    /// Vor dem ersten Bild des neuen Stands; `swap` = Dauer des Tauschs, `stroke` = Strich,
    /// den er zeigt.
    pub fn installed(&mut self, b: &Built, swap: Duration, stroke: Option<(Instant, Instant)>) {
        self.close();
        let (stages, uploads) = b.renderer.build_times();
        let stages: Vec<_> = stages.iter().map(|(name, t)| format!("{name} {t:.0}")).collect();
        let worker = ms(b.worker);
        self.worker.push(worker);
        let line = format!(
            "Übernahme Stand {}.{} (Jahr {:.0}): Worker {worker:.0} ms ({}; darin Uploads {uploads:.0}), {:.0} ms seit dem Paket, Tausch {:.1} ms",
            b.stamp.world,
            b.stamp.state,
            b.stamp.year,
            stages.join(", "),
            ms(b.since.elapsed()),
            ms(swap),
        );
        let (_, gpu) = channel();
        self.watch = Some(Watch {
            line,
            first: Instant::now(),
            record: 0.0,
            gpu,
            gpu_ms: None,
            stroke,
            sent: false,
            frames: 0,
            gap: 0.0,
        });
    }

    /// Nach dem Einreichen jedes Bilds, `started` = Beginn seiner Aufzeichnung.
    pub fn submitted(&mut self, gpu: &Gpu, started: Instant) {
        if let Some(begun) = self.touched.take() {
            self.touch = Some((begun, finished(gpu)));
        }
        let Some(w) = self.watch.as_mut().filter(|w| !w.sent) else { return };
        w.sent = true;
        w.first = started;
        w.record = ms(started.elapsed());
        w.gpu = finished(gpu);
    }

    /// Abstand zum vorigen Bild; `busy` = der Worker rechnet.
    pub fn frame(&mut self, gap: Duration, busy: bool) {
        if let Some((begun, at)) = &self.touch
            && let Ok(done) = at.try_recv()
        {
            let seen = ms(done - *begun);
            self.lines.push(format!("Strich: erste sichtbare Änderung {seen:.0} ms nach dem Drücken"));
            self.first_seen.push(seen);
            self.touch = None;
        }
        let Some(w) = self.watch.as_mut().filter(|w| w.sent) else {
            let calm = &mut self.calm[busy as usize];
            // Genug für Perzentile, begrenzt für lange Sitzungen.
            if calm.len() < 100_000 {
                calm.push(ms(gap));
            }
            return;
        };
        w.gap = w.gap.max(ms(gap));
        w.frames += 1;
        w.gpu_ms = w.gpu_ms.or_else(|| w.gpu.try_recv().ok().map(|t| ms(t - w.first)));
        if w.frames > WATCHED && w.gpu_ms.is_some() {
            self.close();
        }
    }

    fn close(&mut self) {
        let Some(w) = self.watch.take() else { return };
        let gpu = w.gpu_ms.map_or("unbekannt".into(), |t| format!("{t:.0} ms"));
        self.lines.push(format!(
            "{} | erstes Bild: Aufzeichnen {:.0} ms, GPU fertig nach {gpu}, längster Bildabstand {:.0} ms",
            w.line, w.record, w.gap
        ));
        if let (Some((begun, ended)), Some(gpu)) = (w.stroke, w.gpu_ms) {
            let seen = |from: Instant| ms(w.first - from) + gpu;
            self.lines.push(format!(
                "Strich, volles Detail: {:.0} ms nach dem Drücken, {:.0} ms nach dem Loslassen",
                seen(begun),
                seen(ended)
            ));
            self.stroke.push(seen(ended));
        }
        self.first_gpu.extend(w.gpu_ms);
        self.gap.push(w.gap);
    }

    pub fn takeovers(&self) -> usize {
        self.worker.len().saturating_sub(1)
    }

    /// Median und Maximum über die Sitzung.
    pub fn summary(&mut self) {
        self.close();
        self.lines.push(format!("Übernahmen: {}", self.worker.len()));
        // Die erste Übernahme geschieht im Ladebild, nicht im laufenden Spiel.
        let start = (!self.gap.is_empty()).then(|| self.gap.remove(0));
        if let Some(t) = start {
            self.lines.push(format!("  Bildpause beim Start: {t:.0} ms"));
        }
        let rows = [
            ("Worker je Stand", &mut self.worker),
            ("erstes Bild auf der GPU", &mut self.first_gpu),
            ("längste Bildpause je Übernahme im Spiel", &mut self.gap),
            ("Drücken des Pinsels bis zur ersten sichtbaren Änderung", &mut self.first_seen),
            ("Loslassen des Pinsels bis zum vollen Detail", &mut self.stroke),
        ];
        for (name, v) in rows {
            if !v.is_empty() {
                let line = format!("  {name}: Median {:.0} ms, Maximum {:.0} ms", quantile(v, 0.5), quantile(v, 1.0));
                self.lines.push(line);
            }
        }
        let [calm, busy] = &mut self.calm;
        for (name, v) in [("Worker ruht", calm), ("Worker rechnet", busy)] {
            if !v.is_empty() {
                self.lines.push(format!("  Bilder dazwischen, {name}: {}", describe(v)));
            }
        }
    }
}

/// Meldet, wann die GPU mit allem bisher Eingereichten fertig ist.
fn finished(gpu: &Gpu) -> Receiver<Instant> {
    let (done, at) = channel();
    gpu.queue.on_submitted_work_done(move || {
        let _ = done.send(Instant::now());
    });
    at
}
