//! Verträge der Bodenpflanzen und des gepackten Formats.

use flora::{
    GROUND_LODS, GROUND_VARIANTS, GroundKind, GroundPlant, Mesh, PackedVertex, Species, generate, generate_ground,
    ground_index, ground_library, measure, pack,
};
use glam::Vec3;
use std::sync::OnceLock;

fn plants() -> &'static [GroundPlant] {
    static PLANTS: OnceLock<Vec<GroundPlant>> = OnceLock::new();
    PLANTS.get_or_init(|| ground_library(3))
}

fn tag(p: &GroundPlant) -> String {
    format!("{:?}/{}", p.kind, p.variant)
}

#[test]
fn library_is_ordered_and_reproducible() {
    assert_eq!(plants().len(), GroundKind::ALL.len() * GROUND_VARIANTS);
    for kind in GroundKind::ALL {
        for v in 0..GROUND_VARIANTS {
            let p = &plants()[ground_index(kind, v)];
            assert_eq!((p.kind, p.variant), (kind, v));
            let again = generate_ground(kind, v, 3);
            for (a, b) in p.lods.iter().zip(&again.lods) {
                assert!(bytemuck::cast_slice::<_, u8>(&a.vertices) == bytemuck::cast_slice::<_, u8>(&b.vertices));
                assert_eq!(a.indices, b.indices);
            }
            assert_ne!(p.lods, generate_ground(kind, v, 4).lods, "{}: Seed ohne Wirkung", tag(p));
        }
        let first = &plants()[ground_index(kind, 0)];
        assert_ne!(first.lods, plants()[ground_index(kind, 1)].lods, "{kind:?}: Varianten gleich");
    }
}

#[test]
fn meshes_are_valid_and_small() {
    for p in plants() {
        assert_eq!(p.lods.len(), GROUND_LODS);
        let n = [p.lods[0].triangles(), p.lods[1].triangles()];
        assert!(n[0] <= 260 && n[1] <= 80 && n[1] * 2 < n[0], "{}: {n:?}", tag(p));
        for m in &p.lods {
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()), "{}", tag(p));
            for v in &m.vertices {
                assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-3, "{}: {v:?}", tag(p));
                for x in [v.ao, v.leaf, v.wind, v.phase].into_iter().chain(v.color) {
                    assert!((0.0..=1.0).contains(&x), "{}: {v:?}", tag(p));
                }
                let d = Vec3::from(v.position).distance(p.bounds.center.into());
                assert!(d <= p.bounds.radius, "{}: Kugel", tag(p));
            }
        }
    }
}

/// Die Pflanze reicht bis zum Boden, ihr Fuß steht im Wind still, und die Höhe
/// passt zur Angabe der Art.
#[test]
fn plants_stand_on_the_ground() {
    for p in plants() {
        let m = &p.lods[0];
        let top = m.vertices.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
        let ratio = top / p.kind.height();
        assert!((0.5..1.6).contains(&ratio), "{}: Höhe × {ratio}", tag(p));
        let foot = m.vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
        // Farnwedel haben keinen Stiel, und Treibholz stützt sich nur auf seine Wurzelspitzen.
        let gap = if matches!(p.kind, GroundKind::Fern | GroundKind::Driftwood) { 0.25 } else { 0.05 };
        assert!(foot < gap * p.kind.height(), "{}: schwebt um {foot}", tag(p));
        for v in m.vertices.iter().filter(|v| v.position[1] <= foot.max(0.0)) {
            assert!(v.wind < 0.10, "{}: {v:?}", tag(p));
        }
    }
}

#[test]
fn far_lod_keeps_area_colour_and_light() {
    let mut worst = [0.0f32; 3];
    for p in plants() {
        let look = |m: &Mesh| measure::look(m, p.bounds.center.into(), p.bounds.radius);
        let (near, far) = (look(&p.lods[0]), look(&p.lods[1]));
        let area = (far.area / near.area - 1.0).abs();
        let mut error = [area, 0.0, (far.albedo / near.albedo - 1.0).abs().max_element()];
        if near.leaf_light > 0.0 {
            error[1] = (far.leaf_light / near.leaf_light - 1.0).abs();
        }
        for (w, e) in worst.iter_mut().zip(error) {
            *w = w.max(e);
        }
        assert!(error[0] < 0.15 && error[1] < 0.15 && error[2] < 0.15, "{}: {error:?}", tag(p));
    }
    println!("größte Abweichung (Fläche, Licht, Farbe): {worst:?}");
}

/// Entpacken ≈ Original. Toleranzen: Position eine halbe Stufe von 1/32767 der
/// halben Kantenlänge, Normale 1e-4 rad, Farbe 0,004 linear, Rest 2e-5.
#[test]
fn packed_mesh_round_trips() {
    assert_eq!(size_of::<PackedVertex>(), 20);
    let trees: Vec<_> = [Species::Spruce, Species::Beech, Species::Birch, Species::MountainPine, Species::Snag]
        .map(|s| generate(s, 0.72, 7))
        .into_iter()
        .collect();
    let meshes = trees.iter().flat_map(|t| &t.lods).chain(plants().iter().flat_map(|p| &p.lods));
    for mesh in meshes {
        let packed = pack(mesh);
        let back = packed.unpack();
        assert_eq!(back.indices, mesh.indices);
        assert_eq!(back.vertices.len(), mesh.vertices.len());
        let step = Vec3::from(packed.extent) / 32767.0 * 0.5 + Vec3::splat(2e-7);
        for (a, b) in mesh.vertices.iter().zip(&back.vertices) {
            let d = (Vec3::from(a.position) - Vec3::from(b.position)).abs();
            assert!(d.cmple(step).all(), "Position ± {d}");
            let n = Vec3::from(a.normal).normalize().cross(b.normal.into()).length();
            assert!(n < 1e-4 && Vec3::from(a.normal).dot(b.normal.into()) > 0.0, "Normale ± {n}");
            let c = (Vec3::from(a.color) - Vec3::from(b.color)).abs().max_element();
            assert!(c < 0.004, "Farbe ± {c}");
            assert_eq!(a.leaf, b.leaf);
            for (x, y) in [(a.ao, b.ao), (a.wind, b.wind), (a.phase, b.phase)] {
                assert!((x - y).abs() < 2e-5, "{x} → {y}");
            }
        }
    }
}
