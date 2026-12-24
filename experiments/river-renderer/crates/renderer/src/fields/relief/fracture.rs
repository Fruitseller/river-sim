//! Bruchflächen als kachelbarer Würfel samt Mips: das Bild gebrochenen Gesteins,
//! einmal beim Start gerechnet. Im Raum ausgewertet (`rock_fracture`,
//! common/geology.wgsl) kostet dieselbe Form acht Zellen je Oktave und Bildpunkt,
//! hier ein Abgriff je zwei Oktaven; die Mips filtern, was dort ausgeblendet wird.
//! Ein Würfel statt einer Kachel, weil er keine Projektion braucht: auf schrägen
//! Platten zogen sich ebene Muster zu Streifen.
//!
//! RGB Ableitung des Versatzes (`0,5 + s / SLOPE_RANGE`), A Albedo-Faktor / 2, im
//! Mittel neutral.

use crate::memory::Tracked;
use std::sync::OnceLock;

use super::clouds::hash;

/// 0,0075 Welt je Texel: gröber werden die Kanten weich und der Fels rundlich.
const SIZE: usize = 192;
/// Kante des Würfels in Welt (Gegenstück `FRACTURE_TILE` in common/fracture.wgsl).
const TILE: f32 = 1.44;
/// Zellen je Kante: 0,24 und 0,096 Welt wie `FRACTURE_SIZE`, `FRACTURE_STEP`. Die
/// nächsten zwei Oktaven liest das Bild aus demselben Würfel, 6,25-fach verkleinert.
const CELLS: [usize; 2] = [6, 15];
const DEPTH: f32 = 0.30;
const SLOPE_RANGE: f32 = 4.0;
/// Spanne der Drehung je Zelle in rad, Gegenstück in common/geology.wgsl.
const JOINTED: f32 = 0.55;

struct Plate {
    /// Lage der Bruchfläche, Mittel 0.
    v: f32,
    tone: f32,
    edge: f32,
}

/// Abschrift von `plates3` (common/geology.wgsl), mit umlaufenden Zellen.
fn plate(p: [f32; 3], cells: usize, seed: u32) -> Plate {
    let p = p.map(|v| v * cells as f32);
    let base = p.map(|v| (v - 0.5).floor());
    let mut near = [(9.0f32, 0.0f32, 0.0f32); 2];
    for k in 0..8usize {
        let o = [k & 1, (k >> 1) & 1, k >> 2].map(|v| v as f32);
        let cell: [usize; 3] = std::array::from_fn(|c| ((base[c] + o[c]) as isize).rem_euclid(cells as isize) as usize);
        let h = |n: u32| hash(cell[0] + 211 * cell[2], cell[1], seed + 977 * n);
        let c: [f32; 3] = std::array::from_fn(|a| base[a] + o[a] + 0.5 + (h(a as u32) - 0.5) * 0.7 - p[a]);
        // Drehung um y, dazu Kippung: Klüfte stehen steil, Bänke liegen flach.
        // Fast gleich gedreht (`JOINTED`): zwei Kluftscharen statt rissigem Lehm.
        let (s, co) = (h(3) * JOINTED).sin_cos();
        let tilt = (h(4) - 0.5) * 1.1;
        let n = tilt.hypot(1.0);
        let y = [-s * tilt / n, 1.0 / n, co * tilt / n];
        let x = [co, 0.0, s];
        let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        let dot = |a: [f32; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
        let stretch = 0.85 + 0.65 * h(1);
        let d = dot(x).abs().max(dot(y).abs() * stretch).max(dot(z).abs());
        let t = [h(2) - 0.5, h(5) - 0.5, h(0) - 0.5].map(|v| 1.6 * v);
        let v = 0.5 * (h(5) + h(1)) - 0.5 - dot(t);
        let hit = (d, v, h(4) - 0.5);
        if d < near[0].0 {
            near = [hit, near[0]];
        } else if d < near[1].0 {
            near[1] = hit;
        }
    }
    let [a, b] = near;
    let ramp = |w: f32| {
        let t = ((b.0 - a.0) / w).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mid = 0.5 * (a.1 + b.1);
    Plate { v: mid + (a.1 - mid) * ramp(0.07), tone: a.2, edge: 1.0 - ramp(0.12) }
}

/// Versatz (Welt) und Albedo-Faktor an einem Texel.
fn sample(k: usize) -> [f32; 2] {
    let p = [k % SIZE, k / SIZE % SIZE, k / (SIZE * SIZE)].map(|v| (v as f32 + 0.5) / SIZE as f32);
    let [a, b] = [0, 1].map(|i| plate(p, CELLS[i], 53 + 24 * i as u32));
    let depth = a.v + 0.85 * b.v;
    let tone = a.tone + 0.85 * b.tone;
    [
        DEPTH * TILE * (a.v / CELLS[0] as f32 + 0.85 * b.v / CELLS[1] as f32),
        (1.0 + 0.50 * tone) * (1.0 - 0.14 * a.edge.max(0.85 * b.edge)) * (1.0 + 0.30 * depth),
    ]
}

/// Rgba8, alle Mips hintereinander.
fn pixels() -> &'static [u8] {
    static DATA: OnceLock<Vec<u8>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut base = vec![[0.0f32; 2]; SIZE.pow(3)];
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let part = base.len().div_ceil(threads);
        std::thread::scope(|s| {
            for (t, chunk) in base.chunks_mut(part).enumerate() {
                s.spawn(move || chunk.iter_mut().enumerate().for_each(|(k, v)| *v = sample(t * part + k)));
            }
        });
        // Neutral im Mittel: nah und fern bleibt der gebackene Ton derselbe.
        let mean = base.iter().map(|v| v[1]).sum::<f32>() / base.len() as f32;
        let step = TILE / SIZE as f32;
        let mut level: Vec<[f32; 4]> = (0..base.len())
            .map(|k| {
                let slope = |axis: usize| {
                    let at = k / axis % SIZE;
                    let h = |to: usize| base[k - at * axis + to % SIZE * axis][0];
                    (h(at + 1) - h(at)) / step
                };
                [slope(1), slope(SIZE), slope(SIZE * SIZE), base[k][1] / mean]
            })
            .collect();
        let mut out = Vec::new();
        let mut s = SIZE;
        loop {
            for [x, y, z, tone] in &level {
                let code = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                out.extend([x, y, z].map(|v| code(0.5 + v / SLOPE_RANGE)));
                out.push(code(0.5 * tone));
            }
            if s == 1 {
                return out;
            }
            let h = s / 2;
            level = (0..h * h * h)
                .map(|k| {
                    let at = 2 * (k % h) + 2 * (k / h % h) * s + 2 * (k / (h * h)) * s * s;
                    let texel = |q: usize| level[at + (q & 1) + (q >> 1 & 1) * s + (q >> 2) * s * s];
                    std::array::from_fn(|c| 0.125 * (0..8).map(|q| texel(q)[c]).sum::<f32>())
                })
                .collect();
            s = h;
        }
    })
}

/// Layout-Eintrag zum Lesen.
pub fn layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: crate::frame::ALL,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
        count: None,
    }
}

pub fn texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let desc = wgpu::TextureDescriptor {
        label: Some("rock fracture"),
        size: wgpu::Extent3d { width: SIZE as u32, height: SIZE as u32, depth_or_array_layers: SIZE as u32 },
        mip_level_count: SIZE.ilog2() + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    };
    device.texture_shared(queue, &desc, pixels()).create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Würfel schließt in jeder Achse an sich an, im Mittel ohne Neigung und mit Faktor 1.
    #[test]
    fn fracture_tiles_and_is_neutral_on_average() {
        for cells in CELLS {
            for k in 0..60 {
                let t = (k as f32 + 0.3) / 60.0;
                let p = [t, (t * 7.3).fract(), (t * 3.1).fract()];
                for axis in 0..3 {
                    let [a, b] = [0.0, 1.0].map(|v| {
                        let mut q = p;
                        q[axis] = v;
                        plate(q, cells, 53)
                    });
                    assert!((a.v - b.v).abs() < 1e-2 && (a.tone - b.tone).abs() < 1e-6, "Achse {axis}, {cells}, {t}");
                }
            }
        }
        let top = &pixels()[pixels().len() - 4..];
        assert!(top[..3].iter().all(|v| (124..132).contains(v)), "{top:?}");
        assert!((120..136).contains(&top[3]), "{top:?}");
    }
}
