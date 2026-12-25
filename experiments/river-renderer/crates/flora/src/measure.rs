//! Misst, was eine LOD-Stufe im Bild ausmacht: Silhouettenfläche, mittlere
//! Farbe und mittlere Helligkeit über drei Ansichten.

use crate::Mesh;
use glam::Vec3;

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
    let mut leaves = 0.0f32;
    let (pixels, area) = bake::look(mesh, centre, radius, 112, VIEWS, |v, light| {
        let color = Vec3::from(v.color);
        out.albedo += color;
        if v.leaf > 0.5 {
            leaves += 1.0;
            out.leaf_albedo += color;
            out.leaf_light += v.ao * light;
        }
    });
    out.area = area;
    out.albedo /= pixels.max(1.0);
    out.leaf_albedo /= leaves.max(1.0);
    out.leaf_light /= leaves.max(1.0);
    out
}
