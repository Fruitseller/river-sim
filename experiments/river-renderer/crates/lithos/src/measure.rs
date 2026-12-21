//! Misst, was eine LOD-Stufe im Bild ausmacht: Silhouettenfläche, mittlerer
//! Ton und mittlere Helligkeit über drei Ansichten.

use crate::Mesh;
use crate::raster::Raster;
use glam::Vec3;

const SIZE: usize = 96;

#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// Mittlere Silhouettenfläche in Quadrat-Welteinheiten.
    pub area: f32,
    /// Mittlerer Farbfaktor aller sichtbaren Pixel.
    pub tone: Vec3,
    /// Mittlere Helligkeit (Licht × `ao` × Ton).
    pub light: f32,
}

/// Zwei flache Ansichten und eine von schräg oben.
const VIEWS: [(f32, f32); 3] = [(0.3, 0.15), (1.87, 0.4), (3.6, 0.9)];

pub fn look(mesh: &Mesh, centre: Vec3, radius: f32) -> Look {
    look_turned(mesh, centre, radius, 0.0)
}

/// Wie [`look`], alle Ansichten um `turn` (rad) um die Hochachse versetzt.
pub fn look_turned(mesh: &Mesh, centre: Vec3, radius: f32, turn: f32) -> Look {
    let mut out = Look::default();
    let mut pixels = 0.0f32;
    let zoom = SIZE as f32 * 0.5 / (radius * 1.05);
    for (yaw, pitch) in VIEWS {
        let yaw = yaw + turn;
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
            out.tone += color;
            let lit = 0.45 * (0.5 + 0.5 * n.y) + 0.55 * n.dot(sun).max(0.0);
            out.light += color.element_sum() / 3.0 * v.ao * lit;
        }
    }
    out.area = pixels / VIEWS.len() as f32 / (zoom * zoom);
    out.tone /= pixels.max(1.0);
    out.light /= pixels.max(1.0);
    out
}
