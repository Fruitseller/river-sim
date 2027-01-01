//! Übernahme eines neuen Weltstands: Der Feld-Worker baut aus der Szene im
//! Hintergrund einen neuen Renderer, der Hauptthread tauscht ihn nur ein. Shader und
//! Pipelines liegen am GPU-Gerät bereit (`renderer::programs`).
//! Seine Höhe rechnet der Bau selbst auf der GPU, je Bild eine Scheibe, die der Hauptthread ihm zuteilt
//! (`Worker::grant`): Ihre Zwischenstufen sind frei, bevor der Rest des Renderers entsteht. Die übrigen Felder
//! rechnet danach der Hauptthread in Scheiben (`Renderer::advance`). Ohne Vorgänger derselben Welt tut der Worker
//! beides, ohne zu fragen (`Renderer::fields_aside`). Was das erste Bild danach trotzdem länger braucht, wird hier
//! gemessen.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use renderer::gpu::OutOfMemory;
use renderer::orbit::Ground;
use renderer::{Camera, Carry, Gpu, Renderer, Switches};

use sim::Stamp;

use crate::journal::{describe, last_words, ms, quantile};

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
    /// `GpuTimer::rates` seiner eigenen Scheiben.
    pub rates: String,
}

enum Job {
    Build {
        stamp: Stamp,
        scene: Box<scene::Scene>,
        size: [u32; 2],
        switches: Switches,
        /// GPU-Zustand des gezeigten Stands, wenn es dieselbe Welt ist.
        carry: Option<Box<Carry>>,
        /// Steht noch das Ladebild?
        first: bool,
        since: Instant,
    },
    /// Abgelöster Renderer: seine Texturen freigeben kostet auch Zeit.
    Drop(#[allow(dead_code, reason = "nur zum Freigeben")] Box<Renderer>),
}

/// Antwort des Hauptfadens auf einen Nachfolger, der weiterrechnen will.
enum Turn {
    /// Eine Scheibe mit so viel GPU-Zeit (ms).
    Slice(f32),
    Abandon,
}

/// Der Hauptfaden brauchte diesen Stand nicht mehr.
#[derive(Debug)]
pub struct Abandoned;

impl std::fmt::Display for Abandoned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bau abgebrochen")
    }
}

impl std::error::Error for Abandoned {}

/// Name des Fadens, der die Weltstände baut.
const THREAD: &str = "felder";

/// Meldung der Panik, an der der laufende Weltstand scheitert, mit Ort.
static CAUSE: Mutex<String> = Mutex::new(String::new());

/// Schreibt ab jetzt jede Panik samt Ort ins Protokoll und merkt sich in `CAUSE`, woran der Feld-Faden
/// scheitert. Der Haken gilt für den ganzen Prozess, deshalb hängt er nur einmal, egal wie viele Worker
/// starten.
pub fn watch_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Die Helfer des Feld-Fadens tragen keinen Namen. Scheitert einer, meldet der Feld-Faden
            // danach nur noch, dass er ihn verlor: Die erste Meldung nennt die Ursache.
            let thread = std::thread::current();
            if thread.name().is_none_or(|name| name == THREAD) {
                let mut cause = CAUSE.lock().unwrap();
                if cause.is_empty() {
                    *cause = info.to_string().replace('\n', " ");
                }
            }
            last_words(&format!("PANIK im Faden {}: {info}", thread.name().unwrap_or("ohne Namen")));
            print(info);
        }));
    });
}

/// Scheitert EIN Stand an seiner Welt, geht das Spiel mit dem nächsten weiter.
fn guarded<T>(stamp: Stamp, build: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    CAUSE.lock().unwrap().clear();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)).unwrap_or_else(|_| {
        let (Stamp { world, state, year }, what) = (stamp, CAUSE.lock().unwrap());
        Err(anyhow::anyhow!("Weltstand {world}.{state} (Jahr {year:.0}) ausgefallen: {what}"))
    })
}

pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<anyhow::Result<Built>>,
    freed: Arc<AtomicBool>,
    /// Der Stand, dessen Bau auf die nächste Scheibe wartet, und wohin die Antwort geht.
    asking: Arc<Mutex<Option<Stamp>>>,
    turns: Sender<Turn>,
    /// Schalter der nächsten Bauten.
    pub switches: Switches,
    /// Kamera des letzten Bilds, der Hauptfaden führt sie nach.
    pub view: Arc<Mutex<Option<Camera>>>,
    thread: std::thread::JoinHandle<()>,
    /// Er endete, und [`Worker::try_recv`] hat es gemeldet.
    lost: Cell<bool>,
}

impl Worker {
    pub fn start(gpu: Arc<Gpu>, switches: Switches, shaders: PathBuf, format: wgpu::TextureFormat) -> Worker {
        let (jobs, todo) = channel();
        let (out, done) = channel();
        let freed = Arc::new(AtomicBool::new(false));
        let mark = freed.clone();
        let asking = Arc::<Mutex<Option<Stamp>>>::default();
        let ask = asking.clone();
        let (turns, turn) = channel();
        let view = Arc::<Mutex<Option<Camera>>>::default();
        let seen = view.clone();
        let ours = switches;
        watch_panics();
        let thread = std::thread::Builder::new()
            .name(THREAD.into())
            .spawn(move || {
                // Das Bild zeichnet weiter, während hier gerechnet wird.
                scene::reserve_cores(3);
                // Nicht unter Windows: Dieser Faden lädt auch hoch und hält dabei Sperren von wgpu, auf die das Bild wartet.
                // Belegt die Simulation alle Kerne, käme er nicht dazu, sie freizugeben.
                #[cfg(not(windows))]
                scene::step_back();
                let pool = renderer::pool::Pool::default();
                let timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue);
                // Was an Flüssen von Stand zu Stand wächst und vergeht; mit jeder neuen Welt leer.
                let mut memory = scene::Memory::default();
                let mut world = None;
                for job in todo {
                    let Job::Build { stamp, scene, size, switches, carry, first, since } = job else {
                        gpu.release(job);
                        renderer::memory::release_free_pages();
                        mark.store(true, Ordering::Relaxed);
                        continue;
                    };
                    if world.replace(stamp.world) != Some(stamp.world) {
                        pool.forget_world();
                        memory = Default::default();
                    }
                    let started = Instant::now();
                    let build = || {
                        Ground::new(&scene).and_then(|ground| {
                            let start = Camera::from_scene(&scene.manifest.camera);
                            let carry = carry.map(|c| *c);
                            let heir = carry.is_some();
                            let memory = &mut memory;
                            let next = || {
                                if !heir {
                                    return Ok(None);
                                }
                                *ask.lock().unwrap() = Some(stamp);
                                match turn.recv() {
                                    Ok(Turn::Slice(ms)) => Ok(Some(ms)),
                                    Ok(Turn::Abandon) => Err(Abandoned.into()),
                                    // Niemand zeichnet mehr Bilder.
                                    Err(_) => Ok(None),
                                }
                            };
                            let mut renderer = pool.scope(|| {
                                let (scene, shaders) = (*scene, &shaders);
                                gpu.validated(|| {
                                    Renderer::in_turns(
                                        &gpu,
                                        scene,
                                        switches,
                                        shaders,
                                        format,
                                        size,
                                        carry,
                                        memory,
                                        &next,
                                        timer.as_ref(),
                                    )
                                })
                            })?;
                            // Einen Nachfolger rechnet der Hauptfaden in Scheiben neben seinen Bildern fertig. Eine
                            // andere Welt tauscht er sofort ein, ihre Felder müssen dann stehen.
                            gpu.validated(|| {
                                if first {
                                    renderer.first_frame(&gpu, &start);
                                } else if !heir {
                                    renderer.fields_aside(&gpu, || seen.lock().unwrap().unwrap_or(start));
                                }
                                Ok(())
                            })?;
                            let rates = timer.as_ref().map(|t| t.rates()).unwrap_or_default();
                            Ok(Built { stamp, renderer, ground, since, worker: started.elapsed(), rates })
                        })
                    };
                    let built = guarded(stamp, build);
                    // Diese beiden ließen das Gedächtnis und den Vorrat heil. Ohne den Vorrat rechnete der nächste Stand
                    // sein Licht neu, mit noch mehr Speicher.
                    let harmless = |e: &anyhow::Error| e.is::<Abandoned>() || e.is::<OutOfMemory>();
                    if built.as_ref().is_err_and(|e| !harmless(e)) {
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
        Worker { jobs, done, freed, asking, turns, switches: ours, view, thread, lost: Cell::new(false) }
    }

    /// `first`: Noch steht das Ladebild, keine Welt.
    pub fn build(&self, stamp: Stamp, scene: scene::Scene, size: [u32; 2], carry: Option<Carry>, first: bool) {
        let (scene, carry, switches) = (Box::new(scene), carry.map(Box::new), self.switches.clone());
        let job = Job::Build { stamp, scene, size, switches, carry, first, since: Instant::now() };
        // Läuft der Faden nicht mehr, sagt es [`Worker::try_recv`].
        let _ = self.jobs.send(job);
    }

    pub fn retire(&self, old: Renderer) {
        let _ = self.jobs.send(Job::Drop(Box::new(old)));
    }

    /// Der Stand, dessen Bau auf seine nächste Scheibe wartet.
    pub fn asking(&self) -> Option<Stamp> {
        *self.asking.lock().unwrap()
    }

    /// Lässt ihn eine Scheibe von höchstens rund `ms` auf der GPU rechnen.
    pub fn grant(&self, ms: f32) {
        self.answer(Turn::Slice(ms));
    }

    /// Bricht seinen Bau ab; er meldet sich mit [`Abandoned`].
    pub fn abandon(&self) {
        self.answer(Turn::Abandon);
    }

    /// Je Frage eine Antwort: Sonst gälte die überzählige dem nächsten Stand.
    fn answer(&self, turn: Turn) {
        if self.asking.lock().unwrap().take().is_some() {
            let _ = self.turns.send(turn);
        }
    }

    /// Hat er seit der letzten Frage einen abgelösten Renderer freigegeben?
    pub fn freed(&self) -> bool {
        self.freed.swap(false, Ordering::Relaxed)
    }

    /// Baut er noch etwas? Wer abstürzt, verliert seinen Ausgang etwas früher, als der Faden endet.
    pub fn alive(&self) -> bool {
        !self.lost.get() && !self.thread.is_finished()
    }

    pub fn try_recv(&self) -> Option<anyhow::Result<Built>> {
        match self.done.try_recv() {
            Ok(built) => Some(built),
            // Einmal reicht: Das Spiel fragt in jedem Bild.
            Err(TryRecvError::Disconnected) if !self.lost.replace(true) => {
                Some(Err(anyhow::anyhow!("Feld-Faden abgestürzt")))
            }
            Err(_) => None,
        }
    }
}

#[cfg(test)]
impl Worker {
    /// Einer, dessen Faden schon abstürzte.
    pub fn crashed(switches: Switches) -> Worker {
        let (thread, freed) = (std::thread::spawn(|| {}), Arc::default());
        let (jobs, done, turns) = (channel().0, channel().1, channel().0);
        let (asking, view, lost) = Default::default();
        Worker { jobs, done, freed, asking, turns, switches, view, thread, lost }
    }
}

/// Ein Test gibt die GPU erst frei, wenn der Worker nicht mehr auf ihr rechnet. Das Spiel wartet beim
/// Schließen nicht auf ihn.
#[cfg(test)]
impl Drop for Worker {
    fn drop(&mut self) {
        // Ohne Auftraggeber und Abnehmer endet er nach dem Stand, an dem er gerade baut.
        (self.jobs, self.done, self.turns) = (channel().0, channel().1, channel().0);
        let end = Instant::now() + std::time::Duration::from_secs(60);
        while !self.thread.is_finished() {
            if Instant::now() > end {
                // Hängt er im Treiber, soll der Lauf rot werden und nicht mit ihm stehen.
                assert!(std::thread::panicking(), "Feld-Faden endet nicht");
                return eprintln!("Feld-Faden endet nicht");
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Adresse des Hakens, der gerade hängt.
    fn hook() -> *const () {
        let hook = std::panic::take_hook();
        let at = (&raw const *hook).cast();
        std::panic::set_hook(hook);
        at
    }

    fn die(what: &str) {
        panic!("{what}");
    }

    /// Ein Faden, der nichts mit den Weltständen zu tun hat, stürzt ab.
    fn stranger_dies() {
        let stranger = std::thread::Builder::new().name("fremd".into()).spawn(|| die("fremde Panik"));
        assert!(stranger.unwrap().join().is_err());
    }

    /// Ein Test für beides: Haken und `CAUSE` gelten für den ganzen Prozess.
    #[test]
    fn only_the_field_thread_names_the_cause_and_the_hook_hangs_once() {
        watch_panics();
        let first = hook();
        watch_panics();
        assert_eq!(first, hook(), "jeder Worker hängt einen Haken über den vorigen");

        // Jeder Absturz steht im Protokoll, auch der des Sim-Threads und des Hauptthreads.
        let log = std::env::temp_dir().join(format!("riversim-panik-{}.log", std::process::id()));
        crate::journal::log_to(Some(log.clone()));
        stranger_dies();
        crate::journal::log_to(None);
        let noted = std::fs::read_to_string(&log).unwrap_or_default();
        let line = noted.lines().find(|l| l.contains("PANIK im Faden fremd: ")).expect("kein Wort im Protokoll");
        assert!(line.contains("takeover.rs") && line.contains("fremde Panik"), "{line}");
        let _ = std::fs::remove_file(log);

        const STAMP: Stamp = Stamp { world: 1, state: 2, year: 30.0 };
        let fine = guarded(STAMP, || {
            stranger_dies();
            Ok(())
        });
        fine.expect("ein fremder Faden scheiterte, nicht der Stand");
        assert_eq!(*CAUSE.lock().unwrap(), "");
        // Scheitert ein Helfer, steht seine Meldung da, nicht die des Fremden und nicht nur, dass er fehlt.
        let build = || {
            guarded(STAMP, || {
                stranger_dies();
                std::thread::scope(|s| s.spawn(|| die("Lauf ohne Punkte")).join().expect("Helfer"));
                Ok(())
            })
        };
        let built = std::thread::Builder::new().name(THREAD.into()).spawn(build).unwrap().join().unwrap();
        let text = built.unwrap_err().to_string();
        assert!(text.starts_with("Weltstand 1.2 (Jahr 30) ausgefallen: "), "{text}");
        assert!(text.contains("takeover.rs") && text.contains("Lauf ohne Punkte"), "{text}");
    }

    /// Wie ein Bild: ein Auftrag, der fertig werden muss, und die Sperre, die auch `Queue::present` braucht.
    fn picture(gpu: &Gpu) -> Duration {
        use renderer::memory::Tracked;
        let since = Instant::now();
        let buffer = gpu.device.buffer("bild", 64, wgpu::BufferUsages::COPY_DST);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&buffer, 0, None);
        let submission = gpu.queue.submit([encoder.finish()]);
        buffer.destroy();
        // Nicht mit `wait_aside`, das wird hier geprüft.
        let wait = wgpu::PollType::Wait { submission_index: submission, timeout: None };
        gpu.device.poll(wait).unwrap();
        since.elapsed()
    }

    /// Rechnet der Worker eine Welt ohne Vorgänger, laufen die Bilder weiter: beim Start das Ladebild, vor einer neuen
    /// Insel die alte. Das erste Bild danach rechnet Höhe, Relief und Bewuchs nicht mehr, auch wo die Kamera erst nach
    /// der Bestellung hinkam. Einen Nachfolger rechnet er nicht, das tut der Hauptfaden neben seinen Bildern.
    ///
    /// Braucht die GPU allein. Gemessen wartete das Ladebild höchstens 44 ms, mit den Feldern am Stück 405 ms. Die
    /// Schranke von 70 ms gilt für diese Maschine, einen M4 Max.
    #[test]
    fn a_world_without_a_predecessor_stops_no_picture() {
        let Some(_turn) = crate::gpu_turn() else { return };
        const SIZE: [u32; 2] = [640, 360];
        let dir = std::env::temp_dir().join(format!("riversim-ohne-vorgaenger-{}", std::process::id()));
        scene::synth::write(&dir, 64).unwrap();
        let load = || scene::Scene::load(&dir).unwrap();
        let (gpu, format) = (Arc::new(Gpu::headless().unwrap()), renderer::Offscreen::FORMAT);
        // Mit den Größen des Spiels: Am Stück sind die Felder rund 0,4 s auf der GPU (M4 Max).
        let worker = Worker::start(gpu.clone(), renderer::default_switches(), renderer::resources::shaders(), format);
        let off = renderer::Offscreen::new(&gpu.device, SIZE);
        let finished = |what: &str| {
            let mut longest = Duration::ZERO;
            let built = loop {
                longest = longest.max(picture(&gpu));
                worker.grant(4.0);
                if let Some(built) = worker.try_recv() {
                    break built.unwrap().renderer;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            println!("{what}: längstes Bild {longest:.1?}");
            assert!(longest < Duration::from_millis(70), "{what}: ein Bild stand {longest:.0?}");
            built
        };
        // Nah genug, dass Relief-Fenster um die Kamera liegen, und so weit auseinander, dass keines beiden dient.
        let near = |x: f32| {
            let target = glam::Vec3::new(x, 0.0, 0.0);
            renderer::orbit::Orbit { target, dist: 12.0, yaw: 0.7, pitch: 0.85 }.camera(&crate::camera::LENS)
        };
        let start = Camera::from_scene(&load().manifest.camera);
        let stamp = |world, state| Stamp { world, state, year: 0.0 };
        let mut shown = None;
        for (world, camera) in [(1, start), (2, near(30.0))] {
            *worker.view.lock().unwrap() = (world > 1).then_some(near(-30.0));
            worker.build(stamp(world, 1), load(), SIZE, None, world == 1);
            *worker.view.lock().unwrap() = (world > 1).then_some(camera);
            let mut next = finished(&format!("Welt {world}"));
            next.render(&gpu, &camera, 0.0, 0.0, &off.view);
            let events = next.trace.take().1;
            let again = |e: &String| ["Höhe", "Relief", "Pflanzen"].iter().any(|what| e.contains(what));
            assert!(!events.iter().any(again), "Welt {world}: {events:?}");
            shown = Some((next, camera));
        }
        let (old, camera) = shown.unwrap();
        worker.build(stamp(2, 2), load(), SIZE, Some(old.carry()), false);
        let mut heir = finished("Nachfolger");
        assert!(!heir.advance(&gpu, &camera, 1.0), "der Worker rechnet auch den Nachfolger");
        // Ein überholter Nachfolger bricht ab, der nächste entsteht trotzdem.
        worker.build(stamp(2, 3), load(), SIZE, Some(heir.carry()), false);
        while worker.asking().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        worker.abandon();
        let ended = loop {
            match worker.try_recv() {
                Some(ended) => break ended,
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        assert!(ended.is_err_and(|e| e.is::<Abandoned>()), "baut den überholten Stand fertig");
        worker.build(stamp(2, 4), load(), SIZE, Some(heir.carry()), false);
        finished("nach dem Abbruch");
        let _ = std::fs::remove_dir_all(dir);
        renderer::gpu::check_errors().unwrap();
    }
}
