//! Bestands-Körper für die Ferne: mehrere Kronen als EIN Mesh. Wo eine Krone nur
//! noch wenige Pixel groß ist, ersetzt ein Körper rund zehn Bäume. Er schließt das
//! Dach (dunkler Sockel zwischen den Kronen) und behält ihre Silhouette: Nadelholz
//! gezackt, Laubholz wolkig, Kiefer schirmig, Gebüsch flach.
//!
//! Maßstab wie `flora`: 1 = reifer Waldbaum. Die Farbe ist neutral, der Bestand
//! färbt sie über den Ton der Pflanze.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};

use super::library::{Entry, Hull};

/// Reihenfolge = Nummer, in WGSL `CLUMP_<NAME>`.
pub const FAMILIES: [&str; 4] = ["SPIRE", "CLOUD", "UMBRELLA", "THICKET"];
pub const VARIANTS: usize = 3;
pub const COUNT: usize = FAMILIES.len() * VARIANTS;

struct Shape {
    crowns: usize,
    /// Radius des ganzen Körpers.
    spread: f32,
    height: [f32; 2],
    radius: [f32; 2],
}

const SHAPES: [Shape; 4] = [
    Shape { crowns: 12, spread: 0.70, height: [0.72, 1.24], radius: [0.17, 0.24] },
    Shape { crowns: 9, spread: 0.62, height: [0.62, 1.00], radius: [0.23, 0.36] },
    Shape { crowns: 9, spread: 0.66, height: [0.70, 1.04], radius: [0.22, 0.31] },
    Shape { crowns: 8, spread: 0.46, height: [0.12, 0.27], radius: [0.14, 0.24] },
];

struct Rng(u32);

impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let x = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((x >> 22) ^ x) as f32 / u32::MAX as f32
    }

    fn range(&mut self, [a, b]: [f32; 2]) -> f32 {
        a + (b - a) * self.unit()
    }
}

pub fn entries() -> impl Iterator<Item = Entry> {
    (0..COUNT).map(|k| entry(k / VARIANTS, k % VARIANTS))
}

fn entry(family: usize, variant: usize) -> Entry {
    let shape = &SHAPES[family];
    let lod = |coarse: bool| {
        // Gleiche Kronen in beiden Stufen: derselbe Zufallsstrom.
        let mut rng = Rng(0x9e37_79b9 ^ (family * 97 + variant * 31 + 7) as u32);
        let mut m = flora::Mesh::default();
        for k in 0..shape.crowns {
            // Sonnenblumen-Muster, verwackelt: dicht und ohne Reihen.
            let r = ((k as f32 + 0.35) / shape.crowns as f32).sqrt() * shape.spread * (0.88 + 0.24 * rng.unit());
            let a = k as f32 * 2.399_963 + variant as f32 * 1.3 + rng.unit() * 0.5;
            let foot = Vec2::from_angle(a) * r;
            // Zum Rand hin niedriger: Waldmantel.
            let edge = 1.0 - 0.16 * (r / shape.spread).powi(2);
            let (h, w) = (rng.range(shape.height) * edge, rng.range(shape.radius));
            let (turn, tone) = (rng.unit() * TAU, 0.70 + 0.60 * rng.unit());
            crown(&mut m, family, foot, h, w, turn, tone, coarse);
        }
        m
    };
    let top = shape.height[1];
    let radius = shape.spread + shape.radius[1] * 0.6;
    let hull = Hull {
        base: top * 0.2,
        top,
        radius,
        extinction: 3.0,
        profile: [radius; 8],
        albedo: [1.0, 1.0, 1.0, 0.05 * top],
        ..Default::default()
    };
    let empty = [flora::Mesh::default(), flora::Mesh::default()];
    Entry { lods: empty.into_iter().chain([lod(false), lod(true)]).collect(), hull, rooted: true }
}

/// Eine Krone als Ringe (Höhe, Radius, ao) um die Achse, oben eine Spitze.
#[allow(clippy::too_many_arguments)]
fn crown(m: &mut flora::Mesh, family: usize, foot: Vec2, h: f32, w: f32, turn: f32, tone: f32, coarse: bool) {
    // Je Schale: untere Ringe, dann Spitze. Zwei Schalen beim Nadelbaum: Etagen.
    type Shell = (&'static [(f32, f32, f32)], (f32, f32));
    let (shells, sides): (&[Shell], usize) = match (family, coarse) {
        (0, false) => (&[(&[(0.12, 1.0, 0.10)], (0.70, 0.55)), (&[(0.46, 0.66, 0.28)], (1.0, 1.0))], 6),
        (0, true) => (&[(&[(0.12, 0.95, 0.12)], (1.0, 1.0))], 4),
        (1, false) => (&[(&[(0.22, 0.80, 0.08), (0.60, 1.02, 0.34), (0.86, 0.66, 0.78)], (1.0, 1.0))], 6),
        (1, true) => (&[(&[(0.25, 0.92, 0.10), (0.74, 0.88, 0.58)], (1.0, 1.0))], 5),
        (2, false) => (&[(&[(0.46, 0.62, 0.10), (0.74, 1.05, 0.45)], (1.0, 1.0))], 6),
        (2, true) => (&[(&[(0.50, 0.95, 0.40)], (1.0, 1.0))], 5),
        (_, false) => (&[(&[(0.0, 1.0, 0.25), (0.58, 0.86, 0.72)], (1.0, 1.0))], 6),
        (_, true) => (&[(&[(0.0, 1.0, 0.35)], (1.0, 1.0))], 5),
    };
    // Eine Spitze je Krone hält alle Schalen als EIN Element zusammen.
    let mut hub = None;
    for (rings, (tip_y, tip_ao)) in shells {
        let start = m.vertices.len() as u32;
        let vertex = |p: Vec3, n: Vec3, ao: f32| flora::Vertex {
            position: p.to_array(),
            normal: n.normalize().to_array(),
            color: [tone; 3],
            ao,
            leaf: 1.0,
            wind: p.y / h,
            phase: turn / TAU,
        };
        for (r, &(y, radius, ao)) in rings.iter().enumerate() {
            for s in 0..sides {
                let a = turn + (s as f32 + 0.5 * r as f32) / sides as f32 * TAU;
                // Nadelholz: jede zweite Zacke eingezogen; Laub: leicht unrund.
                let ragged = match family {
                    0 if s % 2 == 1 => 0.62,
                    0 => 1.12,
                    _ => 0.88 + 0.24 * ((s * 5 + r * 3) % 4) as f32 / 3.0,
                };
                let d = Vec2::from_angle(a);
                let q = foot + d * radius * w * ragged;
                // Zacken hängen.
                let y = if family == 0 && s % 2 == 0 { y - 0.05 } else { y };
                let up = if family == 0 { 0.55 } else { 0.25 + 1.1 * y };
                m.vertices.push(vertex(Vec3::new(q.x, y * h, q.y), Vec3::new(d.x, up, d.y), ao));
            }
        }
        let tip = m.vertices.len() as u32;
        let lean = Vec2::from_angle(turn * 3.0) * w * 0.12;
        m.vertices.push(vertex(Vec3::new(foot.x + lean.x, tip_y * h, foot.y + lean.y), Vec3::Y, *tip_ao));
        let n = sides as u32;
        for r in 0..rings.len() as u32 - 1 {
            for s in 0..n {
                let (a, b) = (start + r * n + s, start + r * n + (s + 1) % n);
                m.indices.extend([a, a + n, b, b, a + n, b + n]);
            }
        }
        let last = start + (rings.len() as u32 - 1) * n;
        for s in 0..n {
            m.indices.extend([last + s, tip, last + (s + 1) % n]);
        }
        if let Some(h) = hub {
            // Entartetes Dreieck: verbindet die Schalen, zeichnet nichts.
            m.indices.extend([h, tip, tip]);
        }
        hub = Some(tip);
    }
}
