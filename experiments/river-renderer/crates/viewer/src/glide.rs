//! `rr glide`: Zeitraffer über eine Folge von Weltständen, als Film und als Kurve, bei stehender
//! Kamera, ohne Spiel und Oberfläche. Takt wie im Spiel: Jeder Stand übernimmt in dem Augenblick,
//! in dem der vorige erreicht ist, und gleitet `--gap` Sekunden lang linear in seine Form. Die
//! Sim-Höhe läuft dabei stetig mit.
//!
//! Die Kurve (`--curve`) nennt je Bild, wie viel sich gegen das vorige ändert: mittlere Differenz (0…255) und
//! Anteil der Pixel über 8. Ein Tick ist eine Spitze am Tausch (Spalte `swap`), Stillstand ein
//! Wert nahe null dazwischen. `--timings` nennt dazu die GPU-Zeit je Pass (Median der Bilder im
//! Übergang).
//!
//! `rr glide <Stand 1> --to <Stand 2> --stills ordner` schreibt stattdessen Standbilder: `alt.png` ist
//! das letzte Bild des alten Stands, `000.png` … `100.png` der neue bei diesem Anteil (Prozent) des
//! Übergangs. Springt am Tausch nichts, sind `alt.png` und `000.png` gleich; `alt2.png` ist
//! `alt.png` noch einmal, also das Rauschen der Aufnahme.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

use anyhow::{Context, ensure};
use renderer::timer::GpuTimer;
use renderer::{Camera, Gpu, Offscreen, Renderer};

use crate::Args;
use crate::path::Mp4;

/// So viele Pixelwerte Abstand zählen als Änderung.
const CHANGED: u8 = 8;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    let to = args.opt("to").context("--to <Stand>[,<Stand>…] fehlt")?;
    let (gap, fps): (f32, u32) = (args.num("gap", 2.5)?, args.num("fps", 60)?);
    let size = args.size([1728, 1052])?;
    let first = args.scene()?;
    let mut camera = Camera::from_scene(&first.manifest.camera);
    if let Some(own) = crate::orbit(args, &first)? {
        camera = own.camera(&camera);
    }
    let gpu = Gpu::headless()?;
    let (switches, shaders, mut memory) = (args.switches()?, args.shader_dir(), scene::Memory::default());
    // Wie im Spiel: Ohne gemeinsamen Vorrat erbt der Nachfolger kein Licht.
    let (pool, format) = (renderer::pool::Pool::default(), Offscreen::FORMAT);
    let mut build = |scene, carry| {
        pool.scope(|| Renderer::following(&gpu, scene, switches.clone(), &shaders, format, size, carry, &mut memory))
    };
    let mut heights = first.buffer("heights")?.f32s()?;
    let mut shown = build(first, None)?;
    let target = Offscreen::new(&gpu.device, size);
    for _ in 0..crate::SETTLE_FRAMES {
        shown.render(&gpu, &camera, 0.0, 0.0, &target.view);
    }
    let mut film = match args.opt("mp4") {
        Some(file) => Some(Mp4::start(Path::new(file), size, fps, size[0], args.num("crf", 18)?)?),
        None => None,
    };
    let (dt, frames) = (1.0 / fps as f32, (gap * fps as f32).round() as u32);
    let mut last = target.read(&gpu);
    let mut curve = String::from("frame,seconds,swap,mean,changed_percent\n");
    let (mut frame, mut swaps, mut rest) = (0u32, Vec::new(), Vec::new());
    let mut passes = BTreeMap::<&'static str, Vec<f64>>::new();
    for dir in to.split(',') {
        let scene = scene::Scene::load(Path::new(dir)).with_context(|| format!("--to {dir}"))?;
        let goal = scene.buffer("heights")?.f32s()?;
        ensure!(goal.len() == heights.len(), "{dir}: anderes Raster");
        let mut next = build(scene, Some(shown.carry()))?;
        while !next.advance(&gpu, &camera, 1e3) {}
        if let Some(dir) = args.opt("stills") {
            return stills(&gpu, &camera, &target, [shown, next], [&heights, &goal], Path::new(dir));
        }
        next.continue_from(&shown);
        shown = next;
        if args.on("timings") {
            shown.timer = GpuTimer::new(&gpu.device, &gpu.queue);
        }
        for k in 0..frames {
            let s = k as f32 / frames as f32;
            shown.settle_at = Some(s);
            let now: Vec<f32> = heights.iter().zip(&goal).map(|(a, b)| a + (b - a) * s).collect();
            shown.set_heights(&now);
            frame += 1;
            shown.render(&gpu, &camera, frame as f32 * dt, dt, &target.view);
            let px = target.read(&gpu);
            for (name, ms) in shown.timer.iter().flat_map(|t| t.collect(&gpu.device, &gpu.queue)).flatten() {
                passes.entry(name).or_default().push(ms);
            }
            let far = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
            let (now, then) = (px.as_chunks::<4>().0, last.as_chunks::<4>().0);
            let (sum, changed) =
                now.iter().zip(then).map(far).fold((0u64, 0u64), |(s, n), d| (s + d as u64, n + (d > CHANGED) as u64));
            let count = now.len() as f64;
            let (mean, share) = (sum as f64 / count, 100.0 * changed as f64 / count);
            writeln!(curve, "{frame},{:.4},{},{mean:.4},{share:.4}", frame as f32 * dt, (k == 0) as u8)?;
            if k == 0 { &mut swaps } else { &mut rest }.push(share);
            if let Some(film) = &mut film {
                film.push(&px)?;
            }
            last = px;
        }
        heights = goal;
    }
    rest.sort_by(f64::total_cmp);
    let of = |q: f64| rest[((rest.len() - 1) as f64 * q) as usize];
    println!(
        "Pixel über {CHANGED}: im Tausch-Bild {swaps:.2?} %, dazwischen Median {:.2} %, 95 % der Bilder unter {:.2} %",
        of(0.5),
        of(0.95)
    );
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let mut passes: Vec<_> = passes.iter_mut().map(|(name, v)| (*name, median(v))).collect();
    passes.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (name, ms) in passes {
        println!("  {name:<28} {ms:6.2} ms");
    }
    if let Some(file) = args.opt("curve") {
        std::fs::write(file, curve).with_context(|| format!("{file} nicht schreibbar"))?;
    }
    film.map_or(Ok(()), Mp4::finish)
}

fn stills(
    gpu: &Gpu,
    camera: &Camera,
    target: &Offscreen,
    [mut shown, mut next]: [Renderer; 2],
    [from, to]: [&[f32]; 2],
    dir: &Path,
) -> anyhow::Result<()> {
    const TIME: f32 = 5.0;
    let save = |r: &mut Renderer, name: &str| {
        // Ganze Runden des Versatzes: Endeten die Aufnahmen in verschiedenen Phasen, wichen sie
        // auch ohne Übergang auf rund 1 % der Pixel ab.
        for _ in 0..crate::SETTLE_FRAMES.next_multiple_of(r.jitter_phases()) {
            r.render(gpu, camera, TIME, 0.0, &target.view);
        }
        crate::save_png(&dir.join(format!("{name}.png")), r.size(), target.read(gpu))
    };
    save(&mut shown, "alt2")?;
    save(&mut shown, "alt")?;
    next.continue_from(&shown);
    drop(shown);
    for part in [0, 12, 25, 37, 50, 62, 75, 87, 99, 100] {
        let s = part as f32 / 100.0;
        next.settle_at = Some(s);
        next.set_heights(&from.iter().zip(to).map(|(a, b)| a + (b - a) * s).collect::<Vec<_>>());
        save(&mut next, &format!("{part:03}"))?;
    }
    Ok(())
}
