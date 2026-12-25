//! Kompaktes Format der Cache-Datei: 20 statt 52 Byte je Vertex, 16-Bit-Indizes.
//!
//! Kein Vertex-Layout auf der GPU: Der Renderer entpackt und packt mit Ankerpunkt
//! und Rang neu (`passes/vegetation/library.rs`).

use crate::{Mesh, Vertex};
use bake::{Packed, oct_decode, oct_encode, real, snorm, unorm8, unorm16};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// 20 Byte ohne Füllbytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct PackedVertex {
    /// xyz auf die Bounds des Meshs normiert, w = `ao`.
    pub position_ao: [i16; 4],
    /// Normale, oktaedrisch.
    pub normal: [i16; 2],
    /// Wurzel der linearen Albedo (mehr Stufen im Dunkeln), a = `leaf`.
    pub color_leaf: [u8; 4],
    /// `wind`, `phase`.
    pub wind_phase: [u16; 2],
}

pub type PackedMesh = bake::PackedMesh<PackedVertex>;

pub fn pack(mesh: &Mesh) -> PackedMesh {
    bake::pack(mesh)
}

impl Packed for PackedVertex {
    type Vertex = Vertex;

    fn pack(v: &Vertex, p: Vec3) -> Self {
        let c = Vec3::from(v.color).max(Vec3::ZERO).map(f32::sqrt);
        PackedVertex {
            position_ao: [p.x, p.y, p.z, v.ao].map(snorm),
            normal: oct_encode(v.normal),
            color_leaf: [c.x, c.y, c.z, v.leaf].map(unorm8),
            wind_phase: [v.wind, v.phase].map(unorm16),
        }
    }

    fn unpack(&self) -> Vertex {
        let [x, y, z, ao] = self.position_ao.map(real);
        let [r, g, b, leaf] = self.color_leaf.map(|x| x as f32 / 255.0);
        let [wind, phase] = self.wind_phase.map(|x| x as f32 / 65535.0);
        let normal = oct_decode(self.normal);
        Vertex { position: [x, y, z], normal, color: [r * r, g * g, b * b], ao, leaf, wind, phase }
    }
}
