//! Ein Körper in seiner Standlage: Feld plus Abbildung Material → Mesh-Raum.

use crate::field::{Body, Plane};
use crate::rng::sphere;
use crate::surface::{Lattice, Soup, axis};
use crate::{Axes, Support, Surface};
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

/// Punktwolke der Oberfläche (Strahlen aus der Mitte) mit Schwerpunkt.
struct Cloud {
    points: Vec<Vec3>,
    mass: Vec3,
}

fn cloud(body: &Body) -> Cloud {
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
    Cloud { points, mass: mid + moment / volume.max(1e-9) }
}

impl Solid {
    /// Standlage finden, unten eine echte Auflagefläche anschneiden.
    pub fn rest(mut body: Body, pose: Pose) -> Self {
        let Cloud { points, mass } = cloud(&body);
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
        let (angle, _) = principal(&flat);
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
        let shift = support(&soup.points, &soup.tris).0.with_y(0.0);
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

/// Hauptachse einer ebenen Wolke: Winkel und Streuungen (groß, klein).
fn principal(p: &[Vec2]) -> (f32, [f32; 2]) {
    let mean = p.iter().sum::<Vec2>() / p.len().max(1) as f32;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for q in p {
        let d = *q - mean;
        (xx, xy, yy) = (xx + d.x * d.x, xy + d.x * d.y, yy + d.y * d.y);
    }
    let n = p.len().max(1) as f32;
    ellipse(xx / n, xy / n, yy / n)
}

fn ellipse(xx: f32, xy: f32, yy: f32) -> (f32, [f32; 2]) {
    let (mid, half) = ((xx + yy) * 0.5, (((xx - yy) * 0.5).powi(2) + xy * xy).sqrt());
    (0.5 * (2.0 * xy).atan2(xx - yy), [mid + half, (mid - half).max(0.0)])
}

/// Flächenschwerpunkt der Auflage und die Ellipse mit gleichen Momenten.
pub(crate) fn support(points: &[Vec3], tris: &[[u32; 3]]) -> (Vec3, Support) {
    let base: Vec<([Vec3; 3], f32)> = tris
        .iter()
        .map(|t| t.map(|i| points[i as usize]))
        .filter(|t| t.iter().all(|p| p.y.abs() < 1e-3))
        .map(|t| (t, (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5))
        .collect();
    let area: f32 = base.iter().map(|b| b.1).sum::<f32>().max(1e-9);
    let center = base.iter().map(|(t, a)| (t[0] + t[1] + t[2]) / 3.0 * *a).sum::<Vec3>() / area;
    let (mut xx, mut xz, mut zz) = (0.0, 0.0, 0.0);
    for (t, a) in &base {
        // Kantenmitten: exakte Quadratur für quadratische Momente.
        for k in 0..3 {
            let d = (t[k] + t[(k + 1) % 3]) * 0.5 - center;
            let w = a / 3.0 / area;
            (xx, xz, zz) = (xx + w * d.x * d.x, xz + w * d.x * d.z, zz + w * d.z * d.z);
        }
    }
    let (angle, m) = ellipse(xx, xz, zz);
    (center, Support { half: m.map(|m| 2.0 * m.sqrt()), angle, area })
}

/// Hauptachsen aus der Oberfläche (flächengewichtete Kovarianz, Jacobi), lang
/// nach kurz, mit den halben Ausdehnungen entlang der Achsen.
pub(crate) fn axes(points: &[Vec3], tris: &[[u32; 3]]) -> Axes {
    let tri: Vec<(Vec3, f32)> = tris
        .iter()
        .map(|t| t.map(|i| points[i as usize]))
        .map(|t| ((t[0] + t[1] + t[2]) / 3.0, (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5))
        .collect();
    let area: f32 = tri.iter().map(|t| t.1).sum();
    let mean = tri.iter().map(|(c, a)| *c * *a).sum::<Vec3>() / area;
    let mut m = [[0.0f32; 3]; 3];
    for (c, a) in &tri {
        let d = (*c - mean).to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += a / area * d[i] * d[j];
            }
        }
    }
    let mut v = Mat3::IDENTITY;
    for _ in 0..12 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-12 {
                continue;
            }
            let a = 0.5 * (2.0 * m[p][q]).atan2(m[q][q] - m[p][p]);
            let (s, c) = a.sin_cos();
            let mut r = Mat3::IDENTITY.to_cols_array_2d();
            (r[p][p], r[q][q], r[p][q], r[q][p]) = (c, c, -s, s);
            // Spaltenweise: r[Spalte][Zeile].
            let r = Mat3::from_cols_array_2d(&r);
            let a = r.transpose() * Mat3::from_cols_array_2d(&m) * r;
            m = a.to_cols_array_2d();
            v *= r;
        }
    }
    let mut found: Vec<(f32, Vec3)> = (0..3)
        .map(|k| {
            let d = v.col(k).normalize();
            let reach = |s: f32| points.iter().map(|p| p.dot(d) * s).fold(f32::MIN, f32::max);
            ((reach(1.0) + reach(-1.0)) * 0.5, d)
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    Axes { half: [0, 1, 2].map(|k| found[k].0), dirs: [0, 1, 2].map(|k| found[k].1.to_array()) }
}
