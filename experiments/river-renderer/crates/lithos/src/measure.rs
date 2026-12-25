//! Misst, was eine LOD-Stufe im Bild ausmacht: Silhouettenfläche, mittlerer
//! Ton und mittlere Helligkeit über drei Ansichten.

use crate::Mesh;
use glam::Vec3;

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
    let views = VIEWS.map(|(yaw, pitch)| (yaw + turn, pitch));
    let (pixels, area) = bake::look(mesh, centre, radius, 96, views, |v, light| {
        let color = Vec3::from(v.color);
        out.tone += color;
        out.light += color.element_sum() / 3.0 * v.ao * light;
    });
    out.area = area;
    out.tone /= pixels.max(1.0);
    out.light /= pixels.max(1.0);
    out
}
