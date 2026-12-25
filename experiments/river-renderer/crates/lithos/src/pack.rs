//! Kompaktes GPU-Format: 20 statt 52 Byte je Vertex, 16-Bit-Indizes.
//!
//! Jedes Feld hat ein natives Vertexformat (`VERTEX_LAYOUT` in
//! `passes/boulders/library.rs`), der Shader rechnet nur Position, Normale und
//! Farbe zurück.

use crate::{Mesh, Vertex};
use bake::{Packed, oct_decode, oct_encode, real, snorm, unorm8, unorm16};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// 20 Byte ohne Füllbytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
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

pub type PackedMesh = bake::PackedMesh<PackedVertex>;

pub fn pack(mesh: &Mesh) -> PackedMesh {
    bake::pack(mesh)
}

impl Packed for PackedVertex {
    type Vertex = Vertex;

    fn pack(v: &Vertex, p: Vec3) -> Self {
        let c = (Vec3::from(v.color) * 0.5).max(Vec3::ZERO).map(f32::sqrt);
        PackedVertex {
            position_ao: [p.x, p.y, p.z, v.ao].map(snorm),
            normal: oct_encode(v.normal),
            color_face: [c.x, c.y, c.z, v.face / 5.0].map(unorm8),
            up_edge: [v.up, v.edge].map(unorm16),
        }
    }

    /// Rechnet wie der Shader.
    fn unpack(&self) -> Vertex {
        let [x, y, z, ao] = self.position_ao.map(real);
        let [r, g, b, face] = self.color_face.map(|x| x as f32 / 255.0);
        let [up, edge] = self.up_edge.map(|x| x as f32 / 65535.0);
        let color = [r, g, b].map(|c| 2.0 * c * c);
        Vertex { position: [x, y, z], normal: oct_decode(self.normal), color, ao, face: (face * 5.0).round(), up, edge }
    }
}
