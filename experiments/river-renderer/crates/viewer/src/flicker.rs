//! `rr flicker`: beziffert zeitliche Instabilität auf einer Kamerafahrt.
//!
//! Je Bildpaar wird das Vorbild über die Bewegungsvektoren auf das jetzige Bild
//! gezogen und die Luminanz verglichen (sRGB-kodiert, 0…255, also in dem Raum,
//! den man sieht), getrennt nach Flächen-Klasse, ohne frisch aufgedeckte
//! Stellen. Bewegung, Abstand und Klasse kommen aus einem eigenen, nativen
//! G-Buffer ohne Jitter, sind also für jeden geprüften Stand dieselben.
//!
//! - `rest`: |Bild − gezogenes Vorbild|. Enthält auch den Verlust durch das
//!   Umtasten; die Vergleichszeile der Referenz sagt, wie viel davon unvermeidbar ist.
//! - `flimmern` (mit `--reference N`): um wie viel sich das Bild je Pixel STÄRKER
//!   ändert als die Referenz (N gemittelte Bilder je Kamera) an derselben Stelle.
//!   Was sich zu Recht ändert, zählt nicht, bloße Unschärfe auch nicht.
//! - `fehler` (mit `--reference N`): Abstand zum Referenzbild selbst (RMSE),
//!   Schmieren und Verlust an Schärfe eingeschlossen.
//!
//! `--frames ordner` prüft eine fremde Bildfolge `NNNN.png` (z. B. Godot auf
//! derselben Fahrt) statt des eigenen Bilds.

use std::path::{Path, PathBuf};

use anyhow::Context;
use glam::Vec3;
use renderer::passes::probe::FORWARD;
use renderer::{Camera, Offscreen, Renderer};

use crate::Args;
use crate::path::Fahrt;

const GROUPS: usize = FORWARD as usize + 1;
/// Ab hier (von 255) fällt ein Sprung im Bewegtbild auf.
pub const VISIBLE: f32 = 8.0;

/// Bild als Luminanz 0…255 samt Prüfwerten.
struct Frame {
    luma: Vec<f32>,
    /// Luminanz der Referenz, leer ohne `--reference`.
    reference: Vec<f32>,
    /// Bewegung uv, Abstand, Klasse.
    probe: Vec<[f32; 4]>,
    camera: Camera,
}

pub fn luma(rgba: &[u8]) -> Vec<f32> {
    rgba.as_chunks::<4>().0.iter().map(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32).collect()
}

#[derive(Clone, Copy, Default)]
struct Sums {
    pixels: f64,
    skipped: f64,
    abs: f64,
    visible: f64,
    flicker_abs: f64,
    flicker_visible: f64,
    error2: f64,
}

impl Sums {
    fn add(&mut self, o: &Sums) {
        self.pixels += o.pixels;
        self.skipped += o.skipped;
        self.abs += o.abs;
        self.visible += o.visible;
        self.flicker_abs += o.flicker_abs;
        self.flicker_visible += o.flicker_visible;
        self.error2 += o.error2;
    }
}

/// Catmull-Rom an `(x, y)` in Pixelkoordinaten (Mitte = +0,5).
pub fn cubic(img: &[f32], size: [usize; 2], x: f32, y: f32) -> f32 {
    let weights = |f: f32| {
        [
            f * (-0.5 + f * (1.0 - 0.5 * f)),
            1.0 + f * f * (-2.5 + 1.5 * f),
            f * (0.5 + f * (2.0 - 1.5 * f)),
            f * f * (-0.5 + 0.5 * f),
        ]
    };
    let (px, py) = (x - 0.5, y - 0.5);
    let (bx, by) = (px.floor(), py.floor());
    let (wx, wy) = (weights(px - bx), weights(py - by));
    let mut out = 0.0;
    for (j, wy) in wy.iter().enumerate() {
        let row = (by as i64 + j as i64 - 1).clamp(0, size[1] as i64 - 1) as usize * size[0];
        for (i, wx) in wx.iter().enumerate() {
            out += img[row + (bx as i64 + i as i64 - 1).clamp(0, size[0] as i64 - 1) as usize] * wx * wy;
        }
    }
    out
}

/// Vergleicht zwei Bilder; `map` bekommt den Rest je Pixel (NaN = ausgenommen).
fn compare(now: &Frame, before: &Frame, size: [usize; 2], map: &mut [f32]) -> [Sums; GROUPS] {
    let [w, h] = size;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let rows = h.div_ceil(threads);
    let half = (now.camera.fov_y * 0.5).tan();
    let back = before.camera.view() * now.camera.world_from_camera;
    let has_reference = !now.reference.is_empty();
    let mut total = [Sums::default(); GROUPS];
    std::thread::scope(|scope| {
        let jobs: Vec<_> = map
            .chunks_mut(rows * w)
            .enumerate()
            .map(|(part, map)| {
                scope.spawn(move || {
                    let mut sums = [Sums::default(); GROUPS];
                    for (o, m) in map.iter_mut().enumerate() {
                        let k = part * rows * w + o;
                        let (x, y) = ((k % w) as f32 + 0.5, (k / w) as f32 + 0.5);
                        let [mu, mv, z, class] = now.probe[k];
                        let s = &mut sums[class as usize % GROUPS];
                        *m = f32::NAN;
                        if has_reference {
                            s.error2 += (now.luma[k] - now.reference[k]).powi(2) as f64;
                        }
                        let (qx, qy) = (x - mu * w as f32, y - mv * h as f32);
                        // Abstand desselben Punkts im Vorbild (ruhende Fläche).
                        let ray = Vec3::new(
                            (2.0 * x / w as f32 - 1.0) * half * w as f32 / h as f32,
                            (1.0 - 2.0 * y / h as f32) * half,
                            -1.0,
                        );
                        let expected = -back.transform_point3(ray * z).z;
                        if !seen_before(&before.probe, size, qx, qy, z, expected) {
                            s.skipped += 1.0;
                            continue;
                        }
                        s.pixels += 1.0;
                        let old = cubic(&before.luma, size, qx, qy);
                        let rest = (now.luma[k] - old).abs();
                        *m = rest;
                        s.abs += rest as f64;
                        s.visible += (rest > VISIBLE) as u32 as f64;
                        if has_reference {
                            let rightful = now.reference[k] - cubic(&before.reference, size, qx, qy);
                            let flicker = (rest - rightful.abs()).max(0.0);
                            *m = flicker;
                            s.flicker_abs += flicker as f64;
                            s.flicker_visible += (flicker > VISIBLE) as u32 as f64;
                        }
                    }
                    sums
                })
            })
            .collect();
        for job in jobs {
            for (t, s) in total.iter_mut().zip(job.join().expect("Rechenfaden")) {
                t.add(&s);
            }
        }
    });
    total
}

/// Lag der Punkt schon im Vorbild offen? Ein Nachbar (3×3) im passenden Abstand
/// genügt, sonst fiele dünne Geometrie ganz aus der Messung.
fn seen_before(probe: &[[f32; 4]], [w, h]: [usize; 2], x: f32, y: f32, z: f32, expected: f32) -> bool {
    if x < 1.0 || y < 1.0 || x > w as f32 - 1.0 || y > h as f32 - 1.0 {
        return false;
    }
    (-1i64..=1).any(|dy| {
        (-1i64..=1).any(|dx| {
            let i = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
            let j = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
            let old = probe[j * w + i][2];
            if z == 0.0 { old == 0.0 } else { (old - expected).abs() < 0.03 * expected }
        })
    })
}

fn group_name(k: usize) -> &'static str {
    match k as u32 {
        0 => "himmel",
        FORWARD => "wasser (forward)",
        _ => renderer::targets::CLASSES.get(k).map_or("?", |c| c.0),
    }
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let _lock = crate::lock::heavy()?;
    let (gpu, mut renderer, offscreen, lens) = crate::offscreen_renderer(args)?;
    let mut fahrt = Fahrt::load(args, renderer.scene())?;
    // `--max` Bilder in Folge genügen je Abschnitt; Vorgabe: alles.
    fahrt.frames.truncate(args.num("max", usize::MAX)?);
    let samples: u32 = args.num("reference", 0)?;
    let foreign = args.opt("frames").map(PathBuf::from);
    let size = renderer.size();
    let dims = size.map(|v| v as usize);

    // Zweiter Renderer: gleiche Schalter, aber nativ, ohne TAAU und Optik.
    let mut plain = args.switches()?;
    for s in ["taa=0", "render_scale=1", "jitter=0", "water_sim_budget=0"] {
        plain.set_from_arg(s).map_err(anyhow::Error::msg)?;
    }
    let mut truth = Renderer::new(&gpu, args.scene()?, plain, &args.shader_dir(), Offscreen::FORMAT, size)?;
    let truth_target = Offscreen::new(&gpu.device, size);

    let dt = 1.0 / fahrt.fps as f32;
    crate::settle(&gpu, &mut renderer, &fahrt.frames[0].camera(&lens), 0.0, &offscreen);
    let mut sums = [Sums::default(); GROUPS];
    let mut floor = [Sums::default(); GROUPS];
    let mut heat = vec![0f32; dims[0] * dims[1]];
    let mut heat_count = vec![0f32; dims[0] * dims[1]];
    let mut rest = vec![0f32; dims[0] * dims[1]];
    let mut before: Option<Frame> = None;
    for (f, o) in fahrt.frames.iter().enumerate() {
        let (camera, time) = (o.camera(&lens), f as f32 * dt);
        // Erst ohne Mittelung: so ist das Vorbild die Kamera des letzten Bilds.
        truth.focus = o.dist;
        truth.stop_accumulation();
        truth.render(&gpu, &camera, time, dt, &truth_target.view);
        let probe = truth.probe(&gpu);
        let reference = if samples > 0 {
            truth.start_accumulation();
            for _ in 0..samples {
                truth.render(&gpu, &camera, time, dt, &truth_target.view);
            }
            luma(&truth_target.read(&gpu))
        } else {
            Vec::new()
        };
        let image = match &foreign {
            Some(dir) => load(&dir.join(format!("{f:04}.png")), size)?,
            None => {
                renderer.focus = o.dist;
                renderer.render(&gpu, &camera, time, dt, &offscreen.view);
                luma(&offscreen.read(&gpu))
            }
        };
        let now = Frame { luma: image, reference, probe, camera };
        if let Some(before) = &before {
            for (s, n) in sums.iter_mut().zip(compare(&now, before, dims, &mut rest)) {
                s.add(&n);
            }
            for ((h, c), r) in heat.iter_mut().zip(&mut heat_count).zip(&rest) {
                if !r.is_nan() {
                    *h += r;
                    *c += 1.0;
                }
            }
            if samples > 0 {
                // Unvermeidbarer Anteil: die Referenzfolge gegen sich selbst.
                let only = |f: &Frame| Frame {
                    luma: f.reference.clone(),
                    reference: Vec::new(),
                    probe: f.probe.clone(),
                    camera: f.camera,
                };
                for (s, n) in floor.iter_mut().zip(compare(&only(&now), &only(before), dims, &mut rest)) {
                    s.add(&n);
                }
            }
        }
        before = Some(now);
    }

    let pairs = fahrt.frames.len() as f64 - 1.0;
    anyhow::ensure!(pairs > 0.0, "mindestens zwei Bilder nötig");
    println!(
        "Flimmern auf `{}`: {} Bildpaare, {}×{}, intern {:?} | {}",
        fahrt.name,
        pairs,
        size[0],
        size[1],
        renderer.internal_size(),
        foreign.as_ref().map_or_else(|| renderer.switches.describe(), |d| format!("Bildfolge {}", d.display())),
    );
    println!("  Luminanz 0…255; `sichtbar` = Anteil der Pixel mit Sprung > {VISIBLE}");
    println!(
        "  {:<18}{:>8}{:>9}{:>8}{:>10}{:>11}{:>10}{:>11}{:>9}",
        "Klasse", "Bild %", "verdeckt%", "rest", "sichtbar%", "rest(Ref)", "flimmern", "sichtbar%", "fehler"
    );
    let mut rows = Vec::new();
    let all = (dims[0] * dims[1]) as f64 * pairs;
    let mut whole = (Sums::default(), Sums::default());
    for (s, f) in sums.iter().zip(&floor) {
        whole.0.add(s);
        whole.1.add(f);
    }
    let named = (0..GROUPS).map(|k| (group_name(k), sums[k], floor[k]));
    for (name, s, f) in named.chain([("gesamt", whole.0, whole.1)]) {
        let seen = s.pixels + s.skipped;
        if seen == 0.0 {
            continue;
        }
        let p = s.pixels.max(1.0);
        let row = [
            100.0 * seen / all,
            100.0 * s.skipped / seen,
            s.abs / p,
            100.0 * s.visible / p,
            f.abs / f.pixels.max(1.0),
            s.flicker_abs / p,
            100.0 * s.flicker_visible / p,
            (s.error2 / seen).sqrt(),
        ];
        let show = |v: f64, needs_reference: bool, width: usize| {
            if needs_reference && samples == 0 { format!("{:>width$}", "–") } else { format!("{v:>width$.3}") }
        };
        println!(
            "  {name:<18}{:>8.2}{:>9.2}{}{}{}{}{}{}",
            row[0],
            row[1],
            show(row[2], false, 8),
            show(row[3], false, 10),
            show(row[4], true, 11),
            show(row[5], true, 10),
            show(row[6], true, 11),
            show(row[7], true, 9)
        );
        rows.push(serde_json::json!({
            "class": name, "image_percent": row[0], "disoccluded_percent": row[1], "residual": row[2],
            "residual_visible_percent": row[3], "residual_reference": (samples > 0).then_some(row[4]),
            "flicker": (samples > 0).then_some(row[5]), "flicker_visible_percent": (samples > 0).then_some(row[6]),
            "rmse": (samples > 0).then_some(row[7]),
        }));
    }
    if let Some(file) = args.opt("json") {
        let json = serde_json::json!({
            "path": fahrt.name, "fps": fahrt.fps, "pairs": pairs, "output": size,
            "internal": renderer.internal_size(), "reference_samples": samples,
            "source": foreign.map_or("rr".into(), |d| d.display().to_string()),
            "switches": crate::switch_json(&renderer.switches), "classes": rows,
        });
        std::fs::write(file, serde_json::to_string_pretty(&json)?)?;
        println!("{file}");
    }
    if let Some(file) = args.opt("map") {
        // Mittlerer Rest je Bildstelle, ×8, als Graubild.
        let px = heat.iter().zip(&heat_count).flat_map(|(h, c)| {
            let v = (h / c.max(1.0) * 8.0).min(255.0) as u8;
            [v, v, v, 255]
        });
        crate::save_png(Path::new(file), size, px.collect())?;
        println!("{file}");
    }
    Ok(())
}

fn load(file: &Path, size: [u32; 2]) -> anyhow::Result<Vec<f32>> {
    let img = image::open(file).with_context(|| file.display().to_string())?.to_rgba8();
    anyhow::ensure!(
        img.dimensions() == (size[0], size[1]),
        "{}: {:?} statt {size:?} (--size anpassen)",
        file.display(),
        img.dimensions()
    );
    Ok(luma(&img))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    const SIZE: [usize; 2] = [64, 48];

    /// Ebene im Abstand 10, Bild wandert um ganze `shift` Pixel nach rechts.
    fn frame(shift: f32, motion: f32, noise: f32) -> Frame {
        let cam = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.1, far: 100.0 };
        let (mut luma, mut probe) = (Vec::new(), Vec::new());
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let u = x as f32 - shift;
                let flip = if (x + y) % 2 == 0 { noise } else { -noise };
                luma.push(128.0 + 40.0 * (u * 0.3).sin() * (y as f32 * 0.2).cos() + flip);
                probe.push([motion / SIZE[0] as f32, 0.0, 10.0, 1.0]);
            }
        }
        Frame { luma, reference: Vec::new(), probe, camera: cam }
    }

    #[test]
    fn moving_image_is_calm_and_noise_is_counted() {
        let mut map = vec![0.0; SIZE[0] * SIZE[1]];
        let mean = |s: [Sums; GROUPS]| s[1].abs / s[1].pixels;
        let calm = mean(compare(&frame(3.0, 3.0, 0.0), &frame(0.0, 0.0, 0.0), SIZE, &mut map));
        assert!(calm < 1e-3, "{calm}");
        // Ohne Bewegungsvektor zählt dieselbe Verschiebung als Rest …
        let blind = mean(compare(&frame(3.0, 0.0, 0.0), &frame(0.0, 0.0, 0.0), SIZE, &mut map));
        assert!(blind > 5.0, "{blind}");
        // … und wechselndes Rauschen von ±5 als 10.
        let noisy = mean(compare(&frame(0.0, 0.0, 5.0), &frame(0.0, 0.0, -5.0), SIZE, &mut map));
        assert!((noisy - 10.0).abs() < 0.01, "{noisy}");
    }

    #[test]
    fn disocclusion_is_left_out() {
        let mut before = frame(0.0, 0.0, 0.0);
        before.probe.iter_mut().for_each(|p| p[2] = 4.0);
        let mut map = vec![0.0; SIZE[0] * SIZE[1]];
        let s = compare(&frame(0.0, 0.0, 0.0), &before, SIZE, &mut map);
        assert_eq!(s[1].pixels, 0.0);
        assert!(map.iter().all(|v| v.is_nan()));
    }
}
