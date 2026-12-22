//! Bestands-Körper für die Ferne: mehrere Kronen als EIN Mesh. Wo eine Krone nur
//! noch wenige Pixel groß ist, ersetzt ein Körper rund zehn Bäume. Er schließt das
//! Dach (dunkler Kern je Krone) und behält ihre Silhouette: Nadelholz gezackt,
//! Laubholz wolkig, Kiefer schirmig, Gebüsch flach. Gezeichnet aus denselben
//! Blattkarten wie die Einzelbäume daneben.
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
            let tone = 0.74 + 0.52 * rng.unit();
            // Eigener Strom je Krone: beide Stufen haben so dieselben Kronen.
            let mut leaves = Rng(rng.0 ^ 0x5bd1_e995);
            crown(&mut m, &mut leaves, family, foot, h, w, tone, if coarse { 10 } else { 22 });
        }
        m
    };
    let top = shape.height[1];
    let radius = shape.spread + shape.radius[1];
    let hull = Hull {
        base: top * 0.2,
        top,
        radius,
        extinction: 3.0,
        profile: [radius; 8],
        albedo: [1.0, 1.0, 1.0, 0.0],
        wind: [0.05 * top, 0.25, 0.012 * top, 1.0],
        // Nadelholz, Kiefer, Laubwolke, Dickicht.
        center: [0.0, 0.0, 0.0, [0.18, 0.30, 0.55, 0.18][family]],
        ..Default::default()
    };
    let empty = [flora::Mesh::default(), flora::Mesh::default()];
    Entry { lods: empty.into_iter().chain([lod(false), lod(true)]).collect(), hull, rooted: false }
}

/// Eine Krone: Blattkarten auf ihrer Hülle, darin ein dunkler Kern, der sie schließt.
/// Karten statt einer glatten Schale: daneben stehen Bäume aus denselben Karten, eine
/// Schale läse sich dort als Kugel.
#[allow(clippy::too_many_arguments)]
fn crown(m: &mut flora::Mesh, rng: &mut Rng, family: usize, foot: Vec2, h: f32, w: f32, tone: f32, cards: usize) {
    let foot = Vec3::new(foot.x, 0.0, foot.y);
    let spire = family == 0;
    // Hülle: Kegel (Nadelholz) oder Ellipsoid (Mitte, halbe Höhe; Anteile von h).
    let (mid, half) = match family {
        1 => (0.62, 0.40),
        2 => (0.78, 0.22),
        _ => (0.30, 0.70),
    };
    // Punkt und Normale der Hülle: `t` 0 unten … 1 Spitze, `a` Azimut.
    let shell = |t: f32, a: f32| {
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        if spire {
            let r = w * (1.0 - t).powf(0.85);
            (foot + d * r + Vec3::Y * h * (0.10 + 0.88 * t), (d + Vec3::Y * 0.45).normalize())
        } else {
            let up = 2.0 * t - 1.0;
            let r = (1.0 - up * up).max(0.0).sqrt();
            let p = foot + d * r * w + Vec3::Y * h * (mid + half * up);
            (p, (d * r / w + Vec3::Y * up / (half * h)).normalize())
        }
    };
    let phase = rng.unit();
    let vertex = |p: Vec3, n: Vec3, shade: f32, ao: f32| flora::Vertex {
        position: p.to_array(),
        normal: n.normalize().to_array(),
        color: [shade; 3],
        ao,
        leaf: 1.0,
        wind: (p.y / h).clamp(0.0, 1.0),
        phase,
    };

    // Kern: Doppelkegel, fast schwarz. Er zeigt sich nur in den Lücken der Karten.
    const SIDES: u32 = 5;
    let start = m.vertices.len() as u32;
    let (low, belly, top) = if spire { (0.08, 0.16, 0.90) } else { (mid - 0.8 * half, mid, mid + 0.72 * half) };
    m.vertices.push(vertex(foot + Vec3::Y * h * low.max(0.0), Vec3::Y, 0.35 * tone, 0.05));
    m.vertices.push(vertex(foot + Vec3::Y * h * top, Vec3::Y, 0.35 * tone, 0.25));
    for s in 0..SIDES {
        let d = Vec2::from_angle(s as f32 / SIDES as f32 * TAU);
        let p = foot + Vec3::new(d.x, 0.0, d.y) * w * 0.70 + Vec3::Y * h * belly;
        m.vertices.push(vertex(p, Vec3::new(d.x, 0.6, d.y), 0.35 * tone, 0.10));
        let (a, b) = (start + 2 + s, start + 2 + (s + 1) % SIDES);
        m.indices.extend([start + 1, b, a, start, a, b]);
    }

    for k in 0..cards {
        // Gleichmäßig über die Höhe, Azimut im goldenen Winkel. Die Unterseite sieht
        // von oben niemand: dort liegen kaum Karten.
        let t = (k as f32 + 0.3 + 0.6 * rng.unit()) / cards as f32;
        let t = if spire { t * 0.97 } else { 0.24 + 0.74 * t };
        let (p, n) = shell(t, k as f32 * 2.399_963 + phase * TAU + rng.unit() * 0.7);
        let side = n.cross(Vec3::Y).normalize_or(Vec3::X);
        let rise = side.cross(n);
        let shade = tone * (0.72 + 0.56 * rng.unit());
        let light = 0.12 + 0.88 * t * t * (3.0 - 2.0 * t);
        let base = m.vertices.len() as u32;
        if spire {
            // Hängender Zweig: schmales Dreieck, Spitze nach außen unten.
            let size = w * (0.50 + 0.65 * (1.0 - t));
            let out = Vec3::new(n.x, 0.0, n.z).normalize_or(Vec3::X);
            m.vertices.push(vertex(
                p - out * size * 0.55 + side * size * 0.42 + Vec3::Y * size * 0.30,
                n,
                shade,
                light,
            ));
            m.vertices.push(vertex(
                p - out * size * 0.55 - side * size * 0.42 + Vec3::Y * size * 0.30,
                n,
                shade,
                light,
            ));
            m.vertices.push(vertex(p + out * size * 0.50 - Vec3::Y * size * 0.22, n + out * 0.4, shade * 1.1, light));
            m.indices.extend([base, base + 1, base + 2]);
        } else {
            // Büschel: verdrehtes, entlang der Diagonale geknicktes Viereck.
            let size = w * (0.46 + 0.26 * rng.unit());
            let turn = Vec2::from_angle(rng.unit() * TAU);
            let (u, v) = (side * turn.x + rise * turn.y, rise * turn.x - side * turn.y);
            for (x, y, lift) in [(-1.0, 0.0, -0.18), (0.0, -0.72, 0.12), (0.0, 0.72, 0.12), (1.0, 0.0, -0.18f32)] {
                let q = p + (u * x + v * y) * size + n * lift * size;
                m.vertices.push(vertex(q, n + (u * x + v * y) * 0.45, shade, light));
            }
            m.indices.extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
        }
    }
    if spire {
        // Gipfeltrieb.
        let base = m.vertices.len() as u32;
        for s in 0..3 {
            let d = Vec2::from_angle(s as f32 / 3.0 * TAU + phase);
            let p = foot + Vec3::new(d.x, 0.0, d.y) * w * 0.14 + Vec3::Y * h * 0.84;
            m.vertices.push(vertex(p, Vec3::new(d.x, 0.5, d.y), tone, 0.8));
        }
        m.vertices.push(vertex(foot + Vec3::Y * h * 1.03, Vec3::Y, tone, 1.0));
        m.indices.extend([0, 1, 3, 1, 2, 3, 2, 0, 3].map(|i: u32| base + i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Karten müssen eigene Elemente bleiben (sonst wächst der Körper als Klumpen ein),
    /// und die grobe Stufe behält dieselben Kronen.
    #[test]
    fn bodies_are_loose_cards_within_their_hull() {
        for e in entries() {
            let [fine, coarse] = [&e.lods[2], &e.lods[3]];
            assert!(fine.triangles() > coarse.triangles() && coarse.triangles() > 60);
            for v in fine.vertices.iter().chain(&coarse.vertices) {
                let p = Vec3::from(v.position);
                assert!(p.is_finite() && Vec2::new(p.x, p.z).length() < e.hull.radius * 1.35, "{p}");
                assert!(p.y < e.hull.top * 1.25 + 0.1, "{p} über {}", e.hull.top);
            }
        }
    }
}
