//! Ein Körper in seiner Standlage: Feld plus Abbildung Material → Mesh-Raum.

use crate::Surface;
use crate::field::{Body, Plane};
use crate::noise::sphere;
use crate::surface::{Lattice, Soup, axis};
use glam::{Mat3, Vec2, Vec3};

/// Wie der Körper auf dem Boden steht.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pose {
    /// Lose: tiefster Schwerpunkt, also die stabilste Lage.
    Free,
    /// Lose, aber die Schichtung fällt um diesen Winkel (rad) ein.
    Dipping(f32),
    /// Fest verwurzelt: Schichtung fällt ein, der Boden schneidet den Körper
    /// auf diesem Anteil seiner Höhe.
    Rooted(f32, f32),
}

#[derive(Clone, Debug)]
pub(crate) struct Solid {
    pub body: Body,
    /// Spalten: Achsen des Mesh-Raums in Materialkoordinaten.
    turn: Mat3,
    origin: Vec3,
    scale: f32,
}

/// Punktwolke der Oberfläche (Strahlen aus der Mitte) und Schwerpunkt.
fn cloud(body: &Body) -> (Vec<Vec3>, Vec3) {
    let (lo, hi) = body.bounds();
    let mid = body.warp((lo + hi) * 0.5);
    let half = (hi - lo) * 0.5;
    let reach = 1.75;
    let mut points = vec![];
    let (mut volume, mut moment) = (0.0f32, Vec3::ZERO);
    for d in sphere(480) {
        // Richtungen nach den Halbachsen gestreckt: sonst hat eine Platte
        // kaum Punkte am Rand.
        let ray = d * half * reach;
        let (mut a, mut b) = (0.0f32, 1.0f32);
        for i in (0..=24).rev() {
            let t = i as f32 / 24.0;
            if body.distance(mid + ray * t) < 0.0 {
                a = t;
                break;
            }
            b = t;
        }
        for _ in 0..7 {
            let t = (a + b) * 0.5;
            if body.distance(mid + ray * t) < 0.0 { a = t } else { b = t }
        }
        let r = ray * a;
        points.push(mid + r);
        // Die Streckung ist linear, a³ also proportional zum Kegelvolumen.
        volume += a.powi(3) / 3.0;
        moment += r * (a.powi(3) / 4.0);
    }
    (points, mid + moment / volume.max(1e-9))
}

impl Solid {
    /// Standlage finden, unten eine echte Auflagefläche anschneiden.
    pub fn rest(mut body: Body, pose: Pose) -> Self {
        let (points, mass) = cloud(&body);
        let low = |down: Vec3| points.iter().map(|p| (*p - mass).dot(down)).fold(f32::MIN, f32::max);
        let down = match pose {
            Pose::Free => sphere(900)
                .chain(body.cells.iter().flat_map(|c| c.planes.iter().map(|p| p.n)))
                .map(|d| (low(d), d))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|b| b.1)
                .unwrap_or(Vec3::NEG_Y),
            // Einfallen nach +X: die Schichtköpfe zeigen nach −X.
            Pose::Dipping(a) | Pose::Rooted(a, _) => Vec3::new(-a.sin(), -a.cos(), 0.0),
        };
        let height = low(down) + low(-down);
        let up = -down;
        let (u, v) = up.any_orthonormal_pair();
        let level = match pose {
            Pose::Rooted(_, cut) => low(down) - cut * height,
            _ => {
                // So viel abschneiden, dass der Schwerpunkt über der
                // Auflage liegt.
                let mut slice = 0.035;
                loop {
                    let level = low(down) - slice * height;
                    let stable = (0..12).all(|k| {
                        let (s, c) = (k as f32 * std::f32::consts::TAU / 12.0).sin_cos();
                        let e = u * c + v * s;
                        points
                            .iter()
                            .map(|p| *p - mass)
                            .filter(|p| p.dot(down) >= level)
                            .any(|p| p.dot(e) > 0.09 * height.max(0.5))
                    });
                    if stable || slice > 0.3 {
                        break level;
                    }
                    slice *= 1.25;
                }
            }
        };
        body.ground = Some(Plane::new(down, down.dot(mass) + level, Surface::Underside));

        // Längste waagerechte Achse nach +X.
        let flat: Vec<Vec2> = points.iter().map(|p| Vec2::new((*p - mass).dot(u), (*p - mass).dot(v))).collect();
        let angle = principal(&flat);
        let mut x = u * angle.cos() + v * angle.sin();
        if matches!(pose, Pose::Dipping(_) | Pose::Rooted(..)) {
            // Hier hat +X eine Bedeutung (Einfallsrichtung).
            x = (Vec3::X - up * up.x).normalize();
        } else if x.x < 0.0 {
            x = -x;
        }
        Solid { body, turn: Mat3::from_cols(x, up, x.cross(up)), origin: mass - up * level, scale: 1.0 }
    }

    pub fn to_material(&self, p: Vec3) -> Vec3 {
        self.origin + self.turn * (p / self.scale)
    }

    pub fn to_mesh(&self, p: Vec3) -> Vec3 {
        self.turn.transpose() * (p - self.origin) * self.scale
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        self.body.distance(self.to_material(p)) * self.scale
    }

    pub fn gradient(&self, p: Vec3, eps: f32) -> Vec3 {
        self.turn.transpose() * self.body.gradient(self.to_material(p), eps / self.scale)
    }

    /// Rohnetz; legt dabei Ursprung und Maßstab fest (Schwerpunkt der Auflage
    /// im Ursprung, größte Ausdehnung 1).
    pub fn polygonise(&mut self, step: f32) -> Soup {
        let (lo, hi) = self.body.bounds();
        let margin = Vec3::splat(1.6 * step);
        let (lo, hi) = (lo - margin, hi + margin);
        // Rundung und Wellen brauchen Luft, eine Schichtfuge eine Reihe.
        let lattice = Lattice {
            axes: [
                axis(lo.x, hi.x, step, &[]),
                axis(lo.y, hi.y, step, &self.body.joints()),
                axis(lo.z, hi.z, step, &[]),
            ],
        };
        let body = &self.body;
        let mut soup = lattice.polygonise(|q| body.warp(q), |p| body.distance(p), |p| body.gradient(p, 0.0015));
        soup.keep_largest();
        for p in &mut soup.points {
            *p = self.to_mesh(*p);
        }
        for n in &mut soup.normals {
            *n = self.turn.transpose() * *n;
        }
        let lo = soup.points.iter().copied().fold(Vec3::splat(f32::MAX), Vec3::min);
        let hi = soup.points.iter().copied().fold(Vec3::splat(f32::MIN), Vec3::max);
        let scale = 1.0 / (hi - lo).max_element();
        let shift = base_center(&soup.points, &soup.tris).with_y(0.0);
        for p in &mut soup.points {
            *p = (*p - shift) * scale;
            // Interpolierte Gitterpunkte liegen bis 0,004 unter der Auflage.
            if p.y < 2e-4 {
                p.y = 0.0;
            }
        }
        self.origin += self.turn * shift;
        self.scale = scale;
        soup
    }
}

/// Winkel der Hauptachse einer ebenen Wolke.
fn principal(p: &[Vec2]) -> f32 {
    let mean = p.iter().sum::<Vec2>() / p.len().max(1) as f32;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for q in p {
        let d = *q - mean;
        (xx, xy, yy) = (xx + d.x * d.x, xy + d.x * d.y, yy + d.y * d.y);
    }
    let n = p.len().max(1) as f32;
    0.5 * (2.0 * (xy / n)).atan2(xx / n - yy / n)
}

/// Flächenschwerpunkt der Auflage.
fn base_center(points: &[Vec3], tris: &[[u32; 3]]) -> Vec3 {
    let base: Vec<([Vec3; 3], f32)> = tris
        .iter()
        .map(|t| t.map(|i| points[i as usize]))
        .filter(|t| t.iter().all(|p| p.y.abs() < 1e-3))
        .map(|t| (t, (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5))
        .collect();
    let area: f32 = base.iter().map(|b| b.1).sum::<f32>().max(1e-9);
    base.iter().map(|(t, a)| (t[0] + t[1] + t[2]) / 3.0 * *a).sum::<Vec3>() / area
}
