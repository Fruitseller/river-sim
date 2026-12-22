//! Übernahme eines neuen Weltstands (M1): Der Feld-Worker baut aus der Szene im
//! Hintergrund einen kompletten neuen Renderer, der Hauptthread tauscht ihn nur ein.
//! Das erste Bild danach rechnet Synthese, Relief und den Einlauf des Wassers auf der
//! GPU; dieser Ruck wird hier gemessen.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use renderer::orbit::Ground;
use renderer::{Gpu, Renderer, Switches};

use crate::journal::{describe, ms, quantile};
use crate::source::Stamp;

/// Einlauf des Wassers (s). Die Vorgabe des Renderers (8 s) kostet die GPU rund 1,8 s
/// in einem Bild, und das bei jeder Übernahme; hier läuft die Strömung sichtbar an.
const WARMUP: f32 = 0.0;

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
        since: Instant,
    },
    /// Abgelöster Renderer: seine Texturen freigeben kostet auch Zeit.
    Drop(#[allow(dead_code, reason = "nur zum Freigeben")] Box<Renderer>),
}

pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<anyhow::Result<Built>>,
}

impl Worker {
    pub fn start(gpu: Arc<Gpu>, switches: Switches, shaders: PathBuf, format: wgpu::TextureFormat) -> Worker {
        let (jobs, todo) = channel();
        let (out, done) = channel();
        std::thread::Builder::new()
            .name("felder".into())
            .spawn(move || {
                // Vor der ersten Welt steht noch ein Ladebild: deren Felder rechnet er samt GPU
                // fertig. Später liefe das nur in die Bilder des alten Stands hinein.
                let mut first = true;
                for job in todo {
                    let Job::Build { stamp, scene, size, since } = job else { continue };
                    let started = Instant::now();
                    let mut switches = switches.clone();
                    let _ = switches.set("water_sim_warmup", WARMUP);
                    let built = Ground::new(&scene).and_then(|ground| {
                        let camera = renderer::Camera::from_scene(&scene.manifest.camera);
                        let mut renderer = Renderer::new(&gpu, *scene, switches, &shaders, format, size)?;
                        if std::mem::take(&mut first) {
                            renderer.first_frame(&gpu, &camera);
                        }
                        Ok(Built { stamp, renderer, ground, since, worker: started.elapsed() })
                    });
                    if out.send(built).is_err() {
                        return;
                    }
                }
            })
            .expect("Feld-Faden");
        Worker { jobs, done }
    }

    pub fn build(&self, stamp: Stamp, scene: scene::Scene, size: [u32; 2]) {
        let job = Job::Build { stamp, scene: Box::new(scene), size, since: Instant::now() };
        self.jobs.send(job).expect("Feld-Faden läuft");
    }

    pub fn retire(&self, old: Renderer) {
        let _ = self.jobs.send(Job::Drop(Box::new(old)));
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
    /// Bildabstände außerhalb der Übernahmen: ohne und mit rechnendem Worker.
    calm: [Vec<f64>; 2],
    /// Fertige Zeilen, der Aufrufer schreibt sie weg.
    pub lines: Vec<String>,
}

impl Log {
    /// Vor dem ersten Bild des neuen Stands; `swap` = Dauer des Tauschs.
    pub fn installed(&mut self, b: &Built, swap: Duration) {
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
        self.watch = Some(Watch { line, first: Instant::now(), record: 0.0, gpu, gpu_ms: None, frames: 0, gap: 0.0 });
    }

    /// Nach dem Einreichen jedes Bilds, `started` = Beginn seiner Aufzeichnung.
    pub fn submitted(&mut self, gpu: &Gpu, started: Instant) {
        let Some(w) = self.watch.as_mut().filter(|w| w.frames == 0) else { return };
        w.first = started;
        w.record = ms(started.elapsed());
        let (done, at) = channel();
        w.gpu = at;
        gpu.queue.on_submitted_work_done(move || {
            let _ = done.send(Instant::now());
        });
    }

    /// Abstand zum vorigen Bild; `busy` = der Worker rechnet.
    pub fn frame(&mut self, gap: Duration, busy: bool) {
        let Some(w) = &mut self.watch else {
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
        self.first_gpu.extend(w.gpu_ms);
        self.gap.push(w.gap);
    }

    /// Median und Maximum über die Sitzung.
    pub fn summary(&mut self) {
        self.close();
        self.lines.push(format!("Übernahmen: {}", self.worker.len()));
        let rows = [
            ("Worker je Stand", &mut self.worker),
            ("erstes Bild auf der GPU", &mut self.first_gpu),
            ("längster Bildabstand je Übernahme (Ruck)", &mut self.gap),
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
