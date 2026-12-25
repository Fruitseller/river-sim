//! Die Pflanzen-Bibliothek: EINE Stelle zwischen Mesh-Quelle und Renderer.
//!
//! Quellen: `flora::library` (Bäume), `blades.rs` (Gräser), `flora::ground_library`
//! (übrige Bodenpflanzen), `clumps.rs` (Bestands-Körper für die Ferne). Alles liegt in einem Vertex- und
//! einem Index-Puffer; ein Eintrag („Pflanzen-Mesh") ist nur seine Nummer. Wer die
//! Meshes tauscht, ändert `entries`.
//!
//! **Elemente:** Jedes zusammenhängende Laub-Stück hat einen Ankerpunkt (Schwerpunkt)
//! und einen Rang 0…1. Der Index-Puffer beginnt mit dem Holz, dann folgen die
//! Elemente nach Rang. Ein Teil f des Laubs ist damit ein Anfangsstück des
//! Index-Puffers; der Vertex-Shader schrumpft Elemente an der Grenze auf ihren
//! Anker und vergrößert die übrigen um 1/√f (stochastische Vereinfachung nach Cook
//! u. a. 2007). Dieselbe Bewegung trägt den Wechsel der LOD-Stufe.

use crate::memory::Tracked;
use std::fmt::Write;
use std::sync::OnceLock;

use bytemuck::{Pod, Zeroable};
use flora::GROUND_VARIANTS;
use flora::{GroundKind, LODS, Species};
use glam::Vec3;

use super::{blades, clumps};

/// Fester Seed: die Meshes hängen nicht an der Welt.
const SEED: u64 = 344;
/// Zeichen-Schritte je Mesh: jede Stufe ganz und als Anfangsstücke (`PREFIXES`), die gröbste nur ganz.
pub const STEPS: usize = PER_LOD * (LODS - 1) + 1;
pub const PER_LOD: usize = PREFIXES.len() + 1;
/// Laub-Anteile der Anfangsstücke: was dahinter liegt, wäre auf 0 geschrumpft und kostete trotzdem.
const PREFIXES: [f32; 2] = [0.78, 0.55];

/// 20 Byte je Vertex, Gegenstück `VsIn` in `tree.wgsl`. Wie `flora::pack`, aber mit
/// Anker und Rang; Positionen relativ zur Hülle ALLER Stufen eines Meshes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Packed {
    /// xyz Position in der Hülle, w ao.
    position_ao: [i16; 4],
    /// xyz Anker in der Hülle, w Rang (Holz −1).
    anchor_rank: [i8; 4],
    /// Albedo, Wurzel-kodiert; a Laub.
    color_leaf: [u8; 4],
    /// xy Normale oktaedrisch, z Wind-Gewicht, w Windphase.
    normal_wind: [i8; 4],
}

pub const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Packed>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Snorm16x4, 1 => Snorm8x4, 2 => Unorm8x4, 3 => Snorm8x4],
};

/// Kronen-Hülle und Mesh-Kennzahlen, Gegenstück `Hull` in `veg.wgsl` (Einheiten des Meshes).
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct Hull {
    pub base: f32,
    pub top: f32,
    pub radius: f32,
    pub extinction: f32,
    pub profile: [f32; 8],
    /// Mittlere Laubfarbe (linear); w 1 = Halme (`blades.rs`), sonst 0.
    pub albedo: [f32; 4],
    /// Stamm: Ausschlag (Mesh-Einheiten), Frequenz (Hz); Laub ebenso. 0 = starr.
    pub wind: [f32; 4],
    /// Mitte und halbe Kanten der Hülle aller Stufen; `center.w` Silber der Blattunterseite.
    pub center: [f32; 4],
    pub extent: [f32; 4],
    /// Dreiecke je Stufe, 0 = fehlt.
    pub triangles: [f32; LODS],
}

/// Fester Teil eines indirekten Zeichenaufrufs, Gegenstück `Template`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Template {
    index_count: u32,
    first_index: u32,
    base_vertex: i32,
    pad: u32,
}

pub struct Entry {
    /// `LODS` Stufen, fein nach grob; fehlende sind leer.
    pub lods: Vec<flora::Mesh>,
    pub hull: Hull,
    /// Elemente wachsen aus dem Boden statt aus ihrer Mitte.
    pub rooted: bool,
}

struct Data {
    vertices: Vec<Packed>,
    indices: Vec<u16>,
    hulls: Vec<Hull>,
    templates: Vec<Template>,
}

pub struct Library {
    pub vertices: wgpu::Buffer,
    /// `Uint16`.
    pub indices: wgpu::Buffer,
    pub hulls: wgpu::Buffer,
    pub templates: wgpu::Buffer,
}

const TREES: usize = Species::ALL.len() * flora::LIBRARY_AGES.len() * flora::LIBRARY_VARIANTS;
const GROUND: usize = (blades::GRASSES.len() + GroundKind::ALL.len()) * GROUND_VARIANTS;

/// Zahl der Pflanzen-Meshes.
pub const fn count() -> usize {
    TREES + GROUND + clumps::COUNT
}

/// Gruppe eines Meshes: 0 Bäume und Büsche, 1 Bodenpflanzen, 2 Bestands-Körper.
pub fn group(mesh: usize) -> usize {
    (mesh >= TREES) as usize + (mesh >= TREES + GROUND) as usize
}

/// Zahl der indirekten Zeichenaufrufe (Mesh × Schritt).
pub const fn buckets() -> usize {
    count() * STEPS
}

/// Inhalt von `generated/flora.wgsl`: Nummern der Arten und Größen.
pub fn wgsl() -> String {
    let mut s = String::from("// generiert aus passes/vegetation/library.rs, nicht editieren\n");
    for sp in Species::ALL {
        let _ = writeln!(s, "const SP_{}: u32 = {}u;", format!("{sp:?}").to_uppercase(), sp as u32);
    }
    for (k, name) in blades::GRASSES.iter().enumerate() {
        let _ = writeln!(s, "const GK_{name}: u32 = {k}u;");
    }
    for g in GroundKind::ALL {
        let _ = writeln!(s, "const GK_{}: u32 = {}u;", format!("{g:?}").to_uppercase(), g as u32);
    }
    for (k, name) in clumps::FAMILIES.iter().enumerate() {
        let _ = writeln!(s, "const CLUMP_{name}: u32 = {k}u;");
    }
    for (name, value) in [
        ("FLORA_STAGES", flora::LIBRARY_AGES.len()),
        ("FLORA_VARIANTS", flora::LIBRARY_VARIANTS),
        ("MESH_GROUND", TREES),
        ("GROUND_VARIANTS", GROUND_VARIANTS),
        ("MESH_CLUMP", TREES + GROUND),
        ("CLUMP_VARIANTS", clumps::VARIANTS),
        ("MESH_COUNT", count()),
        ("LODS", LODS),
        ("STEPS", STEPS),
        ("PER_LOD", PER_LOD),
        ("BUCKETS", buckets()),
    ] {
        let _ = writeln!(s, "const {name}: u32 = {value}u;");
    }
    let _ = writeln!(s, "const PREFIXES = array<f32, {}>({:?}, {:?});", PREFIXES.len(), PREFIXES[0], PREFIXES[1]);
    s
}

/// Höhe eines Meshes (Baumhöhe 1).
pub fn top(mesh: usize) -> f32 {
    data().hulls[mesh].top
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(build)
}

impl Library {
    /// Meshes entstehen einmal je Prozess (aus dem Platten-Cache, ~20 ms),
    /// hochgeladen wird je Aufruf.
    pub fn new(device: &wgpu::Device) -> Library {
        let d = data();
        let buffer = |label, contents: &'static [u8], usage| device.buffer_shared(label, usage, contents);
        crate::memory::cpu(
            "Bibliothek flora",
            d.vertices.len() * size_of_val(&d.vertices[0]) + size_of_val(&d.indices[..]),
        );
        use wgpu::BufferUsages as U;
        Library {
            vertices: buffer("flora vertices", bytemuck::cast_slice(&d.vertices), U::VERTEX),
            indices: buffer("flora indices", bytemuck::cast_slice(&d.indices), U::INDEX),
            hulls: buffer("flora hulls", bytemuck::cast_slice(&d.hulls), U::STORAGE),
            templates: buffer("flora templates", bytemuck::cast_slice(&d.templates), U::STORAGE),
        }
    }
}

/// Ausschlag bei Gewicht und Nachgiebigkeit 1 in voller Böe, in Mesh-Einheiten.
/// Das Gewicht der Meshes ist schon die Biegelinie (flora/README § Wind).
const WIND_REACH: f32 = 0.26;

fn wind(t: &flora::Tree) -> [f32; 4] {
    let w = t.wind();
    [WIND_REACH * w.trunk.give, w.trunk.frequency, WIND_REACH * 0.3 * w.twig.give, w.twig.frequency]
}

fn entries() -> Vec<Entry> {
    let library = flora::library_cached(SEED, crate::resources::cache());
    let trees = library.trees.iter().map(|t| t.map(flora::PackedMesh::unpack)).map(|t| {
        let c = t.crown;
        let [r, g, b] = leaf_albedo(&t);
        let hull = Hull {
            base: c.base,
            top: c.top,
            radius: c.radius,
            // Totholz hat keine Krone; eine dünne Hülle hält es im Kronenfeld.
            extinction: c.extinction.max(0.3),
            profile: c.profile,
            albedo: [r, g, b, 0.0],
            wind: wind(&t),
            center: [0.0, 0.0, 0.0, silver(t.species)],
            ..Default::default()
        };
        Entry { lods: t.lods, hull, rooted: false }
    });
    let grass = (0..blades::GRASSES.len()).flat_map(|k| (0..GROUND_VARIANTS).map(move |v| blades::blades(k, v)));
    // Halme färbt der Shader nach dem Boden, nicht nach der Hülle.
    let grass = grass.map(|b| ground(b.lods, b.top, b.radius, [0.0, 0.0, 0.0, 1.0], b.sway));
    let plants = library.ground.iter().map(|g| g.map(flora::PackedMesh::unpack)).map(|p| {
        let rigid = matches!(p.kind, GroundKind::Log | GroundKind::Driftwood | GroundKind::Stump);
        let h = p.kind.height();
        let [r, g, b] = p.albedo;
        ground(p.lods, h, p.bounds.radius, [r, g, b, 0.0], if rigid { 0.0 } else { h })
    });
    trees.chain(grass).chain(plants).chain(clumps::entries()).collect()
}

/// Bodenpflanze aus zwei Stufen. `sway`: Höhe, nach der sich der Ausschlag im
/// Wind richtet, 0 = starr.
fn ground(lods: impl IntoIterator<Item = flora::Mesh>, top: f32, radius: f32, albedo: [f32; 4], sway: f32) -> Entry {
    let rigid = sway == 0.0;
    let hull = Hull {
        top,
        radius,
        extinction: 1.0,
        profile: [radius; 8],
        albedo,
        wind: if rigid { [0.0; 4] } else { [0.45 * sway, 0.5, 0.09 * sway, 1.1] },
        center: [0.0, 0.0, 0.0, if rigid { 0.0 } else { 0.5 }],
        ..Default::default()
    };
    // Ihre zwei Stufen haben so viele Dreiecke wie die groben der Bäume.
    let empty = [flora::Mesh::default(), flora::Mesh::default()];
    Entry { lods: empty.into_iter().chain(lods).collect(), hull, rooted: true }
}

/// Wie viel heller die Blattunterseite ist, 0…1: Weide und Pappel filzig weiß, Esche
/// und Birke matt, Nadelzweige nur wenig.
fn silver(s: Species) -> f32 {
    match s {
        Species::Willow => 1.0,
        Species::Poplar => 0.9,
        Species::Ash => 0.65,
        Species::Birch => 0.5,
        Species::Alder | Species::Beech | Species::Maple | Species::Oak | Species::Shrub => 0.55,
        Species::Larch | Species::Pine => 0.30,
        // Weiße Streifen auf der Nadelunterseite.
        Species::Fir => 0.25,
        Species::MountainPine | Species::Spruce => 0.18,
        Species::Snag => 0.0,
    }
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
        let mut hull = e.hull;
        let points = || e.lods.iter().flat_map(|m| &m.vertices).map(|v| Vec3::from(v.position));
        let lo = points().fold(Vec3::splat(f32::MAX), Vec3::min).min(Vec3::ZERO);
        let hi = points().fold(Vec3::splat(f32::MIN), Vec3::max);
        let (center, extent) = ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(Vec3::splat(1e-6)));
        hull.center = center.extend(hull.center[3]).to_array();
        hull.extent = extent.extend(0.0).to_array();
        for (lod, m) in e.lods.iter().enumerate() {
            hull.triangles[lod] = m.triangles() as f32;
            let base_vertex = d.vertices.len() as i32;
            let first_index = d.indices.len() as u32;
            let parts = order(m, e.rooted, center, extent, &mut d);
            let count = m.indices.len() as u32;
            let whole = Template { index_count: count, first_index, base_vertex, pad: 0 };
            d.templates.push(whole);
            if lod + 1 < LODS {
                d.templates.extend(parts.map(|index_count| Template { index_count, ..whole }));
            }
        }
        d.hulls.push(hull);
    }
    d
}

/// Hängt ein Mesh an: Holz zuerst, dann Laub-Elemente nach Rang, Vertices in
/// Reihenfolge der ersten Benutzung. Liefert die Indexzahlen der Anfangsstücke (`PREFIXES`).
fn order(m: &flora::Mesh, rooted: bool, center: Vec3, extent: Vec3, d: &mut Data) -> [u32; PREFIXES.len()] {
    let elements = elements(m);
    let rank = |k: u32| if m.vertices[k as usize].leaf > 0.5 { elements[k as usize].1 } else { -1.0 };
    let mut triangles: Vec<&[u32; 3]> = m.indices.as_chunks::<3>().0.iter().collect();
    triangles.sort_by(|a, b| rank(a[0]).total_cmp(&rank(b[0])).then(a[0].cmp(&b[0])));
    let parts = PREFIXES.map(|p| triangles.iter().filter(|t| rank(t[0]) < p).count() as u32 * 3);
    let start = d.vertices.len();
    let mut seen = vec![u16::MAX; m.vertices.len()];
    for &k in triangles.into_iter().flatten() {
        let slot = &mut seen[k as usize];
        if *slot == u16::MAX {
            let n = d.vertices.len() - start;
            assert!(n < u16::MAX as usize, "zu viele Vertices für 16-Bit-Indizes");
            *slot = n as u16;
            let mut anchor = elements[k as usize].0;
            if rooted {
                anchor.y = 0.0;
            }
            d.vertices.push(pack(&m.vertices[k as usize], (anchor - center) / extent, rank(k), center, extent));
        }
        d.indices.push(*slot);
    }
    parts
}

/// Je Vertex: Schwerpunkt seines zusammenhängenden Elements und dessen Rang.
fn elements(m: &flora::Mesh) -> Vec<(Vec3, f32)> {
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
    let mut number = vec![u32::MAX; parent.len()];
    let mut next = 0;
    for (v, &r) in m.vertices.iter().zip(&roots) {
        let s = &mut sum[r as usize];
        *s = (s.0 + Vec3::from(v.position), s.1 + 1.0);
        if number[r as usize] == u32::MAX {
            number[r as usize] = next;
            next += 1;
        }
    }
    // Goldener Schnitt über die Entstehungsfolge: Nachbarn im Baum bekommen weit
    // entfernte Ränge, das Ausdünnen reißt keine Löcher.
    let rank = |r: u32| (number[r as usize] as f32 * 0.618_034 + 0.13).fract();
    roots.iter().map(|&r| (sum[r as usize].0 / sum[r as usize].1, rank(r))).collect()
}

fn pack(v: &flora::Vertex, anchor: Vec3, rank: f32, center: Vec3, extent: Vec3) -> Packed {
    let n = Vec3::from(v.normal);
    let l1 = n.abs().element_sum().max(1e-6);
    // Wie `octa_encode` in common/octa.wgsl (Hauptachse y).
    let mut e = [n.x / l1, n.z / l1];
    if n.y < 0.0 {
        let wrap = |a: f32, b: f32| (1.0 - b.abs()) * if a >= 0.0 { 1.0 } else { -1.0 };
        e = [wrap(e[0], e[1]), wrap(e[1], e[0])];
    }
    let s8 = |x: f32| (x.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let s16 = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let root8 = |x: f32| (x.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
    let p = (Vec3::from(v.position) - center) / extent;
    Packed {
        position_ao: [s16(p.x), s16(p.y), s16(p.z), s16(v.ao)],
        anchor_rank: [s8(anchor.x), s8(anchor.y), s8(anchor.z), s8(rank)],
        color_leaf: [root8(v.color[0]), root8(v.color[1]), root8(v.color[2]), (v.leaf * 255.0).round() as u8],
        normal_wind: [s8(e[0]), s8(e[1]), s8(v.wind), s8(v.phase)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foliage_prefixes_keep_all_wood() {
        let tree = flora::generate(Species::Birch, 0.72, 1);
        let mut d = Data { vertices: Vec::new(), indices: Vec::new(), hulls: Vec::new(), templates: Vec::new() };
        let m = &tree.lods[1];
        let parts = order(m, false, Vec3::ZERO, Vec3::splat(2.0), &mut d);
        assert_eq!(d.indices.len(), m.indices.len());
        let rank = |k: usize| d.vertices[d.indices[k] as usize].anchor_rank[3];
        assert!(rank(0) < 0, "Holz zuerst");
        for (part, share) in parts.map(|p| p as usize).into_iter().zip(PREFIXES) {
            assert!((0..part).all(|k| rank(k) as f32 / 127.0 < share + 0.01));
            assert!((part..d.indices.len()).all(|k| rank(k) as f32 / 127.0 > share - 0.01));
        }
        // Ein Dreieck gehört ganz zu EINEM Element: gleicher Anker, gleicher Rang.
        for t in d.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|k| d.vertices[k as usize].anchor_rank);
            assert!(a == b && b == c);
        }
    }

    #[test]
    fn library_order_matches_the_shader_constants() {
        assert_eq!(flora::library_index(Species::Larch, 2, 1), (Species::Larch as usize * 4 + 2) * 3 + 1);
        // Hinter den Gräsern: Platz in `ground_library` und Nummer `GK_FERN` meinen dasselbe Mesh.
        let grass = blades::GRASSES.len() * GROUND_VARIANTS;
        assert_eq!(grass + flora::ground_index(GroundKind::Fern, 3), GroundKind::Fern as usize * GROUND_VARIANTS + 3);
        assert!(wgsl().contains("const GK_GRASSDRY: u32 = 2u;") && wgsl().contains("const GK_SEDGE: u32 = 3u;"));
        assert!(count() <= 256, "Mesh-Nummer hat 8 Bit");
        assert!(wgsl().contains("const SP_MOUNTAINPINE: u32 = 4u;"));
    }
}
