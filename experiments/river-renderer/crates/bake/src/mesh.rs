//! Mesh und seine gepackte Form: 20 statt 52 Byte je Vertex, 16-Bit-Indizes.
//!
//! Ein Vertex besteht aus 13 `f32` ohne Füllbytes, vorn Position und Normale.
//! Was die übrigen bedeuten, legt das Crate fest.

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh<V> {
    pub vertices: Vec<V>,
    /// Dreiecksliste, Vorderseite gegen den Uhrzeigersinn.
    pub indices: Vec<u32>,
}

impl<V> Default for Mesh<V> {
    fn default() -> Self {
        Mesh { vertices: vec![], indices: vec![] }
    }
}

impl<V: Pod> Mesh<V> {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    pub(crate) fn points(&self) -> impl Iterator<Item = Vec3> {
        self.vertices.iter().map(|v| Vec3::from_slice(floats(v)))
    }

    /// Attribute auf Dreieck `t`, baryzentrisch gemischt.
    pub(crate) fn sample(&self, t: usize, w: [f32; 3]) -> V {
        let mut out = [0.0f32; 13];
        for (k, w) in w.into_iter().enumerate() {
            for (o, v) in out.iter_mut().zip(floats(&self.vertices[self.indices[3 * t + k] as usize])) {
                *o += w * v;
            }
        }
        bytemuck::cast(out)
    }
}

pub(crate) fn floats<V: Pod>(vertex: &V) -> &[f32; 13] {
    // Greift je Vertextyp beim Bau der Crates, die `bake` nutzen, nicht bei `cargo check`.
    const { assert!(size_of::<V>() == size_of::<[f32; 13]>(), "Vertex ohne 13 f32") };
    bytemuck::cast_ref(vertex)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Sphere {
    pub center: [f32; 3],
    pub radius: f32,
}

/// Kugel um alle Punkte aller Meshes.
pub fn bounds<'a, V: Pod>(meshes: impl IntoIterator<Item = &'a Mesh<V>> + Clone) -> Sphere {
    let points = || meshes.clone().into_iter().flat_map(Mesh::points);
    let lo = points().fold(Vec3::splat(f32::MAX), Vec3::min);
    let hi = points().fold(Vec3::splat(f32::MIN), Vec3::max);
    let center = (lo + hi) * 0.5;
    let radius = points().map(|p| p.distance(center)).fold(0.0, f32::max);
    // Rundung der Wurzel darf keinen Eckpunkt hinauslassen.
    Sphere { center: center.into(), radius: radius * 1.0001 }
}

/// Kompakter Vertex; seine Position ist auf die Bounds des Meshs normiert, −1 … 1.
pub trait Packed: Pod {
    type Vertex: Pod;
    /// `position` ist die normierte.
    fn pack(vertex: &Self::Vertex, position: Vec3) -> Self;
    /// Vertex mit normierter Position.
    fn unpack(&self) -> Self::Vertex;
}

/// Gepacktes Mesh; Position = `center` + normierte Position · `extent`.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedMesh<P> {
    pub center: [f32; 3],
    /// Halbe Kantenlängen der Bounding-Box.
    pub extent: [f32; 3],
    pub vertices: Vec<P>,
    pub indices: Vec<u16>,
}

/// # Panics
/// Bei mehr als 65 536 Vertices. Das größte Mesh, LOD0 eines Baums, hat rund 20 000.
pub fn pack<P: Packed>(mesh: &Mesh<P::Vertex>) -> PackedMesh<P> {
    assert!(mesh.vertices.len() <= 1 << 16, "zu viele Vertices für 16-Bit-Indizes");
    let lo = mesh.points().fold(Vec3::splat(f32::MAX), Vec3::min);
    let hi = mesh.points().fold(Vec3::splat(f32::MIN), Vec3::max);
    let (center, extent) = ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(Vec3::splat(1e-9)));
    let vertices = mesh.vertices.iter().zip(mesh.points()).map(|(v, p)| P::pack(v, (p - center) / extent)).collect();
    let indices = mesh.indices.iter().map(|&i| i as u16).collect();
    PackedMesh { center: center.into(), extent: extent.into(), vertices, indices }
}

impl<P: Packed> PackedMesh<P> {
    /// Gegenstück zu [`pack`].
    pub fn unpack(&self) -> Mesh<P::Vertex> {
        let (center, extent) = (Vec3::from(self.center), Vec3::from(self.extent));
        let vertices = self.vertices.iter().map(|p| {
            let mut out = *floats(&p.unpack());
            let position = center + Vec3::from_slice(&out) * extent;
            position.write_to_slice(&mut out);
            bytemuck::cast(out)
        });
        Mesh { vertices: vertices.collect(), indices: self.indices.iter().map(|&i| i as u32).collect() }
    }
}

/// −1 … 1 als `Snorm16`.
pub fn snorm(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Gegenstück zu [`snorm`].
pub fn real(x: i16) -> f32 {
    (x as f32 / 32767.0).max(-1.0)
}

/// 0 … 1 als `Unorm8`.
pub fn unorm8(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// 0 … 1 als `Unorm16`.
pub fn unorm16(x: f32) -> u16 {
    (x.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// Einheitskugel → Oktaeder → Quadrat, als `Snorm16x2`.
pub fn oct_encode(n: [f32; 3]) -> [i16; 2] {
    let n = Vec3::from(n);
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-9);
    let p = Vec2::new(n.x, n.y);
    let e = if n.z >= 0.0 { p } else { (Vec2::ONE - Vec2::new(p.y.abs(), p.x.abs())) * p.map(|x| 1f32.copysign(x)) };
    e.to_array().map(snorm)
}

/// Gegenstück zu [`oct_encode`].
pub fn oct_decode(e: [i16; 2]) -> [f32; 3] {
    let [x, y] = e.map(real);
    let z = 1.0 - x.abs() - y.abs();
    let t = (-z).max(0.0);
    Vec3::new(x - t.copysign(x), y - t.copysign(y), z).normalize().into()
}
