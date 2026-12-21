//! Kompaktes GPU-Format: 20 statt 52 Byte je Vertex, 16-Bit-Indizes.
//!
//! Dieselben vier Vertexformate wie `flora::PackedVertex`: der Renderer kommt
//! mit EINEM Vertex-Layout aus. Der Shader rechnet nur Position, Normale und
//! Farbe zurück (WGSL dazu im `README.md`).

use crate::{Mesh, Vertex};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

/// 20 Byte ohne Füllbytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct PackedVertex {
    /// `Snorm16x4`: xyz auf die Bounds des Meshs normiert, w = `ao`.
    pub position_ao: [i16; 4],
    /// `Snorm16x2`: Normale, oktaedrisch.
    pub normal: [i16; 2],
    /// `Unorm8x4`: Wurzel des halben Farbfaktors (Bereich 0 … 2), a = `face` / 5.
    pub color_face: [u8; 4],
    /// `Unorm16x2`: `up`, `edge`.
    pub up_edge: [u16; 2],
}

/// Gepacktes Mesh; `position = center + position_ao.xyz * extent`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackedMesh {
    pub center: [f32; 3],
    /// Halbe Kantenlängen der Bounding-Box.
    pub extent: [f32; 3],
    pub vertices: Vec<PackedVertex>,
    pub indices: Vec<u16>,
}

/// Packt ein Mesh dieser Bibliothek.
///
/// # Panics
/// Bei mehr als 65 536 Vertices; der größte Haufen hat rund 10 000.
pub fn pack(mesh: &Mesh) -> PackedMesh {
    assert!(mesh.vertices.len() <= 1 << 16, "zu viele Vertices für 16-Bit-Indizes");
    if mesh.vertices.is_empty() {
        return PackedMesh::default();
    }
    let points = || mesh.vertices.iter().map(|v| Vec3::from(v.position));
    let lo = points().fold(Vec3::splat(f32::MAX), Vec3::min);
    let hi = points().fold(Vec3::splat(f32::MIN), Vec3::max);
    let (center, extent) = ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(Vec3::splat(1e-9)));
    let vertices = mesh
        .vertices
        .iter()
        .map(|v| {
            let p = (Vec3::from(v.position) - center) / extent;
            let n = oct_encode(v.normal.into());
            let c = (Vec3::from(v.color) * 0.5).max(Vec3::ZERO).map(f32::sqrt);
            PackedVertex {
                position_ao: [snorm(p.x), snorm(p.y), snorm(p.z), snorm(v.ao)],
                normal: [snorm(n.x), snorm(n.y)],
                color_face: [c.x, c.y, c.z, v.face / 5.0].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8),
                up_edge: [v.up, v.edge].map(|x| (x.clamp(0.0, 1.0) * 65535.0).round() as u16),
            }
        })
        .collect();
    let indices = mesh.indices.iter().map(|&i| i as u16).collect();
    PackedMesh { center: center.into(), extent: extent.into(), vertices, indices }
}

impl PackedMesh {
    /// Gegenstück zu [`pack`]; rechnet wie der Shader.
    pub fn unpack(&self) -> Mesh {
        let real = |x: i16| (x as f32 / 32767.0).max(-1.0);
        let vertices = self
            .vertices
            .iter()
            .map(|v| {
                let [x, y, z, ao] = v.position_ao.map(real);
                let [r, g, b, face] = v.color_face.map(|x| x as f32 / 255.0);
                let [up, edge] = v.up_edge.map(|x| x as f32 / 65535.0);
                Vertex {
                    position: (Vec3::from(self.center) + Vec3::new(x, y, z) * Vec3::from(self.extent)).into(),
                    normal: oct_decode(Vec2::from(v.normal.map(real))).into(),
                    color: [r, g, b].map(|c| 2.0 * c * c),
                    ao,
                    face: (face * 5.0).round(),
                    up,
                    edge,
                }
            })
            .collect();
        Mesh { vertices, indices: self.indices.iter().map(|&i| i as u32).collect() }
    }
}

fn snorm(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Einheitskugel → Oktaeder → Quadrat [−1, 1]².
fn oct_encode(n: Vec3) -> Vec2 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-9);
    let p = Vec2::new(n.x, n.y);
    if n.z >= 0.0 { p } else { (Vec2::ONE - Vec2::new(p.y.abs(), p.x.abs())) * p.map(|x| 1f32.copysign(x)) }
}

fn oct_decode(e: Vec2) -> Vec3 {
    let z = 1.0 - e.x.abs() - e.y.abs();
    let t = (-z).max(0.0);
    Vec3::new(e.x - t.copysign(e.x), e.y - t.copysign(e.y), z).normalize()
}
