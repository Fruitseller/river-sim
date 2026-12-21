//! `rr compare <godot.png> <rust.png> --out <ordner> [--name nah] [--markers <export>]`
//!
//! Schreibt `nebeneinander-<name>.jpg`, `ueberblendung-<name>.jpg` (50 %) und
//! misst den Projektionsversatz zweifach:
//!
//! 1. Im Bild: an Prüfpunkten wird ein Fenster des Godot-Bilds im Rust-Bild
//!    gesucht (normierte Kreuzkorrelation, Suchradius `--search` px, Subpixel
//!    per Parabel). Merkmal ist min(G, B) − R: Wasser, Meer und Himmel gibt
//!    es in beiden Bildern, Bäume und Texturen nur in Godot. Am saubersten
//!    gegen ein Rust-Bild mit `--set debug_view=1` (Albedo, ohne bläuliches
//!    Himmelslicht auf Schattenhängen). Prüfpunkte:
//!    ein 4×3-Raster und, mit `--markers`, markante Punkte der Szene (Gipfel,
//!    Küste, Fluss), über die Export-Kamera projiziert.
//! 2. Quer zu Kanten (mit `--markers`): an vielen Stellen der Flussmitte und
//!    der Küstenlinie ein Profil entlang der Bild-Normalen in beiden Bildern;
//!    Versatz = Schwerpunkt des Wassers (Fluss) bzw. Lage des Land-Meer-
//!    Übergangs (Küste), Rust minus Godot. Kanten legen nur diese Richtung
//!    fest; längs der Kante ist jeder Versatz unsichtbar.
//! 3. Analytisch (mit `--markers`, wenn das Manifest Godots
//!    `camera.projection` trägt): Weltpunkte mit Godots Matrix und mit der
//!    eigenen Projektion ins Bild, größte Pixel-Abweichung.
//!
//! Versatz = wohin ein Merkmal aus Godot im Rust-Bild gewandert ist.

use std::path::{Path, PathBuf};

use anyhow::Context;
use glam::Vec3;
use image::{Rgb, RgbImage};
use renderer::Camera;

use crate::Args;

pub fn run(args: &Args) -> anyhow::Result<()> {
    let [a, b] = [0, 1].map(|k| args.positional.get(k).cloned());
    let (a, b) = (a.context("godot.png fehlt")?, b.context("rust.png fehlt")?);
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let name = args.opt("name").unwrap_or("nah");
    let search: i32 = args.num("search", 15)?;
    let radius: i32 = args.num("patch", 80)?;
    std::fs::create_dir_all(&out)?;

    let godot = image::open(&a).with_context(|| a.clone())?.to_rgb8();
    let mut rust = image::open(&b).with_context(|| b.clone())?.to_rgb8();
    let (w, h) = godot.dimensions();
    if rust.dimensions() != (w, h) {
        eprintln!("Größen verschieden ({:?} vs {:?}), Rust-Bild wird skaliert", rust.dimensions(), (w, h));
        rust = image::imageops::resize(&rust, w, h, image::imageops::FilterType::Triangle);
    }

    let mut side = RgbImage::new(w * 2, h);
    image::imageops::replace(&mut side, &godot, 0, 0);
    image::imageops::replace(&mut side, &rust, w as i64, 0);
    save_jpg(&side, &out.join(format!("nebeneinander-{name}.jpg")))?;

    // Prüfpunkte.
    let mut points: Vec<(String, f32, f32)> = Vec::new();
    for j in 0..3 {
        for i in 0..4 {
            points.push((
                format!("raster {i},{j}"),
                (i as f32 + 0.5) / 4.0 * w as f32,
                (j as f32 + 0.5) / 3.0 * h as f32,
            ));
        }
    }
    let mut analytic = String::new();
    let mut scene = None;
    if let Some(dir) = args.opt("markers") {
        let s = scene::Scene::load(dir)?;
        points.extend(scene_markers(&s, [w, h])?);
        analytic = analytic_check(&s, [w, h])?;
        scene = Some(s);
    }

    let ga = box_blur(&blueness(&godot), w as usize, h as usize, 3);
    let gb = box_blur(&blueness(&rust), w as usize, h as usize, 3);
    if args.opt("features").is_some() {
        // Merkmalsbilder zur Kontrolle des Vergleichs.
        for (tag, f) in [("godot", &ga), ("rust", &gb)] {
            let img =
                image::GrayImage::from_fn(w, h, |x, y| image::Luma([(f[(y * w + x) as usize] * 6.0).min(255.0) as u8]));
            img.save(out.join(format!("merkmal-{tag}-{name}.png")))?;
        }
    }
    let mut blend = RgbImage::from_fn(w, h, |x, y| {
        let (p, q) = (godot.get_pixel(x, y).0, rust.get_pixel(x, y).0);
        Rgb([0, 1, 2].map(|c| ((p[c] as u16 + q[c] as u16) / 2) as u8))
    });

    let mut report = format!(
        "Projektionsversatz {name}: Godot {a} gegen Rust {b}\nFenster ±{radius} px, Suche ±{search} px; dx/dy = Lage im Rust-Bild minus Lage im Godot-Bild\n\n{:<22} {:>8} {:>8} {:>7} {:>7} {:>6}\n",
        "Punkt", "x", "y", "dx", "dy", "NCC"
    );
    let mut good = Vec::new();
    for (label, x, y) in &points {
        let (cx, cy) = (*x as i32, *y as i32);
        if cx < radius + search
            || cy < radius + search
            || cx >= w as i32 - radius - search
            || cy >= h as i32 - radius - search
        {
            report.push_str(&format!("{label:<22} {x:>8.1} {y:>8.1}   (zu nah am Rand)\n"));
            continue;
        }
        match match_patch(&ga, &gb, w as i32, cx, cy, radius, search) {
            Some((dx, dy, score))
                if score > -1.0 && dx.abs() < search as f32 - 0.5 && dy.abs() < search as f32 - 0.5 =>
            {
                report.push_str(&format!("{label:<22} {x:>8.1} {y:>8.1} {dx:>7.2} {dy:>7.2} {score:>6.3}\n"));
                cross(&mut blend, cx, cy, Rgb([0, 255, 0]));
                cross(&mut blend, (*x + dx) as i32, (*y + dy) as i32, Rgb([255, 0, 0]));
                if score > 0.5 {
                    good.push((dx, dy));
                }
            }
            Some(_) => report.push_str(&format!("{label:<22} {x:>8.1} {y:>8.1}   (Maximum am Suchrand, unsicher)\n")),
            None => report.push_str(&format!("{label:<22} {x:>8.1} {y:>8.1}   (kein Muster)\n")),
        }
    }
    if !good.is_empty() {
        let n = good.len() as f32;
        let (mx, my) = good.iter().fold((0.0, 0.0), |s, d| (s.0 + d.0 / n, s.1 + d.1 / n));
        let max = good.iter().map(|d| d.0.hypot(d.1)).fold(0.0f32, f32::max);
        report.push_str(&format!(
            "\nPunkte mit NCC > 0.5: {}; mittlerer Versatz ({mx:.2}, {my:.2}) px, größter Betrag {max:.2} px\n",
            good.len()
        ));
    }
    if let Some(scene) = &scene {
        report.push_str(&profile_report(scene, &ga, &gb, [w, h])?);
    }
    report.push_str(&analytic);
    save_jpg(&blend, &out.join(format!("ueberblendung-{name}.jpg")))?;
    std::fs::write(out.join(format!("versatz-{name}.txt")), &report)?;
    print!("{report}");
    Ok(())
}

/// `rr side`: zwei Bilder nebeneinander, jedes auf `--width` verkleinert.
pub fn side(args: &Args) -> anyhow::Result<()> {
    let out = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let width: u32 = args.num("width", 1600)?;
    let [a, b] = args.positional.as_slice() else { anyhow::bail!("zwei Bilder erwartet") };
    let load = |p: &String| -> anyhow::Result<RgbImage> {
        let img = image::open(p).with_context(|| p.clone())?.to_rgb8();
        let height = (img.height() as u64 * width as u64 / img.width() as u64) as u32;
        Ok(image::imageops::resize(&img, width, height, image::imageops::FilterType::CatmullRom))
    };
    let (a, b) = (load(a)?, load(b)?);
    let mut sheet = RgbImage::new(2 * width, a.height().max(b.height()));
    image::imageops::replace(&mut sheet, &a, 0, 0);
    image::imageops::replace(&mut sheet, &b, width as i64, 0);
    save_jpg(&sheet, &out)
}

fn save_jpg(img: &RgbImage, path: &Path) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(file, 90).encode_image(img)?;
    println!("{}", path.display());
    Ok(())
}

fn cross(img: &mut RgbImage, x: i32, y: i32, c: Rgb<u8>) {
    let (w, h) = img.dimensions();
    for d in -14..=14 {
        for t in -1..=1 {
            for (px, py) in [(x + d, y + t), (x + t, y + d)] {
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    img.put_pixel(px as u32, py as u32, c);
                }
            }
        }
    }
}

/// „Wasser-Merkmal“ je Pixel: min(G, B) − R über einer Schwelle von 25,
/// begrenzt auf 0…40. Hebt Wasser, Meer und Himmel hervor; Grün, Sand und
/// Godots graublauer Fels und Schatten (Abstand meist < 25) bleiben 0.
fn blueness(img: &RgbImage) -> Vec<f32> {
    img.pixels().map(|p| (p[1].min(p[2]) as f32 - p[0] as f32 - 25.0).clamp(0.0, 40.0)).collect()
}

/// Kastenfilter (Radius r, zweimal separabel): nimmt Baum- und Texturdetail
/// aus Godot, das es im Platzhalter-Bild nicht gibt.
fn box_blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
        let at = |o: usize, i: usize| if horizontal { o * w + i } else { i * w + o };
        for o in 0..outer {
            for i in 0..inner {
                let (lo, hi) = (i.saturating_sub(r), (i + r).min(inner - 1));
                out[at(o, i)] = (lo..=hi).map(|k| src[at(o, k)]).sum::<f32>() / (hi - lo + 1) as f32;
            }
        }
        out
    };
    pass(&pass(v, true), false)
}

/// Weltpunkte des Höhenfelds (Raster) mit Godots Projektionsmatrix und mit
/// `Camera::project` ins Bild; größte Abweichung in Pixeln.
fn analytic_check(scene: &scene::Scene, size: [u32; 2]) -> anyhow::Result<String> {
    let c = &scene.manifest.camera;
    let Some(p) = c.projection else {
        return Ok("\nAnalytisch: Manifest ohne camera.projection, übersprungen\n".into());
    };
    let godot_proj = glam::Mat4::from_cols_array(&p);
    let cam = Camera::from_scene(c);
    let view = cam.view();
    let w = &scene.manifest.world;
    let h = scene.buffer("heights")?.f32s()?;
    let (mut max, mut count) = (0.0f32, 0);
    for j in (0..w.n).step_by(7) {
        for i in (0..w.n).step_by(7) {
            let q = Vec3::new(
                w.grid_origin[0] + i as f32 * w.cell,
                h[j * w.n + i] * w.height_scale,
                w.grid_origin[1] + j as f32 * w.cell,
            );
            let clip = godot_proj * view * q.extend(1.0);
            let Some((x, y, _)) = cam.project(q, size) else { continue };
            if clip.w <= 0.0 || x < 0.0 || y < 0.0 || x > size[0] as f32 || y > size[1] as f32 {
                continue;
            }
            let gx = (clip.x / clip.w * 0.5 + 0.5) * size[0] as f32;
            let gy = (0.5 - clip.y / clip.w * 0.5) * size[1] as f32;
            max = max.max((gx - x).hypot(gy - y));
            count += 1;
        }
    }
    Ok(format!(
        "\nAnalytisch: {count} Geländepunkte im Bild, Godots Projektionsmatrix gegen Camera::project: größte Abweichung {max:.4} px\n"
    ))
}

/// Sucht das Fenster um (cx, cy) aus `a` in `b`; liefert Versatz und NCC.
fn match_patch(a: &[f32], b: &[f32], w: i32, cx: i32, cy: i32, r: i32, s: i32) -> Option<(f32, f32, f32)> {
    let patch = |img: &[f32], ox: i32, oy: i32| -> Vec<f32> {
        let mut v = Vec::with_capacity(((2 * r + 1) * (2 * r + 1)) as usize);
        for y in oy - r..=oy + r {
            v.extend_from_slice(&img[(y * w + ox - r) as usize..=(y * w + ox + r) as usize]);
        }
        v
    };
    let normalize = |v: &mut Vec<f32>| -> bool {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
        if var < 1.0 {
            return false;
        }
        let sd = var.sqrt();
        v.iter_mut().for_each(|x| *x = (*x - mean) / sd);
        true
    };
    let mut pa = patch(a, cx, cy);
    if !normalize(&mut pa) {
        return None;
    }
    let side = (2 * s + 1) as usize;
    let mut scores = vec![f32::MIN; side * side];
    for dy in -s..=s {
        for dx in -s..=s {
            let mut pb = patch(b, cx + dx, cy + dy);
            if normalize(&mut pb) {
                let ncc = pa.iter().zip(&pb).map(|(x, y)| x * y).sum::<f32>() / pa.len() as f32;
                scores[((dy + s) as usize) * side + (dx + s) as usize] = ncc;
            }
        }
    }
    let (best, &score) = scores.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1))?;
    let (bx, by) = ((best % side) as i32, (best / side) as i32);
    // Subpixel: Parabel durch die Nachbarn (nicht am Suchrand).
    let sub = |m: f32, c: f32, p: f32| {
        let d = m - 2.0 * c + p;
        if d.abs() > 1e-6 { 0.5 * (m - p) / d } else { 0.0 }
    };
    let at = |x: i32, y: i32| scores[(y as usize) * side + x as usize];
    let fx = if bx > 0 && bx < 2 * s { sub(at(bx - 1, by), score, at(bx + 1, by)) } else { 0.0 };
    let fy = if by > 0 && by < 2 * s { sub(at(bx, by - 1), score, at(bx, by + 1)) } else { 0.0 };
    Some(((bx - s) as f32 + fx, (by - s) as f32 + fy, score))
}

/// Markante Punkte aus der Szene, projiziert über die Export-Kamera; nur
/// sichtbare (Strahl zur Kamera nicht vom Höhenfeld verdeckt).
fn scene_markers(scene: &scene::Scene, size: [u32; 2]) -> anyhow::Result<Vec<(String, f32, f32)>> {
    let cam = Camera::from_scene(&scene.manifest.camera);
    let w = &scene.manifest.world;
    let n = w.n;
    let h = scene.buffer("heights")?.f32s()?;
    let world = |i: usize, j: usize| {
        Vec3::new(
            w.grid_origin[0] + i as f32 * w.cell,
            h[j * n + i] * w.height_scale,
            w.grid_origin[1] + j as f32 * w.cell,
        )
    };
    let height_at = |x: f32, z: f32| -> Option<f32> {
        let (fi, fj) = ((x - w.grid_origin[0]) / w.cell, (z - w.grid_origin[1]) / w.cell);
        if fi < 0.0 || fj < 0.0 || fi >= (n - 1) as f32 || fj >= (n - 1) as f32 {
            return None;
        }
        let (i, j) = (fi as usize, fj as usize);
        let (tx, tz) = (fi.fract(), fj.fract());
        let v = |i, j| h[j * n + i];
        let top = v(i, j) * (1.0 - tx) + v(i + 1, j) * tx;
        let bot = v(i, j + 1) * (1.0 - tx) + v(i + 1, j + 1) * tx;
        Some((top * (1.0 - tz) + bot * tz) * w.height_scale)
    };
    let eye = cam.position();
    let visible = |p: Vec3| -> bool {
        // Erst ab zwei Zellen Abstand prüfen: Wasser liegt knapp unter dem
        // interpolierten Gelände seiner eigenen Zelle.
        let len = (eye - p).length();
        let steps = 400;
        (1..steps).all(|k| {
            let t = k as f32 / steps as f32;
            let q = p + (eye - p) * t;
            t * len < 2.0 * w.cell || height_at(q.x, q.z).is_none_or(|g| q.y > g - 0.02)
        })
    };
    let inside = |p: Vec3| -> Option<(f32, f32)> {
        let (x, y, _) = cam.project(p, size)?;
        let m = 0.08;
        (x > size[0] as f32 * m
            && x < size[0] as f32 * (1.0 - m)
            && y > size[1] as f32 * m
            && y < size[1] as f32 * (1.0 - m))
            .then_some((x, y))
    };
    let center = (size[0] as f32 * 0.5, size[1] as f32 * 0.5);
    let dist_c = |(x, y): (f32, f32)| (x - center.0).hypot(y - center.1);
    let mut out = Vec::new();

    // Gipfel: höchste sichtbare Zelle im Bild (Raster 4 Zellen).
    let mut peak: Option<(f32, (f32, f32))> = None;
    for j in (1..n - 1).step_by(4) {
        for i in (1..n - 1).step_by(4) {
            let p = world(i, j);
            if peak.is_some_and(|(y, _)| p.y <= y) {
                continue;
            }
            if let Some(px) = inside(p).filter(|_| visible(p)) {
                peak = Some((p.y, px));
            }
        }
    }
    if let Some((_, (x, y))) = peak {
        out.push(("gipfel".into(), x, y));
    }

    // Küste: Land-Zelle mit Meeres-Nachbar, nächst der Bildmitte.
    let sea = w.sea_level;
    let mut coast: Option<(f32, (f32, f32))> = None;
    for j in (1..n - 1).step_by(2) {
        for i in (1..n - 1).step_by(2) {
            let v = h[j * n + i];
            let shore = v >= sea
                && [h[j * n + i - 1], h[j * n + i + 1], h[(j - 1) * n + i], h[(j + 1) * n + i]]
                    .iter()
                    .any(|&u| u < sea);
            if !shore {
                continue;
            }
            let mut p = world(i, j);
            p.y = sea * w.height_scale;
            if let Some(px) = inside(p).filter(|_| visible(p))
                && coast.is_none_or(|(d, _)| dist_c(px) < d)
            {
                coast = Some((dist_c(px), px));
            }
        }
    }
    if let Some((_, (x, y))) = coast {
        out.push(("kueste".into(), x, y));
    }

    // Fluss: Band-Mitte als Mittelpunkt eines Kantenpaars (uv.x 0 und 1 bei
    // gleicher Bogenlänge uv.y), nahe Bildmitte, links und rechts davon.
    if let (Ok(verts), Ok(uvs)) = (scene.buffer("ribbon_verts"), scene.buffer("ribbon_uvs")) {
        let (verts, uvs) = (verts.f32s()?, uvs.f32s()?);
        let vert = |k: usize| Vec3::new(verts[3 * k], verts[3 * k + 1], verts[3 * k + 2]);
        let mut best: [Option<(f32, (f32, f32))>; 3] = [None; 3];
        let targets = [center, (size[0] as f32 * 0.25, center.1), (size[0] as f32 * 0.75, center.1)];
        for k in 0..verts.len() / 3 - 1 {
            let pair = uvs[2 * k] == 0.0 && uvs[2 * k + 2] == 1.0 && (uvs[2 * k + 1] - uvs[2 * k + 3]).abs() < 1e-4;
            if !pair {
                continue;
            }
            let p = (vert(k) + vert(k + 1)) * 0.5;
            let Some(px) = inside(p) else { continue };
            for (t, slot) in targets.iter().zip(best.iter_mut()) {
                let d = (px.0 - t.0).hypot(px.1 - t.1);
                if slot.is_none_or(|(bd, _)| d < bd) && visible(p) {
                    *slot = Some((d, px));
                }
            }
        }
        for (label, slot) in ["fluss mitte", "fluss links", "fluss rechts"].iter().zip(best) {
            if let Some((_, (x, y))) = slot {
                out.push((label.to_string(), x, y));
            }
        }
    }
    Ok(out)
}

/// Wert eines Merkmalsbilds an (x, y), bilinear; außerhalb `None`.
fn sample(f: &[f32], size: [u32; 2], x: f32, y: f32) -> Option<f32> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
        return None;
    }
    let (i, j) = (x as usize, y as usize);
    let (tx, ty) = (x.fract(), y.fract());
    let v = |i: usize, j: usize| f[j * w + i];
    Some(
        (v(i, j) * (1.0 - tx) + v(i + 1, j) * tx) * (1.0 - ty) + (v(i, j + 1) * (1.0 - tx) + v(i + 1, j + 1) * tx) * ty,
    )
}

const PROFILE_HALF: i32 = 40;

fn profile(f: &[f32], size: [u32; 2], p: (f32, f32), n: (f32, f32)) -> Option<Vec<f32>> {
    (-PROFILE_HALF..=PROFILE_HALF).map(|t| sample(f, size, p.0 + n.0 * t as f32, p.1 + n.1 * t as f32)).collect()
}

/// Schwerpunkt (in px längs der Normalen) eines Profils; nur mit genug Masse.
fn centroid(v: &[f32]) -> Option<f32> {
    let m: f32 = v.iter().sum();
    (m > 40.0).then(|| v.iter().enumerate().map(|(k, x)| (k as i32 - PROFILE_HALF) as f32 * x).sum::<f32>() / m)
}

/// Erster Übergang Land → Meer: Profil läuft von Land (t < 0) zum Meer.
fn crossing(v: &[f32]) -> Option<f32> {
    let max = v.iter().copied().fold(0.0f32, f32::max);
    if max < 10.0 {
        return None;
    }
    let half = max * 0.5;
    let k = v.windows(2).position(|w| w[0] < half && w[1] >= half)?;
    let t = (half - v[k]) / (v[k + 1] - v[k]);
    Some((k as i32 - PROFILE_HALF) as f32 + t)
}

fn profile_report(scene: &scene::Scene, ga: &[f32], gb: &[f32], size: [u32; 2]) -> anyhow::Result<String> {
    let cam = Camera::from_scene(&scene.manifest.camera);
    let w = &scene.manifest.world;
    let n = w.n;
    let h = scene.buffer("heights")?.f32s()?;
    let margin = PROFILE_HALF as f32 + 2.0;
    let inside =
        |x: f32, y: f32| x > margin && y > margin && x < size[0] as f32 - margin && y < size[1] as f32 - margin;
    // Bild-Normale aus zwei Weltpunkten (a → b quer zur Kante).
    type Px = (f32, f32);
    let screen = |a: Vec3, b: Vec3| -> Option<(Px, Px, f32)> {
        let (ax, ay, _) = cam.project(a, size)?;
        let (bx, by, _) = cam.project(b, size)?;
        let len = (bx - ax).hypot(by - ay);
        (len > 1e-3 && inside(ax, ay)).then(|| ((ax, ay), ((bx - ax) / len, (by - ay) / len), len))
    };
    let mut out = String::from("\nQuerprofile (Versatz längs der Bild-Normalen, Rust minus Godot):\n");

    // Fluss: Kantenpaare (uv.x 0/1, gleiches uv.y), Normale von links nach rechts.
    let mut river = Vec::new();
    if let (Ok(verts), Ok(uvs)) = (scene.buffer("ribbon_verts"), scene.buffer("ribbon_uvs")) {
        let (verts, uvs) = (verts.f32s()?, uvs.f32s()?);
        let vert = |k: usize| Vec3::new(verts[3 * k], verts[3 * k + 1], verts[3 * k + 2]);
        for k in (0..verts.len() / 3 - 1).step_by(3) {
            if !(uvs[2 * k] == 0.0 && uvs[2 * k + 2] == 1.0 && (uvs[2 * k + 1] - uvs[2 * k + 3]).abs() < 1e-4) {
                continue;
            }
            let (l, r) = (vert(k), vert(k + 1));
            let c = (l + r) * 0.5;
            let Some((p, nrm, width)) = screen(c, r) else { continue };
            // Band im Bild mindestens 8 px breit (Halbbreite ≥ 4), höchstens das halbe Profil.
            if !(4.0..PROFILE_HALF as f32 * 0.5).contains(&width) {
                continue;
            }
            let (Some(pa), Some(pb)) = (profile(ga, size, p, nrm), profile(gb, size, p, nrm)) else { continue };
            if let (Some(ca), Some(cb)) = (centroid(&pa), centroid(&pb)) {
                river.push(cb - ca);
            }
        }
    }
    out.push_str(&summary("Flussmitte", &mut river));

    // Küste: Landzelle mit Meeresnachbar, Normale bergab (Land → Meer).
    let mut coast = Vec::new();
    let sea = w.sea_level;
    let at = |i: usize, j: usize| h[j * n + i];
    for j in (2..n - 2).step_by(3) {
        for i in (2..n - 2).step_by(3) {
            let v = at(i, j);
            if v < sea || [at(i - 1, j), at(i + 1, j), at(i, j - 1), at(i, j + 1)].iter().all(|&u| u >= sea) {
                continue;
            }
            let g = glam::Vec2::new(at(i + 1, j) - at(i - 1, j), at(i, j + 1) - at(i, j - 1));
            if g.length() < 1e-6 {
                continue;
            }
            let d = -g.normalize() * w.cell;
            let p = Vec3::new(
                w.grid_origin[0] + i as f32 * w.cell,
                sea * w.height_scale,
                w.grid_origin[1] + j as f32 * w.cell,
            );
            let Some((px, nrm, _)) = screen(p, p + Vec3::new(d.x, 0.0, d.y)) else { continue };
            let (Some(pa), Some(pb)) = (profile(ga, size, px, nrm), profile(gb, size, px, nrm)) else { continue };
            if let (Some(ca), Some(cb)) = (crossing(&pa), crossing(&pb)) {
                coast.push(cb - ca);
            }
        }
    }
    out.push_str(&summary("Küstenlinie", &mut coast));
    Ok(out)
}

fn summary(label: &str, v: &mut [f32]) -> String {
    if v.is_empty() {
        return format!("  {label:<12} keine auswertbaren Stellen\n");
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let median = v[v.len() / 2];
    let mut abs: Vec<f32> = v.iter().map(|x| x.abs()).collect();
    abs.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f32| abs[((abs.len() as f32 * p) as usize).min(abs.len() - 1)];
    format!(
        "  {label:<12} {:>5} Stellen: Median {median:+.2} px, |Versatz| Median {:.2} px, p90 {:.2} px\n",
        v.len(),
        q(0.5),
        q(0.9)
    )
}
