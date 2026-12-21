//! Kantenkollaps nach Garland und Heckbert (Quadric Error Metrics).
//!
//! Zwei Abweichungen vom Lehrbuch: Die Startquadriken sind die TANGENTIAL-
//! EBENEN DES FELDES, nicht die der Rohdreiecke. Zwei Punkte links und rechts
//! einer Bruchkante verschmelzen damit genau auf der Kante. Und die LOD-Kette
//! ist EIN Lauf, der an den Budgets anhält: jede Stufe ist die Vergröberung
//! der vorigen.

use crate::solid::Solid;
use glam::{DMat3, DVec3, Vec3};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Symmetrische 4×4-Form: Σ w·(n·p + d)².
#[derive(Clone, Copy, Default)]
struct Quadric {
    a: [f64; 6],
    b: DVec3,
    c: f64,
}

impl Quadric {
    fn plane(n: DVec3, p: DVec3, w: f64) -> Self {
        let d = -n.dot(p);
        Quadric {
            a: [n.x * n.x, n.x * n.y, n.x * n.z, n.y * n.y, n.y * n.z, n.z * n.z].map(|x| x * w),
            b: n * (d * w),
            c: d * d * w,
        }
    }

    fn point(p: DVec3, w: f64) -> Self {
        Quadric { a: [w, 0.0, 0.0, w, 0.0, w], b: -p * w, c: p.length_squared() * w }
    }

    fn add(&self, o: &Self) -> Self {
        let mut a = self.a;
        a.iter_mut().zip(o.a).for_each(|(a, o)| *a += o);
        Quadric { a, b: self.b + o.b, c: self.c + o.c }
    }

    fn matrix(&self) -> DMat3 {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        DMat3::from_cols(DVec3::new(xx, xy, xz), DVec3::new(xy, yy, yz), DVec3::new(xz, yz, zz))
    }

    fn error(&self, p: DVec3) -> f64 {
        p.dot(self.matrix() * p) + 2.0 * self.b.dot(p) + self.c
    }
}

/// Klein gehalten: der Haufen sortiert Hunderttausende davon um. Der Zielpunkt
/// wird erst gebraucht, wenn die Kante drankommt.
struct Move {
    cost: f32,
    edge: [u32; 2],
    stamp: [u32; 2],
}

impl PartialEq for Move {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Move {}
impl PartialOrd for Move {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Move {
    // Umgekehrt, damit der Haufen das Billigste zuerst liefert; der Kantenname
    // entscheidet Gleichstände, sonst wäre die Ausgabe nicht reproduzierbar.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.edge.cmp(&self.edge))
    }
}

pub(crate) struct Simplifier {
    points: Vec<DVec3>,
    quadrics: Vec<Quadric>,
    /// Summe der Feldnormalen aller verschmolzenen Punkte, ohne die Auflage.
    normals: Vec<DVec3>,
    /// Punkt liegt auf der Auflagefläche und bleibt auf y = 0.
    ground: Vec<bool>,
    stamp: Vec<u32>,
    tris: Vec<Option<[u32; 3]>>,
    around: Vec<Vec<u32>>,
    heap: BinaryHeap<Move>,
    count: usize,
    /// Arbeitspuffer für [`neighbours`].
    rings: [Vec<u32>; 2],
}

impl Simplifier {
    pub fn new(points: &[Vec3], normals: &[Vec3], tris: &[[u32; 3]]) -> Self {
        let points: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
        let mut around = vec![vec![]; points.len()];
        let mut area = vec![0.0f64; points.len()];
        for (t, tri) in tris.iter().enumerate() {
            let [a, b, c] = tri.map(|i| points[i as usize]);
            let share = (b - a).cross(c - a).length() / 6.0;
            for &i in tri {
                around[i as usize].push(t as u32);
                area[i as usize] += share;
            }
        }
        let total: f64 = area.iter().sum();
        let ground: Vec<bool> = points.iter().map(|p| p.y.abs() < 1e-4).collect();
        let quadrics = (0..points.len())
            .map(|i| {
                // Wurzel statt Fläche: schmale Fugen und Rillen haben kaum Fläche
                // und fielen sonst als Erstes weg.
                let w = (area[i].max(1e-9 * total) / total).sqrt() / (points.len() as f64).sqrt();
                let q = Quadric::plane(normals[i].as_dvec3(), points[i], w).add(&Quadric::point(points[i], 6e-4 * w));
                if ground[i] { q.add(&Quadric::plane(DVec3::Y, DVec3::ZERO, 1.0)) } else { q }
            })
            .collect();
        let mut s = Simplifier {
            normals: normals
                .iter()
                .zip(&area)
                .zip(&ground)
                .map(|((n, a), g)| if *g { DVec3::ZERO } else { n.as_dvec3() * *a })
                .collect(),
            ground,
            quadrics,
            stamp: vec![0; points.len()],
            count: tris.len(),
            tris: tris.iter().copied().map(Some).collect(),
            points,
            around,
            heap: BinaryHeap::with_capacity(tris.len() * 3),
            rings: [vec![], vec![]],
        };
        for t in tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if a < b {
                    s.push(a, b);
                }
            }
        }
        s
    }

    fn push(&mut self, a: u32, b: u32) {
        let edge = [a.min(b), a.max(b)];
        let cost = self.target(edge).1 as f32;
        self.heap.push(Move { cost, edge, stamp: edge.map(|i| self.stamp[i as usize]) });
    }

    /// Bester Ort für den verschmolzenen Punkt und sein Fehler.
    fn target(&self, edge: [u32; 2]) -> (DVec3, f64) {
        let [i, j] = edge.map(|i| i as usize);
        let q = self.quadrics[i].add(&self.quadrics[j]);
        let (pa, pb) = (self.points[i], self.points[j]);
        let mid = (pa + pb) * 0.5;
        let m = q.matrix();
        let best = if m.determinant().abs() > 1e-30 { m.inverse() * -q.b } else { mid };
        // Weit weg liegende Optima (fast parallele Ebenen) sind Zipfel.
        let mut to = if best.is_finite() && best.distance(mid) < 1.6 * pa.distance(pb) + 1e-6 {
            best
        } else {
            [mid, pa, pb].into_iter().min_by(|x, y| q.error(*x).total_cmp(&q.error(*y))).unwrap()
        };
        if self.ground[i] || self.ground[j] {
            to.y = 0.0;
        }
        to.y = to.y.max(0.0);
        (to, q.error(to).max(0.0))
    }

    fn neighbours(&self, v: u32, out: &mut Vec<u32>) {
        out.clear();
        for t in self.around[v as usize].iter().filter_map(|&t| self.tris[t as usize]) {
            for i in t {
                if i != v && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
    }

    /// Bleibt das Netz eine geschlossene Fläche ohne umgeklappte Dreiecke?
    fn allowed(&mut self, [a, b]: [u32; 2], to: DVec3, strict: bool, gap: f32, solid: &Solid) -> bool {
        let [mut na, mut nb] = std::mem::take(&mut self.rings);
        self.neighbours(a, &mut na);
        self.neighbours(b, &mut nb);
        let shared = na.iter().filter(|i| nb.contains(i)).count();
        let ring = na.len() + nb.len();
        self.rings = [na, nb];
        // Genau zwei gemeinsame Nachbarn, sonst entstünde eine Kante mit mehr
        // als zwei Dreiecken; ein Tetraeder bleibt stehen.
        if shared != 2 || ring <= 6 {
            return false;
        }
        for v in [a, b] {
            for t in self.around[v as usize].iter().filter_map(|&t| self.tris[t as usize]) {
                if t.contains(&a) && t.contains(&b) {
                    continue;
                }
                let old = t.map(|i| self.points[i as usize]);
                let new = t.map(|i| if i == v { to } else { self.points[i as usize] });
                let normal = |p: [DVec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
                let (n0, n1) = (normal(old), normal(new));
                let turn = n0.dot(n1) / (n0.length() * n1.length()).max(1e-30);
                if n0.length() > 1e-12 && turn < if strict { 0.25 } else { -0.2 } {
                    return false;
                }
                // Viele kleine Drehungen können ein Dreieck umstülpen; das
                // Feld weiß noch, wo außen ist. In der Auflage ist das unten.
                let out = if new.iter().all(|p| p.y == 0.0) {
                    DVec3::NEG_Y
                } else {
                    t.iter().map(|&i| self.normals[i as usize].normalize_or_zero()).sum()
                };
                if n1.dot(out) < -0.1 * n1.length() * out.length() {
                    return false;
                }
                // Nadeln vermeiden, außer es war schon eine.
                let slim = |p: [DVec3; 3], n: DVec3| {
                    let long = p[0].distance_squared(p[1]) + p[1].distance_squared(p[2]) + p[2].distance_squared(p[0]);
                    n.length() / long.max(1e-30)
                };
                if strict && slim(new, n1) < 0.02_f64.min(0.7 * slim(old, n0)) {
                    return false;
                }
            }
        }
        // Zuletzt die teure Frage ans Feld: große neue Dreiecke dürfen es
        // nicht überspannen, sonst verschwinden ganze Bänke.
        [a, b].into_iter().all(|v| {
            self.around[v as usize].iter().filter_map(|&t| self.tris[t as usize]).all(|t| {
                if t.contains(&a) && t.contains(&b) {
                    return true;
                }
                let p = t.map(|i| if i == v { to } else { self.points[i as usize] }.as_vec3());
                let long = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
                long < 0.12 || solid.distance((p[0] + p[1] + p[2]) / 3.0).abs() < gap
            })
        })
    }

    fn collapse(&mut self, [a, b]: [u32; 2], to: DVec3) {
        let (i, j) = (a as usize, b as usize);
        self.points[i] = to;
        self.quadrics[i] = self.quadrics[i].add(&self.quadrics[j]);
        self.ground[i] |= self.ground[j];
        let other = self.normals[j];
        self.normals[i] += other;
        self.stamp[i] += 1;
        self.stamp[j] += 1;
        for t in std::mem::take(&mut self.around[j]) {
            let Some(tri) = &mut self.tris[t as usize] else { continue };
            if tri.contains(&a) {
                self.tris[t as usize] = None;
                self.count -= 1;
            } else {
                tri.iter_mut().filter(|v| **v == b).for_each(|v| *v = a);
                self.around[i].push(t);
            }
        }
        let tris = &self.tris;
        self.around[i].retain(|&t| tris[t as usize].is_some());
        let mut ring = std::mem::take(&mut self.rings[0]);
        self.neighbours(a, &mut ring);
        for &n in &ring {
            self.push(a, n);
        }
        self.rings[0] = ring;
    }

    /// Vergröbert bis höchstens `target` Dreiecke, soweit es geht.
    pub fn reduce(&mut self, target: usize, solid: &Solid) {
        // Erst streng, dann mit immer größerer Abweichung vom Feld.
        for (strict, gap) in [(true, 0.02), (true, 0.04), (false, 0.04), (false, 0.07), (false, 0.11)] {
            let mut stuck = vec![];
            while self.count > target {
                let Some(m) = self.heap.pop() else { break };
                if m.edge.map(|i| self.stamp[i as usize]) != m.stamp {
                    continue;
                }
                let to = self.target(m.edge).0;
                if self.allowed(m.edge, to, strict, gap, solid) {
                    self.collapse(m.edge, to);
                } else {
                    stuck.push(m);
                }
            }
            self.heap.extend(stuck);
            if self.count <= target {
                break;
            }
        }
    }

    pub fn mesh(&self) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut map = vec![u32::MAX; self.points.len()];
        let mut points = vec![];
        let tris = self
            .tris
            .iter()
            .flatten()
            .map(|t| {
                t.map(|i| {
                    let slot = &mut map[i as usize];
                    if *slot == u32::MAX {
                        *slot = points.len() as u32;
                        points.push(self.points[i as usize].as_vec3());
                    }
                    *slot
                })
            })
            .collect();
        (points, tris)
    }
}
