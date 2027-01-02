//! Orbit-Kamera: Ziel, Abstand, Gier, Nick.

use crate::Camera;
use anyhow::Context;
use glam::{Mat4, Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Orbit {
    pub target: Vec3,
    pub dist: f32,
    pub yaw: f32,
    /// 0 waagerecht, π/2 senkrecht von oben.
    pub pitch: f32,
}

impl Orbit {
    /// `camera.orbit` des Manifests; ohne diese Angabe (Synth-Szene) aus der
    /// Kamera-Matrix: Blickpunkt auf Meereshöhe, höchstens eine Weltbreite weit.
    pub fn from_manifest(m: &scene::Manifest) -> Orbit {
        let o = &m.camera.orbit;
        let num = |v: Option<f64>| v.map(|v| v as f32);
        if let (Some(x), Some(y), Some(z), Some(dist), Some(yaw), Some(pitch)) = (
            num(o["target"][0].as_f64()),
            num(o["target"][1].as_f64()),
            num(o["target"][2].as_f64()),
            num(o["dist"].as_f64()),
            num(o["yaw"].as_f64()),
            num(o["pitch"].as_f64()),
        ) {
            return Orbit { target: Vec3::new(x, y, z), dist, yaw, pitch };
        }
        let cam = Camera::from_scene(&m.camera);
        let (eye, f) = (cam.position(), cam.forward());
        let sea = m.world.sea_level * m.world.height_scale;
        let dist = if f.y < -1e-3 { (sea - eye.y) / f.y } else { f32::MAX }.clamp(1.0, m.world.world_size);
        Orbit { target: eye + f * dist, dist, yaw: (-f.x).atan2(-f.z), pitch: (-f.y).clamp(-1.0, 1.0).asin() }
    }

    /// Richtung vom Ziel zur Kamera.
    fn back(&self) -> Vec3 {
        let c = self.pitch.cos();
        Vec3::new(self.yaw.sin() * c, self.pitch.sin(), self.yaw.cos() * c)
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.dist
    }

    /// Kamera mit Optik (fov, near, far) von `lens`.
    pub fn camera(&self, lens: &Camera) -> Camera {
        let back = self.back();
        let right = Vec3::Y.cross(back).normalize();
        let world_from_camera =
            Mat4::from_cols(right.extend(0.0), back.cross(right).extend(0.0), back.extend(0.0), self.eye().extend(1.0));
        Camera { world_from_camera, ..*lens }
    }
}

/// Sichtbare Höhe (Gelände bzw. Meeresspiegel) in Welt-Y, bilinear.
pub struct Ground {
    /// Sim-Höhe, auch unter dem Meer.
    y: Vec<f32>,
    /// Wasserspiegel dieses Weltstands und, wenn es einen gab, der des vorigen; trocken −∞.
    level: Vec<f32>,
    was: Option<Vec<f32>>,
    /// So weit (0…1) ist der Spiegel vom vorigen zu diesem Stand.
    pub settle: f32,
    n: usize,
    origin: Vec2,
    cell: f32,
    sea: f32,
    /// Im Übergang steht der Boden stellenweise anders (`Renderer::local_ground`).
    pub local: Option<crate::fields::local::Local>,
}

impl Ground {
    pub fn new(scene: &scene::Scene) -> anyhow::Result<Ground> {
        let w = &scene.manifest.world;
        let sea = w.sea_level * w.height_scale;
        let y = scene.buffer("heights").context("Puffer heights")?.f32s()?;
        let filled = scene.buffer("filled").context("Puffer filled")?.f32s()?;
        let level = levels(&filled, &y, w.height_scale);
        let y = y.into_iter().map(|h| h * w.height_scale).collect();
        Ok(Ground {
            y,
            level,
            was: None,
            settle: 1.0,
            n: w.n,
            origin: Vec2::from(w.grid_origin),
            cell: w.cell,
            sea,
            local: None,
        })
    }

    /// Neue Sim-Höhen auf demselben Raster (schnelles Paket).
    pub fn set_heights(&mut self, heights: &[f32], height_scale: f32) {
        assert_eq!(heights.len(), self.y.len(), "gleiches Raster");
        for (y, h) in self.y.iter_mut().zip(heights) {
            *y = h * height_scale;
        }
    }

    /// Ebene auf Höhe `y`, für Tests.
    pub fn flat(y: f32) -> Ground {
        Ground {
            y: vec![y; 4],
            level: vec![y; 4],
            was: None,
            settle: 1.0,
            n: 2,
            origin: Vec2::splat(-500.0),
            cell: 1000.0,
            sea: y,
            local: None,
        }
    }

    pub fn at(&self, xz: Vec2) -> f32 {
        self.dry(xz).map_or(self.sea, |y| y.max(self.sea))
    }

    /// Dasselbe, in Seen und Flüssen der Wasserspiegel. Von unten ist das Wasser nicht zu zeichnen.
    pub fn top(&self, xz: Vec2) -> f32 {
        let depth = |k: usize| {
            let y = self.y[k];
            let now = self.level[k].max(y);
            let was = self.was.as_ref().map_or(now, |was| was[k].max(y));
            was + (now - was) * self.settle - y
        };
        self.dry(xz).zip(self.between(xz, depth)).map_or(self.sea, |(y, depth)| (y + depth).max(self.sea))
    }

    /// Neuer Wasserspiegel nach einem Strich; `heights`: die Höhen dazu.
    pub fn set_level(&mut self, filled: &[f32], heights: &[f32], height_scale: f32) {
        (self.level, self.was) = (levels(filled, heights, height_scale), None);
    }

    /// Dieser Stand löst `old` ab: Der Wasserspiegel geht mit `settle` von dort aus.
    pub fn succeed(&mut self, old: Ground) {
        self.was = Some(old.level).filter(|was| was.len() == self.level.len());
    }

    /// Gezeichneter Boden ohne das Meer, `None` = außerhalb des Rasters.
    fn dry(&self, xz: Vec2) -> Option<f32> {
        let y = self.between(xz, |k| self.y[k])?;
        Some(self.local.as_ref().map_or(y, |local| local.ground(xz, y)))
    }

    fn between(&self, xz: Vec2, v: impl Fn(usize) -> f32) -> Option<f32> {
        let p = (xz - self.origin) / self.cell;
        let top = (self.n - 1) as f32;
        if p.min_element() < 0.0 || p.max_element() > top {
            return None;
        }
        let base = p.floor().min(Vec2::splat(top - 1.0));
        let f = p - base;
        let k = base.y as usize * self.n + base.x as usize;
        let row = |k: usize| v(k) + (v(k + 1) - v(k)) * f.x;
        Some(row(k) + (row(k + self.n) - row(k)) * f.y)
    }

    pub fn sea(&self) -> f32 {
        self.sea
    }

    /// Mittel über eine Kreisscheibe.
    pub fn mean(&self, xz: Vec2, radius: f32) -> f32 {
        let sum: f32 = (0..32)
            .map(|k| {
                let a = k as f32 * 2.399_963;
                self.at(xz + Vec2::from_angle(a) * radius * ((k as f32 + 0.5) / 32.0).sqrt())
            })
            .sum();
        sum / 32.0
    }

    /// Hat die Kamera Luft unter sich und freie Sicht aufs Ziel?
    pub fn clear(&self, o: &Orbit, gap: f32) -> bool {
        let eye = o.eye();
        (0..=32).all(|k| {
            let t = k as f32 / 32.0 * 0.95;
            let p = eye.lerp(o.target, t);
            p.y > self.at(Vec2::new(p.x, p.z)) + gap * (1.0 - t)
        })
    }

    /// Steht hier der Meeresspiegel an?
    pub fn is_sea(&self, p: Vec3) -> bool {
        self.at(Vec2::new(p.x, p.z)) <= self.sea + 1e-3
    }

    /// Erster Treffer eines Strahls mit der Fläche (Schritt halbe Zelle, dann
    /// halbiert), `None` = Himmel.
    pub fn trace(&self, eye: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        self.cast(eye, dir, max, |xz| self.at(xz))
    }

    /// Dasselbe mit [`Ground::top`].
    pub fn trace_top(&self, eye: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        self.cast(eye, dir, max, |xz| self.top(xz))
    }

    fn cast(&self, eye: Vec3, dir: Vec3, max: f32, height: impl Fn(Vec2) -> f32) -> Option<f32> {
        let gap = |t: f32| {
            let p = eye + dir * t;
            p.y - height(Vec2::new(p.x, p.z))
        };
        let step = 0.5 * self.cell.min(1.0);
        let (mut a, mut t) = (0.0, 0.0);
        while t < max {
            // Über dem Meer außerhalb des Rasters reicht die Ebene.
            let g = gap(t);
            if g <= 0.0 {
                let mut b = t;
                for _ in 0..12 {
                    let m = 0.5 * (a + b);
                    if gap(m) > 0.0 { a = m } else { b = m }
                }
                return Some(b);
            }
            a = t;
            // Steiler als 6:1 steigt das Gelände je Schritt nicht.
            t += step.max(g / (6.0 + dir.y.abs()));
        }
        None
    }

    /// Sieht man von `eye` den Boden bei `at`? Gefragt wird eine halbe Einheit darüber: Ein Buckel davor
    /// verdeckt ihn noch nicht, und was zu sehen ist, gilt immer als gesehen.
    pub fn sees(&self, eye: Vec3, at: Vec2) -> bool {
        const AIR: f32 = 0.5;
        let way = Vec3::new(at.x, self.at(at) + AIR, at.y) - eye;
        let far = way.length();
        self.trace(eye, way / far, far).is_none_or(|t| t > far - AIR)
    }

    /// Abstand entlang eines Strahls bis zum Boden, höchstens `max`.
    pub fn hit(&self, eye: Vec3, dir: Vec3, max: f32) -> f32 {
        let steps = 256;
        (1..=steps)
            .map(|k| max * (k as f32 / steps as f32).powi(2))
            .find(|&t| {
                let p = eye + dir * t;
                p.y <= self.at(Vec2::new(p.x, p.z))
            })
            .unwrap_or(max)
    }
}

/// S. [`Ground::level`].
fn levels(filled: &[f32], heights: &[f32], scale: f32) -> Vec<f32> {
    filled.iter().zip(heights).map(|(level, h)| if level > h { level * scale } else { f32::NEG_INFINITY }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hinter einem Grat ist das Tal verdeckt, der Gegenhang nicht. Von oben ist alles zu sehen.
    #[test]
    fn a_ridge_hides_the_valley_behind_it() {
        let profile = [0.0, 0.0, 6.0, 0.0, 0.0, 4.0, 8.0, 8.0];
        let y = (0..64).map(|k| profile[k % 8]).collect();
        let g = Ground {
            y,
            level: vec![-1.0; 64],
            was: None,
            settle: 1.0,
            n: 8,
            origin: Vec2::ZERO,
            cell: 4.0,
            sea: -1.0,
            local: None,
        };
        let sees = |eye: Vec3, x: f32| g.sees(eye, Vec2::new(x, 14.0));
        let low = Vec3::new(0.0, 7.0, 14.0);
        assert!([4.0, 8.0, 23.0].iter().all(|x| sees(low, *x)), "Vorland, Grat, Gegenhang");
        assert!([11.0, 14.0].iter().all(|x| !sees(low, *x)), "Tal hinter dem Grat");
        assert!((0..28).all(|x| sees(Vec3::new(14.0, 200.0, 14.0), x as f32)));
    }

    /// Erwartung aus einer unabhängigen Umsetzung (Welt 1337, Kamera „Nah“).
    #[test]
    fn orbit_matches_the_known_transform() {
        let lens = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 1.0, near: 0.05, far: 1000.0 };
        let o = Orbit { target: Vec3::new(17.0, 5.732_63, 10.0), dist: 16.0, yaw: 0.0, pitch: 0.55 };
        let m = o.camera(&lens).world_from_camera;
        assert!((m.w_axis.truncate() - Vec3::new(17.0, 14.095_626, 23.640_392)).length() < 1e-4, "{m}");
        assert!((m.y_axis.truncate() - Vec3::new(0.0, 0.852_524_5, -0.522_687_26)).length() < 1e-5, "{m}");
    }
}
