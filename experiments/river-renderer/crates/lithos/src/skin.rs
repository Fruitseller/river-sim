//! Vereinfachtes Netz + Feld → Vertices mit Normalen, Farbe, `ao`, Flächenart.
//!
//! Alles kommt aus dem FELD, nicht aus dem groben Netz: auch eine Stufe mit
//! 30 Dreiecken trägt damit die Normalen und die Verschattung des feinen
//! Körpers.

use crate::rng::{noise, smooth, sphere};
use crate::{Mesh, Surface, Vertex};
use glam::Vec3;

/// Was die Haut vom Körper (oder Haufen) wissen muss.
pub(crate) trait Shape {
    fn distance(&self, p: Vec3) -> f32;
    fn gradient(&self, p: Vec3, eps: f32) -> Vec3;
    /// Flächenart, Grundton und Seed der Fleckung.
    fn surface(&self, p: Vec3) -> (Surface, Vec3, u32);
    /// Maßstab der Einzelkörper (1 für einen Körper).
    fn grain(&self, _p: Vec3) -> f32 {
        1.0
    }
}

impl Shape for crate::solid::Solid {
    fn distance(&self, p: Vec3) -> f32 {
        self.distance(p)
    }
    fn gradient(&self, p: Vec3, eps: f32) -> Vec3 {
        self.gradient(p, eps)
    }
    fn surface(&self, p: Vec3) -> (Surface, Vec3, u32) {
        let s = self.body.sample(self.to_material(p));
        (s.face, s.tone, self.body.seed)
    }
}

/// Ab diesem Winkel zwischen zwei Eckennormalen ist die Kante hart (cos 30°).
const CREASE: f32 = 0.866;

struct Corner {
    normal: Vec3,
    weight: f32,
    face: Surface,
}

pub(crate) fn dress(points: &[Vec3], tris: &[[u32; 3]], shape: &impl Shape) -> Mesh {
    let mut corners: Vec<Vec<(usize, Corner)>> = (0..points.len()).map(|_| vec![]).collect();
    for (t, tri) in tris.iter().enumerate() {
        let p = tri.map(|i| points[i as usize]);
        let cross = (p[1] - p[0]).cross(p[2] - p[0]);
        let (flat, area) = (cross.normalize_or(Vec3::Y), cross.length() * 0.5);
        let center = (p[0] + p[1] + p[2]) / 3.0;
        let base = p.iter().all(|p| p.y == 0.0);
        let eps = (0.22 * area.sqrt()).clamp(0.003, 0.06);
        let face = if base { Surface::Underside } else { shape.surface(project(shape, center, 0.12)).0 };
        let face =
            if flat.y < -0.45 && !matches!(face, Surface::Wood | Surface::Soil) { Surface::Underside } else { face };
        for k in 0..3 {
            let normal = if base {
                Vec3::NEG_Y
            } else {
                let at = project(shape, p[k].lerp(center, 0.4), 0.10);
                let n = shape.gradient(at, eps);
                if n.dot(flat) < 0.35 { flat } else { (n * 0.7 + flat * 0.3).normalize() }
            };
            let (e, f) = (p[(k + 1) % 3] - p[k], p[(k + 2) % 3] - p[k]);
            let weight = area.max(1e-9) * e.angle_between(f).max(1e-3);
            corners[tri[k] as usize].push((3 * t + k, Corner { normal, weight, face }));
        }
    }

    let mut mesh = Mesh { vertices: vec![], indices: vec![0; tris.len() * 3] };
    for (v, mut list) in corners.into_iter().enumerate() {
        list.sort_by(|a, b| b.1.weight.total_cmp(&a.1.weight).then(a.0.cmp(&b.0)));
        // Glättungsgruppen kennen nur die Normale; die Flächenart trennt danach
        // Vertices, ohne in der Schattierung eine Kante zu ziehen.
        let mut groups: Vec<(Vec3, Vec3)> = vec![];
        let mut members = vec![];
        for (slot, c) in list {
            let hit = groups.iter().position(|g| g.0.dot(c.normal) > CREASE);
            let g = hit.unwrap_or_else(|| {
                groups.push((c.normal, Vec3::ZERO));
                groups.len() - 1
            });
            groups[g].1 += c.normal * c.weight;
            members.push((slot, g, c.face));
        }
        let mut made: Vec<(usize, Surface, u32)> = vec![];
        for (slot, g, face) in members {
            let known = made.iter().find(|m| m.0 == g && m.1 == face).map(|m| m.2);
            mesh.indices[slot] = known.unwrap_or_else(|| {
                let index = mesh.vertices.len() as u32;
                let (first, sum) = groups[g];
                mesh.vertices.push(vertex(shape, points[v], sum.normalize_or(first), face));
                made.push((g, face, index));
                index
            });
        }
    }
    mesh
}

/// Zieht einen Punkt auf die Oberfläche, höchstens `limit` weit.
fn project(shape: &impl Shape, p: Vec3, limit: f32) -> Vec3 {
    let mut q = p;
    for _ in 0..2 {
        let d = shape.distance(q).clamp(-limit, limit);
        if d.abs() < 1e-3 {
            break;
        }
        q -= shape.gradient(q, 0.004) * d;
    }
    q.with_y(q.y.max(0.0))
}

fn vertex(shape: &impl Shape, position: Vec3, normal: Vec3, face: Surface) -> Vertex {
    let on = project(shape, position, 0.12);
    let grain = shape.grain(on);
    let (_, tone, seed) = shape.surface(on);
    // Krümmung über das mittlere Feld ringsum: an Graten liegt mehr Luft.
    let h = 0.035 * grain;
    let around: f32 = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z]
        .into_iter()
        .map(|e| shape.distance(on + e * h))
        .sum();
    let bend = (around / 6.0 - shape.distance(on)) / h;
    let edge = (0.5 + 1.6 * bend).clamp(0.0, 1.0);
    let ao = ambient(shape, on, normal, grain);

    // Farbe: Neutralton mal Zelle, Fleckung, Flächenart und Kantenabrieb.
    let q = on / grain;
    let blotch = 0.6 * noise(q * 3.1, seed ^ 0xb1) + 0.4 * noise(q * 8.0, seed ^ 0xb2);
    let warm = noise(q * 2.2 + 9.0, seed ^ 0xb3);
    let kind = match face {
        Surface::Fresh => Vec3::new(1.06, 1.07, 1.09),
        Surface::Weathered => Vec3::new(0.97, 0.95, 0.92),
        Surface::Bedding => Vec3::new(1.03, 1.01, 0.97),
        Surface::Underside => Vec3::new(0.82, 0.79, 0.75),
        Surface::Wood | Surface::Soil => Vec3::ONE,
    };
    let rub = 1.0 + 0.36 * (edge - 0.5).max(0.0) - 0.80 * (0.5 - edge).max(0.0);
    let tint = Vec3::new(1.0 + 0.035 * warm, 1.0, 1.0 - 0.045 * warm);
    let color = (tone * kind * tint * (1.0 + 0.15 * blotch) * rub).clamp(Vec3::splat(0.3), Vec3::splat(1.9));

    let up = cover(normal, ao);
    Vertex { position: position.into(), normal: normal.into(), color: color.into(), ao, face: face.code(), up, edge }
}

/// Auflage für Schnee und Moos: nach oben offen UND nicht zu steil.
pub(crate) fn cover(normal: Vec3, ao: f32) -> f32 {
    smooth(0.25, 0.85, normal.y) * smooth(0.25, 0.8, ao)
}

/// Himmelslicht aus Strahlproben gegen Feld und Boden, relativ zu einer
/// FREIEN Fläche gleicher Neigung: das Hemisphärenmodell des Renderers kommt
/// ohne Doppelzählung obendrauf.
pub(crate) fn ambient(shape: &impl Shape, p: Vec3, normal: Vec3, grain: f32) -> f32 {
    const STEPS: [f32; 5] = [0.03, 0.08, 0.16, 0.30, 0.50];
    // Der Startpunkt muss frei liegen, sonst wird die Ecke fälschlich schwarz.
    let mut start = p + normal * (0.012 * grain);
    for _ in 0..3 {
        let deep = 0.008 * grain - shape.distance(start);
        if deep <= 0.0 {
            break;
        }
        start += (shape.gradient(start, 0.006 * grain) + normal * 0.5).normalize_or(normal) * (deep + 0.002 * grain);
    }
    let (mut light, mut total) = (0.0f32, 0.0f32);
    for d in sphere(30) {
        let w = d.dot(normal);
        if w <= 0.05 {
            continue;
        }
        // Von unten kommt nur der Widerschein des Bodens.
        let sky = if d.y > 0.0 { 1.0 } else { 0.45 };
        total += w * sky;
        let mut open = 1.0f32;
        for t in STEPS {
            let q = start + d * (t * grain);
            if q.y < 0.0 {
                break;
            }
            open = open.min(shape.distance(q) / (0.30 * t * grain) + 0.15);
            if open <= 0.0 {
                break;
            }
        }
        if d.y < 0.0 {
            // Je näher der Boden, desto weniger Licht fällt auf ihn.
            open = open.min((-start.y / d.y).max(0.0) / (0.28 * grain)).min(1.0);
        }
        light += w * sky * open.clamp(0.0, 1.0);
    }
    (light / total.max(1e-6)).clamp(0.03, 1.0)
}
