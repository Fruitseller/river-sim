//! Bäume und Sträucher mit einer Krone aus Teilkronen.
//!
//! Drei Ebenen: Hauptast → Teilkrone → Büschel → Blätter. Die Lücken zwischen
//! den Teilkronen sind die Durchblicke, die Büschel geben der Oberfläche
//! Relief, und jede LOD-Stufe streicht einfach die unterste Ebene.

use crate::plan::{Blade, Plan, Shell, Tube, along, growth, mix, smooth, wind};
use crate::rng::Rng;
use crate::species::Lobed;
use glam::Vec3;
use std::f32::consts::TAU;

const FRAME: u64 = 1;
const LOBE: u64 = 2;
const CLUMP: u64 = 3;

/// Büschel, die LOD2 höchstens zeichnet (je 2 Dreiecke).
const FAR_CLUMPS: usize = 84;

pub(crate) fn plan(s: &Lobed, mature_height: f32, age: f32, seed: u64) -> Plan {
    let mut rng = Rng::new(seed, &[FRAME]);
    let height = mature_height * growth(age) * rng.range(0.94, 1.06);
    let old = smooth(0.70, 1.0, age);
    let ripe = smooth(0.10, 0.75, age);
    let radius = height * mix(s.radius[0], s.radius[1], ripe) * rng.range(0.92, 1.08);
    let base = height * mix(s.base[0], s.base[1], ripe);
    let widest = mix(s.widest[0], s.widest[1], ripe);
    let flat = mix(s.flat[0], s.flat[1], ripe);
    let count = mix(4.0, s.lobes, smooth(0.0, 0.7, age));
    // Weniger Teilkronen sind dafür größer.
    let lobe_r = height * s.lobe * (s.lobes / count).powf(0.42);
    // Blätter wachsen nicht mit dem Baum: ein junger Baum hat wenige große.
    let leaf_scale = height.max(0.001) * (mature_height / height).powf(0.45);

    // Kronenradius bei Höhe u (0 Basis … 1 Dach), breiteste Stelle bei `widest`.
    let power = 0.5f32.ln() / widest.ln();
    let envelope =
        |u: f32| radius * (std::f32::consts::PI * u.clamp(0.0, 1.0).powf(power)).sin().max(0.0).powf(s.profile);

    let lean = Vec3::new(rng.sym(1.0), 0.0, rng.sym(1.0)) * (0.03 + 0.04 * old) * height;
    let trunk_r = height * s.trunk * mix(0.75, 1.3, age);
    let turn = rng.unit() * TAU;
    let mut tubes = vec![];
    let mut stems = vec![];
    for i in 0..s.stems {
        let mut r = Rng::new(seed, &[FRAME, 1 + i as u64]);
        let az = turn + TAU * (i as f32 + r.sym(0.25)) / s.stems as f32;
        let out = Vec3::new(az.cos(), 0.0, az.sin()) * (s.spread * radius * r.range(0.7, 1.1));
        let top = if s.stems == 1 { height * 0.88 } else { height * r.range(0.38, 0.62) };
        let foot = -0.12 * height;
        let wave = (r.unit() * TAU, r.unit() * TAU, 0.014 * height);
        let mut tube = Tube {
            points: vec![],
            radii: vec![],
            wind: vec![],
            order: 0,
            phase: if s.stems == 1 { 0.0 } else { r.unit() },
            color: s.bark,
            spots: s.spots,
        };
        for k in 0..11 {
            let t = k as f32 / 10.0;
            let y = mix(foot, top, t);
            let h = (y / height).max(0.0);
            let splay = if s.stems == 1 { 0.0 } else { 0.06 + 0.94 * (y.max(0.0) / top).powf(0.8) };
            let p = out * splay
                + lean * h * h
                + Vec3::new((wave.0 + h * 7.0).sin(), 0.0, (wave.1 + h * 6.0).sin()) * (wave.2 * (h * 4.0).min(1.0));
            tube.points.push(p + Vec3::Y * y);
            let flare = 1.0 + 0.45 * (-h * 34.0).exp();
            tube.radii.push((trunk_r * (1.0 - 0.86 * (y.max(0.0) / top)).powf(1.1) * flare).max(0.002 * height));
            tube.wind.push(wind(y, height, 0.0));
        }
        stems.push((az, top, foot));
        tubes.push(tube);
    }
    let stem_at = |i: usize, y: f32| along(&tubes[i].points, (y - stems[i].2) / (stems[i].1 - stems[i].2));

    let mut limbs = vec![];
    let mut blades = [vec![], vec![], vec![]];
    let mut clump_list = vec![];
    for i in 0..count.ceil() as usize {
        let mut r = Rng::new(seed, &[LOBE, i as u64]);
        // Die jüngste Teilkrone wächst mit dem gebrochenen Anteil ein.
        let part = (count - i as f32).min(1.0);
        // Überständig: einzelne Hauptäste sterben ab und stehen kahl.
        let dead = i > 1 && r.unit() < if s.stems > 1 { 0.18 } else { 0.34 } * old;
        let size = lobe_r * r.range(0.80, 1.18) * mix(0.55, 1.0, part);
        // Teilkrone 0 sitzt auf der Spitze, die übrigen folgen der R2-Folge
        // (Roberts): Höhe und Azimut decken den Mantel für JEDE Zahl von
        // Teilkronen gleichmäßig, ohne Spirale.
        let u =
            if i == 0 { 1.0 } else { ((i as f32 * 0.569_840_3 + 0.25).fract() * 0.94 + r.sym(0.05)).clamp(0.02, 0.96) };
        let az = turn + (i as f32 * 0.754_877_7).fract() * TAU + r.sym(0.30);
        let out = Vec3::new(az.cos(), 0.0, az.sin());
        let lo = base + size * flat * 0.8;
        let hi = height - size * flat * 0.92;
        let y = mix(lo.min(hi), hi, u);
        let inner = if i % 5 == 4 { 0.55 } else { 1.0 };
        let reach = if i == 0 {
            0.0
        } else {
            (envelope((y - base) / (height - base)) - size * 0.72).max(size * 0.25) * inner * r.range(0.86, 1.1)
        };
        let centre = Vec3::Y * y + out * reach + lean * (y / height).powi(2);

        // Hauptast: vom nächstgelegenen Stamm im Bogen zur Teilkrone.
        let stem = (0..s.stems).min_by_key(|&k| (((az - stems[k].0).cos() * -1000.0) as i32, k)).unwrap_or(0);
        let rise = mix(0.35, 1.0, u) * reach.max(size * 0.5) + size * 0.3;
        let y0 = (y - rise).clamp(height * 0.05 + base * 0.45, stems[stem].1 * 0.97);
        let from = stem_at(stem, y0);
        let bow = from.lerp(centre, 0.5) + out * (reach * 0.12) - Vec3::Y * (reach * 0.10);
        let reach01 = |p: Vec3| (p - from).length() / radius;
        let phase = r.unit();
        let limb_r = (trunk_r * 0.42 * (size / lobe_r) * mix(1.1, 0.6, u)).max(0.0025 * height);
        let points: Vec<Vec3> = [0.0f32, 0.33, 0.67, 1.0]
            .iter()
            .map(|&t| from.lerp(bow, t).lerp(bow.lerp(centre, t), t) + r.dir() * (size * 0.07 * (t * (1.0 - t) * 4.0)))
            .collect();
        limbs.push(Tube {
            wind: points.iter().map(|&p| wind(p.y, height, reach01(p))).collect(),
            radii: vec![limb_r, limb_r * 0.78, limb_r * 0.55, limb_r * 0.32],
            points,
            order: 1,
            phase,
            color: [s.bark[1], if dead { Vec3::splat(0.30) } else { s.bark[1] * 0.85 }],
            spots: s.spots * 0.4,
        });

        let clumps = (s.clumps * r.range(0.85, 1.15) * mix(0.75, 1.0, ripe)).round() as usize;
        let tint = r.range(-0.12, 0.12);
        let spin = r.unit() * TAU;
        for c in 0..clumps {
            let mut r = Rng::new(seed, &[CLUMP, i as u64, c as u64]);
            // Fibonacci-Kugel, unten ausgedünnt: dort fehlt das Licht.
            let dy = 1.0 - 1.62 * (c as f32 + 0.5) / clumps as f32;
            let ring = (1.0 - dy * dy).max(0.0).sqrt();
            let a = spin + c as f32 * 2.399_963;
            let d = (Vec3::new(a.cos() * ring, dy, a.sin() * ring) + r.dir() * 0.28).normalize();
            let ellipse = Vec3::new(1.0, flat, 1.0);
            let clump_r = size * s.clump * r.range(0.85, 1.15);
            let mut p =
                centre + d * ellipse * (size - clump_r * 0.55) * if c % 6 == 5 { 0.45 } else { r.range(0.86, 1.06) };
            // Hängende Zweige: äußere Büschel sinken.
            p.y -= s.weep.max(0.0) * size * 0.35 * (1.0 - dy).max(0.0) * r.unit();
            p.y = p.y.max(clump_r * 0.35);
            let tip_wind = wind(p.y, height, reach01(p));
            limbs.push(Tube {
                points: vec![twig_start(&limbs, clumps, c), p],
                radii: vec![limb_r * 0.30, limb_r * 0.10],
                wind: vec![wind(centre.y, height, reach01(centre)) * 0.98, tip_wind],
                order: 2,
                phase,
                color: [s.bark[1] * 0.8, s.bark[1] * 0.7],
                spots: 0.0,
            });
            if dead {
                continue;
            }
            let axis = Vec3::new(0.0, base * 0.4 + height * 0.35, 0.0);
            let bend_at = |q: Vec3| {
                let lobe = ((q - centre) / ellipse).normalize_or(Vec3::Y);
                let clump = (q - p).normalize_or(Vec3::Y);
                (lobe * 0.70 + clump * 0.55 + (q - axis).normalize_or(Vec3::Y) * 0.35).normalize_or(Vec3::Y)
            };
            // Jede Teilkrone hat eine helle Kappe und einen dunklen Bauch;
            // das Dichtegitter ist dafür zu grob.
            let cap = |dir: Vec3| mix(0.42, 1.0, smooth(-0.75, 0.55, dir.y));
            clump_list.push(Clump {
                centre: p,
                out: d,
                radius: clump_r,
                phase,
                wind: tip_wind,
                tint,
                bend: bend_at(p + d * clump_r * 0.5),
                shade: cap(d),
            });
            // Je Büschel nur so viele Blätter, dass die nächsten Stufen eine
            // echte Teilmenge davon sind.
            let near = ((s.leaves + 3) / 6).max(2);
            for l in 0..s.leaves {
                let fresh = (tint + 0.30 + 0.25 * d.y + r.range(0.0, 0.45)).clamp(0.0, 1.0);
                let (base_p, dir, up);
                if s.needles {
                    // Büschel: Strahlen aus der Mitte, unten ausgespart.
                    let v = r.dir();
                    dir = (v + d * 0.55 + Vec3::Y * 0.45).normalize_or(Vec3::Y);
                    base_p = p + (r.dir() * Vec3::new(1.0, 0.45, 1.0)) * clump_r * 0.75 - dir * (clump_r * 0.15);
                    up = dir.cross(r.dir()).normalize_or(Vec3::Y);
                } else {
                    // Schale: quer zur Auswärtsrichtung weit, längs dünn.
                    let v = r.dir() * r.unit().sqrt();
                    let flat_v = v - d * v.dot(d) * 0.55;
                    base_p = p + flat_v * clump_r;
                    let tang = (r.dir() + flat_v * 0.9).normalize_or(Vec3::X);
                    let hang = -Vec3::Y * (s.weep + 0.12);
                    dir = (tang + d * 0.45 + hang).normalize_or(Vec3::Y);
                    let n = (d * 0.6 + Vec3::Y * 0.35 + r.dir() * 0.55).normalize_or(Vec3::Y);
                    up = (n - dir * n.dot(dir)).normalize_or(Vec3::Y);
                }
                let size_l = r.range(0.75, 1.25) * leaf_scale;
                let b = Blade {
                    base: base_p,
                    dir,
                    up,
                    len: s.leaf_len * size_l,
                    width: s.leaf_width * size_l,
                    droop: 0.12,
                    bend: bend_at(base_p + dir * (s.leaf_len * size_l * 0.5)),
                    color: s.leaf[0].lerp(s.leaf[1], fresh),
                    wind: tip_wind,
                    phase,
                    shade: cap((d + (base_p - p) / clump_r * 0.6).normalize_or(d)),
                    root_shade: if s.needles { 0.55 } else { 0.72 },
                    leaf: 1.0,
                };
                blades[0].push(b);
                if l < near {
                    // Weniger, dafür größer, um die eigene Mitte gestreckt.
                    let grow = (s.leaves as f32 / near as f32).sqrt();
                    let wide = if s.needles { grow * 1.5 } else { grow };
                    let len = b.len * grow.min(1.7);
                    blades[1].push(Blade {
                        len,
                        width: b.width * wide,
                        base: b.base - dir * ((len - b.len) * 0.5),
                        ..b
                    });
                }
            }
        }
    }
    far_clumps(s, seed, &clump_list, &mut blades[2]);
    tubes.extend(limbs);
    Plan { height, tubes, blades, shell: Shell::Hull, opacity: s.opacity }
}

/// Ansatz des Zweigs auf dem äußeren Drittel seines Hauptasts. `limbs` enthält
/// je Teilkrone den Ast und danach dessen Zweige; der Ast liegt also `c`
/// Einträge vor dem Ende.
fn twig_start(limbs: &[Tube], clumps: usize, c: usize) -> Vec3 {
    let limb = &limbs[limbs.len() - 1 - c];
    along(&limb.points, 1.0 - 0.45 * c as f32 / clumps as f32)
}

struct Clump {
    centre: Vec3,
    /// Auswärts aus der Teilkrone.
    out: Vec3,
    radius: f32,
    phase: f32,
    wind: f32,
    tint: f32,
    bend: Vec3,
    shade: f32,
}

/// LOD2: ein schalenförmig liegendes Viereck je Büschel. Gibt es zu viele
/// Büschel, trägt eine gleichmäßige Auswahl die Fläche der übrigen mit.
fn far_clumps(s: &Lobed, seed: u64, clumps: &[Clump], out: &mut Vec<Blade>) {
    let n = clumps.len().min(FAR_CLUMPS);
    let grow = (clumps.len() as f32 / n.max(1) as f32).sqrt();
    for i in 0..n {
        let &Clump { centre: p, out: d, radius, phase, wind, tint, bend, shade } = &clumps[i * clumps.len() / n];
        let mut r = Rng::new(seed, &[CLUMP, 1 << 32, i as u64]);
        let tang = (r.dir() - Vec3::Y * s.weep).normalize_or(Vec3::X);
        let dir = (tang - d * tang.dot(d)).normalize_or(Vec3::X);
        let len = radius * 2.1 * grow;
        out.push(Blade {
            base: p - dir * (len * 0.5) + d * (radius * 0.2),
            dir,
            up: d,
            len,
            width: radius * 1.7 * grow,
            droop: 0.1,
            bend,
            color: s.leaf[0].lerp(s.leaf[1], (tint + 0.5 + 0.25 * d.y).clamp(0.0, 1.0)),
            wind,
            phase,
            shade,
            root_shade: 0.85,
            leaf: 1.0,
        });
    }
}
