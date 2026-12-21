//! Misst, was eine LOD-Stufe im Bild ausmacht: Silhouettenfläche, mittlere
//! Farbe und mittlere Helligkeit über drei Ansichten.

use crate::Mesh;
use crate::raster::Raster;
use glam::Vec3;

const SIZE: usize = 112;

#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// Mittlere Silhouettenfläche in Quadrat-Welteinheiten.
    pub area: f32,
    /// Mittlere Albedo aller sichtbaren Pixel.
    pub albedo: Vec3,
    /// Mittlere Albedo des sichtbaren Laubs.
    pub leaf_albedo: Vec3,
    /// Mittlere Helligkeit des sichtbaren Laubs (Licht × `ao`).
    pub leaf_light: f32,
}

/// Zwei Seitenansichten und eine von schräg oben.
const VIEWS: [(f32, f32); 3] = [(0.3, 0.0), (1.87, 0.25), (3.6, 0.8)];

pub fn look(mesh: &Mesh, centre: Vec3, radius: f32) -> Look {
    let mut out = Look::default();
    let (mut pixels, mut leaves) = (0.0f32, 0.0f32);
    let zoom = SIZE as f32 * 0.5 / (radius * 1.05);
    for (yaw, pitch) in VIEWS {
        let eye = Vec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
        let right = Vec3::Y.cross(eye).normalize();
        let up = eye.cross(right);
        let sun = (eye * 0.4 + right * 0.7 + Vec3::Y * 0.7).normalize();
        let mut hit = vec![None; SIZE * SIZE];
        let mut raster = Raster::new(SIZE, SIZE);
        raster.draw(
            mesh,
            |p| {
                let q = (p - centre) * zoom;
                let mid = SIZE as f32 * 0.5;
                Vec3::new(mid + q.dot(right), mid - q.dot(up), -q.dot(eye))
            },
            |i, t, w| {
                hit[i] = Some((t, w));
                true
            },
        );
        for (t, w) in hit.into_iter().flatten() {
            let v = mesh.sample(t, w);
            let color = Vec3::from(v.color);
            let n = Vec3::from(v.normal).normalize_or(Vec3::Y);
            pixels += 1.0;
            out.albedo += color;
            if v.leaf > 0.5 {
                leaves += 1.0;
                out.leaf_albedo += color;
                out.leaf_light += v.ao * (0.45 * (0.5 + 0.5 * n.y) + 0.55 * n.dot(sun).max(0.0));
            }
        }
    }
    out.area = pixels / VIEWS.len() as f32 / (zoom * zoom);
    out.albedo /= pixels.max(1.0);
    out.leaf_albedo /= leaves.max(1.0);
    out.leaf_light /= leaves.max(1.0);
    out
}
