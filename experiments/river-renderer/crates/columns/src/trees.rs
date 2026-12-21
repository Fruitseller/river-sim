//! Baumformen als kleine Dichtevolumen, prozedural erzeugt. Der Tracer
//! marschiert durch sie; ihre 3D-Mips sind zugleich das LOD: aus dem Baum wird
//! mit wachsendem Fußabdruck stetig ein trübes Medium.
//!
//! Kanäle: R Dichte, G Sonnendurchlass über die nächsten `NEAR` Welteinheiten
//! (Sonne steht fest, also vorab gerechnet), B Himmelsanteil, A Büscheltönung.

pub const W: usize = 48;
pub const H: usize = 64;
pub const VARIANTS: usize = 16;
/// Variante < CONIFERS ist Laubbaum, darüber Nadelbaum.
pub const CONIFERS: usize = 8;
/// Nennmaße für die Lichtrechnung (Breite, Höhe in Welteinheiten).
const NOMINAL: [f32; 2] = [0.135, 0.29];
/// Reichweite der Selbstverschattung; weiter weg rechnet der Kronen-Atlas.
pub const NEAR: f32 = 0.06;
pub const SIGMA: f32 = 85.0;

struct Rng(u32);

impl Rng {
    fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let s = self.0;
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
        ((w >> 22) ^ w) as f32 / 4_294_967_296.0
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

type V3 = [f32; 3];

struct Volume {
    dens: Vec<f32>,
    tint: Vec<f32>,
}

impl Volume {
    /// Büschel: Ellipsoid mit weichem Rand. Koordinaten: x/z in −0,5…0,5 der
    /// Breite, y in 0…1 der Höhe; `r` in denselben Einheiten.
    fn clump(&mut self, c: V3, r: V3, tone: f32, strength: f32) {
        let lo = |k: usize, n: usize, o: f32| (((c[k] - r[k] + o) * n as f32) as i32).clamp(2, n as i32 - 3) as usize;
        let hi =
            |k: usize, n: usize, o: f32| (((c[k] + r[k] + o) * n as f32) as i32 + 1).clamp(2, n as i32 - 3) as usize;
        for y in lo(1, H, 0.0)..=hi(1, H, 0.0) {
            for z in lo(2, W, 0.5)..=hi(2, W, 0.5) {
                for x in lo(0, W, 0.5)..=hi(0, W, 0.5) {
                    let p = [
                        (x as f32 + 0.5) / W as f32 - 0.5 - c[0],
                        (y as f32 + 0.5) / H as f32 - c[1],
                        (z as f32 + 0.5) / W as f32 - 0.5 - c[2],
                    ];
                    let d = (0..3).map(|k| (p[k] / r[k]).powi(2)).sum::<f32>();
                    if d < 1.0 {
                        let i = (y * W + z) * W + x;
                        let v = ((1.0 - d) * 2.2).min(1.0) * strength;
                        if v > self.dens[i] {
                            self.dens[i] = v;
                            self.tint[i] = tone;
                        }
                    }
                }
            }
        }
    }

    fn at(&self, p: V3) -> f32 {
        let x = ((p[0] + 0.5) * W as f32) as i32;
        let y = (p[1] * H as f32) as i32;
        let z = ((p[2] + 0.5) * W as f32) as i32;
        if x < 0 || y < 0 || z < 0 || x >= W as i32 || y >= H as i32 || z >= W as i32 {
            return 0.0;
        }
        self.dens[(y as usize * W + z as usize) * W + x as usize]
    }

    /// Durchlass von `p` in Weltrichtung `d` über `NEAR`.
    fn transmit(&self, p: V3, d: V3) -> f32 {
        const STEPS: usize = 10;
        let ds = NEAR / STEPS as f32;
        let mut tau = 0.0;
        for s in 0..STEPS {
            let t = (s as f32 + 0.7) * ds;
            tau += self.at([p[0] + d[0] * t / NOMINAL[0], p[1] + d[1] * t / NOMINAL[1], p[2] + d[2] * t / NOMINAL[0]]);
        }
        (-tau * ds * SIGMA).exp()
    }
}

fn broadleaf(v: &mut Volume, rng: &mut Rng) {
    // Krone aus mehreren Ästen mit eigener Kuppe, dazwischen Lücken.
    let lobes = 6 + (rng.f() * 4.0) as usize;
    let top = rng.r(0.86, 0.95);
    let mut tips: Vec<(V3, f32)> = vec![([rng.r(-0.05, 0.05), top - 0.20, rng.r(-0.05, 0.05)], rng.r(0.17, 0.21))];
    for k in 0..lobes {
        let a = (k as f32 + rng.r(-0.3, 0.3)) / lobes as f32 * std::f32::consts::TAU;
        let low = rng.f();
        let rad = rng.r(0.17, 0.27) * (0.75 + 0.35 * low);
        tips.push(([a.cos() * rad, rng.r(0.62, 0.74) - 0.26 * low, a.sin() * rad], rng.r(0.12, 0.185)));
    }
    let bole = tips.iter().map(|t| t.0[1]).fold(1.0, f32::min);
    for y in 0..40 {
        let t = y as f32 / 40.0 * bole;
        v.clump([0.0, t, 0.0], [0.030, 0.03, 0.030], -1.0, 1.0);
    }
    for (c, r) in &tips {
        for s in 0..14 {
            let t = s as f32 / 14.0;
            let y0 = bole * 0.8;
            v.clump([c[0] * t, y0 + (c[1] - y0) * t, c[2] * t], [0.016, 0.02, 0.016], -1.0, 0.9);
        }
        let tone = rng.f();
        for _ in 0..85 {
            // Blattbüschel sitzen auf der Kuppe, unten offen.
            let u = rng.r(-0.55, 1.0);
            let a = rng.f() * std::f32::consts::TAU;
            let q = (1.0 - u * u).max(0.0).sqrt();
            let shell = rng.r(0.62, 1.0);
            let p = [
                c[0] + a.cos() * q * r * shell,
                (c[1] + u * r * shell * 0.62).max(bole * 0.7),
                c[2] + a.sin() * q * r * shell,
            ];
            let s = rng.r(0.030, 0.060);
            let t = (tone * 0.5 + rng.f() * 0.5).clamp(0.0, 1.0);
            let strength = rng.r(0.55, 1.0);
            v.clump(p, [s, s * 0.42, s], t, strength);
        }
    }
}

fn conifer(v: &mut Volume, rng: &mut Rng) {
    let top = rng.r(0.93, 0.98);
    let foot = rng.r(0.05, 0.14);
    for y in 0..60 {
        v.clump([0.0, y as f32 / 60.0 * top, 0.0], [0.024, 0.02, 0.024], -1.0, 1.0);
    }
    let whorls = 15 + (rng.f() * 5.0) as usize;
    let slim = rng.r(0.34, 0.43);
    for w in 0..whorls {
        let t = (w as f32 + rng.r(0.0, 0.5)) / whorls as f32;
        let y = foot + (top - foot) * t;
        let reach = slim * (1.0 - t).powf(0.85) + 0.02;
        let arms = 6 + (rng.f() * 3.0) as usize;
        let phase = rng.f() * std::f32::consts::TAU;
        for b in 0..arms {
            if rng.f() < 0.09 {
                continue;
            }
            let a = phase + b as f32 / arms as f32 * std::f32::consts::TAU + rng.r(-0.25, 0.25);
            let len = reach * rng.r(0.70, 1.12);
            let tone = rng.f();
            let parts = 5 + (len * 14.0) as usize;
            for s in 0..parts {
                let u = (s as f32 + 0.6) / parts as f32;
                // Äste hängen durch und heben sich an der Spitze.
                let droop = -0.10 * u + 0.045 * u * u;
                let size = 0.034 + 0.030 * (1.0 - u) * (1.0 - t * 0.5);
                let p = [a.cos() * len * u, y + droop * (0.4 + 0.9 * (1.0 - t)), a.sin() * len * u];
                let shade = (tone * 0.6 + 0.4 * u).clamp(0.0, 1.0);
                v.clump(p, [size, 0.016 + 0.010 * (1.0 - t), size], shade, 0.95);
            }
        }
    }
}

/// Alle Varianten nebeneinander: Texturgröße `[W·VARIANTS, H, W]`, RGBA8.
pub fn atlas(sun: V3) -> Vec<u8> {
    let vols: Vec<Vec<[u8; 4]>> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..VARIANTS)
            .map(|k| {
                s.spawn(move || {
                    let mut v = Volume { dens: vec![0.0; W * W * H], tint: vec![0.5; W * W * H] };
                    let mut rng = Rng(k as u32 * 9781 + 17);
                    if k < CONIFERS {
                        broadleaf(&mut v, &mut rng)
                    } else {
                        conifer(&mut v, &mut rng)
                    }
                    light(&v, sun)
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().expect("Baum-Thread")).collect()
    });
    let mut out = Vec::with_capacity(W * VARIANTS * H * W * 4);
    for z in 0..W {
        for y in 0..H {
            for v in &vols {
                for x in 0..W {
                    out.extend_from_slice(&v[(y * W + z) * W + x]);
                }
            }
        }
    }
    out
}

fn light(v: &Volume, sun: V3) -> Vec<[u8; 4]> {
    let dirs: Vec<V3> = (0..14)
        .map(|k| {
            let y = 1.0 - (k as f32 + 0.5) / 14.0;
            let a = k as f32 * 2.399_963;
            let r = (1.0 - y * y).sqrt();
            [r * a.cos(), y, r * a.sin()]
        })
        .collect();
    let mut out = Vec::with_capacity(v.dens.len());
    for y in 0..H {
        for z in 0..W {
            for x in 0..W {
                let i = (y * W + z) * W + x;
                let p =
                    [(x as f32 + 0.5) / W as f32 - 0.5, (y as f32 + 0.5) / H as f32, (z as f32 + 0.5) / W as f32 - 0.5];
                let b = |f: f32| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                let sky = dirs.iter().map(|d| v.transmit(p, *d)).sum::<f32>() / dirs.len() as f32;
                // Holz: Tönung 0; Laub 0,2…1.
                let tint = if v.tint[i] < 0.0 { 0.0 } else { 0.2 + 0.8 * v.tint[i] };
                out.push([b(v.dens[i]), b(v.transmit(p, sun)), b(sky), b(tint)]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trees_fill_their_box_but_keep_a_margin() {
        let a = atlas([0.0, 1.0, 0.0]);
        assert_eq!(a.len(), W * VARIANTS * H * W * 4);
        let at = |v: usize, x: usize, y: usize, z: usize| a[((z * H + y) * W * VARIANTS + v * W + x) * 4];
        for v in 0..VARIANTS {
            let mut full = 0;
            for z in 0..W {
                for y in 0..H {
                    // Leerer Rand: Mips dürfen nicht in den Nachbarn bluten.
                    assert_eq!(at(v, 0, y, z), 0);
                    assert_eq!(at(v, W - 1, y, z), 0);
                    full += (0..W).filter(|&x| at(v, x, y, z) > 40).count();
                }
            }
            let share = full as f32 / (W * W * H) as f32;
            assert!((0.03..0.6).contains(&share), "Variante {v}: {share}");
        }
    }
}
