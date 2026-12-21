//! Der Gesteinskörper als implizites Feld (negativ = innen).
//!
//! Ein Körper ist die Vereinigung von KLUFTZELLEN: eine Bank im Kalk, eine Lage
//! im Schiefer, ein Wollsack im Granit ist je eine Zelle, begrenzt von
//! Halbräumen. Jede Zelle rundet ihre Kanten für sich;
//! wo zwei gerundete Zellen aneinanderstoßen, bleibt von selbst eine Fuge.
//! Eine gemeinsame Hülle rundet den Körper als Ganzes (Transport).

use crate::Surface;
use crate::rng::{noise, scallop, smooth};
use glam::Vec3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    pub n: Vec3,
    pub h: f32,
    pub face: Surface,
}

impl Plane {
    pub fn new(n: Vec3, h: f32, face: Surface) -> Self {
        Plane { n: n.normalize(), h, face }
    }

    pub fn at(&self, p: Vec3) -> f32 {
        self.n.dot(p) - self.h
    }
}

/// Konvexe Zelle, dazu Ausbrüche.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub planes: Vec<Plane>,
    /// Treppen: der Keil, der über BEIDEN Ebenen liegt, ist herausgebrochen.
    pub steps: Vec<[Plane; 2]>,
    /// Halbachsen eines Ellipsoids, das die Zelle zusätzlich begrenzt (Geröll).
    pub egg: Option<Vec3>,
    /// Rundung der Kanten (Längeneinheiten).
    pub rho: f32,
    /// Lage entlang der Schichtnormalen Y; außerhalb wird die Zelle übersprungen.
    pub lo: f32,
    pub hi: f32,
    pub tone: Vec3,
}

impl Cell {
    pub fn new(planes: Vec<Plane>, rho: f32) -> Self {
        Cell { planes, steps: vec![], egg: None, rho, lo: f32::NEG_INFINITY, hi: f32::INFINITY, tone: Vec3::ONE }
    }

    fn values(&self, p: Vec3) -> impl Iterator<Item = (f32, Surface)> + '_ {
        let steps = self.steps.iter().map(move |[a, b]| {
            let (u, v) = (a.at(p), b.at(p));
            if u < v { (u, a.face) } else { (v, b.face) }
        });
        // Ellipsoid, näherungsweise in Längeneinheiten.
        let egg = self.egg.map(|r| {
            let (k, g) = ((p / r).length(), (p / (r * r)).length());
            (if g > 1e-6 { k * (k - 1.0) / g } else { -r.min_element() }, Surface::Weathered)
        });
        self.planes.iter().map(move |q| (q.at(p), q.face)).chain(steps).chain(egg)
    }

    /// Kreisrunde Kanten: Abstand zum um ρ geschrumpften Körper minus ρ. Für
    /// rechtwinklige Flächen exakt, und anders als ein exponentielles
    /// Maximum wirkt es nur an der Kante, auch bei zwanzig Flächen.
    fn distance(&self, p: Vec3, wear: f32) -> f32 {
        let rho = self.rho * wear;
        let (mut top, mut sum) = (f32::NEG_INFINITY, 0.0f32);
        for (v, _) in self.values(p) {
            top = top.max(v);
            sum += (v + rho).max(0.0).powi(2);
        }
        if sum > 0.0 { sum.sqrt() - rho } else { top }
    }

    /// Bestimmende Fläche und ihr Anteil an der Rundung (1 = Flächenmitte).
    fn face(&self, p: Vec3, wear: f32) -> (Surface, f32) {
        let rho = self.rho * wear;
        let (top, face) =
            self.values(p).fold((f32::NEG_INFINITY, Surface::Weathered), |a, b| if b.0 > a.0 { b } else { a });
        let sum: f32 = self.values(p).map(|v| (v.0 + rho).max(0.0).powi(2)).sum();
        (face, if sum > 0.0 { (top + rho).max(0.0).powi(2) / sum } else { 1.0 })
    }

    /// Ecken des ungerundeten Polyeders.
    pub fn corners(&self) -> Vec<Vec3> {
        let q = &self.planes;
        let mut out = vec![];
        for a in 0..q.len() {
            for b in 0..a {
                for c in 0..b {
                    let m = glam::Mat3::from_cols(q[a].n, q[b].n, q[c].n).transpose();
                    if m.determinant().abs() < 1e-3 {
                        continue;
                    }
                    let p = m.inverse() * Vec3::new(q[a].h, q[b].h, q[c].h);
                    if q.iter().all(|q| q.at(p) < 1e-4) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }
}

/// Parallele Rillen: Karren im Kalk, Kritzer auf Moränenblöcken.
#[derive(Clone, Debug)]
pub(crate) struct Rills {
    /// Einheitsvektor quer zu den Rillen.
    pub across: Vec3,
    pub along: Vec3,
    /// Fläche, auf der sie liegen; `reach` begrenzt den Abstand dazu.
    pub plane: Plane,
    pub reach: f32,
    pub depth: f32,
    /// Lage und halbe Breite, dazu Anfang und Ende je Rille.
    pub lines: Vec<[f32; 4]>,
    pub wobble: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Body {
    pub cells: Vec<Cell>,
    pub envelope: Option<Cell>,
    /// Muschelige Ausbrüche: Kugeln (Mitte, Radius), die abgezogen werden.
    pub scoops: Vec<(Vec3, f32)>,
    /// Auflage; steht erst nach der Standlage fest.
    pub ground: Option<Plane>,
    /// Grobes und feines Relief der Flächen: (Amplitude, Frequenz).
    pub relief: [(f32, f32); 2],
    /// Muschelige Facetten frischer Bruchflächen: (Tiefe, Frequenz).
    pub facets: (f32, f32),
    /// Abgeplatzte Schale (Desquamation): Dicke, 0 = keine.
    pub shell: f32,
    pub rills: Option<Rills>,
    /// Welligkeit der Schichtflächen: Verschiebung von Y über (x, z).
    pub wave: (f32, f32),
    /// Krümmung der Längsachse (Treibholz).
    pub bend: f32,
    pub rounding: f32,
    pub seed: u32,
}

pub(crate) struct Sample {
    pub face: Surface,
    pub tone: Vec3,
}

/// Bis hierhin wirkt das Relief; darüber lohnt das Rauschen nicht.
const NEAR: f32 = 0.09;

impl Body {
    pub fn new(cells: Vec<Cell>, rounding: f32, seed: u32) -> Self {
        Body {
            cells,
            envelope: None,
            scoops: vec![],
            ground: None,
            relief: [(0.0, 1.0); 2],
            facets: (0.0, 1.0),
            shell: 0.0,
            rills: None,
            wave: (0.0, 1.0),
            bend: 0.0,
            rounding,
            seed,
        }
    }

    fn lift(&self, x: f32, z: f32) -> f32 {
        let (a, f) = self.wave;
        let wave = if a > 0.0 { a * noise(Vec3::new(x * f, 7.7, z * f * 0.6), self.seed ^ 0x51) } else { 0.0 };
        wave + self.bend * (4.0 * x * x - 0.5)
    }

    /// Ort → ungewellte Schichtkoordinaten.
    fn unwarp(&self, p: Vec3) -> Vec3 {
        Vec3::new(p.x, p.y - self.lift(p.x, p.z), p.z)
    }

    /// Umkehrung von [`Self::unwarp`]: damit liegen die Gitterreihen des
    /// Mesh-Schritts genau auf den gewellten Schichtfugen.
    pub fn warp(&self, q: Vec3) -> Vec3 {
        Vec3::new(q.x, q.y + self.lift(q.x, q.z), q.z)
    }

    /// Kanten verwittern ungleichmäßig.
    fn wear(&self, q: Vec3) -> f32 {
        1.0 + 0.55 * noise(q * 2.7, self.seed)
    }

    fn cells_at(&self, q: Vec3, wear: f32) -> (f32, usize) {
        let mut best = (f32::INFINITY, 0);
        for (i, c) in self.cells.iter().enumerate() {
            if (c.lo - q.y).max(q.y - c.hi) < best.0 {
                let d = c.distance(q, wear);
                if d < best.0 {
                    best = (d, i);
                }
            }
        }
        best
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        let q = self.unwarp(p);
        let wear = self.wear(q);
        let mut d = self.cells_at(q, wear).0;
        if let Some(e) = &self.envelope {
            d = d.max(e.distance(q, wear));
        }
        for (c, r) in &self.scoops {
            d = d.max(r - q.distance(*c));
        }
        if d.abs() < NEAR {
            d += self.relief_at(q) * (1.0 - smooth(0.6 * NEAR, NEAR, d.abs()));
        }
        self.ground.map_or(d, |g| d.max(g.at(p)))
    }

    /// Positiv = Material fehlt.
    fn relief_at(&self, q: Vec3) -> f32 {
        let mut d = 0.0;
        for (i, (amp, freq)) in self.relief.into_iter().enumerate() {
            if amp > 0.0 {
                d += amp * noise(q * freq, self.seed ^ (0x77 + i as u32));
            }
        }
        let (depth, freq) = self.facets;
        if depth > 0.0 {
            // Gestreckt, damit die Dellen nicht wie Hammerschläge aussehen.
            let f = scallop(q * Vec3::new(freq * 0.8, freq * 1.3, freq), self.seed ^ 0x88);
            d += depth * (0.5 - f).max(-0.4);
        }
        if self.shell > 0.0 {
            d += self.shell * smooth(0.0, 0.14, noise(q * 2.1, self.seed ^ 0x99));
        }
        if let Some(r) = &self.rills {
            let reach = 1.0 - smooth(0.6 * r.reach, r.reach, r.plane.at(q).abs());
            if reach > 0.0 {
                let s = q.dot(r.along);
                let u = q.dot(r.across) + r.wobble * noise(Vec3::new(s * 4.0, 0.3, 1.7), self.seed ^ 0x33);
                let cut = r
                    .lines
                    .iter()
                    .map(|&[at, half, from, to]| {
                        let fade = smooth(from, from + 0.12, s) * (1.0 - smooth(to - 0.12, to, s));
                        // Muldenprofil: ein V bräche im Gitter zu Zähnen auf.
                        fade * (1.0 - ((u - at) / half).powi(2)).max(0.0)
                    })
                    .fold(0.0, f32::max);
                d += r.depth * reach * cut;
            }
        }
        d
    }

    pub fn gradient(&self, p: Vec3, eps: f32) -> Vec3 {
        // Vier Tetraederecken statt sechs Achsproben.
        [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::ONE]
            .into_iter()
            .map(|e| e * self.distance(p + e * eps))
            .sum::<Vec3>()
            .normalize_or(Vec3::Y)
    }

    /// Flächenart und Grundton am nächsten Punkt der Oberfläche.
    pub fn sample(&self, p: Vec3) -> Sample {
        let q = self.unwarp(p);
        let wear = self.wear(q);
        let (mut d, i) = self.cells_at(q, wear);
        let cell = &self.cells[i];
        let (mut face, share) = cell.face(q, wear);
        // Runde Kante: dort ist nichts mehr Bruchfläche.
        if share < 0.75 && self.rounding > 0.12 && face != Surface::Wood {
            face = Surface::Weathered;
        }
        if let Some(e) = &self.envelope {
            let o = e.distance(q, wear);
            if o > d {
                (d, face) = (o, e.face(q, wear).0);
            }
        }
        for (c, r) in &self.scoops {
            let o = r - q.distance(*c);
            if o > d {
                (d, face) = (o, if self.rounding < 0.45 { Surface::Fresh } else { Surface::Weathered });
            }
        }
        if self.ground.is_some_and(|g| g.at(p) > d - 1e-3) {
            face = Surface::Underside;
        }
        Sample { face, tone: cell.tone }
    }

    /// Schichtfugen: hier braucht das Gitter eine eigene Reihe.
    pub fn joints(&self) -> Vec<f32> {
        let mut y: Vec<f32> = self.cells.iter().flat_map(|c| [c.lo, c.hi]).filter(|y| y.is_finite()).collect();
        y.sort_by(f32::total_cmp);
        y.dedup_by(|a, b| (*a - *b).abs() < 0.012);
        y
    }

    /// Umschließender Quader in ungewellten Koordinaten.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let corners: Vec<Vec3> = self.cells.iter().flat_map(Cell::corners).collect();
        assert!(!corners.is_empty(), "leerer Körper");
        let lo = corners.iter().copied().fold(Vec3::splat(f32::MAX), Vec3::min);
        let hi = corners.iter().copied().fold(Vec3::splat(f32::MIN), Vec3::max);
        (lo, hi)
    }
}
