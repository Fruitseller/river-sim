//! Bodenpflanzen und liegendes Holz: kleine Flecken mit winzigem Budget.
//!
//! Gleiche Bausteine wie bei den Bäumen (`Blade`, `Tube`), aber nur zwei
//! Stufen. Die grobe ist eine verbreiterte Auswahl der feinen und wird wie
//! dort auf Silhouette, Farbe und Helligkeit geeicht.

use crate::emit::Emit;
use crate::plan::{Bark, Blade, KITE, Outline, Plan, Shell, Tube, mix};
use crate::rng::Rng;
use crate::shade::ShadeGrid;
use crate::species::srgb;
use crate::{Mesh, Sphere, bounds, calibrate, measure, on_all_cores};
use glam::Vec3;
use std::f32::consts::TAU;

/// LOD-Stufen je Bodenpflanze.
pub const GROUND_LODS: usize = 2;

/// Varianten je Art in [`ground_library`].
pub const GROUND_VARIANTS: usize = 4;

/// Arten der Bodenschicht. Alle Maße stehen im Maßstab der Bäume (1 = reifer
/// Waldbaum) und sind wie die Sträucher rund doppelt überhöht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GroundKind {
    /// Kurzes, dichtes Weidegras.
    GrassShort,
    /// Hohes, überhängendes Gras.
    GrassLong,
    /// Trockenes, strohfarbenes Gras mit Ähren.
    GrassDry,
    /// Seggenhorst: steif, dunkel, nasser Boden.
    Sedge,
    /// Schilf mit Rispen, Ufer und Verlandung.
    Reed,
    /// Farn als Trichter aus gefiederten Wedeln.
    Fern,
    /// Wiesenblumen; die Variante bestimmt die Farbe (weiß, gelb, violett, rosa).
    Flowers,
    /// Hochstauden mit Blütenständen (Mädesüß, Weidenröschen).
    TallHerb,
    /// Heide: Polster mit rosa Spitzen.
    Heath,
    /// Alpenrose: dunkles Laub, rote Blüten, Waldgrenze.
    Alpenrose,
    /// Jungwuchs-Teppich: Varianten 0 und 1 Nadel-, 2 und 3 Laubholz.
    Saplings,
    /// Liegender Stamm im Wald, bemoost.
    Log,
    /// Treibholz: gebleicht, mit Wurzelteller.
    Driftwood,
    /// Baumstumpf.
    Stump,
}

impl GroundKind {
    pub const ALL: [GroundKind; 14] = [
        GroundKind::GrassShort,
        GroundKind::GrassLong,
        GroundKind::GrassDry,
        GroundKind::Sedge,
        GroundKind::Reed,
        GroundKind::Fern,
        GroundKind::Flowers,
        GroundKind::TallHerb,
        GroundKind::Heath,
        GroundKind::Alpenrose,
        GroundKind::Saplings,
        GroundKind::Log,
        GroundKind::Driftwood,
        GroundKind::Stump,
    ];

    /// Ungefähre Höhe über dem Boden, Baumhöhe = 1.
    pub fn height(self) -> f32 {
        match self {
            GroundKind::GrassShort => 0.020,
            GroundKind::GrassLong => 0.045,
            GroundKind::GrassDry => 0.045,
            GroundKind::Sedge => 0.050,
            GroundKind::Reed => 0.110,
            GroundKind::Fern => 0.045,
            GroundKind::Flowers => 0.032,
            GroundKind::TallHerb => 0.070,
            GroundKind::Heath => 0.030,
            GroundKind::Alpenrose => 0.045,
            GroundKind::Saplings => 0.075,
            GroundKind::Log => 0.035,
            GroundKind::Driftwood => 0.050,
            GroundKind::Stump => 0.040,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroundPlant<M = Mesh> {
    pub kind: GroundKind,
    pub variant: usize,
    pub seed: u64,
    /// [`GROUND_LODS`] Stufen, fein nach grob.
    pub lods: Vec<M>,
    /// Umschließt beide Stufen in Ruhelage.
    pub bounds: Sphere,
    /// Mittlere sichtbare Albedo.
    pub albedo: [f32; 3],
}

/// Erzeugt eine Bodenpflanze; gleiche Eingabe ergibt bytegleiche Ausgabe.
pub fn generate_ground(kind: GroundKind, variant: usize, seed: u64) -> GroundPlant {
    let mut bed = Bed::new(kind, Rng::new(seed, &[1 << 40, kind as u64, variant as u64]));
    bed.grow(kind, variant);
    let wood = bed.near.is_empty();
    let plan = Plan {
        height: bed.height,
        tubes: bed.tubes,
        blades: [bed.near, bed.far, vec![]],
        shell: if wood { Shell::Bare } else { Shell::Hull },
        opacity: 1.6,
    };
    let grid = ShadeGrid::new(&plan.blades[0], plan.opacity);
    // Bodenpflanzen lesen sich als Fläche: Normalen stark nach oben gebogen.
    let emit = Emit { plan: &plan, grid: &grid, normal_bend: 0.7 };
    let near = emit.lod(0, 1.0);
    let frame = bounds(&[&near]);
    let look = measure::look(&near, frame.center.into(), frame.radius);
    let far = calibrate(|scale| emit.lod(1, scale), &look, &frame);
    let bounds = bounds(&[&near, &far]);
    GroundPlant { kind, variant, seed, lods: vec![near, far], bounds, albedo: look.albedo.into() }
}

/// Fester Satz: [`GroundKind::ALL`] × [`GROUND_VARIANTS`], in dieser
/// Reihenfolge ([`ground_index`]).
pub fn ground_library(seed: u64) -> Vec<GroundPlant> {
    let jobs: Vec<(GroundKind, usize)> =
        GroundKind::ALL.into_iter().flat_map(|kind| (0..GROUND_VARIANTS).map(move |v| (kind, v))).collect();
    on_all_cores(&jobs, |&(kind, variant)| generate_ground(kind, variant, seed))
}

/// Platz in [`ground_library`].
pub fn ground_index(kind: GroundKind, variant: usize) -> usize {
    kind as usize * GROUND_VARIANTS + variant
}

/// Halm: schmale Linse, die sich in der Mitte biegt.
const HALM: Outline = Outline::Leaf(&[(0.36, 1.0)], &[(0.52, 0.9)]);
/// Blütenstern bzw. ganzrandiges Blatt aus vier Dreiecken.
const PETALS: Outline = Outline::Leaf(&[(0.28, 1.0), (0.80, 0.85)], &[(0.28, 1.0), (0.80, 0.85)]);

struct Bed {
    rng: Rng,
    height: f32,
    tubes: Vec<Tube>,
    near: Vec<Blade>,
    far: Vec<Blade>,
}

impl Bed {
    fn new(kind: GroundKind, mut rng: Rng) -> Self {
        let height = kind.height() * rng.range(0.85, 1.15);
        Bed { rng, height, tubes: vec![], near: vec![], far: vec![] }
    }

    /// Punkt `i` von `n`, gleichmäßig auf einer Scheibe mit Radius `r`.
    fn spot(&mut self, i: usize, n: usize, r: f32) -> Vec3 {
        let a = i as f32 * 2.399_963 + self.rng.sym(0.5);
        Vec3::new(a.cos(), 0.0, a.sin()) * (r * ((i as f32 + self.rng.unit()) / n as f32).sqrt())
    }

    /// Blatt, das aus `base` in Richtung `dir` wächst.
    fn blade(&mut self, outline: Outline, base: Vec3, dir: Vec3, len: f32, width: f32, color: Vec3) -> Blade {
        let dir = dir.normalize_or(Vec3::Y);
        let n = (Vec3::Y * 0.7 + self.rng.dir() * 0.7).normalize_or(Vec3::X);
        let up = (n - dir * n.dot(dir)).normalize_or(dir.any_orthonormal_vector());
        let h = (base.y / self.height).clamp(0.0, 1.0);
        Blade {
            outline,
            base,
            dir,
            up,
            len,
            width,
            droop: 0.0,
            bend: (Vec3::Y + base.with_y(0.0) / self.height * 0.3).normalize_or(Vec3::Y),
            color,
            wind: h * h * 0.8,
            flex: 0.8 * (len * dir.y.max(0.0) / self.height).min(1.0),
            phase: self.rng.unit(),
            shade: mix(0.55, 1.0, h.max(dir.y * 0.8)),
            root_shade: mix(0.35, 0.85, h),
            leaf: 1.0,
        }
    }

    /// Grobe Stufe: jedes `k`-te Blatt, dafür entsprechend breiter.
    fn thin(&mut self, from: usize, k: usize) {
        let grow = (k as f32).powf(0.75);
        let part: Vec<Blade> = self.near[from..]
            .iter()
            .step_by(k)
            .map(|b| Blade { width: (b.width * grow).min(b.len * 0.6), ..*b })
            .collect();
        self.far.extend(part);
    }

    /// Horst aus `n` Halmen; `spread` ist die Neigung nach außen.
    #[allow(clippy::too_many_arguments)]
    fn tussock(&mut self, n: usize, radius: f32, spread: f32, droop: f32, width: f32, colors: [Vec3; 2], keep: usize) {
        let from = self.near.len();
        for i in 0..n {
            let at = self.spot(i, n, radius);
            let edge = at.length() / radius;
            let r = &mut self.rng;
            let dir = Vec3::Y + at / radius * (spread * (0.4 + edge)) + r.dir().with_y(0.0) * 0.28;
            let len = self.height * r.range(0.65, 1.1) * (1.0 + 0.4 * droop) * mix(1.0, 0.8, edge);
            let color = colors[0].lerp(colors[1], r.unit());
            let w = width * r.range(0.8, 1.25);
            let mut b = self.blade(HALM, at, dir, len, w, color);
            b.droop = droop * self.rng.range(0.6, 1.4);
            self.near.push(b);
        }
        self.thin(from, keep);
    }

    fn wood(&mut self, points: Vec<Vec3>, radii: Vec<f32>, order: u8, color: [Vec3; 2], bark: Bark) {
        let wind = vec![0.0; points.len()];
        self.tubes.push(Tube { points, radii, wind, order, phase: 0.0, color, bark });
    }

    fn grow(&mut self, kind: GroundKind, variant: usize) {
        let h = self.height;
        let green = [srgb(58, 82, 30), srgb(118, 138, 58)];
        match kind {
            GroundKind::GrassShort => self.tussock(40, 0.042, 0.45, 0.16, 0.0036, green, 4),
            GroundKind::GrassLong => {
                self.tussock(42, 0.034, 0.55, 0.42, 0.0046, [srgb(66, 90, 34), srgb(134, 146, 70)], 4)
            }
            GroundKind::GrassDry => {
                let straw = [srgb(134, 116, 62), srgb(192, 172, 108)];
                self.tussock(30, 0.034, 0.50, 0.30, 0.0044, straw, 4);
                let from = self.near.len();
                for i in 0..8 {
                    let at = self.spot(i, 8, 0.026);
                    let stem = Vec3::Y * h * self.rng.range(0.85, 1.1) + at * 0.6;
                    let dir = Vec3::Y + at * 14.0;
                    let ear = self.blade(KITE, at + stem, dir, h * 0.32, h * 0.10, straw[1]);
                    self.near.push(ear);
                }
                self.thin(from, 2);
            }
            GroundKind::Sedge => {
                self.tussock(38, 0.026, 0.75, 0.30, 0.0050, [srgb(44, 66, 30), srgb(92, 112, 48)], 4);
                let from = self.near.len();
                for i in 0..6 {
                    let at = self.spot(i, 6, 0.020);
                    let ear =
                        self.blade(KITE, at * 1.6 + Vec3::Y * h * 0.86, Vec3::Y, h * 0.2, h * 0.07, srgb(92, 66, 40));
                    self.near.push(ear);
                }
                self.thin(from, 3);
            }
            GroundKind::Reed => self.reed(),
            GroundKind::Fern => self.fern(),
            GroundKind::Flowers => {
                self.tussock(16, 0.040, 0.45, 0.20, 0.0050, green, 4);
                let petal =
                    [srgb(236, 234, 222), srgb(238, 200, 60), srgb(132, 98, 190), srgb(222, 128, 164)][variant % 4];
                let from = self.near.len();
                for i in 0..11 {
                    let at = self.spot(i, 11, 0.042);
                    let top = at + Vec3::Y * h * self.rng.range(0.65, 1.05);
                    let stem = self.blade(Outline::Needle, at, top - at, (top - at).length(), 0.0022, green[1]);
                    self.near.push(stem);
                    self.head(top, 0.0105, petal);
                }
                // Grob: nur jede zweite Blüte, ohne Stängel.
                let heads: Vec<Blade> = self.near[from..].iter().copied().filter(|b| b.outline == PETALS).collect();
                self.far.extend(heads.iter().step_by(2).map(|b| Blade { outline: KITE, width: b.width * 1.7, ..*b }));
            }
            GroundKind::TallHerb => self.tall_herb(variant),
            GroundKind::Heath => {
                self.cushion(52, 0.045, [srgb(50, 58, 32), srgb(92, 92, 50)], (0.016, 0.0080));
                self.tips(0.45, srgb(172, 96, 136), 0.0075);
            }
            GroundKind::Alpenrose => {
                self.cushion(40, 0.050, [srgb(34, 56, 28), srgb(78, 100, 46)], (0.020, 0.0125));
                self.tips(0.30, srgb(198, 62, 88), 0.0115);
            }
            GroundKind::Saplings => self.saplings(variant < 2),
            GroundKind::Log => self.log(),
            GroundKind::Driftwood => self.driftwood(),
            GroundKind::Stump => self.stump(),
        }
    }

    /// Blüte: ein Blütenblatt-Stern, nach oben offen.
    fn head(&mut self, at: Vec3, size: f32, color: Vec3) {
        let tilt = (Vec3::Y + self.rng.dir() * 0.5).normalize_or(Vec3::Y);
        let dir = tilt.any_orthonormal_vector();
        let size = size * self.rng.range(0.8, 1.2);
        let color = color * self.tint();
        let mut b = self.blade(PETALS, at - dir * (size * 0.5), dir, size, size, color);
        b.up = tilt;
        b.shade = 1.0;
        b.root_shade = 0.9;
        b.wind = 0.8;
        b.flex = 0.0;
        self.near.push(b);
    }

    fn tint(&mut self) -> f32 {
        self.rng.range(0.85, 1.0)
    }

    fn reed(&mut self) {
        let h = self.height;
        let (n, stalk) = (13, [srgb(110, 124, 62), srgb(152, 152, 88)]);
        for i in 0..n {
            let at = self.spot(i, n, 0.036);
            let lean = Vec3::Y + self.rng.dir().with_y(0.0) * 0.12 + at * 2.0;
            let len = h * self.rng.range(0.72, 1.0);
            let dir = lean.normalize();
            let color = stalk[0].lerp(stalk[1], self.rng.unit());
            let stem = self.blade(Outline::Needle, at, dir, len, 0.0040, color);
            self.near.push(stem);
            for k in 0..3 {
                let a = self.rng.unit() * TAU;
                let side = Vec3::new(a.cos(), 0.0, a.sin());
                let base = at + dir * (len * (0.25 + 0.2 * k as f32));
                let long = h * self.rng.range(0.28, 0.42);
                let mut leaf = self.blade(HALM, base, side * 0.55 + Vec3::Y, long, 0.0062, color);
                leaf.droop = 0.35;
                self.near.push(leaf);
                if i % 3 == 0 && k < 2 {
                    self.far.push(Blade { outline: KITE, width: leaf.width * 3.0, len: leaf.len * 1.2, ..leaf });
                }
            }
            if i % 3 == 0 {
                self.far.push(Blade { outline: KITE, width: 0.0085, ..stem });
            }
            if i % 3 != 1 {
                let mut plume =
                    self.blade(KITE, at + dir * (len * 0.93), dir + at * 5.0, h * 0.22, h * 0.055, srgb(120, 88, 66));
                plume.droop = 0.2;
                plume.shade = 1.0;
                self.near.push(plume);
                if i % 3 == 0 {
                    self.far.push(Blade { width: plume.width * 1.7, ..plume });
                }
            }
        }
    }

    fn fern(&mut self) {
        let h = self.height;
        let fronds = 8;
        let turn = self.rng.unit() * TAU;
        for i in 0..fronds {
            let a = turn + (i as f32 + self.rng.sym(0.3)) * TAU / fronds as f32;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let side = Vec3::new(-out.z, 0.0, out.x);
            let len = h * self.rng.range(1.0, 1.4);
            let fresh = self.rng.unit();
            let color = srgb(52, 84, 28).lerp(srgb(112, 142, 54), fresh);
            // Wedel als Bogen: steil hinaus, dann überhängend.
            let arc = |t: f32| out * (len * (0.10 * t + 0.72 * t * t)) + Vec3::Y * (len * (1.25 * t - 0.72 * t * t));
            const PAIRS: usize = 5;
            for k in 0..PAIRS {
                let t = 0.22 + 0.70 * k as f32 / (PAIRS - 1) as f32;
                let ahead = (arc(t + 0.05) - arc(t - 0.05)).normalize();
                let long = len * 0.36 * (1.12 - t).powf(0.8) * (t * 5.0).min(1.0);
                for sgn in [-1.0, 1.0] {
                    let mut b = self.blade(Outline::Needle, arc(t), side * sgn + ahead * 0.55, long, len * 0.13, color);
                    b.up = ahead.cross(side * -1.0).normalize_or(Vec3::Y);
                    b.droop = 0.15;
                    b.flex = 0.1;
                    b.shade = mix(0.6, 1.0, t);
                    self.near.push(b);
                }
            }
            let mut tip = self.blade(HALM, arc(0.9), arc(1.0) - arc(0.9), len * 0.2, len * 0.07, color);
            tip.shade = 1.0;
            self.near.push(tip);
            let mut far = self.blade(KITE, arc(0.12), arc(0.85) - arc(0.12), len * 0.95, len * 0.42, color);
            far.up = (Vec3::Y - out * 0.3).normalize();
            far.droop = 0.12;
            self.far.push(far);
        }
    }

    fn tall_herb(&mut self, variant: usize) {
        let h = self.height;
        let leaf = [srgb(50, 78, 30), srgb(102, 128, 52)];
        let bloom = [srgb(228, 222, 196), srgb(178, 72, 140), srgb(214, 190, 74), srgb(126, 104, 180)][variant % 4];
        for i in 0..6 {
            let at = self.spot(i, 6, 0.030);
            let top = at * 1.5 + Vec3::Y * h * self.rng.range(0.7, 1.0);
            let dir = top - at;
            let stem = self.blade(Outline::Needle, at, dir, dir.length(), 0.0034, leaf[0]);
            self.near.push(stem);
            for k in 0..5 {
                let a = k as f32 * 2.399_963 + i as f32;
                let t = 0.12 + 0.13 * k as f32;
                let side = Vec3::new(a.cos(), 0.35, a.sin());
                let color = leaf[0].lerp(leaf[1], self.rng.unit());
                let mut b = self.blade(KITE, at + dir * t, side, h * mix(0.36, 0.2, t), h * 0.13, color);
                b.droop = 0.25;
                self.near.push(b);
                if k % 2 == 0 && i % 2 == 0 {
                    self.far.push(Blade { width: b.width * 1.9, len: b.len * 1.3, ..b });
                }
            }
            // Blütenstand: gegenständige Flocken, nach oben kleiner.
            for k in 0..3 {
                let size = h * mix(0.19, 0.09, k as f32 / 2.0);
                self.head(top + dir * (0.075 * k as f32 - 0.06), size, bloom);
            }
            let mut spike = self.near[self.near.len() - 3];
            (spike.outline, spike.dir) = (KITE, dir.normalize());
            spike.up = spike.dir.any_orthonormal_vector();
            spike.base = top - dir * 0.12;
            (spike.len, spike.width) = (h * 0.30, h * 0.17);
            self.far.push(spike);
        }
    }

    /// Zwergstrauch: Halbkugel aus Zweigspitzen.
    fn cushion(&mut self, n: usize, radius: f32, colors: [Vec3; 2], (len, width): (f32, f32)) {
        for i in 0..n {
            let at = self.spot(i, n, radius);
            let edge = at.length() / radius;
            let dome = self.height * (1.0 - edge * edge).max(0.0).sqrt() * self.rng.range(0.6, 1.0);
            let dir = Vec3::Y + at / radius * 1.1 + self.rng.dir() * 0.55;
            let color = colors[0].lerp(colors[1], self.rng.unit());
            let base = at * 0.9 + Vec3::Y * (dome - len * 0.4).max(0.0);
            let len = len * self.rng.range(0.8, 1.25);
            let b = self.blade(KITE, base, dir, len, width, color);
            self.near.push(b);
        }
        // Grob: statt einer Auswahl der Spitzen (zu löchrig) wenige große
        // Blätter, die flach auf der Kuppel liegen.
        for i in 0..8 {
            let at = self.spot(i, 8, radius * 0.8);
            let edge = at.length() / radius;
            let dome = self.height * (1.0 - edge * edge).max(0.0).sqrt() * 0.8;
            let out = (at / radius + Vec3::Y * 0.5).normalize_or(Vec3::Y);
            let dir = (at.with_y(0.0) + self.rng.dir() * 0.01).cross(Vec3::Y).normalize_or(Vec3::X);
            let size = radius * 0.75;
            let color = colors[0].lerp(colors[1], 0.5);
            let mut b = self.blade(KITE, at + Vec3::Y * dome - dir * (size * 0.5), dir, size, size * 0.8, color);
            b.up = out;
            b.shade = 0.8;
            self.far.push(b);
        }
    }

    /// Blüten auf einem Anteil der Polsterspitzen.
    fn tips(&mut self, share: f32, color: Vec3, size: f32) {
        let mut heads = 0;
        for i in 0..self.near.len() {
            let b = self.near[i];
            let tip = b.base + b.dir * b.len;
            if tip.y > 0.5 * self.height && self.rng.unit() < share {
                let tint = self.tint();
                let mut head = self.blade(KITE, tip - b.dir * (size * 0.5), b.dir, size, size * 0.9, color * tint);
                head.shade = 1.0;
                head.root_shade = 0.8;
                self.near.push(head);
                if heads % 3 == 0 {
                    self.far.push(Blade { len: size * 1.3, width: size * 1.3, ..head });
                }
                heads += 1;
            }
        }
    }

    fn saplings(&mut self, needles: bool) {
        for i in 0..6 {
            let at = self.spot(i, 6, 0.060);
            let h = self.height * self.rng.range(0.55, 1.0);
            let (dark, light) =
                if needles { (srgb(38, 62, 30), srgb(88, 112, 52)) } else { (srgb(70, 96, 34), srgb(134, 152, 62)) };
            let stem = self.blade(Outline::Needle, at, Vec3::Y, h, 0.0045, srgb(96, 78, 58));
            self.near.push(stem);
            let turn = self.rng.unit() * TAU;
            let count = if needles { 10 } else { 9 };
            for k in 0..count {
                let t = (k as f32 + 0.5) / count as f32;
                let a = turn + k as f32 * 2.399_963;
                let out = Vec3::new(a.cos(), 0.0, a.sin());
                let color = dark.lerp(light, 0.6 * t + 0.4 * self.rng.unit());
                let b = if needles {
                    // Kegel: Äste nach oben kürzer und steiler.
                    let dir = out + Vec3::Y * mix(-0.15, 1.6, t * t);
                    self.blade(
                        KITE,
                        at + Vec3::Y * (h * mix(0.12, 0.80, t)),
                        dir,
                        h * mix(0.42, 0.26, t),
                        h * 0.17,
                        color,
                    )
                } else {
                    let dir = out + Vec3::Y * mix(0.1, 1.0, t) + self.rng.dir() * 0.3;
                    let len = h * self.rng.range(0.26, 0.36);
                    self.blade(PETALS, at + Vec3::Y * (h * mix(0.30, 0.88, t)), dir, len, len * 0.62, color)
                };
                let mut b = b;
                b.droop = 0.12;
                b.flex = 0.1;
                self.near.push(b);
            }
            // Grob: zwei gekreuzte Drachenvierecke je Bäumchen.
            for k in 0..2 {
                let a = turn + k as f32 * TAU / 4.0;
                let color = dark.lerp(light, 0.45);
                let mut b = self.blade(KITE, at, Vec3::Y, h * 1.05, h * if needles { 0.55 } else { 0.62 }, color);
                b.up = Vec3::new(a.cos(), 0.0, a.sin());
                self.far.push(b);
            }
        }
    }

    fn log(&mut self) {
        let r = &mut self.rng;
        let len = r.range(0.24, 0.42);
        let thick = self.height * 0.50;
        let bend = r.sym(0.03);
        let sink = r.range(0.45, 0.85);
        let at = |t: f32| Vec3::new((t - 0.5) * len, thick * (sink - 0.25 * t), bend * (t - 0.5).powi(2) * 4.0);
        let bark = [srgb(96, 80, 64), srgb(116, 102, 86)];
        let points: Vec<Vec3> = (0..6).map(|i| at(i as f32 / 5.0)).collect();
        let radii = (0..6).map(|i| thick * mix(1.0, 0.72, i as f32 / 5.0) * r.range(0.93, 1.07)).collect();
        let stubs: Vec<(f32, f32, f32)> =
            (0..3).map(|i| (0.25 + 0.27 * i as f32, r.range(0.2, 2.9), r.range(0.006, 0.020))).collect();
        self.wood(points, radii, 3, bark, Bark { streaks: 0.5, moss: 0.75, ..Bark::default() });
        for (t, a, l) in stubs {
            let from = at(t);
            let dir = Vec3::new(0.5, a.sin(), a.cos()).normalize();
            let r0 = thick * 0.26;
            self.wood(vec![from, from + dir * (l + thick)], vec![r0, r0 * 0.4], 1, [bark[1]; 2], Bark::default());
        }
    }

    fn driftwood(&mut self) {
        let r = &mut self.rng;
        let len = r.range(0.20, 0.34);
        let thick = self.height * 0.27;
        let bow = r.range(0.010, 0.032) * if r.unit() < 0.5 { -1.0 } else { 1.0 };
        let at = |t: f32| Vec3::new((t - 0.5) * len, thick * (0.9 + 1.2 * (1.0 - t).powi(3)), bow * (t * 3.0).sin());
        let gray = [srgb(158, 148, 132), srgb(188, 180, 164)];
        let points: Vec<Vec3> = (0..7).map(|i| at(i as f32 / 6.0)).collect();
        let radii = (0..7).map(|i| thick * mix(1.0, 0.30, i as f32 / 6.0) * r.range(0.9, 1.1)).collect();
        // Wurzelteller: Strahlen um das dicke Ende, die unteren stützen es.
        let spin = r.unit() * TAU;
        let roots: Vec<(f32, f32, Vec3)> =
            (0..7).map(|i| (spin + i as f32 * TAU / 7.0 + r.sym(0.25), r.range(0.55, 1.0), r.dir())).collect();
        let fork = (r.range(0.45, 0.7), r.range(0.4, 1.0));
        self.wood(points, radii, 3, gray, Bark { streaks: 0.45, ..Bark::default() });
        let foot = at(0.03);
        for (i, (a, long, wild)) in roots.into_iter().enumerate() {
            let dir = Vec3::new(-0.45, a.sin(), a.cos()) + wild * 0.25;
            let mid = foot + dir * (self.height * 0.42 * long);
            let tip = mid + (dir + wild * 0.6) * (self.height * 0.34 * long);
            let r0 = thick * 0.42;
            // Nur drei Wurzeln (Ordnung 1) erreichen die grobe Stufe.
            let order = if i % 3 == 0 { 1 } else { 2 };
            self.wood(
                vec![foot, mid.max(Vec3::new(-9.0, r0 * 0.4, -9.0)), tip.max(Vec3::new(-9.0, 0.0, -9.0))],
                vec![r0, r0 * 0.6, r0 * 0.12],
                order,
                [gray[0] * 0.8, gray[1]],
                Bark::default(),
            );
        }
        let from = at(fork.0);
        let tip = from + Vec3::new(0.7, fork.1, -bow.signum()).normalize() * (len * 0.28);
        self.wood(vec![from, tip], vec![thick * 0.4, thick * 0.08], 1, gray, Bark::default());
    }

    fn stump(&mut self) {
        let h = self.height;
        let thick = h * self.rng.range(0.55, 0.80);
        let lean = self.rng.dir().with_y(0.0) * (0.12 * h);
        // Der Fuß reicht für Hanglagen unter den Boden.
        let points: Vec<Vec3> =
            [-0.6, 0.0, 0.12, 0.30, 0.62, 1.0].iter().map(|&t| lean * t + Vec3::Y * (h * t)).collect();
        let radii = [1.75, 1.60, 1.28, 1.10, 1.02, 0.98].iter().map(|k| thick * k).collect();
        let bark = [srgb(92, 74, 58), srgb(112, 94, 76)];
        self.wood(points, radii, 3, bark, Bark { streaks: 0.55, moss: 0.45, buttress: 0.22, ..Bark::default() });
    }
}
