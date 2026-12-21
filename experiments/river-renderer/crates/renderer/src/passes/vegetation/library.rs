//! Die Baum-Bibliothek: EINE Stelle zwischen Mesh-Quelle und Renderer.
//!
//! Quelle ist das Crate `flora` (Arten × Alter × Variante, je `LODS` Stufen),
//! dahinter das Schilf aus diesem Modul. Alles liegt in einem gemeinsamen
//! Vertex- und Index-Puffer; ein Eintrag („Pflanzen-Mesh") ist nur seine Nummer.
//! Wer die Meshes tauscht, ändert `entries` und sonst nichts. Eine Quelle muss
//! liefern: `LODS` Meshes mit den Attributen von `flora::Vertex`, dazu die
//! Kronen-Hülle.
//!
//! **Ankerpunkte:** Jedes Laub-Element (zusammenhängende Vertices) bekommt
//! beim Hochladen seinen Schwerpunkt. Der Vertex-Shader schrumpft Elemente
//! beim LOD-Wechsel darauf zusammen und lässt die der Zielstufe wachsen
//! (stochastische Vereinfachung statt Dither, kein `discard`).

use std::fmt::Write;
use std::sync::OnceLock;

use bytemuck::{Pod, Zeroable};
use flora::{LODS, Species};
use glam::Vec3;
use wgpu::util::DeviceExt;

/// Fester Seed: die Meshes hängen nicht an der Welt.
const SEED: u64 = 344;
/// Varianten des Schilfs.
const REEDS: usize = 3;

/// 24 Byte je Vertex, Gegenstück `VsIn` in `tree.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Packed {
    /// xyz Position, w Wind-Gewicht (f16).
    pos_wind: [u16; 4],
    /// xyz Ankerpunkt des Elements, w Windphase (f16).
    anchor_phase: [u16; 4],
    /// xy Normale oktaedrisch, z ao, w Laub (alle −1…1 bzw. 0…1 als snorm).
    normal_ao_leaf: [i8; 4],
    /// Albedo, Wurzel-kodiert.
    color: [u8; 4],
}

pub const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Packed>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float16x4, 1 => Float16x4, 2 => Snorm8x4, 3 => Unorm8x4],
};

/// Kronen-Hülle, Gegenstück `Hull` in `veg.wgsl` (Einheiten des Meshes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Hull {
    base: f32,
    top: f32,
    radius: f32,
    extinction: f32,
    profile: [f32; 8],
    /// Mittlere Laubfarbe (linear), für ferne Bäume.
    albedo: [f32; 4],
}

/// Fester Teil eines indirekten Zeichenaufrufs, Gegenstück `Template`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Template {
    index_count: u32,
    first_index: u32,
    base_vertex: i32,
    pad: u32,
}

struct Entry {
    lods: Vec<flora::Mesh>,
    hull: Hull,
}

struct Data {
    vertices: Vec<Packed>,
    indices: Vec<u32>,
    hulls: Vec<Hull>,
    templates: Vec<Template>,
}

pub struct Library {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub hulls: wgpu::Buffer,
    pub templates: wgpu::Buffer,
}

/// Zahl der Pflanzen-Meshes.
pub const fn count() -> usize {
    Species::ALL.len() * flora::LIBRARY_AGES.len() * flora::LIBRARY_VARIANTS + REEDS
}

/// Zahl der indirekten Zeichenaufrufe (Mesh × Stufe).
pub const fn buckets() -> usize {
    count() * LODS
}

/// Inhalt von `generated/flora.wgsl`: Nummern der Arten und Größen.
pub fn wgsl() -> String {
    let mut s = String::from("// generiert aus passes/vegetation/library.rs, nicht editieren\n");
    for sp in Species::ALL {
        let _ = writeln!(s, "const SP_{}: u32 = {}u;", format!("{sp:?}").to_uppercase(), sp as u32);
    }
    let _ = writeln!(s, "const FLORA_STAGES: u32 = {}u;", flora::LIBRARY_AGES.len());
    let _ = writeln!(s, "const FLORA_VARIANTS: u32 = {}u;", flora::LIBRARY_VARIANTS);
    let _ = writeln!(s, "const MESH_REED: u32 = {}u;", count() - REEDS);
    let _ = writeln!(s, "const MESH_COUNT: u32 = {}u;", count());
    let _ = writeln!(s, "const REED_VARIANTS: u32 = {REEDS}u;");
    let _ = writeln!(s, "const LODS: u32 = {LODS}u;");
    let _ = writeln!(s, "const BUCKETS: u32 = {}u;", buckets());
    s
}

impl Library {
    /// Meshes entstehen einmal je Prozess (aus dem Platten-Cache, sonst ~2 s Rechnung),
    /// hochgeladen wird je Aufruf.
    pub fn new(device: &wgpu::Device) -> Library {
        static DATA: OnceLock<Data> = OnceLock::new();
        let d = DATA.get_or_init(build);
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        use wgpu::BufferUsages as U;
        Library {
            vertices: buffer("flora vertices", bytemuck::cast_slice(&d.vertices), U::VERTEX),
            indices: buffer("flora indices", bytemuck::cast_slice(&d.indices), U::INDEX),
            hulls: buffer("flora hulls", bytemuck::cast_slice(&d.hulls), U::STORAGE),
            templates: buffer("flora templates", bytemuck::cast_slice(&d.templates), U::STORAGE),
        }
    }
}

/// Platten-Cache der Generatoren; prüft selbst, ob er zu ihren Quellen passt.
fn cache_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/cache")
}

fn entries() -> Vec<Entry> {
    let library = flora::library_cached(SEED, cache_dir());
    let trees = library.trees.iter().map(|t| t.map(flora::PackedMesh::unpack)).map(|t| {
        let c = t.crown;
        // Totholz hat keine Krone; eine dünne Hülle hält es im Kronenfeld.
        let extinction = c.extinction.max(0.3);
        let [r, g, b] = leaf_albedo(&t);
        Entry {
            lods: t.lods,
            hull: Hull {
                base: c.base,
                top: c.top,
                radius: c.radius,
                extinction,
                profile: c.profile,
                albedo: [r, g, b, 0.0],
            },
        }
    });
    trees.chain((0..REEDS).map(|v| reed(v as u32))).collect()
}

/// Mittlere Farbe des Laubs ohne Holz (`Tree::albedo` mittelt den Stamm mit).
fn leaf_albedo(t: &flora::Tree) -> [f32; 3] {
    let leaves: Vec<_> = t.lods[1].vertices.iter().filter(|v| v.leaf > 0.5).collect();
    if leaves.is_empty() {
        return t.albedo;
    }
    (leaves.iter().map(|v| Vec3::from(v.color)).sum::<Vec3>() / leaves.len() as f32).to_array()
}

fn build() -> Data {
    let mut d = Data { vertices: Vec::new(), indices: Vec::new(), hulls: Vec::new(), templates: Vec::new() };
    for e in entries() {
        assert_eq!(e.lods.len(), LODS);
        d.hulls.push(e.hull);
        for m in &e.lods {
            d.templates.push(Template {
                index_count: m.indices.len() as u32,
                first_index: d.indices.len() as u32,
                base_vertex: d.vertices.len() as i32,
                pad: 0,
            });
            let anchors = anchors(m);
            d.vertices.extend(m.vertices.iter().zip(anchors).map(|(v, a)| pack(v, a)));
            d.indices.extend_from_slice(&m.indices);
        }
    }
    d
}

/// Schwerpunkt des zusammenhängenden Elements je Vertex.
fn anchors(m: &flora::Mesh) -> Vec<Vec3> {
    let mut parent: Vec<u32> = (0..m.vertices.len() as u32).collect();
    fn root(parent: &mut [u32], mut k: u32) -> u32 {
        while parent[k as usize] != k {
            parent[k as usize] = parent[parent[k as usize] as usize];
            k = parent[k as usize];
        }
        k
    }
    for t in m.indices.as_chunks::<3>().0 {
        let r = root(&mut parent, t[0]);
        for &v in &t[1..] {
            let s = root(&mut parent, v);
            parent[s as usize] = r;
        }
    }
    let roots: Vec<u32> = (0..parent.len() as u32).map(|k| root(&mut parent, k)).collect();
    let mut sum = vec![(Vec3::ZERO, 0.0f32); parent.len()];
    for (v, &r) in m.vertices.iter().zip(&roots) {
        let s = &mut sum[r as usize];
        *s = (s.0 + Vec3::from(v.position), s.1 + 1.0);
    }
    roots.iter().map(|&r| sum[r as usize].0 / sum[r as usize].1).collect()
}

fn pack(v: &flora::Vertex, anchor: Vec3) -> Packed {
    let n = Vec3::from(v.normal);
    let l1 = n.abs().element_sum().max(1e-6);
    // Wie `octa_encode` in common/octa.wgsl (Hauptachse y).
    let mut e = [n.x / l1, n.z / l1];
    if n.y < 0.0 {
        let wrap = |a: f32, b: f32| (1.0 - b.abs()) * if a >= 0.0 { 1.0 } else { -1.0 };
        e = [wrap(e[0], e[1]), wrap(e[1], e[0])];
    }
    let snorm = |x: f32| (x.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let root8 = |x: f32| (x.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
    let [x, y, z] = v.position.map(half);
    let [ax, ay, az] = anchor.to_array().map(half);
    Packed {
        pos_wind: [x, y, z, half(v.wind)],
        anchor_phase: [ax, ay, az, half(v.phase)],
        normal_ao_leaf: [snorm(e[0]), snorm(e[1]), snorm(v.ao), snorm(v.leaf)],
        color: [root8(v.color[0]), root8(v.color[1]), root8(v.color[2]), 255],
    }
}

/// f32 → IEEE half (Beträge hier < 4; Winziges wird 0).
fn half(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 112;
    if exp <= 0 {
        return sign;
    }
    // Aufrunden der Mantisse darf in den Exponenten übertragen.
    sign | ((((exp as u32) << 10) | ((b >> 13) & 0x3ff)) + ((b >> 12) & 1)) as u16
}

/// Schilf-Horst: Halme als schmale, geknickte Dreiecke, einzelne mit Rispe.
/// 1 = Halmhöhe. Gröbere Stufen haben weniger und breitere Halme.
fn reed(variant: u32) -> Entry {
    let hash = |k: u32, s: u32| {
        let mut x = (k * 7919 + s * 104_729 + variant * 1_299_709 + 17).wrapping_mul(0x9e37_79b9);
        x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
        ((x ^ (x >> 13)) & 0xffff) as f32 / 65535.0
    };
    let lods = [(64u32, 0.022f32), (26, 0.040), (10, 0.075), (5, 0.13)].map(|(stalks, width)| {
        let mut m = flora::Mesh::default();
        for k in 0..stalks {
            let a = hash(k, 1) * std::f32::consts::TAU;
            let r = 0.42 * hash(k, 2).sqrt();
            let foot = Vec3::new(a.cos() * r, 0.0, a.sin() * r);
            let height = 0.65 + 0.35 * hash(k, 3);
            let lean = Vec3::new(a.cos(), 0.0, a.sin()) * (0.10 + 0.22 * hash(k, 4)) * height;
            let turn = hash(k, 5) * std::f32::consts::TAU;
            let side = Vec3::new(turn.cos(), 0.0, turn.sin()) * width;
            let mid = foot + lean * 0.35 + Vec3::Y * height * 0.6;
            let tip = foot + lean + Vec3::Y * height;
            let plume = hash(k, 6) < 0.35;
            let tone = 0.8 + 0.4 * hash(k, 7);
            let stem = [0.065 * tone, 0.115 * tone, 0.030 * tone];
            let head = if plume {
                [0.17 * tone, 0.120 * tone, 0.065 * tone]
            } else {
                [0.130 * tone, 0.165 * tone, 0.050 * tone]
            };
            let n = (Vec3::Y * 0.8 + Vec3::new(a.cos(), 0.0, a.sin()) * 0.6).normalize();
            let base = m.vertices.len() as u32;
            let mut put = |p: Vec3, color: [f32; 3], ao: f32, wind: f32| {
                m.vertices.push(flora::Vertex {
                    position: p.to_array(),
                    normal: n.to_array(),
                    color,
                    ao,
                    leaf: 1.0,
                    wind,
                    phase: hash(k, 8),
                })
            };
            put(foot - side * 0.5, stem, 0.35, 0.0);
            put(foot + side * 0.5, stem, 0.35, 0.0);
            put(mid - side, stem, 0.8, 0.4);
            put(mid + side, stem, 0.8, 0.4);
            put(tip, head, 1.0, 1.0);
            m.indices.extend([0, 1, 2, 2, 1, 3, 2, 3, 4].map(|i| base + i));
        }
        m
    });
    Entry {
        lods: lods.into(),
        hull: Hull {
            base: 0.0,
            top: 0.95,
            radius: 0.55,
            extinction: 1.5,
            profile: [0.45, 0.45, 0.5, 0.5, 0.5, 0.5, 0.55, 0.5],
            albedo: [0.095, 0.130, 0.040, 0.0],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_trip() {
        for x in [0.0f32, 1.0, -0.5, 0.333, 1.9995, -1.234, 0.01] {
            let h = half(x) as u32;
            let (e, m) = ((h >> 10) & 31, h & 1023);
            let v = if e == 0 { 0.0 } else { (1.0 + m as f32 / 1024.0) * 2f32.powi(e as i32 - 15) };
            let v = if h & 0x8000 != 0 { -v } else { v };
            assert!((v - x).abs() <= x.abs() / 1024.0, "{x} → {v}");
        }
    }

    #[test]
    fn anchors_are_per_element() {
        let e = reed(0);
        let m = &e.lods[0];
        let a = anchors(m);
        assert_eq!(a[0], a[4], "ein Halm, ein Anker");
        assert_ne!(a[0], a[5], "nächster Halm, anderer Anker");
    }

    #[test]
    fn library_order_matches_the_shader_constants() {
        assert_eq!(flora::library_index(Species::Larch, 2, 1), (Species::Larch as usize * 4 + 2) * 3 + 1);
        assert!(count() < 256, "Mesh-Nummer hat 8 Bit");
        assert!(wgsl().contains("const SP_MOUNTAINPINE: u32 = 4u;"));
    }
}
