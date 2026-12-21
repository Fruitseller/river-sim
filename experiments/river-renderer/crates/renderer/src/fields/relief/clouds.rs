//! Kachelbare Rauschtextur für die Material-Masken: zwei unabhängige fraktale
//! Wertrauschen (fünf Oktaven, Periode `PERIOD` Zellen) samt Mips. Ein Pixel
//! braucht rund ein Dutzend solcher Masken; gerechnet kostete das im Fragment
//! mehr als alle Scans zusammen (Messung im README). Die Mips filtern nebenbei.

use std::sync::OnceLock;

/// Kantenlänge in Texeln und Periode in Rauschzellen (Gegenstück in fields.wgsl).
const SIZE: usize = 512;
const PERIOD: usize = 16;
const OCTAVES: usize = 5;

pub(super) fn hash(x: usize, y: usize, seed: u32) -> f32 {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed;
    for _ in 0..2 {
        v ^= v >> 16;
        v = v.wrapping_mul(0x7FEB_352D);
        v ^= v >> 15;
        v = v.wrapping_mul(0x846C_A68B);
    }
    ((v ^ (v >> 16)) >> 8) as f32 / 16_777_216.0
}

fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm, mut period) = (0.0, 0.5, 0.0, PERIOD);
    for k in 0..OCTAVES {
        let (px, py) = (x * period as f32, y * period as f32);
        let (i, j) = (px as usize, py as usize);
        let s = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let (u, v) = (s(px.fract()), s(py.fract()));
        let h = |a: usize, b: usize| hash((i + a) % period, (j + b) % period, seed + k as u32 * 101);
        let top = h(0, 0) + (h(1, 0) - h(0, 0)) * u;
        let bottom = h(0, 1) + (h(1, 1) - h(0, 1)) * u;
        sum += amp * (top + (bottom - top) * v);
        norm += amp;
        amp *= 0.5;
        period *= 2;
    }
    sum / norm
}

/// Rg8, alle Mips hintereinander.
fn pixels() -> &'static [u8] {
    static DATA: OnceLock<Vec<u8>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut level: Vec<[f32; 2]> = (0..SIZE * SIZE)
            .map(|k| {
                let (x, y) = ((k % SIZE) as f32 / SIZE as f32, (k / SIZE) as f32 / SIZE as f32);
                [fbm(x, y, 7), fbm(x, y, 7919)]
            })
            .collect();
        let mut out = Vec::new();
        let mut s = SIZE;
        loop {
            out.extend(level.iter().flatten().map(|v| (v * 255.0 + 0.5) as u8));
            if s == 1 {
                return out;
            }
            let h = s / 2;
            level = (0..h * h)
                .map(|k| {
                    let (x, y) = (2 * (k % h), 2 * (k / h));
                    [0, 1].map(|c| {
                        0.25 * (level[y * s + x][c]
                            + level[y * s + x + 1][c]
                            + level[(y + 1) * s + x][c]
                            + level[(y + 1) * s + x + 1][c])
                    })
                })
                .collect();
            s = h;
        }
    })
}

pub fn texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("terrain clouds"),
                size: wgpu::Extent3d { width: SIZE as u32, height: SIZE as u32, depth_or_array_layers: 1 },
                mip_level_count: SIZE.ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            pixels(),
        )
        .create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    #[test]
    fn noise_tiles_and_is_centered() {
        assert!((super::fbm(0.0, 0.37, 7) - super::fbm(0.999_999, 0.37, 7)).abs() < 1e-2);
        let top = &super::pixels()[super::pixels().len() - 2..];
        assert!(top.iter().all(|v| (110..146).contains(v)), "{top:?}");
    }
}
