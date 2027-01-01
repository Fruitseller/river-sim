//! `rr steady`: vergleicht die Ruhe FERTIGER Bildfolgen verschiedener Renderer
//! oder Stände auf derselben Kamerafahrt. Rechnet nur auf der CPU.
//!
//! Beide Folgen gehen durch dasselbe Maß, das keinen Renderer bevorzugt:
//! - Tiefe und Bewegungsvektoren EINES Renderers als Maßstab hieße, dem anderen
//!   jede Abweichung seiner Geometrie (Verfeinerung, Bäume) als Flimmern
//!   anzukreiden. Die Startschätzung der Bewegung kommt deshalb aus Kamera und
//!   nackter SIM-Höhe des Exports (Strahl gegen das Höhenraster), die keiner von
//!   beiden so zeichnet.
//! - Den Rest bis zur wirklichen Bewegung sucht jeder Block (8×8) im Bild selbst
//!   (erst grob ±`FAR_SEARCH` Pixel im viertelgroßen Bild, für nahe Kronen weit über
//!   dem Boden, dann fein ±`SEARCH`, Umfeld 16×16, dann Subpixel). Was sich als Verschiebung
//!   erklären lässt, zählt nie als Unruhe, egal welche Geometrie dahintersteht.
//! - Übrig bleibt der Rest nach bester Ausrichtung: Flimmern, springende
//!   Details, Schlieren, dazu Umtast-Verlust. Der wächst mit der Bildschärfe,
//!   deshalb steht neben `unruhe` auch `je Detail` (Rest geteilt durch die
//!   Feinstruktur des Bilds): ein weiches Bild gewinnt so nicht von selbst.
//!
//! Aufruf: `rr steady <export> --path fluss alt=<ordner|mp4> neu=<ordner|mp4>`.
//! `--sections 0,5,9` Abschnittsgrenzen in Sekunden, `--every N` jedes N-te Bildpaar.
//! Eine Folge muss genau diese Fahrt zeigen, sonst bricht der Lauf ab: Größe (`--size`), Länge (nur `--to`
//! darf eine längere kürzen) und bei Videos die Bildrate.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use glam::{Vec2, Vec3};
use renderer::Camera;
use renderer::orbit::Ground;

use crate::Args;
use crate::flicker::{cubic, luma};
use crate::path::Fahrt;

const BLOCK: usize = 8;
const MARGIN: usize = 4;
const SEARCH: i32 = 4;
/// Grobe Suche in Pixeln des vollen Bilds, gerechnet in Bildern mit 1/`COARSE`.
const FAR_SEARCH: i32 = 48;
const COARSE: usize = 4;
/// Rest (von 255), ab dem ein Block sichtbar unruhig ist.
const VISIBLE: f32 = 8.0;
/// Sprung der Block-HELLIGKEIT, ab dem etwas aufspringt statt nur zu rauschen.
const POP: f32 = 4.0;
const REGIONS: [&str; 5] = ["himmel", "meer", "land nah", "land fern", "gesamt"];

/// Bildquelle: Ordner `NNNN.png` oder Video (über ffmpeg).
enum Source {
    Folder(PathBuf),
    Video(std::process::Child),
}

impl Source {
    fn open(path: &Path, size: [u32; 2], fps: u32) -> anyhow::Result<Source> {
        if path.is_dir() {
            return Ok(Source::Folder(path.into()));
        }
        let probe = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,r_frame_rate"])
            .args(["-of", "csv=p=0"])
            .arg(path)
            .output()
            .context("ffprobe nicht startbar")?;
        anyhow::ensure!(probe.status.success(), "ffprobe: {}", String::from_utf8_lossy(&probe.stderr).trim());
        let found = String::from_utf8_lossy(&probe.stdout).trim().to_string();
        let wanted = format!("{},{},{fps}/1", size[0], size[1]);
        anyhow::ensure!(found == wanted, "{}: Breite, Höhe, Bilder/s {found} statt {wanted}", path.display());
        let child = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-xerror", "-i"])
            .arg(path)
            .args(["-vf", "scale=in_range=tv:out_range=pc", "-f", "rawvideo", "-pix_fmt", "gray", "-"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .context("ffmpeg nicht startbar")?;
        Ok(Source::Video(child))
    }

    /// Luminanz von Bild `f`, Videos liefern der Reihe nach. Ein fehlendes ist ein Fehler: Eine
    /// abgebrochene Folge sähe sonst wie eine kürzere aus. Für einen Ausschnitt gibt es `--to`.
    fn frame(&mut self, f: usize, size: [u32; 2]) -> anyhow::Result<Vec<f32>> {
        match self {
            Source::Folder(dir) => {
                let file = dir.join(format!("{f:04}.png"));
                let img = image::open(&file).with_context(|| file.display().to_string())?.to_rgba8();
                anyhow::ensure!(img.dimensions() == (size[0], size[1]), "{}: {:?}", file.display(), img.dimensions());
                Ok(luma(&img))
            }
            Source::Video(child) => {
                let mut raw = vec![0u8; (size[0] * size[1]) as usize];
                match child.stdout.as_mut().context("Pipe")?.read_exact(&mut raw) {
                    Ok(()) => Ok(raw.into_iter().map(f32::from).collect()),
                    Err(_) => bail!("Clip endet vor Bild {f}"),
                }
            }
        }
    }

    /// Gibt es ein Bild `f`? Ein Video erst fragen, wenn alle davor gelesen sind.
    fn goes_on(&mut self, f: usize) -> bool {
        match self {
            Source::Folder(dir) => dir.join(format!("{f:04}.png")).exists(),
            Source::Video(child) => child.stdout.as_mut().is_some_and(|pipe| pipe.read_exact(&mut [0]).is_ok()),
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Source::Video(child) = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Startwert eines Blocks: Verschiebung zum Vorbild, Region, im Vorbild verdeckt?
#[derive(Clone, Copy)]
struct Start {
    shift: Vec2,
    region: usize,
    hidden: bool,
}

fn starts(ground: &Ground, now: &Camera, before: &Camera, far: f32, size: [usize; 2]) -> Vec<Start> {
    let (cols, rows) = (size[0] / BLOCK, size[1] / BLOCK);
    let output = size.map(|v| v as u32);
    let mut out = vec![Start { shift: Vec2::ZERO, region: 0, hidden: false }; cols * rows];
    let ray = |cam: &Camera, p: Vec2| {
        let half = (cam.fov_y * 0.5).tan();
        let (w, h) = (size[0] as f32, size[1] as f32);
        let dir = Vec3::new((2.0 * p.x / w - 1.0) * half * w / h, (1.0 - 2.0 * p.y / h) * half, -1.0);
        cam.world_from_camera.transform_vector3(dir).normalize()
    };
    rows_parallel(&mut out, cols, |j, row| {
        for (i, s) in row.iter_mut().enumerate() {
            let p = Vec2::new((i * BLOCK + BLOCK / 2) as f32, (j * BLOCK + BLOCK / 2) as f32);
            let (eye, dir) = (now.position(), ray(now, p));
            let t = ground.trace(eye, dir, far);
            let point = eye + dir * t.unwrap_or(1e6);
            let old = before.project(point, output);
            let Some((x, y, _)) =
                old.filter(|&(x, y, _)| x > 0.0 && y > 0.0 && x < output[0] as f32 && y < output[1] as f32)
            else {
                s.hidden = true;
                continue;
            };
            s.shift = p - Vec2::new(x, y);
            if let Some(t) = t {
                s.region = if ground.is_sea(point) { 1 } else { 2 + (t > 25.0) as usize };
                let seen = ground.trace(before.position(), ray(before, Vec2::new(x, y)), far);
                let expected = before.position().distance(point);
                s.hidden = seen.is_some_and(|d| d < expected * 0.95);
            }
        }
    });
    out
}

/// Verteilt Zeilen auf alle Kerne.
fn rows_parallel<T: Send>(data: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let next = std::sync::Mutex::new(data.chunks_mut(width).enumerate());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let job = next.lock().expect("Zeilen").next();
                    let Some((j, row)) = job else { break };
                    work(j, row);
                }
            });
        }
    });
}

#[derive(Clone, Copy, Default)]
struct Block {
    /// −1 = ausgenommen.
    rest: f32,
    detail: f32,
    jump: f32,
}

/// Viertelgroßes Bild (Mittel je Feld).
fn shrink(img: &[f32], size: [usize; 2]) -> Vec<f32> {
    let (w, h) = (size[0] / COARSE, size[1] / COARSE);
    let mut out = vec![0.0; w * h];
    rows_parallel(&mut out, w, |j, row| {
        for (i, v) in row.iter_mut().enumerate() {
            let sum: f32 = (0..COARSE)
                .map(|y| {
                    let k = (j * COARSE + y) * size[0] + i * COARSE;
                    img[k..k + COARSE].iter().sum::<f32>()
                })
                .sum();
            *v = sum / (COARSE * COARSE) as f32;
        }
    });
    out
}

/// Zusätzliche Verschiebung gegenüber der Startschätzung (Pixel des vollen
/// Bilds), gesucht im kleinen Bild auf 7×7 Feldern um den Block. Bleibt null,
/// solange die Startschätzung nicht deutlich schlechter passt.
fn coarse_shift([now, before]: &[Vec<f32>; 2], [w, h]: [usize; 2], center: [usize; 2], shift: Vec2) -> Vec2 {
    const R: i32 = 3;
    let c = center.map(|v| (v / COARSE) as i32);
    let start = [(shift.x / COARSE as f32).round() as i32, (shift.y / COARSE as f32).round() as i32];
    let inside = |x: i32, y: i32| x >= R && y >= R && x + R < w as i32 && y + R < h as i32;
    if !inside(c[0], c[1]) {
        return Vec2::ZERO;
    }
    let cost = |dx: i32, dy: i32| {
        let (x, y) = (c[0] - start[0] - dx, c[1] - start[1] - dy);
        if !inside(x, y) {
            return f32::MAX;
        }
        // Mittelwertfrei: ein Helligkeitssprung soll als Sprung zählen und nicht
        // als Verschiebung zur nächsten helleren Stelle.
        let mut diff = [0.0; ((2 * R + 1) * (2 * R + 1)) as usize];
        for v in -R..=R {
            let a = ((c[1] + v) * w as i32 + c[0] - R) as usize;
            let b = ((y + v) * w as i32 + x - R) as usize;
            let n = (2 * R + 1) as usize;
            let row = (v + R) as usize * n;
            for k in 0..n {
                diff[row + k] = now[a + k] - before[b + k];
            }
        }
        let mean = diff.iter().sum::<f32>() / diff.len() as f32;
        diff.iter().map(|d| (d - mean).abs()).sum()
    };
    let still = cost(0, 0);
    let reach = FAR_SEARCH / COARSE as i32;
    let mut best = (still * 0.8, 0, 0);
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let c = cost(dx, dy);
            if c < best.0 {
                best = (c, dx, dy);
            }
        }
    }
    Vec2::new(best.1 as f32, best.2 as f32) * COARSE as f32
}

/// Bester Rest je Block nach Ausrichtung am Vorbild.
fn blocks(now: &[f32], before: &[f32], size: [usize; 2], starts: &[Start]) -> Vec<Block> {
    let [w, h] = size;
    let small = [shrink(now, size), shrink(before, size)];
    let small_size = size.map(|v| v / COARSE);
    let cols = w / BLOCK;
    let mut out = vec![Block { rest: -1.0, ..Default::default() }; starts.len()];
    rows_parallel(&mut out, cols, |j, row| {
        for (i, block) in row.iter_mut().enumerate() {
            let start = starts[j * cols + i];
            let (x0, y0) = ((i * BLOCK) as i32 - MARGIN as i32, (j * BLOCK) as i32 - MARGIN as i32);
            let side = (BLOCK + 2 * MARGIN) as i32;
            let center = [i * BLOCK + BLOCK / 2, j * BLOCK + BLOCK / 2];
            if start.hidden {
                continue;
            }
            // Von der Startschätzung aus und, wo sie nicht passt, vom groben Treffer:
            // der bessere zählt, eine falsche grobe Zuordnung schadet also nicht.
            let align = |far: Vec2| -> Option<(f32, f32)> {
                let base = [-(start.shift.x + far.x).round() as i32, -(start.shift.y + far.y).round() as i32];
                let reach = SEARCH + 2;
                let fits = |x: i32, y: i32| x >= 0 && y >= 0 && x + side <= w as i32 && y + side <= h as i32;
                if !fits(x0, y0)
                    || !fits(x0 + base[0] - reach, y0 + base[1] - reach)
                    || !fits(x0 + base[0] + reach, y0 + base[1] + reach)
                {
                    return None;
                }
                let cost = |dx: i32, dy: i32| -> f32 {
                    let mut sum = 0.0;
                    for y in 0..side {
                        let a = ((y0 + y) * w as i32 + x0) as usize;
                        let b = ((y0 + y + base[1] + dy) * w as i32 + x0 + base[0] + dx) as usize;
                        let (a, b) = (&now[a..a + side as usize], &before[b..b + side as usize]);
                        sum += a.iter().zip(b).map(|(p, q)| (p - q).abs()).sum::<f32>();
                    }
                    sum
                };
                let mut best = (f32::MAX, 0, 0);
                for dy in -SEARCH..=SEARCH {
                    for dx in -SEARCH..=SEARCH {
                        // Bei Gleichstand gewinnt der kleinere Weg (glatte Flächen).
                        let c = cost(dx, dy) + 0.01 * (dx * dx + dy * dy) as f32;
                        if c < best.0 {
                            best = (c, dx, dy);
                        }
                    }
                }
                let (c, dx, dy) = best;
                // Scheitel der Geraden-Schenkel (SAD ist nahe dem Minimum V-förmig).
                let vertex = |a: f32, b: f32| {
                    let d = (a.max(b) - c).max(1e-3);
                    (0.5 * (a - b) / d).clamp(-0.5, 0.5)
                };
                let sub = [vertex(cost(dx - 1, dy), cost(dx + 1, dy)), vertex(cost(dx, dy - 1), cost(dx, dy + 1))];
                let measure = |sx: f32, sy: f32| {
                    let (mut rest, mut sum) = (0.0, 0.0);
                    for y in 0..BLOCK {
                        for x in 0..BLOCK {
                            let (px, py) = (i * BLOCK + x, j * BLOCK + y);
                            let qx = px as f32 + 0.5 + (base[0] + dx) as f32 + sx;
                            let qy = py as f32 + 0.5 + (base[1] + dy) as f32 + sy;
                            let d = now[py * w + px] - cubic(before, size, qx, qy);
                            rest += d.abs();
                            sum += d;
                        }
                    }
                    let n = (BLOCK * BLOCK) as f32;
                    (rest / n, (sum / n).abs())
                };
                // Subpixel aus dem Scheitel, aus der Startschätzung, ganzzahlig: das Beste zählt.
                let init = [-start.shift.x - base[0] as f32, -start.shift.y - base[1] as f32];
                [sub, init, [0.0, 0.0]].map(|s| measure(s[0], s[1])).into_iter().min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let far = coarse_shift(&small, small_size, center, start.shift);
            let near = align(Vec2::ZERO);
            let found =
                if far == Vec2::ZERO { near } else { align(far).filter(|f| near.is_none_or(|n| f.0 < n.0)).or(near) };
            let Some((rest, jump)) = found else { continue };
            let mut detail = 0.0;
            for y in 0..BLOCK {
                for x in 0..BLOCK {
                    let k = (j * BLOCK + y) * w + i * BLOCK + x;
                    let around = (now[k - 1] + now[k + 1] + now[k - w] + now[k + w]) * 0.25;
                    detail += (now[k] - around).abs();
                }
            }
            *block = Block { rest, jump, detail: detail / (BLOCK * BLOCK) as f32 };
        }
    });
    out
}

#[derive(Clone, Copy, Default)]
struct Sums {
    count: f64,
    skipped: f64,
    rest: f64,
    detail: f64,
    visible: f64,
    pops: f64,
}

/// Darf eine Folge über das Ende der Fahrt hinausgehen? Nur, wenn `--to` sie kürzt. Mit `--from` läge das erste
/// Bild eines Clips der ganzen Fahrt an der falschen Stelle, dort muss er denselben Ausschnitt zeigen.
fn may_go_on(args: &Args) -> anyhow::Result<bool> {
    Ok(args.on("to") && args.num("from", 0.0f32)? <= 0.0)
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?; // alle CPU-Kerne
    let scene = args.scene()?;
    let fahrt = Fahrt::load(args, &scene)?;
    let ground = Ground::new(&scene)?;
    let lens = Camera::from_scene(&scene.manifest.camera);
    let size = args.size(scene.manifest.camera.viewport)?;
    let dims = size.map(|v| v as usize);
    let every: usize = args.num("every", 4)?;
    anyhow::ensure!(every > 0, "--every 0: mindestens 1");
    let may_go_on = may_go_on(args)?;
    let end = fahrt.seconds();
    let mut cuts: Vec<f32> = match args.opt("sections") {
        Some(s) => s.split(',').map(str::parse).collect::<Result<_, _>>().context("--sections")?,
        None => vec![0.0],
    };
    cuts.push(end + 1.0);
    let sources: Vec<(String, PathBuf)> = args.positional[1..]
        .iter()
        .map(|s| {
            s.split_once('=')
                .map(|(n, p)| (n.to_string(), PathBuf::from(p)))
                .with_context(|| format!("`{s}`: erwartet name=pfad"))
        })
        .collect::<Result<_, _>>()?;
    anyhow::ensure!(!sources.is_empty(), "keine Bildfolge angegeben (name=ordner oder name=clip.mp4)");
    let camera = |f: usize| fahrt.frames[f].camera(&lens);

    println!(
        "Ruhe auf `{}`, {}×{}, jedes {every}. Bildpaar; Luminanz 0…255, Blöcke {BLOCK}×{BLOCK}",
        fahrt.name, size[0], size[1]
    );
    println!(
        "  {:<10}{:<12}{:<11}{:>8}{:>9}{:>9}{:>11}{:>11}{:>9}",
        "Folge", "Abschnitt", "Region", "Bild %", "unruhe", "detail", "je Detail", "sichtbar%", "sprung%"
    );
    let (mut report, mut series) = (Vec::new(), Vec::new());
    for (name, path) in &sources {
        let mut source = Source::open(path, size, fahrt.fps)?;
        let mut sums = vec![[Sums::default(); REGIONS.len()]; cuts.len() - 1];
        let mut pairs: Vec<(usize, Sums)> = Vec::new();
        let mut before: Option<Vec<f32>> = None;
        for f in 0..fahrt.frames.len() {
            // Nur Paare (k·every, k·every + 1) werden gebraucht.
            let now = source.frame(f, size)?;
            if f % every == 1 % every
                && let Some(old) = &before
            {
                let starts = starts(&ground, &camera(f), &camera(f - 1), lens.far, dims);
                let mut whole = Sums::default();
                let section = cuts.partition_point(|&c| c <= f as f32 / fahrt.fps as f32).max(1) - 1;
                for (b, s) in blocks(&now, old, dims, &starts).iter().zip(&starts) {
                    let regions = &mut sums[section.min(cuts.len() - 2)];
                    let (own, all) = regions.split_at_mut(REGIONS.len() - 1);
                    for t in [&mut own[s.region], &mut all[0], &mut whole] {
                        if b.rest < 0.0 {
                            t.skipped += 1.0;
                            continue;
                        }
                        t.count += 1.0;
                        t.rest += b.rest as f64;
                        t.detail += b.detail as f64;
                        t.visible += (b.rest > VISIBLE) as u32 as f64;
                        t.pops += (b.jump > POP) as u32 as f64;
                    }
                }
                pairs.push((f, whole));
            }
            before = Some(now);
        }
        let count = fahrt.frames.len();
        anyhow::ensure!(
            may_go_on || !source.goes_on(count),
            "{name}: geht nach den {count} Bildern der Fahrt weiter, zeigt also nicht genau diesen Ausschnitt"
        );
        anyhow::ensure!(!pairs.is_empty(), "{name}: kein Bildpaar gefunden");
        // Einzelne Ausreißer: springende Details (LOD-Wechsel) treffen ein Bild, Flimmern alle.
        let share = |s: &Sums| 100.0 * s.pops / s.count.max(1.0);
        let mut worst: Vec<_> = pairs.iter().collect();
        worst.sort_by(|a, b| share(&b.1).total_cmp(&share(&a.1)));
        let list: Vec<_> = worst
            .iter()
            .take(5)
            .map(|(f, s)| format!("{:.2} s ({:.1} %)", *f as f32 / fahrt.fps as f32, share(s)))
            .collect();
        println!("  {name}: meiste Sprünge bei {}", list.join(", "));
        series.push(serde_json::json!({
            "sequence": name, "t": pairs.iter().map(|(f, _)| *f as f32 / fahrt.fps as f32).collect::<Vec<_>>(),
            "residual": pairs.iter().map(|(_, s)| s.rest / s.count.max(1.0)).collect::<Vec<_>>(),
            "pop_percent": pairs.iter().map(|(_, s)| share(s)).collect::<Vec<_>>(),
        }));
        for (section, regions) in sums.iter().enumerate() {
            let range = format!(
                "{}–{} s",
                cuts[section],
                cuts[section + 1].min(end.floor() + (end.fract() > 0.4) as u32 as f32 * 0.5)
            );
            let all = regions[REGIONS.len() - 1];
            for (region, s) in REGIONS.iter().zip(regions) {
                if s.count < 1.0 {
                    continue;
                }
                let row = [
                    100.0 * (s.count + s.skipped) / (all.count + all.skipped),
                    s.rest / s.count,
                    s.detail / s.count,
                    s.rest / s.detail.max(1e-9),
                    100.0 * s.visible / s.count,
                    100.0 * s.pops / s.count,
                ];
                println!(
                    "  {name:<10}{range:<12}{region:<11}{:>8.1}{:>9.3}{:>9.3}{:>11.3}{:>11.3}{:>9.3}",
                    row[0], row[1], row[2], row[3], row[4], row[5]
                );
                report.push(serde_json::json!({
                    "sequence": name, "from": cuts[section], "to": cuts[section + 1].min(end), "region": region,
                    "image_percent": row[0], "residual": row[1], "detail": row[2], "residual_per_detail": row[3],
                    "visible_percent": row[4], "pop_percent": row[5],
                }));
            }
        }
    }
    if let Some(file) = args.opt("json") {
        let doc =
            serde_json::json!({ "path": fahrt.name, "output": size, "every": every, "rows": report, "pairs": series });
        std::fs::write(file, serde_json::to_string_pretty(&doc)?)?;
        println!("{file}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    const SIZE: [usize; 2] = [256, 192];

    /// Glattes Rauschen ohne Periode: bei einem Sinusmuster passt auch eine
    /// Verschiebung um die Wellenlänge, die grobe Suche hätte kein eindeutiges Ziel.
    fn texture(p: Vec2) -> f32 {
        let corner = |c: Vec2| {
            let mut h = (c.x as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (c.y as i32 as u32).wrapping_mul(0x85EB_CA77);
            h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
            h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
            (h ^ (h >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let (c, f) = (p.floor(), p - p.floor());
        let w = f * f * (3.0 - 2.0 * f);
        let row = |y: f32| corner(c + Vec2::new(0.0, y)) * (1.0 - w.x) + corner(c + Vec2::new(1.0, y)) * w.x;
        row(0.0) * (1.0 - w.y) + row(1.0) * w.y
    }

    fn image(shift: Vec2, noise: f32) -> Vec<f32> {
        (0..SIZE[0] * SIZE[1])
            .map(|k| {
                let p = Vec2::new((k % SIZE[0]) as f32, (k / SIZE[0]) as f32) - shift;
                let flip = if (k / SIZE[0] + k).is_multiple_of(2) { noise } else { -noise };
                128.0 + 50.0 * texture(p / 9.0) + 30.0 * texture(p / 23.0) + flip
            })
            .collect()
    }

    fn mean(now: &[f32], before: &[f32]) -> (f32, f32) {
        let starts = vec![Start { shift: Vec2::ZERO, region: 2, hidden: false }; SIZE[0] / BLOCK * (SIZE[1] / BLOCK)];
        let b: Vec<_> = blocks(now, before, SIZE, &starts).into_iter().filter(|b| b.rest >= 0.0).collect();
        assert!(b.len() > 50);
        (b.iter().map(|b| b.rest).sum::<f32>() / b.len() as f32, b.iter().map(|b| b.jump).sum::<f32>() / b.len() as f32)
    }

    /// Schwarzer Clip aus so vielen Pixeln, ohne ffmpeg.
    #[cfg(unix)]
    fn clip(pixels: &str) -> Source {
        let child = std::process::Command::new("head")
            .args(["-c", pixels, "/dev/zero"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("head");
        Source::Video(child)
    }

    /// Ein abgebrochener Clip ergab sonst eine Tabelle aus dem Anfang der Fahrt.
    #[test]
    #[cfg(unix)]
    fn a_clip_that_ends_early_is_an_error() {
        let mut clip = clip("100");
        assert_eq!(clip.frame(0, [8, 8]).unwrap(), vec![0.0; 64]);
        assert!(clip.frame(1, [8, 8]).is_err());
    }

    #[test]
    fn a_folder_that_ends_early_is_an_error() {
        let dir = std::env::temp_dir().join(format!("rr-steady-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbImage::new(8, 8).save(dir.join("0000.png")).unwrap();
        let mut folder = Source::open(&dir, [8, 8], 60).unwrap();
        let (first, second) = (folder.frame(0, [8, 8]), folder.frame(1, [8, 8]));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first.unwrap().len(), 64);
        assert!(second.unwrap_err().to_string().contains("0001.png"));
    }

    /// Ein zu langer Clip zeigt etwas anderes als die Fahrt, außer `--to` kürzt ihn von hinten.
    #[test]
    #[cfg(unix)]
    fn a_clip_that_goes_on_is_noticed() {
        for (pixels, more) in [("64", false), ("128", true)] {
            let mut clip = clip(pixels);
            clip.frame(0, [8, 8]).unwrap();
            assert_eq!(clip.goes_on(1), more, "{pixels}");
        }
        for (line, may) in [("", false), ("--to 5", true), ("--from 2 --to 5", false), ("--from 0 --to 5", true)] {
            let words = line.split_whitespace().map(String::from);
            let args = Args::parse(words, "steady", 0, &["from", "to"]).unwrap();
            assert_eq!(may_go_on(&args).unwrap(), may, "{line}");
        }
    }

    /// Unbekannte Verschiebung innerhalb der Suche ist keine Unruhe, Rauschen
    /// und Helligkeitssprung sind es.
    #[test]
    fn unexplained_change_counts_and_motion_does_not() {
        let still = image(Vec2::ZERO, 0.0);
        let whole = mean(&image(Vec2::new(2.0, -3.0), 0.0), &still).0;
        assert!(whole < 0.5, "{whole}");
        let sub = mean(&image(Vec2::new(1.4, 0.3), 0.0), &still).0;
        assert!(sub < 1.5, "{sub}");
        let noisy = mean(&image(Vec2::ZERO, 4.0), &image(Vec2::ZERO, -4.0));
        assert!(noisy.0 > 2.0 * sub, "{noisy:?}");
        // Weit über die feine Suche hinaus (nahe Krone vor fernem Boden).
        // Median: am Rand liegt die Herkunft außerhalb des Bilds.
        let starts = vec![Start { shift: Vec2::ZERO, region: 2, hidden: false }; SIZE[0] / BLOCK * (SIZE[1] / BLOCK)];
        let moved = blocks(&image(Vec2::new(17.0, -10.0), 0.0), &still, SIZE, &starts);
        let mut rest: Vec<f32> = moved.iter().map(|b| b.rest).filter(|&r| r >= 0.0).collect();
        rest.sort_by(f32::total_cmp);
        assert!(rest[rest.len() / 2] < 0.5, "{}", rest[rest.len() / 2]);
        let brighter: Vec<f32> = still.iter().map(|v| v + 12.0).collect();
        assert!(mean(&brighter, &still).1 > POP);
    }

    #[test]
    fn camera_shift_is_predicted_from_bare_ground() {
        let ground = Ground::flat(0.0);
        let cam = |x: f32| Camera {
            world_from_camera: Mat4::from_translation(Vec3::new(x, 10.0, 0.0))
                * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            fov_y: std::f32::consts::FRAC_PI_2,
            near: 0.1,
            far: 100.0,
        };
        // Senkrecht von oben aus Höhe 10, 1 Einheit = 9,6 Pixel, Kamera nach rechts: Bild nach links.
        let s = starts(&ground, &cam(1.0), &cam(0.0), 100.0, SIZE);
        let mid = s[SIZE[1] / BLOCK / 2 * (SIZE[0] / BLOCK) + SIZE[0] / BLOCK / 2];
        assert!((mid.shift - Vec2::new(-9.6, 0.0)).length() < 0.05 && !mid.hidden, "{}", mid.shift);
    }
}
