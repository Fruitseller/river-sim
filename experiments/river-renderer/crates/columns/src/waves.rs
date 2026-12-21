//! Seegang als kachelnde Steigungsfelder aus einem Phillips-Spektrum
//! (Tessendorf 2001), drei Kaskaden. Die Mips tragen das zweite Moment mit:
//! was unter die Pixelgröße fällt, wird im Shader Rauheit statt Flimmern.

const N: usize = 256;
/// Kachelgrößen der Kaskaden in Welteinheiten (1 Einheit ≈ 60 m).
pub const TILES: [f32; 3] = [13.7, 3.1, 0.71];
const METERS: f32 = 60.0;
const G: f32 = 9.81;

#[derive(Clone, Copy, Default)]
struct C(f32, f32);

impl C {
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
}

/// Mip-Kette (RGBA32F: Steigung x, Steigung z, Σ Steigung², Höhe) einer Kaskade.
pub fn cascade(k: usize, time: f32, wind: f32) -> Vec<Vec<f32>> {
    let size = TILES[k] * METERS;
    let k_lo = if k == 0 { 0.0 } else { cut(k - 1) };
    let k_hi = if k == 2 { f32::INFINITY } else { cut(k) };
    let mut sx = vec![C::default(); N * N];
    let mut sz = vec![C::default(); N * N];
    let mut h = vec![C::default(); N * N];
    let spectrum = |i: usize, j: usize| -> (f32, f32, C) {
        let f = |a: usize| (a as i32 - if a >= N / 2 { N as i32 } else { 0 }) as f32 * std::f32::consts::TAU / size;
        let (kx, kz) = (f(i), f(j));
        let kk = kx.hypot(kz);
        if kk < 1e-6 || kk < k_lo || kk >= k_hi {
            return (kx, kz, C::default());
        }
        let l = wind * wind / G;
        let (dx, dz) = (0.93, 0.37);
        let c = (kx * dx + kz * dz) / kk;
        // Richtungsverteilung, über den Vollkreis auf 1 normiert.
        let spread = (c * c * if c < 0.0 { 0.08 } else { 1.0 } + 0.03)
            / (0.54 * std::f32::consts::PI + 0.06 * std::f32::consts::PI);
        // Phillips: S(k) = α/2 · k⁻³, als Dichte in der Ebene also k⁻⁴.
        let p = 0.5 * 0.0081 * (-1.0 / (kk * l).powi(2)).exp() / kk.powi(4)
            * spread
            * (std::f32::consts::TAU / size).powi(2);
        let (u, v) = gauss((i + j * N + k * 7_919_777) as u32);
        // k und −k tragen je die Hälfte, Real- und Imaginärteil wieder je die Hälfte.
        let a = (p * 0.25).sqrt();
        (kx, kz, C(u * a, v * a))
    };
    for j in 0..N {
        for i in 0..N {
            let (kx, kz, a) = spectrum(i, j);
            let (_, _, b) = spectrum((N - i) % N, (N - j) % N);
            let w = (G * kx.hypot(kz)).sqrt() * time;
            let (s, c) = w.sin_cos();
            let f = a.mul(C(c, s));
            let g = C(b.0, -b.1).mul(C(c, -s));
            let q = C(f.0 + g.0, f.1 + g.1);
            h[j * N + i] = q;
            sx[j * N + i] = q.mul(C(0.0, kx));
            sz[j * N + i] = q.mul(C(0.0, kz));
        }
    }
    for f in [&mut sx, &mut sz, &mut h] {
        fft2(f);
    }
    let base: Vec<f32> =
        (0..N * N).flat_map(|q| [sx[q].0, sz[q].0, sx[q].0 * sx[q].0 + sz[q].0 * sz[q].0, h[q].0 / METERS]).collect();
    let mut mips = vec![base];
    let mut n = N;
    while n > 1 {
        let p = mips.last().unwrap();
        let m = n / 2;
        let mut q = Vec::with_capacity(m * m * 4);
        for y in 0..m {
            for x in 0..m {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| p[((2 * y + dy) * n + 2 * x + dx) * 4 + c];
                    q.push((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) * 0.25);
                }
            }
        }
        mips.push(q);
        n = m;
    }
    mips
}

/// Wellenzahl-Grenze zwischen Kaskade k und k+1.
fn cut(k: usize) -> f32 {
    std::f32::consts::TAU / (TILES[k + 1] * METERS) * 6.0
}

fn gauss(seed: u32) -> (f32, f32) {
    let mut s = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let mut next = || {
        s = s.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
        (((w >> 22) ^ w) as f32 + 0.5) / 4_294_967_296.0
    };
    let (a, b) = (next(), next());
    let r = (-2.0 * a.max(1e-9).ln()).sqrt();
    let (s, c) = (std::f32::consts::TAU * b).sin_cos();
    (r * c, r * s)
}

fn fft2(a: &mut [C]) {
    let mut col = vec![C::default(); N];
    for row in a.as_chunks_mut::<N>().0 {
        fft(row);
    }
    for i in 0..N {
        for j in 0..N {
            col[j] = a[j * N + i];
        }
        fft(&mut col);
        for j in 0..N {
            a[j * N + i] = col[j];
        }
    }
}

/// Inverse Radix-2-FFT ohne Normierung.
fn fft(a: &mut [C]) {
    let n = a.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = std::f32::consts::TAU / len as f32;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (sn, cs) = (ang * k as f32).sin_cos();
                let u = a[s + k];
                let v = a[s + k + len / 2].mul(C(cs, sn));
                a[s + k] = C(u.0 + v.0, u.1 + v.1);
                a[s + k + len / 2] = C(u.0 - v.0, u.1 - v.1);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_of_one_frequency_is_a_cosine() {
        let mut a = vec![C::default(); 16];
        a[1] = C(0.5, 0.0);
        a[15] = C(0.5, 0.0);
        fft(&mut a);
        for (i, v) in a.iter().enumerate() {
            assert!((v.0 - (std::f32::consts::TAU * i as f32 / 16.0).cos()).abs() < 1e-5 && v.1.abs() < 1e-5);
        }
    }

    #[test]
    fn slope_variance_is_plausible_and_survives_mips() {
        let total: f32 = (0..3)
            .map(|k| {
                let m = cascade(k, 0.0, 9.0);
                let var = m[0].as_chunks::<4>().0.iter().map(|c| c[2]).sum::<f32>() / (N * N) as f32;
                let last = m.last().unwrap();
                // Oberste Stufe: Mittel ≈ 0, das zweite Moment trägt alles.
                assert!(last[0].abs() < 1e-3 && (last[2] - var).abs() < 1e-4);
                var
            })
            .sum();
        // Cox & Munk 1954: 0,003 + 0,00512·U = 0,049 bei 9 m/s, davon rund die
        // Hälfte in Kapillarwellen, die diese Kacheln nicht auflösen.
        assert!((0.018..0.049).contains(&total), "{total}");
    }
}
