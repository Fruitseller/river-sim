//! Gescannte CC0-Materialien (`assets/materials/`, Herkunft und Prüfsummen
//! im dortigen MANIFEST.md): zwei Textur-Arrays aus Albedo + Höhe und Normale +
//! Rauheit, dazu je Ebene das Mittel der Albedo. Der Shader teilt durch das
//! Mittel: ein Scan bringt nur Struktur, der Farbton bleibt beim Feld, und mit
//! wachsendem Bildpunkt läuft das Material exakt in seinen Makroton aus.

use crate::memory::Tracked;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::Context;

use crate::frame::PassInit;

/// Ebenen der Arrays (Gegenstück `SCAN_*` in material.wgsl und terrain.wgsl).
pub const LAYERS: u32 = 10;

struct Pixels {
    size: u32,
    /// Je Ebene alle Mip-Stufen hintereinander, Ebene für Ebene (LayerMajor).
    albedo: Vec<u8>,
    normal: Vec<u8>,
    means: [[f32; 4]; LAYERS as usize],
}

pub struct Scans {
    pub albedo: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    /// Lineares Mittel je Ebene (rgb Albedo, a Höhe).
    pub means: [[f32; 4]; LAYERS as usize],
}

impl Scans {
    pub fn new(init: &PassInit) -> anyhow::Result<Scans> {
        // Einmal je Prozess: `new` läuft bei jedem R und jeder Größenänderung.
        static PIXELS: OnceLock<Pixels> = OnceLock::new();
        let px: &'static Pixels = match PIXELS.get() {
            Some(p) => p,
            None => {
                let loaded = load(&crate::resources::materials())?;
                PIXELS.get_or_init(|| loaded)
            }
        };
        let texture = |label, format, data: &'static [u8]| {
            init.device
                .texture_shared(
                    init.queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d { width: px.size, height: px.size, depth_or_array_layers: LAYERS },
                        mip_level_count: px.size.ilog2() + 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    },
                    data,
                )
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                })
        };
        Ok(Scans {
            albedo: texture("scan albedo", wgpu::TextureFormat::Rgba8UnormSrgb, &px.albedo),
            normal: texture("scan normal", wgpu::TextureFormat::Rgba8Unorm, &px.normal),
            means: px.means,
        })
    }
}

fn load(dir: &Path) -> anyhow::Result<Pixels> {
    let read = |name: &str| -> anyhow::Result<(u32, Vec<u8>)> {
        let path = dir.join(name);
        let mut reader = image::ImageReader::open(&path)
            .with_context(|| format!("Scan-Material {} fehlt (RR_MATERIALS setzen)", path.display()))?;
        reader.no_limits();
        let img = reader.decode()?.into_rgba8();
        anyhow::ensure!(
            img.height() == img.width() * LAYERS,
            "{}: erwartet {LAYERS} quadratische Ebenen, gefunden {}×{}",
            path.display(),
            img.width(),
            img.height()
        );
        Ok((img.width(), img.into_raw()))
    };
    let (size, albedo) = read("scan_albedo.png")?;
    let (other, normal) = read("scan_normal.png")?;
    anyhow::ensure!(size == other, "Scan-Arrays verschieden groß: {size} und {other}");
    let layer = (size * size * 4) as usize;
    let mut means = [[0.0f32; 4]; LAYERS as usize];
    let (mut a, mut n) = (Vec::new(), Vec::new());
    for (k, m) in means.iter_mut().enumerate() {
        *m = mip_chain(&albedo[k * layer..(k + 1) * layer], size, true, &mut a);
        mip_chain(&normal[k * layer..(k + 1) * layer], size, false, &mut n);
    }
    crate::memory::cpu("Scans", a.capacity() + n.capacity());
    // Volle Auflösung (1024²): mit der halben stand jede nahe Fläche verwischt da.
    Ok(Pixels { size, albedo: a, normal: n, means })
}

fn to_linear(b: u8) -> f32 {
    let c = b as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Hängt alle Mip-Stufen (2×2-Mittel, Farbe linear) an `out`, liefert das Mittel.
fn mip_chain(level0: &[u8], size: u32, srgb: bool, out: &mut Vec<u8>) -> [f32; 4] {
    let lut: Vec<f32> = (0..=255u8).map(to_linear).collect();
    let mut cur: Vec<[f32; 4]> = level0
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let c = |k: usize| if srgb && k < 3 { lut[p[k] as usize] } else { p[k] as f32 / 255.0 };
            [c(0), c(1), c(2), c(3)]
        })
        .collect();
    out.extend_from_slice(level0);
    let mut s = size as usize;
    while s > 1 {
        let h = s / 2;
        cur = (0..h * h)
            .map(|k| {
                let (x, y) = (2 * (k % h), 2 * (k / h));
                let p = [cur[y * s + x], cur[y * s + x + 1], cur[(y + 1) * s + x], cur[(y + 1) * s + x + 1]];
                [0, 1, 2, 3].map(|c| 0.25 * (p[0][c] + p[1][c] + p[2][c] + p[3][c]))
            })
            .collect();
        s = h;
        for p in &cur {
            for (k, &v) in p.iter().enumerate() {
                let v = if srgb && k < 3 { to_srgb(v) } else { v };
                out.push((v * 255.0 + 0.5) as u8);
            }
        }
    }
    cur[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_keep_the_linear_mean() {
        // Schachbrett schwarz/weiß: Mittel 0,5 linear, nicht 0,5 in sRGB.
        let px: Vec<u8> = (0..16).flat_map(|k| [if (k % 4 + k / 4) % 2 == 0 { 255u8 } else { 0 }; 4]).collect();
        let mut out = Vec::new();
        let mean = mip_chain(&px, 4, true, &mut out);
        assert!((mean[0] - 0.5).abs() < 1e-6 && (mean[3] - 0.5).abs() < 1e-6);
        assert_eq!(out.len(), (16 + 4 + 1) * 4);
        assert_eq!(out[out.len() - 4], (to_srgb(0.5) * 255.0 + 0.5) as u8);
    }

    /// Welche Ebene welches Material trägt, sagt das Herkunftsprotokoll der Bilder. Eine
    /// umnummerierte Konstante läse still das falsche Material (#259).
    #[test]
    fn the_shaders_read_the_layers_of_the_manifest() {
        let dir = crate::resources::materials();
        load(&dir).expect("eingecheckte Scans");
        let manifest = std::fs::read_to_string(dir.join("MANIFEST.md")).unwrap();
        let row = |line: &str| {
            let mut cells = line.split('|').map(str::trim).skip(1);
            Some((cells.next()?.parse::<u32>().ok()?, cells.next()?.to_uppercase()))
        };
        let layers: Vec<(u32, String)> = manifest.lines().filter_map(row).collect();
        assert!(layers.iter().map(|l| l.0).eq(0..LAYERS), "{layers:?}");
        for (file, all) in [("fields/relief/material.wgsl", true), ("passes/terrain/terrain.wgsl", false)] {
            let code = std::fs::read_to_string(crate::resources::shaders().join(file)).unwrap();
            let consts = code.lines().filter_map(|l| l.strip_prefix("const SCAN_")?.split_once(": i32 = "));
            let read: Vec<(u32, String)> =
                consts.map(|(name, k)| (k.trim_end_matches(';').parse().unwrap(), name.into())).collect();
            assert!(!read.is_empty() && read.iter().all(|l| layers.contains(l)), "{file}: {read:?}");
            assert!(!all || read.len() == layers.len(), "{file}: {read:?}");
        }
    }
}
