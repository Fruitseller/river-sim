//! Etagen-Nadelbäume: Stamm, Astquirle, jeder Ast ein Fächer benadelter Zweige.

use crate::plan::{Bark, Blade, FLEX, KITE, Plan, Shell, Tube, along, growth, mix, smooth, wind};
use crate::rng::Rng;
use crate::species::Whorled;
use glam::Vec3;
use std::f32::consts::TAU;

const TRUNK: u64 = 1;
const BRANCH: u64 = 2;

pub(crate) fn plan(s: &Whorled, mature_height: f32, age: f32, seed: u64) -> Plan {
    let mut rng = Rng::new(seed, &[TRUNK]);
    let height = mature_height * growth(age) * rng.range(0.94, 1.06);
    let old = smooth(0.70, 1.0, age);
    let young = 1.0 - smooth(0.0, 0.45, age);
    // Zweige sind absolut fast gleich groß; ein kleiner Baum hat wenige.
    let scale = (height / mature_height).powf(0.75) * mature_height;
    let crown_base = height * mix(s.base[0], s.base[1] + 0.13 * old, 1.0 - young);
    let radius = height * s.radius * mix(1.0, 1.25, young) * rng.range(0.92, 1.08);
    let whorls = mix(5.0, s.whorls, growth(age).min(1.0)) * rng.range(0.93, 1.07);

    // Stamm: leicht krumm, im Alter mit Neigung.
    let lean = Vec3::new(rng.sym(1.0), 0.0, rng.sym(1.0)) * (0.012 + 0.02 * old) * height;
    let sway = (rng.unit() * TAU, 0.006 * height);
    let trunk_radius = height * s.trunk * mix(0.8, 1.25, age);
    let foot = -0.12 * height;
    let mut trunk = Tube {
        points: vec![],
        radii: vec![],
        wind: vec![],
        order: 0,
        phase: 0.0,
        color: [s.bark[0], s.bark[1].lerp(s.leaf[0], 0.7)],
        bark: Bark { spots: 0.0, streaks: s.streaks, roots: 0.8, ..Bark::default() },
    };
    for i in 0..12 {
        let t = i as f32 / 11.0;
        let y = mix(foot, height * 0.985, t);
        let h = (y / height).max(0.0);
        let off = lean * h * h + Vec3::new((sway.0 + h * 5.0).cos(), 0.0, (sway.0 + h * 4.0).sin()) * (sway.1 * h);
        trunk.points.push(off + Vec3::Y * y);
        trunk.radii.push((trunk_radius * (1.0 - h).powf(1.15)).max(0.0012 * scale));
        trunk.wind.push(wind(y, height, 0.0));
    }
    let at_height = |y: f32| along(&trunk.points, (y - foot) / (height * 0.985 - foot));

    let mut tubes = vec![trunk.clone()];
    let mut blades = [vec![], vec![], vec![]];
    let turn = rng.unit() * TAU;
    // k zählt von der Spitze: neue Etagen kommen unten hinzu.
    for k in 0..(whorls as usize + 1) {
        let t = (k as f32 + 0.45) / whorls;
        if t >= 1.0 {
            break;
        }
        let grow_in = smooth(0.0, 0.8 / whorls, 1.0 - t);
        let full = mix(4.0, s.branches, smooth(0.0, 0.4, t));
        // Quirl plus zwei schwächere Zwischenäste.
        let main = full.round() as usize;
        for j in 0..main + 2 {
            let mut r = Rng::new(seed, &[BRANCH, k as u64, j as u64]);
            let between = j >= main;
            if r.unit() < 0.42 * old {
                continue;
            }
            let (tb, amount) = if between {
                (t + 0.5 / whorls, r.range(0.45, 0.7))
            } else {
                (t + r.sym(0.13) / whorls, r.range(0.80, 1.12))
            };
            let tb = tb.clamp(0.0, 1.0);
            let y = mix(height * 0.97, crown_base, tb.powf(1.12));
            // Unterste Etagen sind beschattet und etwas kürzer.
            // Storchennest: die oberste Etage wächst flach in die Breite.
            let nest = s.nest * old * (1.0 - smooth(0.10, 0.22, tb));
            let shape = tb.max(0.02).powf(s.taper).max(0.55 * nest) * (1.0 - 0.22 * smooth(0.80, 1.0, tb));
            let len = radius * shape * amount * mix(0.6, 1.0, grow_in) * (1.0 - old * r.range(0.0, 0.35));
            let len = len.max(mix(0.026, 0.042, smooth(0.0, 0.2, tb)) * scale);
            let az =
                turn + k as f32 * 2.399_963 + j as f32 * TAU / if between { 2.0 } else { main as f32 } + r.sym(0.26);
            let out = Vec3::new(az.cos(), 0.0, az.sin());
            let slope = mix(s.slope[0], s.slope[1], tb.powf(0.7)) * (1.0 - 0.6 * nest) + r.sym(0.09);
            let point = |u: f32| {
                let rise = slope * u - s.sag * tb * u * u + s.tip_up * u * u * u;
                at_height(y) + (out * u + Vec3::Y * rise) * len
            };
            let b = Branch { point: &point, out, len, tb, y, height, radius, scale, phase: r.unit() };
            b.wood(s, trunk_radius, &mut tubes);
            b.foliage(s, between, &mut r, &mut blades);
        }
    }
    // Leittrieb: Nadelkerze mit kurzen, steil aufrechten Seitentrieben, damit
    // der Wipfel auch aus der Ferne als Spitze steht.
    let leader = 1.0 - 0.85 * s.nest * old;
    let shoot = |y: f32, dir: Vec3, up: Vec3, len: f32, width: f32| Blade {
        outline: KITE,
        base: at_height(y),
        dir,
        up,
        len,
        width,
        droop: 0.0,
        bend: (dir + Vec3::Y).normalize(),
        color: s.leaf[0].lerp(s.leaf[1], 0.4),
        wind: wind(height, height, 0.0),
        flex: FLEX,
        phase: 0.0,
        shade: 1.0,
        root_shade: 0.7,
        leaf: 1.0,
    };
    let tall = (height * 0.075 + 0.015 * scale) * leader;
    for (level, list) in blades.iter_mut().enumerate() {
        for i in 0..[2, 2, 1][level] {
            let a = turn + i as f32 * TAU / 4.0;
            list.push(shoot(height * 0.93, Vec3::Y, Vec3::new(a.cos(), 0.0, a.sin()), tall, 0.020 * scale));
        }
        let sprigs = [14, 5, 0][level];
        for i in 0..sprigs {
            let t = (i as f32 + 0.5) / sprigs as f32;
            let a = turn + i as f32 * 2.399_963;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let dir = (out * mix(0.95, 0.45, t) + Vec3::Y).normalize();
            let len = 0.052 * scale * mix(1.0, 0.45, t);
            let up = (Vec3::Y - out).normalize();
            list.push(shoot(height * mix(0.86, 0.93 + 0.05 * leader, t), dir, up, len, len * 0.42));
        }
    }
    Plan { height, tubes, blades, shell: Shell::Tiers, opacity: s.opacity }
}

struct Branch<'a> {
    point: &'a dyn Fn(f32) -> Vec3,
    out: Vec3,
    len: f32,
    tb: f32,
    y: f32,
    height: f32,
    radius: f32,
    scale: f32,
    phase: f32,
}

impl Branch<'_> {
    fn wind(&self, u: f32) -> f32 {
        wind(self.y, self.height, u * self.len / self.radius)
    }

    fn wood(&self, s: &Whorled, trunk_radius: f32, tubes: &mut Vec<Tube>) {
        let r0 = (trunk_radius * 0.26 * (self.len / self.radius).sqrt()).max(0.0015 * self.scale);
        let us = [0.0, 0.5, 0.92];
        tubes.push(Tube {
            points: us.map(self.point).to_vec(),
            radii: vec![r0, r0 * 0.6, r0 * 0.2],
            wind: us.map(|u| self.wind(u)).to_vec(),
            order: 1,
            phase: self.phase,
            color: [(s.bark[0] * 0.6).lerp(s.leaf[0], 0.35), s.leaf[0] * 0.8],
            bark: Bark::default(),
        });
    }

    fn foliage(&self, s: &Whorled, between: bool, r: &mut Rng, blades: &mut [Vec<Blade>; 3]) {
        let side = Vec3::new(-self.out.z, 0.0, self.out.x);
        // Mantelrichtung des Kegels, dazu ein Anteil „oben auf dem Fächer".
        let cone = |u: f32| (self.out * (0.35 + 0.65 * u) + Vec3::Y * mix(0.85, 0.45, u)).normalize();
        let tint = r.range(0.0, 0.55);
        let blade = |u: f32, dir: Vec3, up: Vec3, len: f32, width: f32, droop: f32, light: f32| Blade {
            outline: KITE,
            base: (self.point)(u),
            dir,
            up,
            len,
            width,
            droop,
            bend: cone(u),
            color: s.leaf[0].lerp(s.leaf[1], light.clamp(0.0, 1.0)),
            wind: self.wind(u),
            flex: FLEX,
            phase: self.phase,
            // Unterseite des Fächers: hängende Zweige liegen im Schatten.
            shade: if dir.y < -0.6 { 0.62 } else { 1.0 },
            root_shade: 0.55,
            leaf: 1.0,
        };
        let ahead = |u: f32| ((self.point)((u + 0.05).min(1.0)) - (self.point)(u - 0.05)).normalize();
        // Zweiglänge: am Stamm kurz, bei 30 % am längsten, zur Spitze
        // auslaufend; die kurzen Äste des Wipfels sind trotzdem buschig.
        let twig = |u: f32| {
            let long = self.len * s.frond * (u / 0.30).min(1.0) * (1.12 - u).max(0.1).powf(0.8);
            long.max(0.034 * self.scale * (1.15 - u) * mix(0.45, 1.0, smooth(0.0, 0.25, self.tb)))
        };

        // Im Wipfel wachsen die Zweige auf, erst weiter unten hängen sie.
        let hang = s.hang * smooth(0.10, 0.45, self.tb);
        let pairs = (self.len / (s.spacing * self.scale)).round().clamp(3.0, 8.0) as usize;
        for i in 0..pairs {
            for sgn in [-1.0f32, 1.0] {
                let u = 0.14 + 0.80 * (i as f32 + 0.5 + 0.22 * sgn + r.sym(0.15)) / pairs as f32;
                let f = ahead(u);
                let spread = mix(1.0, 0.45, u) + r.sym(0.15);
                let dir = (f * spread.cos() + side * (sgn * spread.sin())
                    - Vec3::Y * (0.25 * hang * self.tb + 0.25 * smooth(0.05, 0.4, self.tb) - 0.15))
                    .normalize();
                let up = (side * (sgn * 0.45) + Vec3::Y).normalize();
                let len = twig(u) * r.range(0.8, 1.15);
                let light = tint + 0.35 * u + r.range(0.0, 0.25);
                let width = (len * s.needle).max((0.017 * self.scale).min(len * 0.55));
                blades[0].push(blade(u, dir, up, len, width, 0.05 + 0.25 * hang, light));
                // Seitentrieb am langen Zweig: bricht die glatte Kante.
                if len > 0.055 * self.scale {
                    let d2 = (dir + f * 0.9).normalize();
                    let mut b = blade(u, d2, up, len * 0.55, width * 0.75, 0.15, light + 0.1);
                    b.base += dir * (len * 0.55);
                    blades[0].push(b);
                }
            }
            // Hängender Zweig unter dem Ast: gibt der Etage Höhe.
            {
                let u = 0.18 + 0.74 * (i as f32 + r.unit()) / pairs as f32;
                let dir = (self.out * mix(1.3, 0.35, hang / s.hang) + side * r.sym(0.5) - Vec3::Y).normalize();
                let len = (twig(u) * s.hang * r.range(0.6, 1.0)).max(0.030 * self.scale * smooth(0.05, 0.35, self.tb));
                let up = (self.out + side * r.sym(0.8)).normalize();
                blades[0].push(blade(
                    u,
                    dir,
                    up,
                    len,
                    (len * 0.55).max((0.016 * self.scale).min(len * 0.7)),
                    0.0,
                    tint * 0.6,
                ));
            }
        }
        let tip = ahead(0.8);
        let tip_len = self.len * 0.24 + 0.008 * self.scale;
        blades[0].push(blade(0.82, tip, Vec3::Y, tip_len, tip_len * 0.36, 0.05, tint + 0.5));

        // LOD1: derselbe Ast als gezackter Fächer aus vier Seitentrieben,
        // Spitze und einem hängenden Büschel.
        let light = tint + 0.30;
        let forks: &[f32] = if between { &[0.35] } else { &[0.22, 0.52] };
        for &u in forks {
            for sgn in [-1.0f32, 1.0] {
                let spread: f32 = mix(0.95, 0.5, u);
                let f = ahead(u);
                let dir = (f * spread.cos() + side * (sgn * spread.sin()) - Vec3::Y * (0.1 + 0.25 * s.hang * self.tb))
                    .normalize();
                let len = twig(u) * 1.12;
                blades[1].push(blade(u, dir, (side * (sgn * 0.45) + Vec3::Y).normalize(), len, len * 0.62, 0.2, light));
            }
        }
        blades[1].push(blade(0.35, ahead(0.6), Vec3::Y, self.len * 0.68, self.len * s.frond * 0.62, 0.1, light));
        if !between {
            let dir = (self.out * 0.45 - Vec3::Y).normalize();
            let len = twig(0.4) * s.hang;
            blades[1].push(blade(0.45, dir, self.out, len, self.len * 0.4, 0.0, tint * 0.6));
        }

        // LOD2: ein einziger Fächer je Ast.
        let mut b = blade(0.05, ahead(0.5), Vec3::Y, self.len, self.len * s.frond * 1.35, 0.12, light);
        b.root_shade = 0.6;
        blades[2].push(b);
    }
}
