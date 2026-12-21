//! `rr bench` und `rr shot --timings`: rendert die Export-Kamera offscreen
//! fortlaufend (kein VSync, kein Fenster) und meldet GPU-Zeit je Stufe und
//! Pass (Timestamp-Queries an den Pass-Grenzen) samt interner Auflösung. Ohne
//! Timestamp-Fähigkeit nur die CPU-Bildzeit, so benannt. Zählweise je Pass: s.
//! `renderer::timer::GpuTimer::read`.
//!
//! Läuft nebenher ein Godot, trägt jede Zahl den Zusatz „unter Fremdlast".

use std::time::{Duration, Instant};

use renderer::{Camera, Gpu, Offscreen, Renderer};

use crate::Args;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let (gpu, mut renderer, offscreen, camera) = crate::offscreen_renderer(args)?;
    measure(&gpu, &mut renderer, &offscreen, &camera, args.num("warmup", 30)?, args.num("seconds", 10.0)?)
}

/// Fremde GPU-Last durch ein laufendes Godot (`pgrep -fl -i godot`).
fn foreign_load() -> bool {
    std::process::Command::new("pgrep").args(["-fl", "-i", "godot"]).output().is_ok_and(|o| !o.stdout.is_empty())
}

/// Millisekunden je Name, in Aufzeichnungsreihenfolge.
type Series = Vec<(&'static str, Vec<f64>)>;

fn push(series: &mut Series, name: &'static str, ms: f64) {
    match series.iter_mut().find(|(n, _)| *n == name) {
        Some((_, v)) => v.push(ms),
        None => series.push((name, vec![ms])),
    }
}

pub fn measure(
    gpu: &Gpu,
    renderer: &mut Renderer,
    offscreen: &Offscreen,
    camera: &Camera,
    warmup: u32,
    seconds: f64,
) -> anyhow::Result<()> {
    let mut busy = foreign_load();
    renderer.timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue);
    renderer.mark_fields_dirty();
    let size = renderer.size();

    let mut cpu = Vec::new();
    let mut fields = Series::new();
    let mut passes = Series::new();
    let start = Instant::now();
    let mut frame = 0u32;
    while start.elapsed() < Duration::from_secs_f64(seconds) || frame < warmup + 10 {
        let t0 = Instant::now();
        renderer.render(gpu, camera, frame as f32 / 60.0, 1.0 / 60.0, &offscreen.view);
        let times = match &renderer.timer {
            Some(t) => t.read(&gpu.device, &gpu.queue),
            None => {
                gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
                Vec::new()
            }
        };
        let dt = t0.elapsed().as_secs_f64() * 1e3;
        if frame == 0 {
            for (name, ms) in times.iter().filter(|(n, _)| n.starts_with("fields/")) {
                push(&mut fields, name, *ms);
            }
        }
        frame += 1;
        if frame <= warmup {
            continue;
        }
        cpu.push(dt);
        for (name, ms) in times {
            push(&mut passes, name, ms);
        }
    }
    busy |= foreign_load();
    renderer.timer = None;

    println!(
        "GPU-Zeiten: {} | intern {}×{} | {} Bilder nach {warmup} Aufwärmbildern{}",
        gpu.describe(),
        size[0],
        size[1],
        cpu.len(),
        if busy { " | UNTER FREMDLAST (Godot läuft), nicht zur Bewertung" } else { "" }
    );
    println!("Schalter: {}", renderer.switches.describe());
    let veg = renderer.vegetation_stats(gpu);
    println!(
        "Vegetation: {} Pflanzen in der Welt, Bild {} Instanzen / {:.2} Mio. Dreiecke (LOD 0–3: {:?} / {:?}), Büschel {}",
        veg.plants,
        veg.instances.iter().sum::<u64>(),
        veg.triangles.iter().sum::<u64>() as f64 * 1e-6,
        veg.instances,
        veg.triangles,
        veg.tufts
    );
    if passes.is_empty() {
        println!("GPU-Zeitstempel nicht verfügbar: nur CPU-Bildzeit (Einreichen bis GPU fertig)");
    }
    let line = |name: &str, v: &mut Vec<f64>, note: &str| {
        let (lo, m, p) = stats(v);
        // Das Minimum nähert unter fremder Last die ungestörte Zeit an.
        println!("  {name:<18} Mittel {m:7.3} ms  p95 {p:7.3} ms  min {lo:7.3} ms{note}");
    };
    for (name, v) in &mut fields {
        line(name, v, "  (einmalig, nur bei neuem Stand)");
    }
    for (name, v) in &mut passes {
        line(name, v, if *name == "gesamt" { "  (erster Passanfang bis letztes Passende)" } else { "" });
    }
    line("CPU-Bildzeit", &mut cpu, "  (Einreichen bis GPU fertig, samt Zeitstempel-Lesen)");
    Ok(())
}

/// Minimum, Mittel, p95.
fn stats(v: &mut [f64]) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let p95 = v[((v.len() as f64 * 0.95) as usize).min(v.len() - 1)];
    (v[0], mean, p95)
}
