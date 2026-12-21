//! Der Gesteinskörper als implizites Feld (negativ = innen).
//!
//! Ein Körper ist die Vereinigung von KLUFTZELLEN: eine Bank im Kalk, eine Lage
//! im Schiefer, ein Wollsack im Granit ist je eine Zelle, begrenzt von
//! Halbräumen. Jede Zelle rundet ihre Kanten für sich;
//! wo zwei gerundete Zellen aneinanderstoßen, bleibt von selbst eine Fuge.
//! Eine gemeinsame Hülle rundet den Körper als Ganzes (Transport).

use crate::Surface;
use crate::rng::{chance, noise, scallop, smooth};
use glam::Vec3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    pub n: Vec3,
    pub h: f32,
    pub face: Surface,
    pub tread: Option<Tread>,
}

/// Gestufter Bruch: die Fläche springt entlang zweier Klüfte in Feldern
/// zurück. Nimmt nur Material weg.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tread {
    /// Richtungen der Stufen in der Fläche, Länge = Felder je Einheit.
    pub u: Vec3,
    pub v: Vec3,
    pub depth: f32,
    pub seed: u32,
}

impl Tread {
    fn at(&self, p: Vec3) -> f32 {
        // Stufenflanken nehmen das letzte Viertel eines Felds ein.
        let split = |x: f32| (x.floor(), smooth(0.76, 1.0, x - x.floor()));
        let ((i, fu), (j, fv)) = (split(p.dot(self.u) + 0.37), split(p.dot(self.v) + 0.61));
        let drop = |i: f32, j: f32| {
            let h = chance(i as i32, j as i32, self.seed);
            // Meist bleibt die Fläche stehen, selten bricht sie tief aus.
            if h < 0.40 { 0.0 } else { (h - 0.25) / 0.75 }
        };
        let row = |j: f32| drop(i, j) + (drop(i + 1.0, j) - drop(i, j)) * fu;
        self.depth * (row(j) + (row(j + 1.0) - row(j)) * fv)
    }
}

impl Plane {
    pub fn new(n: Vec3, h: f32, face: Surface) -> Self {
        Plane { n: n.normalize(), h, face, tread: None }
    }

    /// Stufen auf der Fläche; sie laufen längs der anderen Kluft `along`.
    pub fn stepped(mut self, along: Vec3, fields: [f32; 2], depth: f32, seed: u32) -> Self {
        let u = (along - self.n * along.dot(self.n)).normalize_or(self.n.any_orthonormal_vector());
        self.tread = Some(Tread { u: u * fields[0], v: self.n.cross(u) * fields[1], depth, seed });
        self
    }

    /// Abstand zur Ebene ohne Stufen.
    pub fn at(&self, p: Vec3) -> f32 {
        self.n.dot(p) - self.h
    }

    fn worn(&self, p: Vec3) -> f32 {
        let d = self.at(p);
        match &self.tread {
            Some(t) if d.abs() < 0.2 => d + t.at(p),
            _ => d,
        }
    }
}

/// Konvexe Zelle, dazu Ausbrüche.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub planes: Vec<Plane>,
    /// Treppen: der Keil, der über BEIDEN Ebenen liegt, ist herausgebrochen.
    pub steps: Vec<[Plane; 2]>,
    /// Halbachsen eines Ellipsoids, das die Zelle zusätzlich begrenzt (Geröll).
    pub egg: Option<(Vec3, Surface)>,
    /// Rundung der Kanten (Längeneinheiten).
    pub rho: f32,
    /// Schichtfugen unter und über der Zelle; sie bekommen Gitterreihen.
    pub lo: f32,
    pub hi: f32,
    /// Umschließender Quader des Polyeders, setzt [`Body::new`].
    room: (Vec3, Vec3),
    pub tone: Vec3,
}

impl Cell {
    pub fn new(planes: Vec<Plane>, rho: f32) -> Self {
        Cell {
            planes,
            steps: vec![],
            egg: None,
            rho,
            lo: f32::NEG_INFINITY,
            hi: f32::INFINITY,
            room: (Vec3::MIN, Vec3::MAX),
            tone: Vec3::ONE,
        }
    }

    fn values(&self, p: Vec3) -> impl Iterator<Item = (f32, Surface)> + '_ {
        let steps = self.steps.iter().map(move |[a, b]| {
            let (u, v) = (a.worn(p), b.worn(p));
            if u < v { (u, a.face) } else { (v, b.face) }
        });
        // Ellipsoid, näherungsweise in Längeneinheiten.
        let egg = self.egg.map(|(r, face)| {
            let (k, g) = ((p / r).length(), (p / (r * r)).length());
            (if g > 1e-6 { k * (k - 1.0) / g } else { -r.min_element() }, face)
        });
        self.planes.iter().map(move |q| (q.worn(p), q.face)).chain(steps).chain(egg)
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

/// Brandungs-Hohlkehle: waagerechte Kerbe ringsum, darunter runder Fuß.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Notch {
    pub y: f32,
    pub half: f32,
    pub depth: f32,
    /// Zuschlag auf die Kantenrundung unter der Kerbe (Vielfaches).
    pub foot: f32,
}

/// Seitlicher Verlauf der Bänke über Z (Streichen): Auskeilen und Versatz.
#[derive(Clone, Debug)]
pub(crate) struct Strike {
    /// Dicke am Ende bei +Z, bezogen auf 1 bei −Z.
    pub thin: f32,
    /// Klüfte quer zum Streichen: Lage und Sprunghöhe dahinter.
    pub faults: Vec<[f32; 2]>,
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
    /// Lösungsnäpfe auf den oberen Flächen: Tiefe, Frequenz, ab dieser Höhe.
    pub pits: [f32; 3],
    pub rills: Option<Rills>,
    pub notch: Option<Notch>,
    pub strike: Option<Strike>,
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
    pub fn new(mut cells: Vec<Cell>, rounding: f32, seed: u32) -> Self {
        for c in &mut cells {
            c.room = c.corners().into_iter().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
        }
        cells.retain(|c| c.room.0.x <= c.room.1.x);
        assert!(!cells.is_empty(), "leerer Körper");
        Body {
            cells,
            envelope: None,
            scoops: vec![],
            ground: None,
            relief: [(0.0, 1.0); 2],
            facets: (0.0, 1.0),
            shell: 0.0,
            pits: [0.0, 1.0, 0.0],
            rills: None,
            notch: None,
            strike: None,
            wave: (0.0, 1.0),
            bend: 0.0,
            rounding,
            seed,
        }
    }

    fn lift(&self, x: f32, z: f32) -> f32 {
        let (a, f) = self.wave;
        let wave = if a > 0.0 { a * noise(Vec3::new(x * f, 7.7, z * f * 0.6), self.seed ^ 0x51) } else { 0.0 };
        let throw: f32 =
            self.strike.iter().flat_map(|s| &s.faults).map(|f| f[1] * smooth(-0.012, 0.012, z - f[0])).sum();
        wave + throw + self.bend * (4.0 * x * x - 0.5)
    }

    /// Dicke der Bänke an dieser Stelle des Streichens.
    fn swell(&self, z: f32) -> f32 {
        self.strike.as_ref().map_or(1.0, |s| 1.0 + (s.thin - 1.0) * smooth(-0.5, 0.6, z))
    }

    /// Ort → ungewellte Schichtkoordinaten.
    fn unwarp(&self, p: Vec3) -> Vec3 {
        Vec3::new(p.x, (p.y - self.lift(p.x, p.z)) / self.swell(p.z), p.z)
    }

    /// Umkehrung von [`Self::unwarp`]: damit liegen die Gitterreihen des
    /// Mesh-Schritts genau auf den gewellten Schichtfugen.
    pub fn warp(&self, q: Vec3) -> Vec3 {
        Vec3::new(q.x, q.y * self.swell(q.z) + self.lift(q.x, q.z), q.z)
    }

    /// Kanten verwittern ungleichmäßig.
    fn wear(&self, q: Vec3) -> f32 {
        let foot = self.notch.map_or(0.0, |n| n.foot * (1.0 - smooth(-n.half, 0.6 * n.half, q.y - n.y)));
        1.0 + 0.55 * noise(q * 2.7, self.seed) + foot
    }

    fn cells_at(&self, q: Vec3, wear: f32) -> (f32, usize) {
        let mut best = (f32::INFINITY, 0);
        for (i, c) in self.cells.iter().enumerate() {
            // Außerhalb des Quaders ist die Zelle mindestens so weit weg.
            if (c.room.0 - q).max(q - c.room.1).max_element() < best.0 {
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
        if let Some(n) = self.notch {
            // Seewärts (+X) tiefer als im Schutz des Blocks.
            let sea = 0.12 + 0.88 * smooth(-0.30, 0.42, q.x + 0.15 * noise(q * 2.0, self.seed ^ 0x44));
            let u = (q.y - n.y) / n.half;
            d += n.depth * sea * (1.0 - u * u).max(0.0).powf(0.75);
        }
        // Gestauchte Bänke: Abstände wieder in Raumeinheiten.
        d *= self.swell(q.z);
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
            // Zwei Schalen mit deutlichem Rand, die innere kleiner.
            let peel = noise(q * 1.6, self.seed ^ 0x99);
            d += self.shell * (smooth(-0.05, 0.03, peel) + smooth(0.30, 0.38, peel));
        }
        let [deep, freq, from] = self.pits;
        if deep > 0.0 && q.y > from {
            // Senkrechte Säulen statt Kugeln: oben Näpfe, am Rand Rinnen.
            let f = scallop(Vec3::new(q.x * freq, 0.5, q.z * freq), self.seed ^ 0xaa);
            d += deep * (1.0 - smooth(0.02, 0.13, f)) * smooth(0.0, 0.08, q.y - from);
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
        if share < 0.75 && self.rounding > 0.12 && !matches!(face, Surface::Wood | Surface::Soil) {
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
        if face != Surface::Soil && self.ground.is_some_and(|g| g.at(p) > d - 1e-3) {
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
        self.cells.iter().fold((Vec3::MAX, Vec3::MIN), |a, c| (a.0.min(c.room.0), a.1.max(c.room.1)))
    }
}
