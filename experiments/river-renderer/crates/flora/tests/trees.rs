//! Verträge der Bibliothek.

use flora::{
    LIBRARY_AGES, LIBRARY_VARIANTS, LODS, Mesh, Options, Species, Tree, Vertex, generate, generate_with, library,
    library_index, measure,
};
use glam::Vec3;
use std::sync::OnceLock;

const AGES: [f32; 5] = [0.0, 0.05, 0.35, 0.72, 1.0];

/// Alle Arten × `AGES`, einmal erzeugt und von allen Tests geteilt.
fn sample() -> impl Iterator<Item = &'static Tree> {
    static TREES: OnceLock<Vec<Tree>> = OnceLock::new();
    TREES
        .get_or_init(|| {
            std::thread::scope(|scope| {
                let rows: Vec<_> =
                    Species::ALL.map(|s| scope.spawn(move || AGES.map(|a| generate(s, a, 7)))).into_iter().collect();
                rows.into_iter().flat_map(|r| r.join().unwrap()).collect()
            })
        })
        .iter()
}

fn bytes(t: &Tree) -> Vec<&[u8]> {
    t.lods.iter().flat_map(|m| [bytemuck::cast_slice(&m.vertices), bytemuck::cast_slice(&m.indices)]).collect()
}

fn points(m: &Mesh) -> impl Iterator<Item = Vec3> + '_ {
    m.vertices.iter().map(|v| Vec3::from(v.position))
}

#[test]
fn vertex_is_thirteen_floats() {
    assert_eq!(size_of::<Vertex>(), 13 * 4);
}

#[test]
fn same_input_gives_same_bytes() {
    for s in Species::ALL {
        let (a, b) = (generate(s, 0.8, 42), generate(s, 0.8, 42));
        assert!(bytes(&a) == bytes(&b), "{s:?}: Meshes weichen ab");
        assert_eq!(a, b);
        assert_ne!(a.lods[0], generate(s, 0.8, 43).lods[0], "{s:?}: Seed ohne Wirkung");
    }
}

#[test]
fn meshes_are_valid() {
    for t in sample() {
        let tag = format!("{:?} {}", t.species, t.age);
        assert_eq!(t.lods.len(), LODS);
        for (l, m) in t.lods.iter().enumerate() {
            assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0, "{tag} LOD{l}");
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()), "{tag} LOD{l}: Index");
            for v in &m.vertices {
                let all: [f32; 13] = bytemuck::cast(*v);
                assert!(all.iter().all(|x| x.is_finite()), "{tag} LOD{l}: {v:?}");
                assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-3, "{tag} LOD{l}: Normale {v:?}");
                for x in [v.ao, v.leaf, v.wind, v.phase].into_iter().chain(v.color) {
                    assert!((0.0..=1.0).contains(&x), "{tag} LOD{l}: {v:?}");
                }
            }
        }
    }
}

#[test]
fn triangle_budgets_hold() {
    for t in sample() {
        let n: Vec<usize> = t.lods.iter().map(Mesh::triangles).collect();
        let tag = format!("{:?} {}: {n:?}", t.species, t.age);
        for (n, max) in n.iter().zip([9000, 1700, 310, 30]) {
            assert!(*n <= max, "{tag}");
        }
        assert!(n.windows(2).all(|w| w[1] < w[0]), "{tag}");
        if t.age == 0.72 && t.species != Species::Snag {
            assert!(n[0] >= 3000 && n[1] >= 600 && n[2] >= 80 && n[3] >= 12, "{tag}");
        }
    }
}

#[test]
fn hulls_enclose_all_lods() {
    for t in sample() {
        let tag = format!("{:?} {}", t.species, t.age);
        let c = &t.crown;
        for m in &t.lods {
            for p in points(m) {
                assert!(p.distance(t.bounds.center.into()) <= t.bounds.radius, "{tag}: Kugel");
            }
            for v in m.vertices.iter().filter(|v| v.leaf > 0.5) {
                let p = Vec3::from(v.position);
                let r = p.with_y(0.0).length();
                assert!(p.y >= c.base && p.y <= c.top && r <= c.radius, "{tag}: Krone");
                let k = (((p.y - c.base) / (c.top - c.base) * 8.0) as usize).min(7);
                assert!(r <= c.profile[k], "{tag}: Kronenprofil");
            }
        }
    }
}

/// Silhouette, Farbe und Helligkeit jeder Stufe gegen LOD0. Der Generator
/// eicht auf genau diese drei Ansichten; die unabhängige Gegenprobe steht in
/// `silhouettes_match_from_other_sides`.
#[test]
fn lods_keep_area_colour_and_light() {
    for t in sample().filter(|t| t.age > 0.0) {
        let look = |m: &Mesh| measure::look(m, t.bounds.center.into(), t.bounds.radius);
        let near = look(&t.lods[0]);
        for (l, m) in t.lods.iter().enumerate().skip(1) {
            let far = look(m);
            let tag = format!("{:?} {} LOD{l}", t.species, t.age);
            let area = far.area / near.area;
            assert!((area - 1.0).abs() < 0.10, "{tag}: Fläche × {area}");
            if t.species != Species::Snag {
                let light = far.leaf_light / near.leaf_light;
                assert!((light - 1.0).abs() < 0.10, "{tag}: Licht × {light}");
                let color = (far.leaf_albedo / near.leaf_albedo - 1.0).abs().max_element();
                assert!(color < 0.03, "{tag}: Farbe ± {color}");
            }
        }
    }
}

/// Dieselbe Prüfung für Ansichten, die der Generator nicht kennt: der Baum
/// wird vorher um die Hochachse gedreht.
#[test]
fn silhouettes_match_from_other_sides() {
    let turn = |m: &Mesh, a: f32| {
        let q = glam::Quat::from_rotation_y(a);
        let mut m = m.clone();
        for v in &mut m.vertices {
            v.position = (q * Vec3::from(v.position)).into();
        }
        m
    };
    let mut worst = [0.0f32; LODS];
    for t in sample().filter(|t| t.age > 0.0) {
        let centre = Vec3::new(0.0, t.bounds.center[1], 0.0);
        let radius = t.bounds.radius + Vec3::from(t.bounds.center).with_y(0.0).length();
        for a in [0.8, 2.4] {
            let area = |m: &Mesh| measure::look(&turn(m, a), centre, radius).area;
            let near = area(&t.lods[0]);
            for (l, worst) in worst.iter_mut().enumerate().skip(1) {
                let ratio = area(&t.lods[l]) / near;
                *worst = worst.max((ratio - 1.0).abs());
                assert!((ratio - 1.0).abs() < 0.20, "{:?} {} LOD{l}: Fläche × {ratio}", t.species, t.age);
            }
        }
    }
    println!("größte Abweichung je LOD: {worst:?}");
}

#[test]
fn age_grows_the_tree() {
    for s in Species::ALL.into_iter().filter(|&s| s != Species::Snag) {
        let top = |a: f32| generate(s, a, 3).crown.top;
        assert!(top(0.05) < 0.4 * top(0.72), "{s:?}");
        assert!(top(0.35) < top(0.72), "{s:?}");
        let reif = top(0.72) / s.mature_height();
        assert!((0.8..1.25).contains(&reif), "{s:?}: Reifehöhe × {reif}");
    }
}

#[test]
fn trunk_foot_stands_still() {
    for t in sample() {
        for m in &t.lods {
            // Der tiefste Holzring gehört dem Stamm, tief hängende Zweige nicht.
            let foot = m.vertices.iter().filter(|v| v.leaf < 0.5).map(|v| v.position[1]).fold(f32::MAX, f32::min);
            assert!(foot < 0.0, "{:?}: Stamm endet über dem Boden", t.species);
            assert!(
                m.vertices.iter().filter(|v| v.leaf < 0.5 && v.position[1] < 0.8 * foot).all(|v| v.wind == 0.0),
                "{:?}",
                t.species
            );
        }
    }
}

#[test]
fn normal_bend_only_changes_normals() {
    let flat = generate_with(Species::Beech, 0.7, 1, &Options { normal_bend: 0.0 });
    let round = generate_with(Species::Beech, 0.7, 1, &Options { normal_bend: 1.0 });
    assert!(points(&flat.lods[0]).eq(points(&round.lods[0])));
    assert_ne!(flat.lods[0].vertices, round.lods[0].vertices);
}

#[test]
fn library_is_ordered_and_reproducible() {
    let a = library(5);
    assert_eq!(a.len(), Species::ALL.len() * LIBRARY_AGES.len() * LIBRARY_VARIANTS);
    let t = &a[library_index(Species::Willow, 2, 1)];
    assert_eq!((t.species, t.age), (Species::Willow, LIBRARY_AGES[2]));
    // Die Zahl der Rechenkerne und die Reihenfolge ändern nichts am Ergebnis.
    for t in a.iter().step_by(11) {
        assert!(*t == generate(t.species, t.age, t.seed), "{:?} {}", t.species, t.age);
    }
}
