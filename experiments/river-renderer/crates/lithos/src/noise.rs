//! Wertrauschen und Streuung in 3D.

use glam::Vec3;

/// Streuwert einer Gitterzelle.
fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= (z as u32).wrapping_mul(0xc2b2_ae3d) ^ seed;
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// Glattes Wertrauschen, etwa −1 … 1, Zellgröße 1.
pub(crate) fn noise(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let [x, y, z] = [cell.x as i32, cell.y as i32, cell.z as i32];
    let at = |dx: i32, dy: i32, dz: i32| {
        (hash(x + dx, y + dy, z + dz, seed) >> 8) as f32 * (2.0 / (1u32 << 24) as f32) - 1.0
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |dy, dz| lerp(at(0, dy, dz), at(1, dy, dz), f.x);
    lerp(lerp(row(0, 0), row(1, 0), f.y), lerp(row(0, 1), row(1, 1), f.y), f.z)
}

/// Fester Zufallswert je Feld, 0 … 1.
pub(crate) fn chance(i: i32, j: i32, seed: u32) -> f32 {
    (hash(i, j, 0, seed) >> 8) as f32 / (1u32 << 24) as f32
}

/// Quadrierter Abstand zum nächsten Streupunkt (Worley), Zellgröße 1. Als
/// Vertiefung gelesen: muschelige Dellen, die sich in scharfen Graten treffen.
pub(crate) fn scallop(p: Vec3, seed: u32) -> f32 {
    // Punkte in der Mitte ihrer Zelle halten: dann genügen acht Nachbarn.
    let cell = (p - 0.5).floor();
    let mut best = f32::MAX;
    for i in 0..8 {
        let c = cell + Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
        let h = hash(c.x as i32, c.y as i32, c.z as i32, seed);
        let jitter = Vec3::new((h & 1023) as f32, (h >> 10 & 1023) as f32, (h >> 20 & 1023) as f32) / 1023.0;
        best = best.min(p.distance_squared(c + 0.15 + 0.7 * jitter));
    }
    best
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn mix2(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `n` gleichmäßig über die Kugel verteilte Richtungen (Fibonacci-Spirale).
pub(crate) fn sphere(n: usize) -> impl Iterator<Item = Vec3> {
    (0..n).map(move |i| {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
        let r = (1.0 - y * y).sqrt();
        let a = i as f32 * 2.399_963;
        Vec3::new(a.cos() * r, y, a.sin() * r)
    })
}
