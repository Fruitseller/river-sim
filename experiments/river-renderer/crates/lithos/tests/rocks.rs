//! Verträge der Einzelsteine, der Haufen und des gepackten Formats.

use glam::{Vec2, Vec3, Vec3Swizzles};
use lithos::*;
use std::collections::HashMap;
use std::sync::OnceLock;

fn rocks() -> &'static [Rock] {
    static ROCKS: OnceLock<Vec<Rock>> = OnceLock::new();
    ROCKS.get_or_init(|| library(3))
}

fn heaps() -> &'static [Aggregate] {
    static HEAPS: OnceLock<Vec<Aggregate>> = OnceLock::new();
    HEAPS.get_or_init(|| aggregate_library(3))
}

fn tag(r: &Rock) -> String {
    format!("{:?} r={} {:?} seed={}", r.kind, r.rounding, r.size, r.seed)
}

/// Alle Meshes beider Bibliotheken mit Namen und Hüllkugel.
fn meshes() -> impl Iterator<Item = (String, &'static Mesh, Sphere)> {
    let rocks = rocks()
        .iter()
        .flat_map(|r| r.lods.iter().enumerate().map(move |(l, m)| (format!("{} LOD{l}", tag(r)), m, r.bounds)));
    let heaps = heaps().iter().flat_map(|a| {
        a.lods.iter().enumerate().map(move |(l, m)| (format!("{:?}/{} LOD{l}", a.kind, a.variant), m, a.bounds))
    });
    rocks.chain(heaps)
}

fn bytes(lods: &[Mesh]) -> Vec<&[u8]> {
    lods.iter().flat_map(|m| [bytemuck::cast_slice(&m.vertices), bytemuck::cast_slice(&m.indices)]).collect()
}

fn corner(m: &Mesh, i: u32) -> Vec3 {
    m.vertices[i as usize].position.into()
}

/// Volumen und Schwerpunkt aus Tetraedern zum Ursprung.
fn volume(m: &Mesh) -> (f32, Vec3) {
    let (mut v, mut c) = (0.0f64, glam::DVec3::ZERO);
    for t in m.indices.as_chunks::<3>().0 {
        let [a, b, d] = [t[0], t[1], t[2]].map(|i| corner(m, i).as_dvec3());
        let w = a.dot(b.cross(d)) / 6.0;
        v += w;
        c += (a + b + d) * (w / 4.0);
    }
    (v as f32, (c / v).as_vec3())
}

#[test]
fn library_is_ordered_and_reproducible() {
    assert_eq!(rocks().len(), RockKind::ALL.len() * LIBRARY_ROUNDING.len() * LIBRARY_VARIANTS);
    let r = &rocks()[library_index(RockKind::Slate, 2, 4)];
    assert_eq!((r.kind, r.rounding), (RockKind::Slate, LIBRARY_ROUNDING[2]));
    for r in rocks().iter().step_by(7) {
        let again = generate(r.kind, r.rounding, r.seed);
        assert!(bytes(&r.lods) == bytes(&again.lods) && *r == again, "{}", tag(r));
        assert_ne!(r.lods[0], generate(r.kind, r.rounding, r.seed + 6).lods[0], "{}: Seed ohne Wirkung", tag(r));
    }
}

#[test]
fn aggregates_are_ordered_and_reproducible() {
    assert_eq!(heaps().len(), AggregateKind::ALL.len() * AGGREGATE_VARIANTS);
    for kind in AggregateKind::ALL {
        let a = &heaps()[aggregate_index(kind, 2)];
        assert_eq!((a.kind, a.variant), (kind, 2));
        assert!((5..=40).contains(&a.bodies), "{kind:?}: {} Körper", a.bodies);
        let again = generate_aggregate(kind, 2, 3);
        assert!(bytes(&a.lods) == bytes(&again.lods), "{kind:?}");
        assert_ne!(a.lods[0], heaps()[aggregate_index(kind, 3)].lods[0], "{kind:?}: Varianten gleich");
    }
}

#[test]
fn meshes_are_valid() {
    for (tag, m, bounds) in meshes() {
        assert!(!m.indices.is_empty() && m.indices.len().is_multiple_of(3), "{tag}");
        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()), "{tag}: Index");
        for v in &m.vertices {
            let all: [f32; 13] = bytemuck::cast(*v);
            assert!(all.iter().all(|x| x.is_finite()), "{tag}: {v:?}");
            assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-3, "{tag}: Normale {v:?}");
            assert!([v.ao, v.up, v.edge].iter().all(|x| (0.0..=1.0).contains(x)), "{tag}: {v:?}");
            assert!(v.color.iter().all(|x| (0.0..=2.0).contains(x)), "{tag}: {v:?}");
            assert!(v.face.fract() == 0.0 && (0.0..=5.0).contains(&v.face), "{tag}: {v:?}");
            let d = Vec3::from(v.position).distance(bounds.center.into());
            assert!(d <= bounds.radius, "{tag}: Kugel");
        }
        for t in m.indices.as_chunks::<3>().0 {
            let f = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize].face);
            assert!(f[0] == f[1] && f[1] == f[2], "{tag}: Flächenart nicht je Dreieck konstant");
        }
    }
}

/// Jede Kante gehört genau zwei Dreiecken, einmal je Richtung. Vertices sind
/// an harten Kanten doppelt, verglichen wird deshalb die Position.
#[test]
fn meshes_are_watertight() {
    for (tag, m, _) in meshes() {
        let mut edges: HashMap<[[u32; 3]; 2], u32> = HashMap::new();
        for t in m.indices.as_chunks::<3>().0 {
            let p = [t[0], t[1], t[2]].map(|i| (corner(m, i) + Vec3::ZERO).to_array().map(f32::to_bits));
            for k in 0..3 {
                *edges.entry([p[k], p[(k + 1) % 3]]).or_default() += 1;
            }
        }
        for (e, n) in &edges {
            assert_eq!((*n, edges.get(&[e[1], e[0]])), (1, Some(&1)), "{tag}: Kante {e:?}");
        }
    }
}

/// Nach außen gewickelt, und die Normale zeigt auf die Seite des Dreiecks.
#[test]
fn faces_point_outwards() {
    for (tag, m, _) in meshes() {
        assert!(volume(m).0 > 0.0, "{tag}: Volumen");
        let (mut wrong, mut total) = (0.0, 0.0);
        for t in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| corner(m, i));
            let n = (b - a).cross(c - a);
            let mean: Vec3 = t.iter().map(|&i| Vec3::from(m.vertices[i as usize].normal)).sum();
            total += n.length();
            wrong += if n.dot(mean) < 0.0 { n.length() } else { 0.0 };
        }
        assert!(wrong < 0.015 * total, "{tag}: {:.1} % der Fläche verkehrt", 100.0 * wrong / total);
    }
}

#[test]
fn triangle_budgets_hold() {
    let (mut over, mut count) = (0, 0);
    for r in rocks() {
        let n: Vec<usize> = r.lods.iter().map(Mesh::triangles).collect();
        assert_eq!(n.len(), LODS);
        assert!((300..=800).contains(&n[0]) && (20..=40).contains(&n[2]), "{}: {n:?}", tag(r));
        assert!((8..=12).contains(&n[3]) && n[1] <= 420, "{}: {n:?}", tag(r));
        count += 1;
        over += usize::from(n[1] > 150);
    }
    // LOD1 gibt lieber das Budget auf, als ein Dreieck umzustülpen.
    println!("LOD1 über 150 Dreiecken: {over} von {count}");
    assert!(over * 20 <= count, "{over} von {count}");
    for a in heaps() {
        let n: Vec<usize> = a.lods.iter().map(Mesh::triangles).collect();
        let max = [9000, 2300, 560, 84];
        assert!(n.iter().zip(max).all(|(n, max)| *n <= max), "{:?}/{}: {n:?}", a.kind, a.variant);
    }
}

/// Größte Ausdehnung 1, nichts unter dem Boden, eine echte Auflage um den
/// Ursprung, und der Schwerpunkt loser Steine liegt darüber.
#[test]
fn rocks_rest_on_the_ground() {
    let mut least = f32::MAX;
    for r in rocks() {
        let near = &r.lods[0];
        let points = || near.vertices.iter().map(|v| Vec3::from(v.position));
        let (lo, hi) = points().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
        assert!(((hi - lo).max_element() - 1.0).abs() < 0.04, "{}: {}", tag(r), hi - lo);
        for (l, m) in r.lods.iter().enumerate() {
            let low = m.vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
            assert_eq!(low, 0.0, "{} LOD{l}", tag(r));
        }
        least = least.min(r.support.area);
        assert!(r.support.area > 0.01, "{}: Auflage {}", tag(r), r.support.area);
        assert!(r.sink > 0.0 && r.sink < 0.25, "{}", tag(r));

        let base: Vec<Vec2> = points().filter(|p| p.y == 0.0).map(|p| Vec2::new(p.x, p.z)).collect();
        let covers = |q: Vec2| {
            (0..64).all(|k| {
                let e = Vec2::from_angle(k as f32 * std::f32::consts::TAU / 64.0);
                base.iter().any(|p| (*p - q).dot(e) > 0.0)
            })
        };
        assert!(covers(Vec2::ZERO), "{}: Ursprung nicht in der Auflage", tag(r));
        let mass = volume(near).1;
        assert!(covers(Vec2::new(mass.x, mass.z)), "{}: kippt, Schwerpunkt {mass}", tag(r));
    }
    println!("kleinste Auflagefläche: {least:.3}");
}

#[test]
fn axes_are_an_ordered_frame() {
    for r in rocks() {
        let d = r.axes.dirs.map(Vec3::from);
        assert!(
            d[0].dot(d[1]).abs() < 1e-3 && d[1].dot(d[2]).abs() < 1e-3 && d[0].dot(d[2]).abs() < 1e-3,
            "{}",
            tag(r)
        );
        assert!(r.axes.half[0] >= r.axes.half[1] && r.axes.half[1] >= r.axes.half[2], "{}", tag(r));
        assert!(r.support.half[0] >= r.support.half[1] && r.support.half[1] > 0.0, "{}", tag(r));
    }
}

/// Silhouette und Helligkeit gegen LOD0, aus Richtungen, die der Generator
/// beim Eichen NICHT benutzt.
#[test]
fn lods_keep_silhouette_and_light() {
    /// LOD1 lässt nur der zerklüfteten Schichtrippe mehr Spiel (150 Dreiecke),
    /// LOD3 (12 Dreiecke, Haufen 84) steht nur noch wenige Pixel hoch.
    const LIMITS: [[f32; 2]; LODS] = [[0.0; 2], [0.07; 2], [0.07; 2], [0.18, 0.22]];
    const LEDGE: [f32; 2] = [0.11, 0.14];
    let mut worst = [[0.0f32; 2]; LODS];
    let mut check = |tag: String, near_limit: [f32; 2], lods: &[Mesh], bounds: &Sphere| {
        let look = |m: &Mesh| measure::look_turned(m, bounds.center.into(), bounds.radius * 1.1, 0.8);
        let near = look(&lods[0]);
        for (l, m) in lods.iter().enumerate().skip(1) {
            let far = look(m);
            let error = [(far.area / near.area - 1.0).abs(), (far.light / near.light - 1.0).abs()];
            let limit = if l == 1 { near_limit } else { LIMITS[l] };
            for k in 0..2 {
                worst[l][k] = worst[l][k].max(error[k]);
                assert!(error[k] < limit[k], "{tag} LOD{l}: Fläche, Licht ± {error:?}");
            }
        }
    };
    for r in rocks() {
        check(tag(r), if r.kind == RockKind::Ledge { LEDGE } else { LIMITS[1] }, &r.lods, &r.bounds);
    }
    for a in heaps() {
        check(format!("{:?}/{}", a.kind, a.variant), LIMITS[1], &a.lods, &a.bounds);
    }
    println!("größte Abweichung je LOD (Fläche, Licht): {worst:?}");
}

/// Wasserlinie und Kolk stehen nur dort, wo der Körper dafür gemacht ist, und
/// liegen am Körper: eine Uferlinie schneidet den Haufen, der Kolk liegt
/// stromab (+X) vom Riegel.
#[test]
fn water_metadata_fits_the_body() {
    let check = |tag: String, line: &Waterline, near: &Mesh| {
        let top = near.vertices.iter().map(|v| v.position[1]).fold(0.0, f32::max);
        assert!(0.0 <= line.level && line.level < line.splash && line.splash < 1.05 * top, "{tag}: {line:?}, {top}");
        assert!((Vec2::from(line.toward).length() - 1.0).abs() < 1e-4, "{tag}: {line:?}");
    };
    for r in rocks() {
        assert_eq!(r.waterline.is_some(), r.kind == RockKind::Coast, "{}", tag(r));
        if let Some(line) = &r.waterline {
            check(tag(r), line, &r.lods[0]);
        }
    }
    for a in heaps() {
        let tag = format!("{:?}/{}", a.kind, a.variant);
        assert_eq!(a.scour.is_some(), a.kind == AggregateKind::BoulderStep, "{tag}");
        let dry = matches!(a.kind, AggregateKind::Talus | AggregateKind::FanTongue);
        assert_eq!(a.waterline.is_none(), dry, "{tag}");
        let points = || a.lods[0].vertices.iter().map(|v| Vec3::from(v.position));
        if let Some(line) = &a.waterline {
            check(tag.clone(), line, &a.lods[0]);
            let wet = points().filter(|p| p.xz().dot(line.toward.into()) >= line.shore).count();
            let cut = 0 < wet && wet < points().count();
            assert!(cut || line.shore == -1.0, "{tag}: Ufer am Haufen vorbei, {wet} Punkte im Wasser, {line:?}");
        }
        if let Some(s) = a.scour {
            let crest = points().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
            assert!(crest.x < s.center[0], "{tag}: Kolk stromauf vom Riegel, Krone {crest}, {s:?}");
            assert!(s.depth > 0.0 && s.half.iter().all(|h| *h > 0.0), "{tag}: Kolk ohne Mulde, {s:?}");
        }
    }
}

/// Der Farbfaktor verschiebt die Gesteinsfarbe des Geländes nicht.
#[test]
fn tone_is_neutral() {
    for r in rocks() {
        for m in &r.lods {
            let tone = measure::look(m, r.bounds.center.into(), r.bounds.radius * 1.1).tone;
            assert!((tone - Vec3::ONE).abs().max_element() < 0.08, "{}: {tone}", tag(r));
        }
    }
}

/// Verrundung nimmt Kanten über 37° weg (gemessen als Kantenlänge, ohne den
/// Rand der Auflage).
#[test]
fn rounding_softens_edges() {
    let hard = |r: f32| -> f32 {
        let mut length = 0.0;
        for m in (0..6).map(|s| generate(RockKind::Talus, r, s).lods.swap_remove(0)) {
            let mut open: HashMap<[[u32; 3]; 2], Vec3> = HashMap::new();
            for t in m.indices.as_chunks::<3>().0 {
                let p = [t[0], t[1], t[2]].map(|i| corner(&m, i) + Vec3::ZERO);
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                for k in 0..3 {
                    let (a, b) = (p[k], p[(k + 1) % 3]);
                    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
                    if open.get(&[bits(b), bits(a)]).is_some_and(|o| n.dot(*o) < 0.8) && a.y + b.y > 0.0 {
                        length += a.distance(b);
                    }
                    open.insert([bits(a), bits(b)], n);
                }
            }
        }
        length
    };
    let (fresh, worn) = (hard(0.0), hard(1.0));
    assert!(worn < 0.7 * fresh, "frisch {fresh}, rund {worn}");
}

#[test]
fn odd_rounding_is_clamped() {
    for (odd, plain) in [(-3.0, 0.0), (7.0, 1.0), (f32::NAN, 0.0)] {
        assert_eq!(generate(RockKind::River, odd, 1), generate(RockKind::River, plain, 1));
    }
}

/// Entpacken ≈ Original. Toleranzen: Position eine halbe Stufe von 1/32767 der
/// halben Kantenlänge, Normale 1e-4 rad, Farbe 0,008, Flächenart exakt, Rest
/// 2e-5.
#[test]
fn packed_mesh_round_trips() {
    assert_eq!(size_of::<PackedVertex>(), 20);
    for (tag, mesh, _) in meshes() {
        let packed = pack(mesh);
        let back = packed.unpack();
        assert_eq!(back.indices, mesh.indices, "{tag}");
        assert_eq!(back.vertices.len(), mesh.vertices.len(), "{tag}");
        let step = Vec3::from(packed.extent) / 32767.0 * 0.5 + Vec3::splat(2e-7);
        for (a, b) in mesh.vertices.iter().zip(&back.vertices) {
            let d = (Vec3::from(a.position) - Vec3::from(b.position)).abs();
            assert!(d.cmple(step).all(), "{tag}: Position ± {d}");
            let n = Vec3::from(a.normal).normalize().cross(b.normal.into()).length();
            assert!(n < 1e-4 && Vec3::from(a.normal).dot(b.normal.into()) > 0.0, "{tag}: Normale ± {n}");
            let c = (Vec3::from(a.color) - Vec3::from(b.color)).abs().max_element();
            assert!(c < 0.008, "{tag}: Farbe ± {c}");
            assert_eq!(a.face, b.face, "{tag}");
            for (x, y) in [(a.ao, b.ao), (a.up, b.up), (a.edge, b.edge)] {
                assert!((x - y).abs() < 2e-5, "{tag}: {x} → {y}");
            }
        }
    }
}
