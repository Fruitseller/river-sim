//! Bestands-Körper: gültig, in Budget, je Krone ein Element, LODs gleich.

use flora::*;
use glam::Vec3;
use std::sync::LazyLock;

static STANDS: LazyLock<Vec<Stand>> = LazyLock::new(|| stand_library(1));

#[test]
fn library_is_ordered_and_reproducible() {
    assert_eq!(STANDS.len(), StandKind::ALL.len() * STAND_VARIANTS);
    for kind in StandKind::ALL {
        for v in 0..STAND_VARIANTS {
            let s = &STANDS[stand_index(kind, v)];
            assert_eq!((s.kind, s.variant, s.is_edge()), (kind, v, v >= STAND_CLOSED));
        }
    }
    assert!(stand_library(1) == *STANDS);
    assert_ne!(stand_library(2)[0].lods, STANDS[0].lods);
}

#[test]
fn meshes_are_valid_and_small() {
    for s in STANDS.iter() {
        let tag = format!("{:?} {}", s.kind, s.variant);
        assert_eq!(s.lods.len(), STAND_LODS);
        for (l, (m, max)) in s.lods.iter().zip([3000, 1150, 330]).enumerate() {
            assert!(m.triangles() <= max, "{tag} LOD{l}: {}", m.triangles());
            assert!(m.vertices.len() < 1 << 16);
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            for v in &m.vertices {
                assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-3, "{tag}: {v:?}");
                for x in [v.ao, v.leaf, v.wind, v.phase].into_iter().chain(v.color) {
                    assert!((0.0..=1.0).contains(&x), "{tag} LOD{l}: {v:?}");
                }
                // Kronen ragen höchstens eine halbe Kronenbreite über die Kachel.
                let [x, y, z] = v.position;
                assert!(y > -0.1 && x.abs().max(z.abs()) < STAND_TILE * 0.5 + 0.55, "{tag} LOD{l}: {v:?}");
            }
        }
    }
}

#[test]
fn crowns_are_connected_elements() {
    // Weniger Elemente als Kronen + Sockel darf es nicht geben, mehr auch nicht.
    let count = |m: &Mesh| {
        let mut parent: Vec<usize> = (0..m.vertices.len()).collect();
        fn root(p: &mut [usize], mut k: usize) -> usize {
            while p[k] != k {
                p[k] = p[p[k]];
                k = p[k];
            }
            k
        }
        for t in m.indices.chunks(3) {
            let a = root(&mut parent, t[0] as usize);
            for &i in &t[1..] {
                let b = root(&mut parent, i as usize);
                parent[b] = a;
            }
        }
        (0..parent.len()).filter(|&k| parent[k] == k).count()
    };
    for s in STANDS.iter() {
        let n: Vec<usize> = s.lods.iter().map(count).collect();
        println!("{:?} {}: {} Kronen", s.kind, s.variant, n[0] - 1);
        assert!(n.iter().all(|&k| k == n[0]) && (6..=40).contains(&n[0]), "{:?} {}: {n:?}", s.kind, s.variant);
    }
}

#[test]
fn edges_fall_towards_plus_x() {
    let top = |s: &Stand, right: bool| {
        s.lods[0]
            .vertices
            .iter()
            .filter(|v| (v.position[0] > 0.35 * STAND_TILE) == right)
            .map(|v| v.position[1])
            .fold(0.0, f32::max)
    };
    for s in STANDS.iter().filter(|s| s.is_edge()) {
        let (inside, rim) = (top(s, false), top(s, true));
        assert!(rim < 0.85 * inside, "{:?} {}: {rim} / {inside}", s.kind, s.variant);
    }
}

#[test]
fn lods_keep_area_colour_and_light() {
    let mut worst = [0.0f32; 3];
    for s in STANDS.iter() {
        let look = |l: usize| measure::look(&s.lods[l], s.bounds.center.into(), s.bounds.radius);
        let near = look(0);
        for l in 1..STAND_LODS {
            let far = look(l);
            let off = [
                (far.area / near.area - 1.0).abs(),
                (far.leaf_light / near.leaf_light - 1.0).abs(),
                (far.leaf_albedo - near.leaf_albedo).abs().max_element() / near.leaf_albedo.max_element(),
            ];
            for (w, o) in worst.iter_mut().zip(off) {
                *w = w.max(o);
            }
            let tag = format!("{:?} {} LOD{l}: Fläche, Licht, Farbe {off:?}", s.kind, s.variant);
            assert!(off[0] < 0.12 && off[1] < 0.12 && off[2] < 0.05, "{tag}");
        }
    }
    println!("größte Abweichung Fläche/Licht/Farbe: {worst:?}");
}
