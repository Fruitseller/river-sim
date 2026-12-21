//! Mesh-Satz der Blöcke aus dem Crate `lithos`, eine Auswahl der Bibliothek:
//! was die Platzierung (`fields/relief/boulders.wgsl`) unterscheidet, nicht mehr.
//! Der volle Satz kostet beim Start mehrere Sekunden.

use std::fmt::Write;
use std::sync::OnceLock;

use lithos::{LODS, PackedVertex, RockKind};
use wgpu::util::DeviceExt;

/// Fester Seed: die Meshes hängen nicht an der Welt.
const SEED: u64 = 344;
/// Varianten je Zeile (Gegenstück `variant` in boulders.wgsl).
const VARIANTS: usize = 3;
/// Name in WGSL (`LITHOS_<NAME>`), Art, Rundung.
const ROWS: [(&str, RockKind, f32); 6] = [
    ("TALUS", RockKind::Talus, 0.05),
    ("GRANITE", RockKind::Granite, 0.15),
    ("BEDDED", RockKind::Bedded, 0.10),
    ("SLATE", RockKind::Slate, 0.10),
    ("WORN", RockKind::Granite, 0.65),
    ("RIVER", RockKind::River, 0.85),
];
pub const BUCKETS: usize = ROWS.len() * VARIANTS * LODS;

pub const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<PackedVertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Snorm16x4, 1 => Snorm16x2, 2 => Unorm8x4, 3 => Unorm16x2],
};

/// Gegenstück `Mesh` in passes/boulders/common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Template {
    center: [f32; 4],
    extent: [f32; 4],
    index_count: u32,
    first_index: u32,
    base_vertex: i32,
    pad: u32,
}

/// Inhalt von `generated/lithos.wgsl`.
pub fn wgsl() -> String {
    let mut s = String::from("// generiert aus passes/boulders/library.rs, nicht editieren\n");
    for (k, (name, ..)) in ROWS.iter().enumerate() {
        let _ = writeln!(s, "const LITHOS_{name}: u32 = {}u;", k * VARIANTS);
    }
    let _ = writeln!(s, "const LITHOS_LODS: u32 = {LODS}u;");
    let _ = writeln!(s, "const LITHOS_BUCKETS: u32 = {BUCKETS}u;");
    s
}

struct Data {
    vertices: Vec<u8>,
    indices: Vec<u32>,
    templates: Vec<Template>,
}

fn build() -> Data {
    // Ein Stein kostet um 100 ms: je Zeile ein Thread.
    let rocks: Vec<lithos::Rock> = std::thread::scope(|scope| {
        let rows: Vec<_> = ROWS
            .iter()
            .enumerate()
            .map(|(r, &(_, kind, rounding))| {
                scope.spawn(move || {
                    let seed = |v: usize| SEED + (r * VARIANTS + v) as u64 * 7919;
                    (0..VARIANTS).map(|v| lithos::generate(kind, rounding, seed(v))).collect::<Vec<_>>()
                })
            })
            .collect();
        rows.into_iter().flat_map(|t| t.join().expect("lithos")).collect()
    });
    let mut d = Data { vertices: Vec::new(), indices: Vec::new(), templates: Vec::new() };
    for rock in rocks {
        assert_eq!(rock.lods.len(), LODS);
        for mesh in &rock.lods {
            let m = lithos::pack(mesh);
            let ext = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
            d.templates.push(Template {
                center: ext(m.center),
                extent: ext(m.extent),
                index_count: m.indices.len() as u32,
                first_index: d.indices.len() as u32,
                base_vertex: (d.vertices.len() / size_of::<PackedVertex>()) as i32,
                pad: 0,
            });
            for v in &m.vertices {
                for c in v.position_ao.into_iter().chain(v.normal) {
                    d.vertices.extend(c.to_le_bytes());
                }
                d.vertices.extend(v.color_face);
                for c in v.up_edge {
                    d.vertices.extend(c.to_le_bytes());
                }
            }
            d.indices.extend(m.indices.iter().map(|&i| u32::from(i)));
        }
    }
    d
}

pub struct Library {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub templates: wgpu::Buffer,
}

impl Library {
    /// Meshes entstehen einmal je Prozess, hochgeladen wird je Aufruf.
    pub fn new(device: &wgpu::Device) -> Library {
        static DATA: OnceLock<Data> = OnceLock::new();
        let d = DATA.get_or_init(build);
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        use wgpu::BufferUsages as U;
        Library {
            vertices: buffer("lithos vertices", &d.vertices, U::VERTEX),
            indices: buffer("lithos indices", bytemuck::cast_slice(&d.indices), U::INDEX),
            templates: buffer("lithos templates", bytemuck::cast_slice(&d.templates), U::STORAGE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 Byte je Vertex, Indizes je Mesh in ihrem Vertexbereich.
    #[test]
    fn meshes_pack_into_one_buffer() {
        assert_eq!(size_of::<PackedVertex>(), 20);
        let d = build();
        assert_eq!(d.templates.len(), BUCKETS);
        assert_eq!(d.vertices.len() % 20, 0);
        let total = d.vertices.len() / 20;
        for (k, t) in d.templates.iter().enumerate() {
            let end = d.templates.get(k + 1).map_or(total, |n| n.base_vertex as usize);
            let range = t.first_index as usize..(t.first_index + t.index_count) as usize;
            assert!(d.indices[range].iter().all(|&i| t.base_vertex as usize + (i as usize) < end), "Mesh {k}");
        }
        assert!(wgsl().contains("const LITHOS_RIVER: u32 = 15u;"));
    }
}
