//! Totholz: gebrochener, ausgebleichter Stamm mit Aststummeln.

use crate::plan::{Bark, Blade, FLEX, KITE, Plan, Shell, Tube, along, growth, mix, wind};
use crate::rng::Rng;
use crate::species::srgb;
use glam::Vec3;
use std::f32::consts::TAU;

/// `age` ist hier Größe UND Zerfall: junge Tote sind dünn und reich an Ästen,
/// alte dick, kürzer gebrochen und fast kahl.
pub(crate) fn plan(mature_height: f32, age: f32, seed: u64) -> Plan {
    let mut rng = Rng::new(seed, &[1]);
    let height =
        mature_height * growth(age.min(0.75)) * mix(1.0, 0.62, (age - 0.75).max(0.0) * 4.0) * rng.range(0.85, 1.12);
    let radius = mature_height * growth(age) * 0.021;
    let bark = [srgb(118, 104, 90), srgb(176, 166, 150)];
    let lean = Vec3::new(rng.sym(1.0), 0.0, rng.sym(1.0)) * 0.09 * height;
    let bend = rng.unit() * TAU;
    let foot = -0.12 * height;
    let axis = |y: f32| {
        let h = (y / height).max(0.0);
        lean * h + Vec3::new((bend + h * 6.0).sin(), 0.0, (bend + h * 5.0).cos()) * (0.012 * height * h) + Vec3::Y * y
    };
    let thick = |h: f32| radius * mix(1.0, 0.42, h);
    let mut trunk = Tube {
        points: vec![],
        radii: vec![],
        wind: vec![],
        order: 0,
        phase: 0.0,
        color: bark,
        bark: Bark { spots: 0.0, streaks: 0.55, roots: 0.7, ..Bark::default() },
    };
    for i in 0..14 {
        let y = mix(foot, height * 0.93, i as f32 / 13.0);
        trunk.points.push(axis(y));
        trunk.radii.push(thick(y / height) * rng.range(0.92, 1.08));
        trunk.wind.push(wind(y, height, 0.0) * 0.3);
    }
    let mut tubes = vec![trunk];
    // Splitter an der Bruchstelle.
    let top = height * 0.90;
    for i in 0..5 {
        let a = bend + i as f32 * TAU / 5.0;
        let edge = axis(top) + Vec3::new(a.cos(), 0.0, a.sin()) * thick(0.93) * 0.55;
        let tall = height * rng.range(0.02, 0.10);
        tubes.push(Tube {
            points: vec![edge, edge + Vec3::Y * tall * 1.0 + Vec3::new(a.cos(), 0.0, a.sin()) * tall * 0.12],
            radii: vec![thick(0.93) * 0.55, 0.0015 * height],
            wind: vec![wind(top, height, 0.0) * 0.3; 2],
            order: 1,
            phase: 0.0,
            color: [bark[1], srgb(196, 178, 146)],
            bark: Bark::default(),
        });
    }
    let stubs = mix(22.0, 8.0, age).round() as usize;
    let mut far = vec![];
    for i in 0..stubs {
        let mut r = Rng::new(seed, &[2, i as u64]);
        let t = (i as f32 + r.unit()) / stubs as f32;
        let y = height * mix(0.22, 0.90, t);
        let a = bend + i as f32 * 2.399_963;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let len = height * mix(0.20, 0.06, t) * r.range(0.35, 1.35) * mix(1.15, 0.8, age);
        let from = axis(y);
        let dir = (out + Vec3::Y * r.range(-0.25, 0.45)).normalize();
        let sag = -Vec3::Y * len * r.range(-0.15, 0.22);
        let points = vec![from, from + dir * len * 0.5 + sag * 0.3 + r.dir() * len * 0.06, from + dir * len + sag];
        let r0 = thick(y / height) * r.range(0.26, 0.42);
        let sway = wind(y, height, 0.0) * 0.3;
        let phase = r.unit();
        if len > 0.07 * height {
            let start = along(&points, 0.62);
            let fork = (dir + r.dir() * 0.8).normalize_or(dir);
            tubes.push(Tube {
                points: vec![start, start + fork * len * 0.42],
                radii: vec![r0 * 0.42, r0 * 0.10],
                wind: vec![sway, sway + 0.1],
                order: 2,
                phase,
                color: [bark[1] * 0.85; 2],
                bark: Bark::default(),
            });
        }
        far.push(Blade {
            outline: KITE,
            base: from,
            dir: (points[2] - from).normalize_or(out),
            up: Vec3::Y,
            len: (points[2] - from).length(),
            width: r0 * 1.6,
            droop: 0.0,
            bend: Vec3::Y,
            color: bark[1] * 0.8,
            wind: sway,
            flex: FLEX,
            phase,
            shade: 1.0,
            root_shade: 1.0,
            leaf: 0.0,
        });
        tubes.push(Tube {
            points,
            radii: vec![r0, r0 * 0.7, r0 * 0.28],
            wind: vec![sway, sway + 0.05, sway + 0.1],
            order: 1,
            phase,
            color: [bark[0], bark[1] * 0.9],
            bark: Bark::default(),
        });
    }
    Plan { height, tubes, blades: [vec![], vec![], far], shell: Shell::Bare, opacity: 0.0 }
}
