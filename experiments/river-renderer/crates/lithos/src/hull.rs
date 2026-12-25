//! Konvexe Hülle mit festem Eckpunkt-Budget für die fernen Stufen.
//!
//! Die Körper sind konvex-nah; unter 40 Dreiecken gibt es deshalb nichts
//! Besseres: nie umgestülpt, immer geschlossen, und mit V Ecken genau
//! 2·V − 4 Dreiecke. Gierig gewählt wird jeweils der Punkt, der am weitesten
//! vor der bisherigen Hülle liegt, also der größte Fehler der Silhouette.

use crate::noise::sphere;
use glam::{DVec3, Vec3};

/// Stützpunkte der Wolke in 300 Richtungen; nur sie können Ecken der Hülle
/// sein.
pub(crate) fn extremes(cloud: &[Vec3]) -> Vec<Vec3> {
    let mut picks: Vec<usize> = sphere(300)
        .map(|d| {
            let mut best = (f32::MIN, 0);
            for (i, p) in cloud.iter().enumerate() {
                let reach = p.dot(d);
                if reach > best.0 {
                    best = (reach, i);
                }
            }
            best.1
        })
        .collect();
    picks.sort_unstable();
    picks.dedup();
    picks.into_iter().map(|i| cloud[i]).collect()
}

/// Hülle mit höchstens `corners` Ecken über Punkte aus [`extremes`].
pub(crate) fn hull(extremes: &[Vec3], corners: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let p: Vec<DVec3> = extremes.iter().map(|q| q.as_dvec3()).collect();

    // Starttetraeder: längste Strecke, dann je der fernste Punkt.
    let far = |f: &dyn Fn(DVec3) -> f64| (0..p.len()).max_by(|&a, &b| f(p[a]).total_cmp(&f(p[b]))).unwrap();
    let a = far(&|q| -q.x - 0.1 * q.y);
    let b = far(&|q| q.distance_squared(p[a]));
    let line = (p[b] - p[a]).normalize();
    let c = far(&|q| (q - p[a]).cross(line).length_squared());
    let n = (p[b] - p[a]).cross(p[c] - p[a]).normalize();
    let d = far(&|q| (q - p[a]).dot(n).abs());
    let mut tris: Vec<[usize; 3]> = if (p[d] - p[a]).dot(n) > 0.0 {
        vec![[a, c, b], [a, b, d], [b, c, d], [c, a, d]]
    } else {
        vec![[a, b, c], [b, a, d], [c, b, d], [a, c, d]]
    };

    let above = |t: &[usize; 3], q: DVec3| {
        let n = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]);
        (q - p[t[0]]).dot(n) / n.length().max(1e-18)
    };
    for _ in 4..corners {
        let next = (0..p.len())
            .map(|i| (tris.iter().map(|t| above(t, p[i])).fold(f64::MIN, f64::max), i))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        if next.0 < 1e-6 {
            break;
        }
        let (seen, kept): (Vec<[usize; 3]>, Vec<_>) = tris.iter().partition(|t| above(t, p[next.1]) > 1e-9);
        let edges: Vec<[usize; 2]> = seen.iter().flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]).collect();
        tris = kept;
        // Horizont: Kanten, deren Gegenrichtung nicht mit verschwindet.
        tris.extend(edges.iter().filter(|e| !edges.contains(&[e[1], e[0]])).map(|e| [e[0], e[1], next.1]));
    }

    let mut used: Vec<usize> = tris.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    let index = |i: usize| used.binary_search(&i).unwrap() as u32;
    (used.iter().map(|&i| p[i].as_vec3()).collect(), tris.iter().map(|t| t.map(index)).collect())
}
