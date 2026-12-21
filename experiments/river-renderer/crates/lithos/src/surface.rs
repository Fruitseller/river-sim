//! Feld → geschlossenes Dreiecksnetz (Marching Tetrahedra).
//!
//! Tetraeder statt Würfel, weil es dort keine mehrdeutigen Fälle gibt: das
//! Ergebnis ist IMMER eine geschlossene Mannigfaltigkeit. Dass das Netz
//! Kanten abstumpft, macht nichts: jeder Punkt trägt die Normale des Feldes,
//! und die Vereinfachung ([`crate::simplify`]) schiebt die Eckpunkte daraus
//! auf den Schnitt der Bruchflächen.

use glam::Vec3;

pub(crate) struct Soup {
    pub points: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
}

pub(crate) struct Lattice {
    pub axes: [Vec<f32>; 3],
}

/// Die sechs Tetraeder eines Würfels, alle um dieselbe Raumdiagonale; so
/// passen die Diagonalen benachbarter Würfel zusammen.
const TETS: [[usize; 4]; 6] = [[0, 1, 3, 7], [0, 1, 5, 7], [0, 2, 3, 7], [0, 2, 6, 7], [0, 4, 5, 7], [0, 4, 6, 7]];

const NONE: u32 = u32::MAX;

/// Gleichmäßige Achse von `lo` bis `hi` mit festen Reihen bei `joints`.
pub(crate) fn axis(lo: f32, hi: f32, step: f32, joints: &[f32]) -> Vec<f32> {
    let mut stops = vec![lo];
    stops.extend(joints.iter().copied().filter(|j| *j > lo + 0.2 * step && *j < hi - 0.2 * step));
    stops.push(hi);
    let mut out = vec![];
    for w in stops.windows(2) {
        let thin = if joints.is_empty() { 1.0 } else { 2.0 };
        let n = ((w[1] - w[0]) / step).ceil().max(thin) as usize;
        out.extend((0..n).map(|i| w[0] + (w[1] - w[0]) * i as f32 / n as f32));
    }
    out.push(hi);
    out
}

impl Lattice {
    /// `place` bildet Gitterkoordinaten auf den Raum ab, in dem `distance`
    /// gilt.
    pub fn polygonise(
        &self,
        place: impl Fn(Vec3) -> Vec3,
        distance: impl Fn(Vec3) -> f32,
        gradient: impl Fn(Vec3) -> Vec3,
    ) -> Soup {
        let dims = [self.axes[0].len(), self.axes[1].len(), self.axes[2].len()];
        let node = |i: usize, j: usize, k: usize| (k * dims[1] + j) * dims[0] + i;
        let at = |i: usize, j: usize, k: usize| place(Vec3::new(self.axes[0][i], self.axes[1][j], self.axes[2][k]));
        let value = self.values(dims, &at, &distance);

        let mut out = Soup { points: vec![], normals: vec![], tris: vec![] };
        // Je Knoten die sieben Kanten zu den Nachbarn in +x/+y/+z-Richtung.
        let mut edge = vec![NONE; value.len() * 7];
        let mut crossing = |out: &mut Soup, a: ([usize; 3], usize), b: ([usize; 3], usize)| -> u32 {
            // `a` ist der kleinere Würfelindex, also der Fußpunkt der Kante.
            let base = node(a.0[0], a.0[1], a.0[2]);
            let slot = &mut edge[base * 7 + (a.1 ^ b.1) - 1];
            if *slot == NONE {
                let (pa, pb) = (at(a.0[0], a.0[1], a.0[2]), at(b.0[0], b.0[1], b.0[2]));
                let p = root(&distance, pa, value[base], pb, value[node(b.0[0], b.0[1], b.0[2])]);
                *slot = out.points.len() as u32;
                out.points.push(p);
                out.normals.push(gradient(p));
            }
            *slot
        };
        for k in 0..dims[2] - 1 {
            for j in 0..dims[1] - 1 {
                for i in 0..dims[0] - 1 {
                    let corner = |c: usize| [i + (c & 1), j + (c >> 1 & 1), k + (c >> 2 & 1)];
                    let inside = |c: usize| {
                        let [x, y, z] = corner(c);
                        value[node(x, y, z)] < 0.0
                    };
                    let count = (0..8).filter(|&c| inside(c)).count();
                    if count == 0 || count == 8 {
                        continue;
                    }
                    for tet in TETS {
                        let (ins, outs): (Vec<usize>, Vec<usize>) = tet.iter().partition(|&&c| inside(c));
                        if ins.is_empty() || outs.is_empty() {
                            continue;
                        }
                        // Kanten in Umlaufreihenfolge um die Schnittfläche.
                        let pairs: Vec<[usize; 2]> = match (ins.len(), outs.len()) {
                            (1, _) => outs.iter().map(|&o| [ins[0], o]).collect(),
                            (_, 1) => ins.iter().map(|&n| [n, outs[0]]).collect(),
                            _ => vec![[ins[0], outs[0]], [ins[0], outs[1]], [ins[1], outs[1]], [ins[1], outs[0]]],
                        };
                        // Umlaufsinn aus der Gitterlage, nicht aus den
                        // Schnittpunkten: die können fast zusammenfallen.
                        let grid = |c: usize| Vec3::new((c & 1) as f32, (c >> 1 & 1) as f32, (c >> 2 & 1) as f32);
                        let mid = |p: [usize; 2]| (grid(p[0]) + grid(p[1])) * 0.5;
                        let mean = |s: &[usize]| s.iter().map(|&c| grid(c)).sum::<Vec3>() / s.len() as f32;
                        let turn = (mid(pairs[1]) - mid(pairs[0])).cross(mid(pairs[2]) - mid(pairs[0]));
                        let flip = turn.dot(mean(&outs) - mean(&ins)) < 0.0;
                        let v: Vec<u32> = pairs
                            .iter()
                            .map(|&[a, b]| {
                                let (a, b) = (a.min(b), a.max(b));
                                crossing(&mut out, (corner(a), a), (corner(b), b))
                            })
                            .collect();
                        for t in 1..v.len() - 1 {
                            let (b, c) = if flip { (v[t + 1], v[t]) } else { (v[t], v[t + 1]) };
                            out.tris.push([v[0], b, c]);
                        }
                    }
                }
            }
        }
        out
    }

    /// Feldwerte; Blöcke weit weg von der Oberfläche bekommen nur das
    /// Vorzeichen ihrer Mitte.
    fn values(
        &self,
        dims: [usize; 3],
        at: &impl Fn(usize, usize, usize) -> Vec3,
        distance: &impl Fn(Vec3) -> f32,
    ) -> Vec<f32> {
        const BLOCK: usize = 4;
        let mut value = vec![0.0f32; dims[0] * dims[1] * dims[2]];
        for k0 in (0..dims[2]).step_by(BLOCK) {
            for j0 in (0..dims[1]).step_by(BLOCK) {
                for i0 in (0..dims[0]).step_by(BLOCK) {
                    let last = |a: usize, n: usize| (a + BLOCK - 1).min(n - 1);
                    let (i1, j1, k1) = (last(i0, dims[0]), last(j0, dims[1]), last(k0, dims[2]));
                    let (a, b) = (at(i0, j0, k0), at(i1, j1, k1));
                    let d = distance((a + b) * 0.5);
                    let far = d.abs() > 0.75 * a.distance(b) + 0.05;
                    for k in k0..=k1 {
                        for j in j0..=j1 {
                            for i in i0..=i1 {
                                value[(k * dims[1] + j) * dims[0] + i] = if far { d } else { distance(at(i, j, k)) };
                            }
                        }
                    }
                }
            }
        }
        value
    }
}

/// Nullstelle zwischen `a` und `b` (Vorzeichenwechsel vorausgesetzt), nie
/// genau auf einem Knoten: sonst fielen Eckpunkte zusammen.
fn root(distance: &impl Fn(Vec3) -> f32, a: Vec3, da: f32, b: Vec3, db: f32) -> Vec3 {
    let (mut lo, mut hi, mut dlo, mut dhi) = (0.0f32, 1.0f32, da, db);
    for i in 0..4 {
        let t =
            if i % 2 == 0 && (dhi - dlo).abs() > 1e-9 { lo - dlo * (hi - lo) / (dhi - dlo) } else { (lo + hi) * 0.5 };
        let t = t.clamp(lo + 0.02 * (hi - lo), hi - 0.02 * (hi - lo));
        let d = distance(a.lerp(b, t));
        if (d < 0.0) == (da < 0.0) {
            (lo, dlo) = (t, d);
        } else {
            (hi, dhi) = (t, d);
        }
    }
    a.lerp(b, ((lo + hi) * 0.5).clamp(0.02, 0.98))
}

impl Soup {
    /// Wirft Splitter weg: behält nur das größte zusammenhängende Teil.
    pub fn keep_largest(&mut self) {
        let mut parent: Vec<u32> = (0..self.points.len() as u32).collect();
        fn find(p: &mut [u32], mut i: u32) -> u32 {
            while p[i as usize] != i {
                p[i as usize] = p[p[i as usize] as usize];
                i = p[i as usize];
            }
            i
        }
        for t in &self.tris {
            for k in 1..3 {
                let (a, b) = (find(&mut parent, t[0]), find(&mut parent, t[k]));
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        let mut size = vec![0usize; self.points.len()];
        let roots: Vec<u32> = self.tris.iter().map(|t| find(&mut parent, t[0])).collect();
        roots.iter().for_each(|&r| size[r as usize] += 1);
        let most = size.iter().copied().max().unwrap_or(0);
        let mut keep = roots.iter().map(|&r| size[r as usize] == most);
        self.tris.retain(|_| keep.next().unwrap());
        let mut map = vec![NONE; self.points.len()];
        let (mut points, mut normals) = (vec![], vec![]);
        for i in self.tris.iter_mut().flatten() {
            let slot = &mut map[*i as usize];
            if *slot == NONE {
                *slot = points.len() as u32;
                points.push(self.points[*i as usize]);
                normals.push(self.normals[*i as usize]);
            }
            *i = *slot;
        }
        (self.points, self.normals) = (points, normals);
    }
}
