//! `rr film`: geschnittener Film aus einer Drehliste (`paths/film-*.json`), je
//! Einstellung ein Clip. Anders als `rr path` belichtet jedes Bild wie eine
//! Filmkamera: N Teilbilder verteilen sich über den offenen Verschluss
//! (Bewegungsunschärfe) und über die Linsenöffnung (Tiefenunschärfe), gemittelt
//! im linearen HDR.
//!
//! Stützpunkte: `at` = x,z,abstand,yaw,pitch wie `--orbit`, `lift` hebt das Ziel
//! über das Gelände, `focus` ist die Schärfe-Entfernung (ohne Angabe der Abstand).

use std::path::PathBuf;

use anyhow::Context;
use glam::{Mat4, Vec2, Vec3};
use renderer::Camera;
use renderer::orbit::{Ground, Orbit};
use serde::Deserialize;

use crate::Args;
use crate::path::Mp4;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Film {
    #[serde(default, rename = "doc")]
    _doc: String,
    fps: u32,
    /// Anteil der Bilddauer, den der Verschluss offen steht (0,5 = 180°).
    shutter: f32,
    shots: Vec<Shot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shot {
    name: String,
    seconds: f32,
    /// Weltzeit am Anfang der Einstellung.
    time: f32,
    /// Senkrechter Öffnungswinkel in Grad, am Anfang und am Ende.
    fov: [f32; 2],
    /// Radius der Linsenöffnung in Welteinheiten, 0 = alles scharf.
    #[serde(default)]
    aperture: f32,
    /// Ausschlag der ruhigen Handbewegung in Radiant.
    #[serde(default)]
    drift: f32,
    /// Weiches Anfahren und Halten: 0 gleichförmig, 1 aus dem Stand in den Stand.
    #[serde(default)]
    ease: f32,
    /// Schalter nur für diese Einstellung.
    #[serde(default)]
    set: Vec<String>,
    keys: Vec<Key>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    at: [f32; 5],
    #[serde(default)]
    lift: f32,
    focus: Option<f32>,
}

/// Catmull-Rom über gleichmäßig verteilte Stützpunkte, `u` in 0..1. Die Enden behalten ihr
/// Tempo: ein Schnitt soll in die Bewegung fallen.
fn spline(v: &[f32], u: f32) -> f32 {
    let n = v.len();
    if n == 1 {
        return v[0];
    }
    let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
    let k = (x as usize).min(n - 2);
    let t = x - k as f32;
    let (b, c) = (v[k], v[k + 1]);
    let a = if k > 0 { v[k - 1] } else { 2.0 * b - c };
    let d = if k + 2 < n { v[k + 2] } else { 2.0 * c - b };
    let (m0, m1) = (0.5 * (c - a), 0.5 * (d - b));
    let (t2, t3) = (t * t, t * t * t);
    b * (2.0 * t3 - 3.0 * t2 + 1.0) + m0 * (t3 - 2.0 * t2 + t) + c * (3.0 * t2 - 2.0 * t3) + m1 * (t3 - t2)
}

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

struct Pose {
    camera: Camera,
    focus: f32,
    dist: f32,
}

impl Shot {
    /// Kamera bei `u` (0..1 der Einstellung).
    fn pose(&self, ground: &Ground, lens: &Camera, u: f32) -> Pose {
        let u = u + self.ease * (u * u * (3.0 - 2.0 * u) - u);
        let of = |get: &dyn Fn(&Key) -> f32| spline(&self.keys.iter().map(get).collect::<Vec<_>>(), u);
        let dist = of(&|k| k.at[2].ln()).exp();
        // Langsam, mit Takten ohne gemeinsamen Teiler: Es atmet, statt zu wackeln.
        let s = u * self.seconds;
        let sway = |a: f32, b: f32, p: f32| self.drift * ((a * s + p).sin() + 0.5 * (b * s + 2.0 * p).sin());
        let orbit = Orbit {
            target: Vec3::new(
                of(&|k| k.at[0]),
                of(&|k| ground.mean(Vec2::new(k.at[0], k.at[1]), 0.1 * k.at[2]) + k.lift),
                of(&|k| k.at[1]),
            ),
            dist,
            yaw: of(&|k| k.at[3]) + sway(0.83, 1.97, 0.4),
            pitch: of(&|k| k.at[4]) + sway(1.13, 2.31, 1.7),
        };
        let mut camera = orbit.camera(lens);
        camera.fov_y = (self.fov[0] + (self.fov[1] - self.fov[0]) * u).to_radians();
        Pose { camera, focus: of(&|k| k.focus.unwrap_or(k.at[2]).ln()).exp(), dist }
    }
}

impl Pose {
    /// Dieselbe Kamera durch einen anderen Punkt der Linse: In der Schärfe-Ebene bleibt das Bild stehen.
    fn through(&self, p: Vec2) -> Camera {
        let m = self.camera.world_from_camera;
        let (right, up) = (m.x_axis.truncate(), m.y_axis.truncate());
        let sharp = self.camera.position() + self.camera.forward() * self.focus;
        let eye = self.camera.position() + right * p.x + up * p.y;
        let back = (eye - sharp).normalize();
        let right = up.cross(back).normalize();
        Camera {
            world_from_camera: Mat4::from_cols(
                right.extend(0.0),
                back.cross(right).extend(0.0),
                back.extend(0.0),
                eye.extend(1.0),
            ),
            ..self.camera
        }
    }
}

/// `rr film <export> --list datei.json --out ordner [--samples N] [--only name,…] [--stills 1] [--crf N]`
pub fn run(args: &Args) -> anyhow::Result<()> {
    let list = args.opt("list").context("--list datei.json fehlt")?;
    let film: Film = serde_json::from_str(&std::fs::read_to_string(list).context(list.to_string())?)?;
    let out = PathBuf::from(args.opt("out").context("--out ordner fehlt")?);
    let samples: u32 = args.num("samples", 16)?;
    anyhow::ensure!(samples > 0, "--samples mindestens 1");
    let stills = args.num("stills", 0)? != 0;
    let only: Option<Vec<&str>> = args.opt("only").map(|v| v.split(',').collect());
    std::fs::create_dir_all(&out)?;

    let _lock = crate::lock::heavy()?;
    let (gpu, mut renderer, offscreen, lens) = crate::offscreen_renderer(args)?;
    let ground = Ground::new(renderer.scene())?;
    let (size, base) = (renderer.size(), renderer.switches.clone());
    let dt = 1.0 / film.fps as f32;
    for shot in film.shots.iter().filter(|s| only.as_ref().is_none_or(|o| o.contains(&s.name.as_str()))) {
        anyhow::ensure!(!shot.keys.is_empty(), "{}: keine Stützpunkte", shot.name);
        let began = std::time::Instant::now();
        renderer.switches = base.clone();
        for s in &shot.set {
            renderer.switches.set_from_arg(s).map_err(anyhow::Error::msg)?;
        }
        let count = (shot.seconds * film.fps as f32).round() as u32;
        anyhow::ensure!(count > 0, "{}: kein Bild bei {} s und {} Bildern/s", shot.name, shot.seconds, film.fps);
        let u = |f: f32| f / count as f32;

        // Der Boden zählt hier ohne Bäume: Was darunter fällt, ist sicher falsch.
        let low = (0..count)
            .map(|f| shot.pose(&ground, &lens, u(f as f32)).camera.position())
            .map(|p| p.y - ground.at(Vec2::new(p.x, p.z)))
            .fold(f32::MAX, f32::min);
        if low < 0.05 {
            println!("{}: Kamera nur {low:.2} über dem Gelände", shot.name);
        }

        // Vorlauf im Takt des Films: Strömung und Schaum stehen, bevor das erste Bild zählt.
        let first = shot.pose(&ground, &lens, 0.0);
        renderer.stop_accumulation();
        renderer.focus = first.dist;
        crate::settle(&gpu, &mut renderer, &first.camera, shot.time - 3.0, &offscreen);
        for k in 0..3 * film.fps {
            renderer.render(&gpu, &first.camera, shot.time - 3.0 + k as f32 * dt, dt, &offscreen.view);
        }

        let frames: Vec<u32> = if stills { vec![0, count / 2, count - 1] } else { (0..count).collect() };
        let mut video = match stills {
            true => None,
            false => Some(Mp4::start(
                &out.join(format!("{}.mp4", shot.name)),
                size,
                film.fps,
                size[0],
                args.num("crf", 12)?,
            )?),
        };
        let mut last = shot.time - dt;
        for &f in &frames {
            renderer.start_accumulation();
            for k in 0..samples {
                let open = f as f32 + film.shutter * (k as f32 + 0.5) / samples as f32;
                let pose = shot.pose(&ground, &lens, u(open));
                let (r, a) = (halton(k + 1, 5).sqrt() * shot.aperture, halton(k + 1, 7) * std::f32::consts::TAU);
                let time = shot.time + open * dt;
                renderer.focus = pose.dist;
                let step = (time - last).clamp(0.0, dt);
                renderer.render(&gpu, &pose.through(Vec2::from_angle(a) * r), time, step, &offscreen.view);
                last = time;
            }
            let rgba = offscreen.read(&gpu);
            match &mut video {
                Some(v) => v.push(&rgba)?,
                None => crate::save_png(&out.join(format!("{}-{f:04}.png", shot.name)), size, rgba)?,
            }
        }
        if let Some(v) = video {
            v.finish()?;
        }
        println!("{}: {} Bilder in {:.0} s", shot.name, frames.len(), began.elapsed().as_secs_f32());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spline_hits_keys_and_keeps_its_speed_at_the_ends() {
        let v = [1.0, 2.0, 4.0];
        for (u, want) in [(0.0, 1.0), (0.5, 2.0), (1.0, 4.0)] {
            assert!((spline(&v, u) - want).abs() < 1e-5);
        }
        assert!(spline(&v, 0.02) > 1.01);
        assert!((spline(&[3.0, 5.0], 0.25) - 3.5).abs() < 1e-5);
    }

    /// Durch jeden Punkt der Linse bleibt der Schärfepunkt in der Bildmitte.
    #[test]
    fn lens_keeps_the_focus_point() {
        let world = Orbit { target: Vec3::ZERO, dist: 10.0, yaw: 0.4, pitch: 0.3 };
        let lens = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 0.6, near: 0.1, far: 100.0 };
        let pose = Pose { camera: world.camera(&lens), focus: 4.0, dist: 10.0 };
        let sharp = pose.camera.position() + pose.camera.forward() * 4.0;
        let c = pose.through(Vec2::new(0.2, -0.1));
        assert!((c.position() - pose.camera.position()).length() > 0.2);
        assert!(c.forward().dot((sharp - c.position()).normalize()) > 0.99999);
    }
}
