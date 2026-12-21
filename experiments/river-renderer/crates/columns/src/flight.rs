//! `rc flight`: Kamerafahrt mit Zeitfilter und ein Maß fürs Flimmern.
//!
//! Gemessen wird, was sich ändert, OBWOHL sich nichts ändern dürfte: jedes Bild
//! wird über die Trefferentfernung ins vorige projiziert und dort verglichen.

use std::path::PathBuf;

use anyhow::Context;
use glam::{Mat4, Vec3, Vec4};

use crate::render::{Camera, Renderer};
use crate::{Args, open, save};

/// Auge und Ziel: Übersicht → Flussbogen → auf die gebankte Wand zu.
const PATH: [[f32; 6]; 5] = [
    [30.0, 21.0, 34.0, 13.0, 6.0, 8.0],
    [18.0, 13.5, 24.0, 14.0, 6.0, 9.0],
    [13.0, 9.6, 14.5, 11.5, 6.3, 4.0],
    [12.0, 8.0, 6.5, 9.5, 8.0, -6.0],
    [11.5, 7.6, 2.0, 8.5, 8.6, -9.0],
];

fn camera(t: f32, fov: f32) -> Camera {
    let n = PATH.len() - 1;
    let x = t.clamp(0.0, 1.0) * n as f32;
    let i = (x as usize).min(n - 1);
    let f = x - i as f32;
    let at = |k: isize| PATH[k.clamp(0, n as isize) as usize];
    let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
    let p: [f32; 6] = std::array::from_fn(|k| {
        0.5 * (2.0 * b[k]
            + (c[k] - a[k]) * f
            + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * f * f
            + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * f * f * f)
    });
    Camera::look_at(Vec3::new(p[0], p[1], p[2]), Vec3::new(p[3], p[4], p[5]), fov)
}

struct Shown {
    luma: Vec<f32>,
    dist: Vec<f32>,
    vp: Mat4,
    pos: Vec3,
}

fn shown(r: &Renderer, cam: &Camera, rgba: &[u8]) -> Shown {
    let luma = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
        .collect();
    let aspect = r.size[0] as f32 / r.size[1] as f32;
    Shown { luma, dist: r.distance(), vp: cam.view_proj(aspect), pos: cam.pos() }
}

/// |Δ Luma| (0…255) je Pixel gegen das reprojizierte Vorbild; nur Pixel, deren
/// Punkt dort sichtbar war.
fn residual(now: &Shown, prev: &Shown, size: [u32; 2], tan: f32, cam: &Camera) -> Vec<f32> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let aspect = w as f32 / h as f32;
    let mut out = Vec::new();
    for y in (2..h - 2).step_by(2) {
        for x in (2..w - 2).step_by(2) {
            let d = now.dist[y * w + x];
            if d > 500.0 {
                continue;
            }
            let ndc = [(x as f32 + 0.5) / w as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / h as f32 * 2.0];
            let dir = (cam.world_from_camera * Vec4::new(ndc[0] * tan * aspect, ndc[1] * tan, -1.0, 0.0)).truncate();
            let p = now.pos + dir.normalize() * d;
            let c = prev.vp * p.extend(1.0);
            if c.w <= 0.0 {
                continue;
            }
            let fx = (c.x / c.w * 0.5 + 0.5) * w as f32 - 0.5;
            let fy = (0.5 - c.y / c.w * 0.5) * h as f32 - 0.5;
            if fx < 1.0 || fy < 1.0 || fx >= w as f32 - 2.0 || fy >= h as f32 - 2.0 {
                continue;
            }
            let (i, j) = (fx as usize, fy as usize);
            let (u, v) = (fx.fract(), fy.fract());
            let k = j * w + i;
            let old = prev.dist[k];
            if (old - (p - prev.pos).length()).abs() > 0.03 * old {
                continue;
            }
            let l = &prev.luma;
            let m = (l[k] * (1.0 - u) + l[k + 1] * u) * (1.0 - v) + (l[k + w] * (1.0 - u) + l[k + w + 1] * u) * v;
            out.push((now.luma[y * w + x] - m).abs());
        }
    }
    out
}

fn quantiles(v: &mut [f32]) -> [f32; 4] {
    v.sort_by(f32::total_cmp);
    [0.5, 0.9, 0.95, 0.99].map(|q| v[((v.len() - 1) as f32 * q) as usize])
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let dir = PathBuf::from(args.opt("out").context("--out fehlt")?);
    let frames = args.num("frames", 150u32)?;
    let (mut r, start) = open(args, Some([1728, 1052]))?;
    let tan = (start.fov_y * 0.5).tan();

    // Stillstand: nach dem Einschwingen darf sich nichts mehr bewegen.
    let cam = camera(0.5, start.fov_y);
    for _ in 0..48 {
        r.moving(&cam, 0.0);
    }
    let mut still = Vec::new();
    let mut prev = shown(&r, &cam, &r.image());
    for _ in 0..6 {
        r.moving(&cam, 0.0);
        let now = shown(&r, &cam, &r.image());
        still.extend(now.luma.iter().zip(&prev.luma).map(|(a, b)| (a - b).abs()));
        prev = now;
    }
    let q = quantiles(&mut still);
    println!("Stillstand |Δ| (0–255): Median {:.2}, p90 {:.2}, p95 {:.2}, p99 {:.2}", q[0], q[1], q[2], q[3]);

    r.restart();
    let cam = camera(0.0, start.fov_y);
    for _ in 0..24 {
        r.moving(&cam, 0.0);
    }
    let mut prev: Option<Shown> = None;
    let mut all = Vec::new();
    for k in 0..frames {
        let t = k as f32 / (frames - 1).max(1) as f32;
        let cam = camera(t * t * (3.0 - 2.0 * t), start.fov_y);
        r.moving(&cam, 0.0);
        let img = r.image();
        let now = shown(&r, &cam, &img);
        if let Some(p) = &prev {
            all.extend(residual(&now, p, r.size, tan, &cam));
        }
        prev = Some(now);
        save(&dir.join(format!("{k:04}.jpg")), r.size, img)?;
    }
    let q = quantiles(&mut all);
    println!("Fahrt, reprojiziert |Δ|: Median {:.2}, p90 {:.2}, p95 {:.2}, p99 {:.2}", q[0], q[1], q[2], q[3]);
    println!("{frames} Bilder in {}", dir.display());
    Ok(())
}
