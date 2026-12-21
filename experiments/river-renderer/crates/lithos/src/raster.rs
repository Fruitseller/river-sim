//! Winziger Software-Rasterizer mit Z-Buffer.
//!
//! Kopie aus `flora` (keine Abhängigkeit zwischen den Crates). Er hat zwei Aufgaben: Der Generator misst damit Silhouettenfläche und
//! mittlere Helligkeit jeder LOD-Stufe und eicht sie auf LOD0
//! ([`crate::measure`]); `lithos-preview` zeichnet damit die Kontaktbögen.

use crate::Mesh;
use glam::Vec3;

/// Z-Buffer; kleinere Werte liegen näher am Auge.
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub depth: Vec<f32>,
}

impl Raster {
    pub fn new(width: usize, height: usize) -> Self {
        Raster { width, height, depth: vec![f32::INFINITY; width * height] }
    }

    /// Zeichnet beidseitig. `project` liefert (Pixel-x, Pixel-y, Tiefe),
    /// `shade` bekommt je sichtbarem Pixel (Pixelindex, Dreiecksindex,
    /// baryzentrische Gewichte), überschreibt den vorherigen Wert und meldet
    /// `false`, wenn der Pixel abgeschnitten ist.
    pub fn draw(
        &mut self,
        mesh: &Mesh,
        project: impl Fn(Vec3) -> Vec3,
        mut shade: impl FnMut(usize, usize, [f32; 3]) -> bool,
    ) {
        let p: Vec<Vec3> = mesh.vertices.iter().map(|v| project(v.position.into())).collect();
        for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = [p[tri[0] as usize], p[tri[1] as usize], p[tri[2] as usize]];
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area == 0.0 {
                continue;
            }
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            let x0 = (lo.x - 0.5).ceil().max(0.0) as usize;
            let y0 = (lo.y - 0.5).ceil().max(0.0) as usize;
            let x1 = (hi.x + 0.5).floor().clamp(0.0, self.width as f32) as usize;
            let y1 = (hi.y + 0.5).floor().clamp(0.0, self.height as f32) as usize;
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
                    let i = y * self.width + x;
                    if z < self.depth[i] && shade(i, t, [u, v, w]) {
                        self.depth[i] = z;
                    }
                }
            }
        }
    }
}
