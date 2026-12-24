//! `rc`: die Säulenwelt. Befehle s. `USAGE`.

mod flight;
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
rc shot  <export> --out bild.png [--size BxH] [--frames N | --reference N]
rc bench <export> [--size BxH] [--frames N] [--moving 1]      GPU-Zeit je Pass (moving: mit Zeitfilter)
rc check <export>                                          Tracer gegen sture Gegenprobe (Löcher, Fehltreffer)
rc flight <export> --out ordner/ [--frames N] [--size BxH]   Kamerafahrt mit Zeitfilter, Flimmermaß
rc reference <export> --out ordner/ [--spp N] [--size BxH]   Pfadverfolger, Atlasbild, Differenz, Fehlermaß
Allgemein: --cam x,y,z,zx,zy,zz (Auge, Ziel statt Export-Kamera), --set name=wert (mehrfach), --shaders <ordner>, --checked 1 (wgpu-Prüfungen im Shader)";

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
        "reference" => reference(&args),
        "check" => check(&args),
        "flight" => flight::run(&args),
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
        "{} | {}×{} | Aufbau {:.2} s, davon Welt backen {:.2} s | GPU-Speicher {:.0} MB",
        r.gpu.describe(),
        size[0],
        size[1],
        t.elapsed().as_secs_f32(),
        r.bake_seconds,
        r.res.bytes() as f64 / 1e6
    );
    let mut cam = Camera::from_scene(&scene.manifest.camera);
    if let Some(v) = args.opt("cam") {
        let v: Vec<f32> = v.split(',').map(str::parse).collect::<Result<_, _>>().context("--cam x,y,z,zx,zy,zz")?;
        anyhow::ensure!(v.len() == 6, "--cam braucht sechs Zahlen: Auge und Ziel");
        cam = Camera::look_at([v[0], v[1], v[2]].into(), [v[3], v[4], v[5]].into(), cam.fov_y);
    }
    Ok((r, cam))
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
    let spp = args.num("reference", 0u32)?;
    if spp > 0 {
        path_trace(&mut r, &cam, spp);
    } else {
        for _ in 0..args.num("frames", 16u32)? {
            r.frame(&cam, 0.0);
        }
    }
    if let Some(name) = args.opt("dump") {
        std::fs::write(out.with_extension(format!("{name}.bin")), r.gpu.read(&r.res.tex[name]))?;
    }
    save(&out, r.size, r.image())?;
    println!("{}", out.display());
    Ok(())
}

fn path_trace(r: &mut Renderer, cam: &Camera, spp: u32) {
    for k in 0..spp {
        r.reference(cam);
        // Warteschlange kurz halten: andere Programme teilen sich die GPU.
        if k % 8 == 7 {
            r.gpu.wait();
        }
    }
    r.gpu.wait();
}

/// Löcher und Fehltreffer des hierarchischen Tracers, ohne Felsschale.
fn check(args: &Args) -> anyhow::Result<()> {
    let (mut r, cam) = open(args, Some([600, 366]))?;
    r.params.set("shell=0")?;
    let fast = r.hits(&cam, false);
    let slow = r.hits(&cam, true);
    let (mut n, mut hole, mut early, mut late) = (0, 0, 0, 0);
    for (f, s) in fast.iter().zip(&slow).filter(|(_, s)| **s > 0.0) {
        n += 1;
        let tol = 0.02 + 0.004 * s;
        match f - s {
            _ if *f <= 0.0 => hole += 1,
            d if d > tol => late += 1,
            d if d < -tol => early += 1,
            _ => {}
        }
    }
    let pct = |k: i32| 100.0 * k as f64 / n as f64;
    println!(
        "{n} Strahlen auf der Insel: Löcher {:.3} %, zu spät {:.3} %, zu früh {:.3} %",
        pct(hole),
        pct(late),
        pct(early)
    );
    Ok(())
}

/// Atlasbild gegen Pfadverfolger bei gleicher Kamera: Bilder, Differenz und
/// Luminanzfehler je Schicht.
fn reference(args: &Args) -> anyhow::Result<()> {
    let dir = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let (mut r, cam) = open(args, None)?;
    r.params.set("karis=0")?;
    for _ in 0..32 {
        r.frame(&cam, 0.0);
    }
    let atlas = r.radiance();
    save(&dir.join("atlas.png"), r.size, r.image())?;
    r.restart();
    let spp = args.num("spp", 256u32)?;
    let t = Instant::now();
    path_trace(&mut r, &cam, spp);
    println!("Referenz: {spp} Proben in {:.1} s", t.elapsed().as_secs_f32());
    let truth = r.radiance();
    save(&dir.join("referenz.png"), r.size, r.image())?;
    let layers = r.layers();
    let lum = |c: &[f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    // Restrauschen der Referenz mitteln: Vergleich auf 4×4-Blöcken.
    let [w, h] = r.size.map(|v| v as usize);
    const B: usize = 4;
    let mut diff = vec![0u8; w * h * 4];
    let mut sums = [[0.0f64; 4]; 6];
    for by in 0..h / B {
        for bx in 0..w / B {
            let (mut a, mut t, mut votes) = (0.0, 0.0, [0u32; 5]);
            for y in 0..B {
                for x in 0..B {
                    let k = (by * B + y) * w + bx * B + x;
                    a += lum(&atlas[k]) / (B * B) as f32;
                    t += lum(&truth[k]) / (B * B) as f32;
                    votes[(layers[k] as usize).min(4)] += 1;
                }
            }
            let class = (0..5).max_by_key(|&c| votes[c]).unwrap();
            for c in [class, 5] {
                let s = &mut sums[c];
                s[0] += 1.0;
                s[1] += (a - t).abs() as f64;
                s[2] += (a - t) as f64;
                s[3] += t as f64;
            }
            let e = ((a - t) / t.max(1e-3)).clamp(-1.0, 1.0);
            let c = [
                128.0 + 127.0 * e.max(0.0) - 100.0 * (-e).max(0.0),
                128.0 - 110.0 * e.abs(),
                128.0 + 127.0 * (-e).max(0.0) - 100.0 * e.max(0.0),
            ];
            for y in 0..B {
                for x in 0..B {
                    let k = ((by * B + y) * w + bx * B + x) * 4;
                    diff[k..k + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
                }
            }
        }
    }
    save(&dir.join("differenz.png"), r.size, diff)?;
    println!("{:<8} {:>8} {:>10} {:>10}", "Schicht", "Anteil", "|Fehler|", "Versatz");
    for (c, name) in ["Himmel", "Boden", "Wasser", "Fels", "Laub", "Bild"].iter().enumerate() {
        let s = sums[c];
        if s[0] > 0.0 {
            println!(
                "{name:<8} {:>7.1}% {:>9.1}% {:>+9.1}%",
                100.0 * s[0] / sums[5][0],
                100.0 * s[1] / s[3],
                100.0 * s[2] / s[3]
            );
        }
    }
    Ok(())
}

/// Interne Auflösung beim Messen: 0,67 von 3456×2104, wie die Vorgabe von `rr`.
const INTERNAL: [u32; 2] = [2316, 1410];

fn bench(args: &Args) -> anyhow::Result<()> {
    let (mut r, cam) = open(args, Some(INTERNAL))?;
    r.timer = Timer::new(&r.gpu);
    anyhow::ensure!(r.timer.is_some(), "GPU ohne Zeitstempel");
    let frames = args.num("frames", 120usize)?;
    let mut order: Vec<String> = Vec::new();
    let mut times: Vec<Vec<f64>> = Vec::new();
    let mut total = Vec::new();
    let moving = args.num("moving", 0u32)? != 0;
    for k in 0..frames + 20 {
        if moving {
            r.moving(&cam, 0.0);
        } else {
            r.frame(&cam, 0.0);
        }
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
