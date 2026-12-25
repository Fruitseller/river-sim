//! Halme der Wiese als Spindeln: jeder Halm ist eine Mittellinie mit einer Breite. Der
//! Vertex-Shader (`blade_vertex` in `tree.wgsl`) dreht die Breite zur Kamera, biegt die
//! Linie als Bogen um den festen Fuß und hält sie im Bild mindestens einen Bruchteil eines
//! Pixels breit. So sieht jeder Halm von allen Seiten gleich dick aus und verschwindet nie
//! auf der Schmalseite, wie ein gestreckter Gauß-Splat, nur opak und ohne Sortieren.
//!
//! Idee und Streuung der Maße nach `examples/examples/storm-meadow/meadow.js` aus
//! Gaussian-Splat-Lite (Apache-2.0, William Liu), hier neu geschrieben.
//!
//! Ein Halm-Mesh nutzt das Vertex-Format der Bibliothek mit eigener Bedeutung:
//!
//! | Feld | Inhalt |
//! | --- | --- |
//! | `position` | Punkt der Mittellinie in Ruhe |
//! | `ao` | halbe Breite mit Vorzeichen der Seite, in `WIDEST` |
//! | `color` | r Helligkeit (0,5 = 1), g wie strohig, b Ähre |
//! | `wind` | 0 Fuß … 1 Spitze |

use std::f32::consts::TAU;

use glam::Vec3;

/// Halbe Breite bei `ao` = 1, Gegenstück `BLADE_WIDEST` in `tree.wgsl`.
const WIDEST: f32 = 0.01;

/// Maße einer Grasart im Maßstab der Bäume (1 = reifer Waldbaum).
struct Sward {
    /// Halme fein und grob.
    blades: [usize; 2],
    height: f32,
    /// Höhe, nach der sich der Ausschlag im Wind richtet.
    sway: f32,
    /// Radius des Horsts am Boden. Breiter als der halbe Ringabstand: die Horste greifen ineinander.
    radius: f32,
    /// Halbe Breite der Halme.
    width: f32,
    /// Anteil der Halme mit Ähre.
    ears: f32,
    straw: f32,
}

/// Namen der Grasarten in WGSL (`GK_<NAME>`): kurz und dicht, hoch, trocken mit Ähren.
/// Ihre Nummern stehen vor denen von `flora::GroundKind`.
pub const GRASSES: [&str; 3] = ["GRASSSHORT", "GRASSLONG", "GRASSDRY"];
const SWARDS: [Sward; GRASSES.len()] = [
    Sward { blades: [40, 16], height: 0.058, sway: 0.020, radius: 0.052, width: 0.0016, ears: 0.0, straw: 0.35 },
    Sward { blades: [42, 16], height: 0.128, sway: 0.045, radius: 0.054, width: 0.0021, ears: 0.03, straw: 0.40 },
    Sward { blades: [38, 15], height: 0.112, sway: 0.045, radius: 0.052, width: 0.0018, ears: 0.10, straw: 0.70 },
];

pub struct Blades {
    /// Fein und grob.
    pub lods: [flora::Mesh; 2],
    pub top: f32,
    pub radius: f32,
    pub sway: f32,
}

pub(super) struct Rng(pub(super) u32);

impl Rng {
    pub(super) fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let x = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((x >> 22) ^ x) as f32 / u32::MAX as f32
    }

    pub(super) fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
}

/// Halme der Grasart `kind` (Platz in `GRASSES`).
pub fn blades(kind: usize, variant: usize) -> Blades {
    let s = &SWARDS[kind];
    let lods = [0, 1].map(|lod| {
        let mut rng = Rng(0x51ab_3c07 ^ (kind * 131 + variant * 17) as u32);
        let mut m = flora::Mesh::default();
        let n = s.blades[lod];
        // Gleiche Fläche in beiden Stufen, aber höchstens gut doppelt so breit.
        let wide = (s.blades[0] as f32 / n as f32).powf(0.85);
        for i in 0..n {
            let a = i as f32 * 2.399_963 + rng.range(-0.5, 0.5);
            let r = s.radius * ((i as f32 + rng.unit()) / n as f32).sqrt();
            let root = Vec3::new(a.cos() * r, 0.0, a.sin() * r);
            let (turn, lean) = (rng.unit() * TAU, rng.range(0.05, 0.50));
            let axis = Vec3::new(lean * turn.cos(), 1.0, lean * turn.sin()).normalize();
            let len = s.height * (0.45 + 0.85 * rng.unit().powf(0.8));
            let half = s.width * rng.range(0.70, 1.35) * wide;
            let color = [rng.range(0.36, 0.64), (s.straw + rng.range(-0.35, 0.35)).clamp(0.0, 1.0), 0.0];
            let phase = rng.unit();
            let ear = rng.unit() < s.ears;
            let mut vertex = |t: f32, half: f32, color: [f32; 3]| {
                m.vertices.push(flora::Vertex {
                    position: (root + axis * len * t).to_array(),
                    normal: axis.to_array(),
                    color,
                    ao: half / WIDEST,
                    leaf: 1.0,
                    wind: t.min(1.0),
                    phase,
                });
                m.vertices.len() as u32 - 1
            };
            if lod == 1 {
                let tri = [vertex(0.0, -half, color), vertex(0.0, half, color), vertex(1.0, 0.0, color)];
                m.indices.extend(tri);
                continue;
            }
            let [a, b] = [-0.8, 0.8].map(|side| vertex(0.0, side * half, color));
            let [c, d] = [-1.0, 1.0].map(|side| vertex(0.42, side * half, color));
            let [e, f] = [-0.62, 0.62].map(|side| vertex(0.76, side * half, color));
            let tip = vertex(1.0, 0.0, color);
            // Drei Abschnitte: ein langer Halm liegt als Bogen im Wind, nicht als Knick.
            m.indices.extend([a, b, c, c, b, d, c, d, e, e, d, f, e, f, tip]);
            if ear {
                let color = [rng.range(0.45, 0.62), 1.0, 1.0];
                let [low, high] = [vertex(0.86, 0.0, color), vertex(1.12, 0.0, color)];
                let [left, right] = [-0.8, 0.8].map(|side| vertex(0.97, side * half, color));
                m.indices.extend([low, right, left, left, right, high]);
            }
        }
        m
    });
    Blades { lods, top: s.height * 1.15, radius: s.radius + 0.4 * s.height, sway: s.sway }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_are_loose_elements_rooted_in_the_ground() {
        for kind in 0..GRASSES.len() {
            let b = blades(kind, 1);
            assert!(b.lods[0].triangles() > 4 * b.lods[1].triangles());
            for v in b.lods.iter().flat_map(|m| &m.vertices) {
                assert!(v.position[1] >= 0.0 && v.position[1] < 1.3 * b.top && v.ao.abs() <= 1.0);
                assert!((0.0..=1.0).contains(&v.wind));
            }
        }
    }
}
