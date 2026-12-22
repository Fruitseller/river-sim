//! Geometrie-LOD des Geländes: Halbierung der längsten Kante (LEB, wie ROAM)
//! mit GESÄTTIGTEM Maß nach Lindstrom & Pascucci („Visualization of Large
//! Terrains Made Easy", 2001).
//!
//! Abweichung vom Entwurf (CDLOD, research/design-surface.md §3): CDLOD wählt
//! nach dem waagrechten Abstand, an einer 75°-Wand stehen die Vertices dann
//! viermal zu weit auseinander, und genau dort sitzt der Fels. Eine
//! gefällabhängige Stufe bricht aber die Randgleichheit der CDLOD-Knoten.
//! Hier misst jede Kante ihre RÄUMLICHE Länge; die Sättigung macht die
//! Zerlegung von selbst konform (keine T-Kreuzungen, also keine Risse), ohne
//! Schürzen und ohne Nachbarschaftssuche.
//!
//! Jeder Punkt v des Gitters ist die Mitte genau einer längsten Kante. Dafür
//! gespeichert: Streckung `stretch` (räumliche ÷ waagrechte Länge) und
//! Höhenschranken, jeweils Maximum über v und alle Nachfahren. Die Kante wird
//! geteilt, wenn H · stretch / Abstand(Kamera, Kugelhülle) über der Schwelle
//! liegt. Beide Dreiecke an der Kante fragen denselben Punkt und kommen zum
//! selben Schluss; ein geteilter Nachfahre erzwingt geteilte Vorfahren.
//!
//! Kein Springen: ein frisch geteiltes Blatt sieht erst aus wie sein Elter und
//! verformt sich dann (`Leaf::morph`). Seine neuen Mikro-Vertices (i + j ungerade)
//! liegen auf den Hypotenusen-Mitten der Mikro-Dreiecke des Elters und wandern
//! von deren Sehne auf die Fläche. Rissfrei: beide Seiten einer Kante hängen am
//! selben Teilungspunkt, und ein feinerer Nachbar entsteht erst, wenn dessen Maß
//! um √2 über der Schwelle liegt; da ist der Morph (Ende bei `MORPH_END`) fertig.
//!
//! Ein Blatt zeichnet `SEG`² Dreiecke. Koordinaten sind ganze Zahlen (Vielfache
//! von `SEG`), gemeinsame Kanten liefern damit bitgleiche Vertices.

use glam::{Mat4, Vec3, Vec4};

/// Segmente je Dreieckskante eines Blatts.
pub const SEG: u32 = 16;
/// Gitter der Maße je Weltkante (Zweierpotenz).
const GRID: usize = 1024;
/// Einheiten je Gitterschritt: 6 weitere Verdopplungen, Mikro-Vertices bleiben ganz.
const SUB: i32 = 64 * SEG as i32;
/// Einheiten je Weltkante.
pub const UNITS: f32 = (GRID as i32 * SUB) as f32;
/// Obergrenze der gezeichneten Blätter (Größe des Instanz-Puffers).
pub const MAX_LEAVES: usize = 1 << 16;

/// Ein Blatt: Ecken in Einheiten (Scheitel zuerst), gegen den Uhrzeigersinn in xz.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Leaf {
    pub v: [[f32; 2]; 3],
    /// Morph 0 (wie der Elter) … 1 (fertig); Schenkel, entlang dem die Nachbarn
    /// des Elters liegen: 0 = zu Ecke 1, 1 = zu Ecke 2.
    pub morph: [f32; 2],
}

/// Verhältnis Maß ÷ Schwelle, bei dem der Morph fertig ist; < √2 (s. o.).
const MORPH_END: f32 = 1.38;

type P = [i32; 2];

pub struct Lod {
    origin: [f32; 2],
    /// Welteinheiten je Einheit.
    unit: f32,
    /// je Gitterpunkt: Streckung, Höhe min, Höhe max (gesättigt).
    data: Vec<[f32; 3]>,
}

/// Kleinster Abstand, mit dem die Kantenlänge verglichen wird (Welt).
const MIN_DISTANCE: f32 = 0.4;

struct Walk<'a> {
    lod: &'a Lod,
    eye: Vec3,
    planes: [Vec4; 5],
    /// Zuschlag auf die Höhenschranken beim Ausblenden (nicht beim Abstand:
    /// sonst stünde eine tiefe Kamera „in" jeder Hülle).
    margin: f32,
    /// Schwelle für H · stretch / Abstand.
    limit: f32,
    max_depth: u32,
    out: Vec<Leaf>,
}

impl Lod {
    /// `heights`: Sim-Raster n×n in Welt-Y.
    pub fn new(w: &scene::World, heights: &[f32]) -> Lod {
        let n = w.n;
        let side = GRID + 1;
        let at = |x: f32, z: f32| -> f32 {
            // Bilinear, Koordinaten in Zellen.
            let (x, z) = (x.clamp(0.0, (n - 1) as f32), z.clamp(0.0, (n - 1) as f32));
            let (i, j) = ((x as usize).min(n - 2), (z as usize).min(n - 2));
            let (fx, fz) = (x - i as f32, z - j as f32);
            let h = |a: usize, b: usize| heights[b * n + a];
            (h(i, j) * (1.0 - fx) + h(i + 1, j) * fx) * (1.0 - fz)
                + (h(i, j + 1) * (1.0 - fx) + h(i + 1, j + 1) * fx) * fz
        };
        let step = (n - 1) as f32 / GRID as f32;
        let h: Vec<f32> = (0..side * side).map(|k| at((k % side) as f32 * step, (k / side) as f32 * step)).collect();
        let edge = (n - 1) as f32 * w.cell;
        let dx = edge / GRID as f32;
        let mut data = vec![[1.0f32, 0.0, 0.0]; side * side];
        for j in 0..side {
            for i in 0..side {
                let g = |a: usize, b: usize| h[b.min(GRID) * side + a.min(GRID)];
                let c = g(i, j);
                let (mut lo, mut hi, mut s2) = (c, c, 0.0f32);
                for (a, b) in [(i + 1, j), (i.wrapping_sub(1), j), (i, j + 1), (i, j.wrapping_sub(1))] {
                    if a > GRID || b > GRID {
                        continue;
                    }
                    let v = g(a, b);
                    (lo, hi) = (lo.min(v), hi.max(v));
                    s2 = s2.max(((v - c) / dx).powi(2));
                }
                // Deckel: darüber kostet eine Wand mehr Dreiecke als Pixel.
                data[j * side + i] = [(1.0 + s2).sqrt().min(4.0), lo, hi];
            }
        }
        // Sättigen, fein nach grob. Kantenmitten (hyp = Seite 2h) haben die
        // Quadratmitten im Abstand h/2 als Nachfahren, Quadratmitten
        // (hyp = Diagonale) die vier Kantenmitten im Abstand h.
        let mut h = 1usize;
        while h <= GRID / 2 {
            for center in [false, true] {
                let half = if center { h } else { h / 2 };
                if half == 0 {
                    continue;
                }
                let mut j = 0;
                while j <= GRID {
                    let mut i = 0;
                    while i <= GRID {
                        let (oi, oj) = ((i / h) % 2 == 1, (j / h) % 2 == 1);
                        if if center { oi && oj } else { oi != oj } {
                            let mut d = data[j * side + i];
                            let k = half as isize;
                            let kids = if center {
                                [(k, 0), (-k, 0), (0, k), (0, -k)]
                            } else {
                                [(k, k), (-k, k), (k, -k), (-k, -k)]
                            };
                            for (a, b) in kids {
                                let (a, b) = (i as isize + a, j as isize + b);
                                if a < 0 || b < 0 || a > GRID as isize || b > GRID as isize {
                                    continue;
                                }
                                let c = data[b as usize * side + a as usize];
                                d = [d[0].max(c[0]), d[1].min(c[1]), d[2].max(c[2])];
                            }
                            data[j * side + i] = d;
                        }
                        i += h;
                    }
                    j += h;
                }
            }
            h *= 2;
        }
        Lod { origin: w.grid_origin, unit: edge / UNITS, data }
    }

    /// Blätter für diese Kamera. `edge_px`: Zielabstand der Vertices in Pixeln
    /// (räumlich gemessen), `px_angle`: Winkel eines Pixels.
    /// `margin`: wie weit die gezeichnete Fläche höchstens von den Höhen abweicht
    /// (Synthese, Fels-Verschiebung, `lift`).
    /// Passt die Auswahl nicht in den Puffer, wird sie gröber wiederholt.
    pub fn select(&self, eye: Vec3, view_proj: Mat4, edge_px: f32, px_angle: f32, margin: f32) -> Vec<Leaf> {
        let mut edge = edge_px;
        loop {
            let leaves = self.walk(eye, view_proj, edge, px_angle, margin);
            if leaves.len() < MAX_LEAVES || edge > 64.0 {
                return leaves;
            }
            edge *= 1.4;
        }
    }

    fn walk(&self, eye: Vec3, view_proj: Mat4, edge_px: f32, px_angle: f32, margin: f32) -> Vec<Leaf> {
        let r = [view_proj.row(0), view_proj.row(1), view_proj.row(3)];
        // Links, rechts, unten, oben, hinter der Kamera; fern schneidet nichts.
        let planes = [r[2] + r[0], r[2] - r[0], r[2] + r[1], r[2] - r[1], r[2]].map(|p| p / p.truncate().length());
        let mut walk = Walk {
            lod: self,
            eye,
            planes,
            margin,
            // Hypotenuse eines Blatts = SEG Segmente; das Teilen halbiert erst
            // nach zwei Stufen, im Mittel liegen die Kanten bei edge_px · 0,85.
            limit: edge_px * px_angle * SEG as f32,
            max_depth: 2 * (GRID.ilog2() + 5),
            out: Vec::with_capacity(16384),
        };
        let e = GRID as i32 * SUB;
        let root = [f32::INFINITY, -1e9, 1e9];
        walk.visit([[0, e], [0, 0], [e, e]], 0, root, [1.0, 0.0]);
        walk.visit([[e, 0], [e, e], [0, 0]], 0, root, [1.0, 0.0]);
        walk.out
    }

    pub fn world(&self, p: [f32; 2]) -> [f32; 2] {
        [self.origin[0] + p[0] * self.unit, self.origin[1] + p[1] * self.unit]
    }
}

impl Walk<'_> {
    /// Dreieck (Scheitel, a, b) mit längster Kante ab. `up`: Daten des Elters
    /// für Kanten unterhalb des Gitters.
    fn visit(&mut self, t: [P; 3], depth: u32, up: [f32; 3], morph: [f32; 2]) {
        let [c, a, b] = t;
        let m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        let d = if m[0] % SUB == 0 && m[1] % SUB == 0 {
            self.lod.data[(m[1] / SUB) as usize * (GRID + 1) + (m[0] / SUB) as usize]
        } else {
            up
        };
        if self.outside(t, d) {
            return;
        }
        let hyp = (((a[0] - b[0]) as f32).powi(2) + ((a[1] - b[1]) as f32).powi(2)).sqrt() * self.lod.unit;
        let ratio = hyp * d[0] / (self.limit * self.distance(m, hyp, d));
        if depth < self.max_depth && ratio > 1.0 {
            let t = ((ratio - 1.0) / (MORPH_END - 1.0)).min(1.0);
            // Das nähere Kind zuerst (grob vorne nach hinten).
            let kids = [[m, c, a], [m, b, c]];
            let near = |p: P| {
                let q = self.lod.world([p[0] as f32, p[1] as f32]);
                (q[0] - self.eye.x).powi(2) + (q[1] - self.eye.z).powi(2)
            };
            let order = if near(a) <= near(b) { [0, 1] } else { [1, 0] };
            for k in order {
                // [m, c, a]: Elter-Nachbarn entlang m→a (Ecke 2); [m, b, c]: entlang m→b (Ecke 1).
                self.visit(kids[k], depth + 1, d, [t, [1.0, 0.0][k]]);
            }
        } else if self.out.len() < MAX_LEAVES {
            self.out.push(Leaf { v: t.map(|p| [p[0] as f32, p[1] as f32]), morph });
        }
    }

    /// Abstand der Kamera zur Hülle um m, die alle Nachfahren enthält
    /// (Summe der geometrischen Reihe: 1,21 · H).
    fn distance(&self, m: P, hyp: f32, d: [f32; 3]) -> f32 {
        let q = self.lod.world([m[0] as f32, m[1] as f32]);
        let r = 1.21 * hyp;
        let dx = ((q[0] - self.eye.x).abs() - r).max(0.0);
        let dz = ((q[1] - self.eye.z).abs() - r).max(0.0);
        let dy = (d[1] - self.eye.y).max(self.eye.y - d[2]).max(0.0);
        (dx * dx + dy * dy + dz * dz).sqrt().max(MIN_DISTANCE)
    }

    fn outside(&self, t: [P; 3], d: [f32; 3]) -> bool {
        let q = t.map(|p| self.lod.world([p[0] as f32, p[1] as f32]));
        self.planes.iter().any(|p| {
            let y = if p.y > 0.0 { d[2] + self.margin } else { d[1] - self.margin };
            // 0,3: waagrechte Fels-Verschiebung.
            q.iter().all(|v| p.x * v[0] + p.y * y + p.z * v[1] + p.w < -0.3)
        })
    }
}

/// Mikro-Gitter eines Blatts: Gewichte (a, b) und Dreiecke.
pub fn patch() -> (Vec<[f32; 2]>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut row_start = Vec::new();
    for j in 0..=SEG {
        row_start.push(verts.len() as u32);
        for i in 0..=SEG - j {
            verts.push([i as f32 / SEG as f32, j as f32 / SEG as f32]);
        }
    }
    let mut idx = Vec::new();
    for j in 0..SEG {
        let (r, s) = (row_start[j as usize], row_start[j as usize + 1]);
        for i in 0..SEG - j {
            idx.extend([r + i, r + i + 1, s + i]);
            if i + 1 < SEG - j {
                idx.extend([r + i + 1, s + i + 1, s + i]);
            }
        }
    }
    (verts, idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn world() -> scene::World {
        scene::World {
            seed: 0,
            year: 0.0,
            n: 128,
            world_size: 112.0,
            sea_level: 0.0,
            height_scale: 1.0,
            height_floor: 0.0,
            height_ceiling: 1.0,
            grid_origin: [-56.0, -56.0],
            cell: 112.0 / 127.0,
            axes: String::new(),
        }
    }

    fn lod() -> Lod {
        // Ebene mit einer steilen Stufe.
        let h: Vec<f32> = (0..128 * 128).map(|k| ((k % 128) as f32 - 64.0).clamp(-2.0, 2.0) * 3.0).collect();
        Lod::new(&world(), &h)
    }

    fn camera(eye: Vec3, target: Vec3) -> Mat4 {
        let back = (eye - target).normalize();
        let right = Vec3::Y.cross(back).normalize();
        let up = back.cross(right);
        let world = Mat4::from_cols(right.extend(0.0), up.extend(0.0), back.extend(0.0), eye.extend(1.0));
        let cam = crate::Camera { world_from_camera: world, fov_y: 2.8, near: 0.05, far: 1000.0 };
        cam.proj(1.6) * cam.view()
    }

    /// Jede innere Blattkante hat ihr Gegenstück mit denselben Endpunkten:
    /// keine T-Kreuzung, also keine Risse. Weiter Blickwinkel, Kamera mittig
    /// darüber: alles im Bild.
    #[test]
    fn leaves_conform() {
        let eye = Vec3::new(3.0, 30.0, -5.0);
        let leaves = lod().select(eye, camera(eye, eye - Vec3::new(0.0, 1.0, 0.001)), 4.0, 2e-3, 0.2);
        assert!(leaves.len() > 500, "{}", leaves.len());
        let mut edges: HashMap<[u32; 4], i32> = HashMap::new();
        for l in &leaves {
            for k in 0..3 {
                let (a, b) = (l.v[k], l.v[(k + 1) % 3]);
                let key = |a: [f32; 2], b: [f32; 2]| [a[0], a[1], b[0], b[1]].map(f32::to_bits);
                *edges.entry(key(a, b)).or_default() += 1;
                *edges.entry(key(b, a)).or_default() -= 1;
            }
        }
        let border = |v: f32| v == 0.0 || v == UNITS;
        for (k, count) in edges {
            let [ax, az, bx, bz] = k.map(f32::from_bits);
            let on_border = (ax == bx && border(ax)) || (az == bz && border(az));
            assert!(count == 0 || on_border, "Kante ({ax}, {az})–({bx}, {bz}) ohne Gegenstück");
        }
    }

    /// Grenzt eine Hypotenuse an einen Schenkel, ist das Schenkel-Blatt gröber und
    /// sein Morph muss fertig sein; Schenkel an Schenkel tragen denselben Morph.
    #[test]
    fn morph_agrees_across_edges() {
        let eye = Vec3::new(3.0, 30.0, -5.0);
        let leaves = lod().select(eye, camera(eye, eye - Vec3::new(0.0, 1.0, 0.001)), 4.0, 2e-3, 0.2);
        let mut edges: HashMap<[u32; 4], Vec<(bool, f32)>> = HashMap::new();
        let mut moving = 0;
        for l in &leaves {
            moving += (l.morph[0] < 1.0) as u32;
            for (a, b, hyp) in [(0, 1, false), (0, 2, false), (1, 2, true)] {
                let mut k = [l.v[a].map(f32::to_bits), l.v[b].map(f32::to_bits)];
                k.sort();
                edges.entry([k[0][0], k[0][1], k[1][0], k[1][1]]).or_default().push((hyp, l.morph[0]));
            }
        }
        assert!(moving > 50, "{moving}");
        for e in edges.values().filter(|e| e.len() == 2) {
            let [(h0, m0), (h1, m1)] = [e[0], e[1]];
            match (h0, h1) {
                (false, false) => assert_eq!(m0, m1),
                (true, false) => assert_eq!(m1, 1.0),
                (false, true) => assert_eq!(m0, 1.0),
                (true, true) => {}
            }
        }
    }

    /// Steile Flächen bekommen mehr Dreiecke als flache im selben Abstand.
    #[test]
    fn steep_ground_is_finer() {
        let eye = Vec3::new(0.0, 30.0, 0.0);
        let leaves = lod().select(eye, camera(eye, Vec3::new(0.0, 0.0, 0.001)), 4.0, 2e-3, 0.2);
        let lod = lod();
        let count = |lo: f32, hi: f32| {
            leaves
                .iter()
                .filter(|l| {
                    let c = lod
                        .world([(l.v[0][0] + l.v[1][0] + l.v[2][0]) / 3.0, (l.v[0][1] + l.v[1][1] + l.v[2][1]) / 3.0]);
                    c[0] > lo && c[0] < hi && c[1].abs() < 8.0
                })
                .count()
        };
        assert!(count(-1.5, 2.0) > 3 * count(6.0, 9.5), "{} gegen {}", count(-1.5, 2.0), count(6.0, 9.5));
    }

    /// Geometrie und Felder benutzen dieselbe Abbildung: Gitterpunkt k·(n−1)/m
    /// liegt in der Mitte seines Sim-Texels, auch wenn `world_size` nicht exakt
    /// (n − 1)·cell ist.
    #[test]
    fn corners_hit_cell_centers() {
        let mut w = world();
        w.world_size = 113.0;
        let lod = Lod::new(&w, &vec![0.0; w.n * w.n]);
        let rect = crate::fields::world_rect(&w);
        for (units, texel) in [(0.0, 0.5), (UNITS, 127.5)] {
            let uv = (lod.world([units, 0.0])[0] - rect[0]) * rect[2];
            assert!((uv * w.n as f32 - texel).abs() < 1e-3, "{units}: {uv}");
        }
    }

    #[test]
    fn patch_covers_the_triangle() {
        let (v, i) = patch();
        assert_eq!(i.len() as u32, 3 * SEG * SEG);
        let area: f32 = i
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|k| v[k as usize]);
                0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
            })
            .sum();
        assert!((area - 0.5).abs() < 1e-5);
    }
}
