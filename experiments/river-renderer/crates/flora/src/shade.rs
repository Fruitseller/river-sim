//! Selbstverschattung der Krone aus einem Dichtegitter.
//!
//! Die Laubfläche von LOD0 wird in ein grobes Gitter verteilt; je Zelle folgt
//! daraus eine Extinktion (Beer-Lambert). Strahlproben über die Himmelskugel
//! ergeben den Lichtanteil, der dort ankommt. ALLE LOD-Stufen lesen dasselbe
//! Gitter, deshalb stimmt die Verschattung zwischen ihnen überein.

use crate::plan::Blade;
use glam::Vec3;

const CELLS: f32 = 26.0;
const RAYS: usize = 18;

pub(crate) struct ShadeGrid {
    min: Vec3,
    cell: f32,
    dims: [usize; 3],
    light: Vec<f32>,
}

impl ShadeGrid {
    pub fn new(blades: &[Blade], opacity: f32) -> Self {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for b in blades {
            let tip = b.base + b.dir * b.len;
            lo = lo.min(b.base).min(tip);
            hi = hi.max(b.base).max(tip);
        }
        if blades.is_empty() {
            return ShadeGrid { min: Vec3::ZERO, cell: 1.0, dims: [1; 3], light: vec![1.0] };
        }
        let cell = (hi - lo).max_element().max(1e-3) / CELLS;
        let min = lo - Vec3::splat(cell);
        let d = ((hi - lo) / cell).ceil() + Vec3::splat(3.0);
        let dims = [d.x as usize, d.y as usize, d.z as usize];
        let mut sigma = vec![0.0f32; dims[0] * dims[1] * dims[2]];
        let index = |p: Vec3| -> Option<usize> {
            let c = (p - min) / cell;
            if c.min_element() < 0.0 {
                return None;
            }
            let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
            (x < dims[0] && y < dims[1] && z < dims[2]).then(|| (y * dims[2] + z) * dims[0] + x)
        };
        for b in blades {
            // Drachenviereck: Fläche = Länge · Breite / 2; ein zufällig
            // stehendes Blatt verdeckt im Mittel die Hälfte davon.
            let part = opacity * 0.25 * b.len * b.width / cell.powi(3) / 3.0;
            for t in [0.2, 0.5, 0.8] {
                if let Some(i) = index(b.base + b.dir * (b.len * t)) {
                    sigma[i] += part;
                }
            }
        }
        let rays: Vec<(Vec3, f32)> = (0..RAYS)
            .map(|i| {
                let y = 1.0 - 2.0 * (i as f32 + 0.5) / RAYS as f32;
                let r = (1.0 - y * y).sqrt();
                let a = i as f32 * 2.399_963;
                // Von unten kommt nur der Widerschein des Bodens.
                (Vec3::new(a.cos() * r, y, a.sin() * r), 0.12 + 0.88 * (0.35 + y).clamp(0.0, 1.0))
            })
            .collect();
        let norm: f32 = rays.iter().map(|r| r.1).sum();
        let mut light = vec![0.0; sigma.len()];
        for y in 0..dims[1] {
            for z in 0..dims[2] {
                for x in 0..dims[0] {
                    let p = min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cell;
                    let mut sum = 0.0;
                    for (d, w) in &rays {
                        let mut tau = 0.0;
                        let mut q = p + d * (0.75 * cell);
                        while let Some(i) = index(q) {
                            tau += sigma[i];
                            if tau * cell > 5.0 {
                                break;
                            }
                            q += d * cell;
                        }
                        sum += w * (-tau * cell).exp();
                    }
                    light[(y * dims[2] + z) * dims[0] + x] = sum / norm;
                }
            }
        }
        ShadeGrid { min, cell, dims, light }
    }

    /// Lichtanteil am Punkt, trilinear; außerhalb des Gitters der Randwert.
    pub fn sample(&self, p: Vec3) -> f32 {
        let c = (p - self.min) / self.cell - 0.5;
        let hi = Vec3::new(self.dims[0] as f32, self.dims[1] as f32, self.dims[2] as f32) - 1.0;
        let c = c.clamp(Vec3::ZERO, hi);
        let f = c.floor();
        let t = c - f;
        let at = |x: usize, y: usize, z: usize| {
            let x = x.min(self.dims[0] - 1);
            let y = y.min(self.dims[1] - 1);
            let z = z.min(self.dims[2] - 1);
            self.light[(y * self.dims[2] + z) * self.dims[0] + x]
        };
        let (x, y, z) = (f.x as usize, f.y as usize, f.z as usize);
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let row = |y, z| lerp(at(x, y, z), at(x + 1, y, z), t.x);
        lerp(lerp(row(y, z), row(y + 1, z), t.y), lerp(row(y, z + 1), row(y + 1, z + 1), t.y), t.z)
    }
}
