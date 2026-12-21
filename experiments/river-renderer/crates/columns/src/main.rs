//! `rc`: die Säulenwelt. Befehle s. `USAGE`.

mod gpu;
mod params;
mod render;
mod shader;
mod trees;
mod waves;
mod world;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, bail};

use crate::gpu::{Gpu, Timer};
use crate::params::{PARAMS, Params};
use crate::render::{Camera, Renderer};

const USAGE: &str = "\
rc shot  <export> --out bild.png [--size BxH] [--frames N]
rc bench <export> [--size BxH] [--frames N]
Allgemein: --set name=wert (mehrfach), --shaders <ordner>, --checked 1 (wgpu-Prüfungen im Shader)";

struct Args {
    positional: Vec<String>,
    options: Vec<(String, String)>,
}

impl Args {
    fn parse() -> anyhow::Result<Args> {
        let mut a = Args { positional: Vec::new(), options: Vec::new() };
        let mut it = std::env::args().skip(1);
        while let Some(s) = it.next() {
            match s.strip_prefix("--") {
                Some(name) => a.options.push((name.into(), it.next().with_context(|| format!("--{name} ohne Wert"))?)),
                None => a.positional.push(s),
            }
        }
        Ok(a)
    }

    fn opt(&self, name: &str) -> Option<&str> {
        self.options.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn num<T: std::str::FromStr>(&self, name: &str, default: T) -> anyhow::Result<T> {
        match self.opt(name) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| anyhow::anyhow!("--{name} {v}: keine Zahl")),
        }
    }

    fn size(&self, default: [u32; 2]) -> anyhow::Result<[u32; 2]> {
        let Some(v) = self.opt("size") else { return Ok(default) };
        let (w, h) = v.split_once('x').context("--size BxH")?;
        Ok([w.parse()?, h.parse()?])
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse()?;
    let Some(cmd) = args.positional.first() else {
        println!("{USAGE}\n\nStellwerte:");
        for (n, v, d) in PARAMS {
            println!("  {n:<16} {v:<8} {d}");
        }
        return Ok(());
    };
    match cmd.as_str() {
        "shot" => shot(&args),
        "bench" => bench(&args),
        _ => bail!("unbekannter Befehl `{cmd}`\n{USAGE}"),
    }
}

fn shader_dir(args: &Args) -> PathBuf {
    args.opt("shaders")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/columns"))
}

fn open(args: &Args, default_size: Option<[u32; 2]>) -> anyhow::Result<(Renderer, Camera)> {
    let dir = args.positional.get(1).context("Export-Ordner fehlt")?;
    let t = Instant::now();
    let scene = scene::Scene::load(dir)?;
    let size = args.size(default_size.unwrap_or(scene.manifest.camera.viewport))?;
    let mut params = Params::default();
    for (_, v) in args.options.iter().filter(|(n, _)| n == "set") {
        params.set(v)?;
    }
    let gpu = Gpu::headless(args.num("checked", 0u32)? != 0)?;
    let r = Renderer::new(gpu, &scene, params, &shader_dir(args), size)?;
    r.gpu.wait();
    eprintln!(
        "{} | {}×{} | Aufbau {:.2} s | GPU-Speicher {:.0} MB",
        r.gpu.describe(),
        size[0],
        size[1],
        t.elapsed().as_secs_f32(),
        r.res.bytes() as f64 / 1e6
    );
    Ok((r, Camera::from_scene(&scene.manifest.camera)))
}

fn save(path: &Path, size: [u32; 2], rgba: Vec<u8>) -> anyhow::Result<()> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    let img = image::RgbaImage::from_raw(size[0], size[1], rgba).context("Bildgröße")?;
    image::DynamicImage::ImageRgba8(img).to_rgb8().save(path).with_context(|| path.display().to_string())
}

fn shot(args: &Args) -> anyhow::Result<()> {
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let (mut r, cam) = open(args, None)?;
    for _ in 0..args.num("frames", 1u32)? {
        r.frame(&cam, 0.0);
    }
    if let Some(name) = args.opt("dump") {
        std::fs::write(out.with_extension(format!("{name}.bin")), r.gpu.read(&r.res.tex[name]))?;
    }
    save(&out, r.size, r.image())?;
    println!("{}", out.display());
    Ok(())
}

/// Interne Auflösung der Godot-Stufe `balanced` (0,67 von 3456×2104).
const INTERNAL: [u32; 2] = [2316, 1410];

fn bench(args: &Args) -> anyhow::Result<()> {
    let (mut r, cam) = open(args, Some(INTERNAL))?;
    r.timer = Timer::new(&r.gpu);
    anyhow::ensure!(r.timer.is_some(), "GPU ohne Zeitstempel");
    let frames = args.num("frames", 120usize)?;
    let mut order: Vec<String> = Vec::new();
    let mut times: Vec<Vec<f64>> = Vec::new();
    let mut total = Vec::new();
    for k in 0..frames + 20 {
        r.frame(&cam, 0.0);
        let t = r.timer.as_ref().unwrap().take(&r.gpu);
        if k < 20 {
            continue;
        }
        total.push(t.iter().map(|x| x.1).sum());
        for (n, ms) in t {
            let i = order.iter().position(|o| *o == n).unwrap_or_else(|| {
                order.push(n);
                times.push(Vec::new());
                order.len() - 1
            });
            times[i].push(ms);
        }
    }
    println!("{:<16} {:>8} {:>8} {:>8}  ms, {frames} Bilder", "Pass", "Median", "p95", "min");
    for (n, t) in order.iter().zip(&mut times) {
        row(n, t);
    }
    row("Summe", &mut total);
    let mut it = r.iterations();
    it.sort_by(f32::total_cmp);
    let q = |p: f64| it[((it.len() - 1) as f64 * p) as usize];
    println!(
        "Iterationen je Strahl: Mittel {:.1}, Median {}, p95 {}, p99 {}, max {}",
        it.iter().map(|v| *v as f64).sum::<f64>() / it.len() as f64,
        q(0.5),
        q(0.95),
        q(0.99),
        q(1.0)
    );
    Ok(())
}

fn row(name: &str, t: &mut [f64]) {
    t.sort_by(f64::total_cmp);
    let q = |p: f64| t[((t.len() - 1) as f64 * p) as usize];
    println!("{name:<16} {:>8.3} {:>8.3} {:>8.3}", q(0.5), q(0.95), q(0.0));
}
