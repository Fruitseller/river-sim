//! Bäume und Sträucher mit einer Krone aus Teilkronen.
//!
//! Fünf Ebenen: Hauptast → Teilkrone → Büschel → Zweig → Blatt. Die Lücken
//! zwischen den Teilkronen sind die Durchblicke, die Büschel geben der
//! Oberfläche Relief. Fernere Stufen zeichnen Splitter ([`SHARD`]: ein Dreieck,
//! so groß wie wenige Bildpunkte) vor einem dunklen Kern je Teilkrone: der Kern
//! deckt billig, die Splitter geben Korn und einen aufgelösten Rand.

use crate::plan::{
    Bark, Blade, FLEX, KITE, Outline, Plan, RAGGED, SHARD, SPIKY, Shell, Tube, along, growth, mix, smooth, wind,
};
use crate::rng::Rng;
use crate::species::Lobed;
use glam::Vec3;
use std::f32::consts::TAU;

const FRAME: u64 = 1;
const LOBE: u64 = 2;
const CLUMP: u64 = 3;
const FLUTTER: u64 = 4;

/// Splitter in LOD1 eines reifen Laubbaums.
const NEAR_SHARDS: f32 = 950.0;

/// Splitter in LOD2 (je 1 Dreieck).
const FAR_SHARDS: usize = 126;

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
        let wave = (r.unit() * TAU, r.unit() * TAU, 0.2 * s.gnarl * height);
        let mut tube = Tube {
            points: vec![],
            radii: vec![],
            wind: vec![],
            order: 0,
            phase: if s.stems == 1 { 0.0 } else { r.unit() },
            color: s.bark,
            bark: Bark {
                spots: s.spots,
                streaks: s.streaks,
                roots: if s.stems == 1 { 1.0 } else { 0.4 },
                ..Bark::default()
            },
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
            tube.radii.push((trunk_r * (1.0 - 0.86 * (y.max(0.0) / top)).powf(1.1)).max(0.002 * height));
            tube.wind.push(wind(y, height, 0.0));
        }
        stems.push((az, top, foot));
        tubes.push(tube);
    }
    let stem_at = |i: usize, y: f32| along(&tubes[i].points, (y - stems[i].2) / (stems[i].1 - stems[i].2));

    let mut limbs = vec![];
    let shards = (NEAR_SHARDS / (s.lobes * s.clumps)).round() as usize;
    let mut blades = [vec![], vec![], vec![]];
    let mut clump_list = vec![];
    let mut cores = vec![];
    for i in 0..count.ceil() as usize {
        let mut r = Rng::new(seed, &[LOBE, i as u64]);
        // Die jüngste Teilkrone wächst mit dem gebrochenen Anteil ein.
        let part = (count - i as f32).min(1.0);
        // Überständig: einzelne Hauptäste sterben ab und stehen kahl.
        let dead = i > 1 && r.unit() < s.dead * old;
        // Ungleiche Teilkronen und eine schwache Seite: gleich große ergäben eine Kugel.
        let size = lobe_r * r.range(1.0 - 0.34 * s.rough, 1.0 + 0.30 * s.rough) * mix(0.55, 1.0, part);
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
            (envelope((y - base) / (height - base)) - size * 0.72).max(size * 0.25)
                * inner
                * r.range(1.0 - 0.26 * s.rough, 1.0 + 0.18 * s.rough)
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
        let limb_r = (trunk_r * s.limb * (size / lobe_r) * mix(1.1, 0.6, u)).max(0.0025 * height);
        let points: Vec<Vec3> = [0.0f32, 0.33, 0.67, 1.0]
            .iter()
            .map(|&t| {
                from.lerp(bow, t).lerp(bow.lerp(centre, t), t) + r.dir() * (size * s.gnarl * (t * (1.0 - t) * 4.0))
            })
            .collect();
        limbs.push(Tube {
            wind: points.iter().map(|&p| wind(p.y, height, reach01(p))).collect(),
            radii: vec![limb_r * 1.35, limb_r * 0.78, limb_r * 0.55, limb_r * 0.32],
            points,
            order: 1,
            phase,
            color: [s.bark[1], if dead { Vec3::new(0.20, 0.185, 0.165) } else { s.bark[1] * 0.85 }],
            bark: Bark { spots: s.spots * 0.4, ..Bark::default() },
        });

        let clumps = (s.clumps * r.range(0.85, 1.15) * mix(0.75, 1.0, ripe)).round() as usize;
        let tint = r.range(-0.12, 0.12);
        let spin = r.unit() * TAU;
        if !dead {
            let wind = wind(centre.y, height, reach01(centre));
            let bend = (out * 0.6 + Vec3::Y * 0.6).normalize();
            cores.push(Clump { centre, out: bend, radius: size, phase, wind, tint, bend, shade: 0.32 });
        }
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
                centre + d * ellipse * (size - clump_r * 0.55) * if c % 6 == 5 { 0.45 } else { r.range(0.84, 1.12) };
            // Hängende Zweige: äußere Büschel sinken.
            p.y -= s.weep.max(0.0) * size * 0.35 * (1.0 - dy).max(0.0) * r.unit();
            p.y = p.y.max(clump_r * 0.35);
            let tip_wind = wind(p.y, height, reach01(p));
            // Belaubte Zweige enden IM Büschel, sonst stechen sie heraus.
            let start = twig_start(&limbs, clumps, c);
            limbs.push(Tube {
                points: vec![start, start.lerp(p, if dead { 1.0 } else { 0.8 })],
                radii: vec![limb_r * 0.30, limb_r * 0.10].into_iter().map(|r| if dead { r * 0.6 } else { r }).collect(),
                wind: vec![wind(centre.y, height, reach01(centre)) * 0.98, tip_wind],
                order: 2,
                phase,
                color: [s.bark[1] * 0.8, s.bark[1] * 0.7],
                bark: Bark::default(),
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
            let clump = Clump {
                centre: p,
                out: d,
                radius: clump_r,
                phase,
                wind: tip_wind,
                tint,
                bend: bend_at(p + d * clump_r * 0.5),
                shade: cap(d),
            };
            clump_list.push(clump);
            let blade = |outline: Outline, base: Vec3, dir: Vec3, up: Vec3, len: f32, width: f32| Blade {
                outline,
                base,
                dir,
                up,
                len,
                width,
                droop: 0.12,
                bend: bend_at(base + dir * (len * 0.5)),
                color: Vec3::ZERO,
                wind: tip_wind,
                flex: FLEX,
                phase,
                shade: cap((d + (base - p) / clump_r * 0.6).normalize_or(d)),
                root_shade: 0.72,
                leaf: 1.0,
            };
            let color = |fresh: f32| s.leaf[0].lerp(s.leaf[1], fresh.clamp(0.0, 1.0));
            // Tiefe: was im Innern der Teilkrone oder an der Kehrseite des Büschels sitzt, ist dunkler.
            // Das Dichtegitter dämpft nur den Himmel, die Sonne schiene sonst bis zum Stamm.
            let depth = |q: Vec3| {
                let lobe = ((q - centre) / ellipse).length() / size;
                let clump = (q - p).dot(d) / clump_r;
                mix(0.50, 1.10, smooth(0.35, 1.0, lobe + 0.16 * clump))
            };
            // Dunkle Füllung im Inneren: schließt das Büschel und setzt die
            // äußeren Zweige als helle Schicht davor ab.
            for _ in 0..s.fill {
                let up = (d + r.dir() * 0.7).normalize_or(d);
                let dir = up.cross(r.dir()).normalize_or(Vec3::X);
                let len = clump_r * r.range(0.85, 1.25) * if s.needles { 0.8 } else { 1.0 };
                let base = p - d * (clump_r * r.range(0.35, 0.75)) - dir * (len * 0.5);
                let mut b = blade(if s.needles { SPIKY } else { RAGGED }, base, dir, up, len, len * 0.85);
                b.color = color(tint);
                b.shade *= if s.needles { 0.45 } else { 0.68 };
                blades[0].push(b);
            }
            for t in 0..s.twigs {
                // Zweige liegen als Schale um das Büschel: quer zur
                // Auswärtsrichtung weit, längs dünn.
                let v = r.dir() * r.unit().sqrt();
                let flat_v = v - d * v.dot(d) * 0.5;
                let fresh = tint + 0.25 + 0.25 * d.y + r.range(0.0, 0.35);
                let grow = r.range(0.8, 1.2) * leaf_scale;
                let len = s.leaf_len * grow;
                if s.needles {
                    tuft(s, &mut r, p + flat_v * (clump_r * 0.95), d, len, &blade, &|x| color(fresh + x), &mut blades);
                    continue;
                }
                let tang = (r.dir() + flat_v * 0.9).normalize_or(Vec3::X);
                let axis = (tang + d * 0.45 - Vec3::Y * (s.weep + 0.12)).normalize_or(Vec3::Y);
                let n = (d * 0.7 + Vec3::Y * 0.35 + r.dir() * 0.4).normalize_or(Vec3::Y);
                let up = (n - axis * n.dot(axis)).normalize_or(Vec3::Y);
                let side = axis.cross(up);
                // Blätter wechselständig, das letzte steht an der Spitze.
                let gap = len * 0.42;
                let reach = gap * (s.leaves - 1) as f32;
                let root = p + flat_v * (clump_r * 0.8) - axis * (reach * 0.5);
                for l in 0..s.leaves {
                    let t = l as f32 / (s.leaves - 1).max(1) as f32;
                    let hand = if l % 2 == 0 { 1.0 } else { -1.0 } * if l + 1 == s.leaves { 0.15 } else { 1.0 };
                    // Fiederblatt: Blättchen paarweise, ohne eigenen Willen.
                    let (seat, stray) = if s.pinnate { ((l / 2 * 2) as f32, 0.35) } else { (l as f32, 1.0) };
                    let dir = (axis * 0.75 + side * (0.8 * hand) - Vec3::Y * (0.15 + 0.3 * s.weep)
                        + r.dir() * (0.25 * stray))
                        .normalize_or(axis);
                    let twist = (up + side * (0.35 * hand) + r.dir() * (0.45 * stray)).normalize_or(up);
                    let up = (twist - dir * twist.dot(dir)).normalize_or(up);
                    let size = r.range(0.78, 1.2) * mix(1.05, 0.9, t);
                    let base = root + axis * (gap * seat) - Vec3::Y * (s.weep * 0.15 * reach * t * t);
                    let mut b = blade(s.outline, base, dir, up, len * size, s.leaf_width * grow * size);
                    b.color = color(fresh + 0.25 * t + r.sym(0.14)) * depth(base);
                    blades[0].push(b);
                }
                blades[0].push(sprig(s, p, root + axis * (reach * 0.8), limb_r, tip_wind, phase));
                // LOD1: Splitter, reihum auf die Zweige verteilt.
                let long = (reach + len * 0.9) * 0.70;
                let wide = mix(0.75, 1.25, (s.leaf_width / s.leaf_len).min(1.0));
                for k in (t..shards).step_by(s.twigs) {
                    let hand = if (t + k / s.twigs) % 2 == 0 { 1.0 } else { -1.0 };
                    let dir = (axis + side * (0.45 * hand) + r.dir() * 0.35).normalize_or(axis);
                    let twist = (up + side * (0.5 * hand) + r.dir() * 0.4).normalize_or(up);
                    let base = root + axis * (reach * r.unit()) - dir * (long * 0.4);
                    let mut b =
                        blade(SHARD, base, dir, (twist - dir * twist.dot(dir)).normalize_or(up), long, long * wide);
                    // Fern soll die Krone ruhig stehen: wenig Ton je Splitter.
                    b.color = color(fresh + 0.12 + r.sym(0.16)) * depth(base);
                    b.shade *= r.range(0.82, 1.12);
                    blades[1].push(b);
                }
            }
        }
    }
    far(s, seed, &clump_list, &mut blades[2]);
    // Blätter flirren: jedes geht seinem Ast etwas vor oder nach.
    let mut r = Rng::new(seed, &[FLUTTER]);
    for b in blades.iter_mut().flatten() {
        b.phase = (b.phase + r.sym(0.10)).rem_euclid(1.0);
    }
    for (i, c) in cores.iter().enumerate() {
        let mut r = Rng::new(seed, &[LOBE, 1 << 32, i as u64]);
        blades[1].push(core(s, &mut r, c, flat, if s.needles { SPIKY } else { RAGGED }));
        blades[2].push(core(s, &mut r, c, flat, KITE));
    }
    tubes.extend(limbs);
    Plan { height, tubes, blades, shell: Shell::Hull, opacity: s.opacity }
}

/// Nadelquirl am Zweigende: eine Bürste, deren Nadeln am Ansatz abstehen und
/// zur Spitze hin anliegen. In LOD1 bleiben davon zwei Splitter.
#[allow(clippy::too_many_arguments)]
fn tuft(
    s: &Lobed,
    r: &mut Rng,
    at: Vec3,
    out: Vec3,
    len: f32,
    blade: &dyn Fn(Outline, Vec3, Vec3, Vec3, f32, f32) -> Blade,
    color: &dyn Fn(f32) -> Vec3,
    blades: &mut [Vec<Blade>; 3],
) {
    let axis = (out * 0.55 + Vec3::Y * 0.65 + r.dir() * 0.55).normalize_or(Vec3::Y);
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let spin = r.unit() * TAU;
    for l in 0..s.leaves {
        let t = (l as f32 + 0.5) / s.leaves as f32;
        let a = spin + l as f32 * 2.399_963;
        let ring = u * a.cos() + v * a.sin();
        let (sin, cos) = mix(1.45, 0.15, t.powf(0.8)).sin_cos();
        let dir = axis * cos + ring * sin;
        let size = r.range(0.85, 1.15);
        let base = at + axis * (len * 0.75 * t);
        let mut b = blade(
            Outline::Needle,
            base,
            dir,
            axis.cross(dir).cross(dir).normalize_or(axis),
            len * size,
            s.leaf_width / s.leaf_len * len,
        );
        b.color = color(0.35 * t + r.sym(0.12));
        b.root_shade = 0.45;
        blades[0].push(b);
    }
    for hand in [1.0, -1.0] {
        let ring = (u * spin.cos() + v * spin.sin()) * hand;
        let dir = (axis + ring * 0.65).normalize();
        let mut b =
            blade(SHARD, at - dir * (len * 0.2), dir, (out - dir * out.dot(dir)).normalize_or(u), len * 1.6, len * 1.7);
        b.color = color(0.18 + r.sym(0.25));
        b.root_shade = 0.6;
        blades[1].push(b);
    }
}

/// Feiner Zweig vom Büschel zu seinen Blättern, ein Dreieck: ohne ihn schwebt das Laub.
fn sprig(s: &Lobed, from: Vec3, to: Vec3, limb_r: f32, wind: f32, phase: f32) -> Blade {
    let way = to - from;
    let dir = way.normalize_or(Vec3::Y);
    Blade {
        outline: Outline::Needle,
        base: from,
        dir,
        up: dir.any_orthonormal_vector(),
        len: way.length(),
        width: limb_r * 0.22,
        droop: 0.0,
        bend: Vec3::Y,
        color: s.bark[1] * 0.65,
        wind,
        flex: 0.0,
        phase,
        shade: 0.8,
        root_shade: 0.8,
        leaf: 0.0,
    }
}

/// Ansatz des Zweigs auf dem äußeren Drittel seines Hauptasts. `limbs` enthält
/// je Teilkrone den Ast und danach dessen Zweige; der Ast liegt also `c`
/// Einträge vor dem Ende.
fn twig_start(limbs: &[Tube], clumps: usize, c: usize) -> Vec3 {
    let limb = &limbs[limbs.len() - 1 - c];
    along(&limb.points, 1.0 - 0.45 * c as f32 / clumps as f32)
}

/// Büschel oder Teilkrone, soweit die fernen Stufen sie brauchen.
struct Clump {
    centre: Vec3,
    /// Auswärts aus der Teilkrone bzw. der Krone.
    out: Vec3,
    radius: f32,
    phase: f32,
    wind: f32,
    tint: f32,
    bend: Vec3,
    shade: f32,
}

impl Clump {
    fn blade(&self, s: &Lobed, outline: Outline, dir: Vec3, up: Vec3, [len, width]: [f32; 2], fresh: f32) -> Blade {
        Blade {
            outline,
            base: self.centre - dir * (len * 0.5),
            dir,
            up,
            len,
            width,
            droop: 0.1,
            bend: self.bend,
            color: s.leaf[0].lerp(s.leaf[1], (self.tint + fresh).clamp(0.0, 1.0)),
            wind: self.wind,
            flex: FLEX,
            phase: self.phase,
            shade: self.shade,
            root_shade: 0.85,
            leaf: 1.0,
        }
    }
}

/// Dunkler Kern einer Teilkrone: schließt die Krone hinter den Splittern.
fn core(s: &Lobed, r: &mut Rng, c: &Clump, flat: f32, outline: Outline) -> Blade {
    let up = (c.out + r.dir() * 0.5).normalize_or(c.out);
    let dir = up.cross(r.dir()).normalize_or(Vec3::X);
    let len = c.radius * 1.25 * flat.clamp(0.7, 1.1);
    c.blade(s, outline, dir, up, [len, len * 0.9], 0.2)
}

/// LOD2: Splitter in den Büscheln, reihum verteilt.
fn far(s: &Lobed, seed: u64, clumps: &[Clump], out: &mut Vec<Blade>) {
    if clumps.is_empty() {
        return;
    }
    let grow = (clumps.len() as f32 / FAR_SHARDS as f32).sqrt();
    for i in 0..FAR_SHARDS {
        let c = &clumps[i * clumps.len() / FAR_SHARDS];
        let mut r = Rng::new(seed, &[CLUMP, 1 << 32, i as u64]);
        let up = (c.out + r.dir() * 0.6).normalize_or(c.out);
        let tang = (r.dir() - Vec3::Y * s.weep).normalize_or(Vec3::X);
        let dir = (tang - up * tang.dot(up)).normalize_or(Vec3::X);
        let len = c.radius * 1.5 * grow * r.range(0.8, 1.2);
        let mut b = c.blade(s, SHARD, dir, up, [len, len * 1.2], 0.5 + 0.25 * c.out.y + r.sym(0.35));
        b.base += (r.dir() * 0.55 + c.out * 0.25) * c.radius;
        b.shade *= r.range(0.8, 1.15);
        out.push(b);
    }
}
