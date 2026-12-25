//! Winziger Software-Rasterizer mit Z-Buffer: Die Generatoren messen damit
//! Silhouettenfläche und mittlere Helligkeit jeder LOD-Stufe und eichen sie auf
//! LOD0.

use crate::mesh::{Mesh, floats};
use bytemuck::Pod;
use glam::Vec3;

/// Sieht `mesh` aus drei Richtungen (Drehung um Y, Höhe; rad) in Bildern von
/// `size`² Pixeln an. `pixel` bekommt je sichtbarem Pixel die gemischten
/// Attribute und die Helligkeit aus Himmel und Sonne. Liefert die Zahl der
/// Pixel und die mittlere Silhouettenfläche in Quadrat-Welteinheiten.
pub fn look<V: Pod>(
    mesh: &Mesh<V>,
    centre: Vec3,
    radius: f32,
    size: usize,
    views: [(f32, f32); 3],
    mut pixel: impl FnMut(&V, f32),
) -> (f32, f32) {
    let mut pixels = 0.0f32;
    let zoom = size as f32 * 0.5 / (radius * 1.05);
    for (yaw, pitch) in views {
        let eye = Vec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
        let right = Vec3::Y.cross(eye).normalize();
        let up = eye.cross(right);
        let sun = (eye * 0.4 + right * 0.7 + Vec3::Y * 0.7).normalize();
        let project = |p: Vec3| {
            let q = (p - centre) * zoom;
            let mid = size as f32 * 0.5;
            Vec3::new(mid + q.dot(right), mid - q.dot(up), -q.dot(eye))
        };
        let points: Vec<Vec3> = mesh.points().map(project).collect();
        for (t, w) in draw(&points, &mesh.indices, size).into_iter().flatten() {
            let v = mesh.sample(t, w);
            let n = Vec3::from_slice(&floats(&v)[3..]).normalize_or(Vec3::Y);
            pixels += 1.0;
            pixel(&v, 0.45 * (0.5 + 0.5 * n.y) + 0.55 * n.dot(sun).max(0.0));
        }
    }
    (pixels, pixels / views.len() as f32 / (zoom * zoom))
}

/// Je Pixel das vorderste Dreieck und die baryzentrischen Gewichte darauf,
/// beidseitig gezeichnet. `p`: Pixel-x, Pixel-y, Tiefe.
fn draw(p: &[Vec3], indices: &[u32], size: usize) -> Vec<Option<(usize, [f32; 3])>> {
    let mut hit = vec![None; size * size];
    let mut depth = vec![f32::INFINITY; size * size];
    for (t, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = tri.map(|i| p[i as usize]);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area == 0.0 {
            continue;
        }
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let x0 = (lo.x - 0.5).ceil().max(0.0) as usize;
        let y0 = (lo.y - 0.5).ceil().max(0.0) as usize;
        let x1 = (hi.x + 0.5).floor().clamp(0.0, size as f32) as usize;
        let y1 = (hi.y + 0.5).floor().clamp(0.0, size as f32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let (qx, qy) = (x as f32 + 0.5, y as f32 + 0.5);
                let u = ((b.x - qx) * (c.y - qy) - (b.y - qy) * (c.x - qx)) / area;
                let v = ((c.x - qx) * (a.y - qy) - (c.y - qy) * (a.x - qx)) / area;
                let w = 1.0 - u - v;
                if u < 0.0 || v < 0.0 || w < 0.0 {
                    continue;
                }
                let z = u * a.z + v * b.z + w * c.z;
                let i = y * size + x;
                if z < depth[i] {
                    depth[i] = z;
                    hit[i] = Some((t, [u, v, w]));
                }
            }
        }
    }
    hit
}
