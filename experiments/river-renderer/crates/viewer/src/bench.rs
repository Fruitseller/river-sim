//! `rr bench`: rendert die Export-Kamera offscreen fortlaufend (kein VSync,
//! kein Fenster) und meldet Mittel und p95 der Bildzeit samt interner
//! Auflösung. GPU-Zeit je Pass über Timestamp-Queries, wenn das Gerät sie
//! kann; sonst nur die CPU-Bildzeit (Einreichen bis GPU fertig), so benannt.
//!
//! Nur ohne fremde GPU-Last messen (`pgrep -fl -i godot` leer).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::Args;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let seconds: f64 = args.num("seconds", 10.0)?;
    let warmup: u32 = args.num("warmup", 30)?;
    let (gpu, mut renderer, offscreen, camera) = crate::offscreen_renderer(args)?;
    renderer.timer = renderer::timer::GpuTimer::new(&gpu.device, &gpu.queue);
    let size = renderer.size();

    let mut cpu = Vec::new();
    let mut gpu_total = Vec::new();
    let mut per_pass: BTreeMap<&'static str, Vec<f64>> = BTreeMap::new();
    let mut order: Vec<&'static str> = Vec::new();
    let start = Instant::now();
    let mut frame = 0u32;
    while start.elapsed() < Duration::from_secs_f64(seconds) || frame < warmup + 10 {
        let t0 = Instant::now();
        renderer.render(&gpu, &camera, frame as f32 / 60.0, 1.0 / 60.0, &offscreen.view);
        let passes = match &renderer.timer {
            Some(t) => t.read(&gpu.device),
            None => {
                gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
                Vec::new()
            }
        };
        let dt = t0.elapsed().as_secs_f64() * 1e3;
        frame += 1;
        if frame <= warmup {
            continue;
        }
        cpu.push(dt);
        if !passes.is_empty() {
            gpu_total.push(passes.iter().map(|(_, ms)| ms).sum());
            for (name, ms) in passes {
                if !order.contains(&name) {
                    order.push(name);
                }
                per_pass.entry(name).or_default().push(ms);
            }
        }
    }

    println!(
        "rr bench: {} | intern {}×{} | {} Bilder nach {} Aufwärmbildern",
        gpu.describe(),
        size[0],
        size[1],
        cpu.len(),
        warmup
    );
    println!("Schalter: {}", renderer.switches.describe());
    if gpu_total.is_empty() {
        println!("GPU-Zeitstempel nicht verfügbar: nur CPU-Bildzeit (Einreichen bis GPU fertig)");
    } else {
        let (m, p) = stats(&mut gpu_total);
        println!("GPU-Zeit (Summe der Pässe): Mittel {m:.3} ms, p95 {p:.3} ms");
        for name in order {
            let (m, p) = stats(per_pass.get_mut(name).unwrap());
            println!("  {name:<10} Mittel {m:.3} ms  p95 {p:.3} ms");
        }
    }
    let (m, p) = stats(&mut cpu);
    println!("CPU-Bildzeit (Einreichen bis GPU fertig, inkl. Zeitstempel-Lesen): Mittel {m:.3} ms, p95 {p:.3} ms");
    Ok(())
}

fn stats(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let p95 = v[((v.len() as f64 * 0.95) as usize).min(v.len() - 1)];
    (mean, p95)
}
