//! Feld `surface_bank` (RGBA16F, 2048²): Lage zum nächsten Flusslauf aus den
//! Band-Stationen des Exports. ÜBERGANG, bis das Gerinne `channel` und
//! `water_level` einträgt; gelesen nur in `shaders/passes/terrain/shore.wgsl`.
//!
//! R Abstand zur Uferkante (Welt, negativ im Wasser), G Gleithang-Anteil 0…1,
//! B Wasserspiegel (Welt-Y), A Halbbreite. Außerhalb der Reichweite R = 9.

use wgpu::TextureFormat as F;

use crate::fields::{Field, world_rect};
use crate::frame::PassInit;

const RES: usize = 2048;
/// Reichweite über die Uferkante hinaus (Welt).
const REACH: f32 = 1.2;

pub fn register(init: &PassInit) -> anyhow::Result<()> {
    use wgpu::util::DeviceExt;
    let rect = world_rect(&init.scene.manifest.world);
    let data = raster(init.scene, rect)?;
    let half: Vec<u16> = data.iter().flatten().map(|v| f16_bits(*v)).collect();
    let texture = init.device.create_texture_with_data(
        init.queue,
        &wgpu::TextureDescriptor {
            label: Some("surface_bank"),
            size: wgpu::Extent3d { width: RES as u32, height: RES as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: F::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&half),
    );
    init.fields.register("surface_bank", Field::new(texture, rect));
    Ok(())
}

fn raster(scene: &scene::Scene, rect: [f32; 4]) -> anyhow::Result<Vec<[f32; 4]>> {
    let mut out = vec![[9.0f32, 0.0, 0.0, 0.0]; RES * RES];
    let (Ok(verts), Ok(uv2), Ok(starts), Ok(color)) = (
        scene.buffer("ribbon_verts"),
        scene.buffer("ribbon_uv2s"),
        scene.buffer("ribbon_strip_starts"),
        scene.buffer("ribbon_colors"),
    ) else {
        return Ok(out);
    };
    let (verts, uv2, color) = (verts.f32s()?, uv2.f32s()?, color.f32s()?);
    let mut starts: Vec<usize> = starts.indices()?.into_iter().map(|s| s as usize).collect();
    starts.push(verts.len() / 3);
    let texel = rect[3] / RES as f32;
    // Station k: linker und rechter Bandrand.
    let station = |k: usize| {
        let p = |v: usize| glam::Vec3::new(verts[3 * v], verts[3 * v + 1], verts[3 * v + 2]);
        let (l, r) = (p(2 * k), p(2 * k + 1));
        ((l + r) * 0.5, l.distance(r) * 0.5, uv2[4 * k + 1], uv2[4 * k], color[8 * k + 3])
    };
    for s in starts.windows(2) {
        for k in s[0].div_ceil(2)..(s[1] / 2).saturating_sub(1) {
            let ((a, ha, bend_a, kind, alpha), (b, hb, bend_b, ..)) = (station(k), station(k + 1));
            if alpha < 0.3 || kind > 0.75 {
                continue;
            }
            let (pa, pb) = (glam::Vec2::new(a.x, a.z), glam::Vec2::new(b.x, b.z));
            let along = pb - pa;
            let len2 = along.length_squared();
            if len2 < 1e-10 {
                continue;
            }
            let r = ha.max(hb) + REACH;
            let cell = |v: f32, o: f32| (((v - o) / texel).max(0.0) as usize).min(RES - 1);
            let (x0, x1) = (cell(pa.x.min(pb.x) - r, rect[0]), cell(pa.x.max(pb.x) + r, rect[0]));
            let (z0, z1) = (cell(pa.y.min(pb.y) - r, rect[1]), cell(pa.y.max(pb.y) + r, rect[1]));
            for j in z0..=z1 {
                for i in x0..=x1 {
                    let q = glam::Vec2::new(rect[0] + (i as f32 + 0.5) * texel, rect[1] + (j as f32 + 0.5) * texel);
                    let t = ((q - pa).dot(along) / len2).clamp(0.0, 1.0);
                    let c = pa + along * t;
                    let half = ha + (hb - ha) * t;
                    let edge = q.distance(c) - half;
                    let o = &mut out[j * RES + i];
                    if edge < o[0] && edge < REACH {
                        // Linksbogen (+): Prallhang liegt links (UV.x = 0), Gleithang rechts.
                        // Bandrand links: Station-Vertex 2k.
                        let left = glam::Vec2::new(verts[6 * k], verts[6 * k + 2]) - pa;
                        let side = (q - c).dot(left).signum();
                        let bend = bend_a + (bend_b - bend_a) * t;
                        *o = [edge, (-bend * side).clamp(0.0, 1.0), a.y + (b.y - a.y) * t, half];
                    }
                }
            }
        }
    }
    Ok(out)
}

/// f32 → IEEE half (Werte hier < 100, keine Sonderfälle außer Null und Unterlauf).
fn f16_bits(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 112;
    if exp <= 0 {
        return sign;
    }
    sign | ((exp.min(30) as u16) << 10) | ((b >> 13) & 0x3ff) as u16
}

#[cfg(test)]
mod tests {
    #[test]
    fn half_floats_round_trip() {
        for (v, bits) in [(0.0f32, 0u16), (1.0, 0x3c00), (-2.0, 0xc000), (9.0, 0x4880), (0.5, 0x3800)] {
            assert_eq!(super::f16_bits(v), bits, "{v}");
        }
    }
}
