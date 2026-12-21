//! Vertrag Bett ↔ Wasser auf Daten: immer an der Synth-Szene, mit
//! `RR_EXPORT_ROOT=<ordner>` zusätzlich an jedem echten Export `1337-*` dort.

use super::raster::half_bits;
use super::station::monotone_downstream;
use super::*;
use crate::Scene;

fn scenes() -> Vec<(String, Scene)> {
    let dir = std::env::temp_dir().join(format!("rr-channel-test-{:?}", std::thread::current().id()));
    crate::synth::write(&dir, 256).unwrap();
    let mut out = vec![("synth".to_string(), Scene::load(&dir).unwrap())];
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(root) = std::env::var_os("RR_EXPORT_ROOT") {
        for e in std::fs::read_dir(root).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("1337-") {
                out.push((name, Scene::load(e.path()).unwrap()));
            }
        }
    }
    out
}

fn from_half(b: u16) -> f32 {
    let (s, e, m) = (if b >> 15 == 1 { -1.0 } else { 1.0 }, (b >> 10) & 31, (b & 1023) as f32);
    s * if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15) }
}

#[test]
fn water_never_climbs() {
    let h = [5.0, 5.2, 4.0, 4.5, 4.4, 1.0, 1.0, 1.5];
    let m = monotone_downstream(&h);
    assert!(m.windows(2).all(|w| w[1] <= w[0]), "{m:?}");
    assert!((m.iter().sum::<f32>() - h.iter().sum::<f32>()).abs() < 1e-4, "Mittel bleibt");
}

#[test]
fn half_floats_match_reference_values() {
    let pairs =
        [(0.0, 0), (1.0, 0x3c00), (-2.0, 0xc000), (0.5, 0x3800), (65504.0, 0x7bff), (1e9, 0x7bff), (5.960_464_5e-8, 1)];
    for (x, bits) in pairs {
        assert_eq!(half_bits(x), bits, "{x}");
    }
    for x in [0.123f32, -7.77, 0.0004] {
        assert!((from_half(half_bits(x)) - x).abs() < x.abs() * 1e-3);
    }
}

/// Spiegel jedes Gerinnes stromab nicht steigend und nie unter dem Meer; Tiefe,
/// Breite und Geschwindigkeit überall positiv.
#[test]
fn every_river_runs_downhill_to_the_sea() {
    for (name, scene) in scenes() {
        let sea = scene.manifest.world.sea_level * scene.manifest.world.height_scale;
        let rivers = rivers(&scene, &Params::default()).unwrap();
        assert!(!rivers.is_empty(), "{name}");
        for (k, r) in rivers.iter().enumerate() {
            for w in r.windows(2) {
                assert!(w[1].level <= w[0].level + 1e-4, "{name}, Lauf {k} bei s = {}", w[1].s);
            }
            for s in r {
                assert!(
                    s.level >= sea - 1e-4 && s.depth > 0.0 && s.half[0] > 0.0 && s.half[1] > 0.0 && s.speed > 0.0,
                    "{name} {k}: {s:?}"
                );
            }
        }
    }
}

/// Der Einschnitt hält für JEDES Gelände: Bett unter W im Wasser, Ufer darüber.
/// Geprüft mit der Sim-Höhe und mit verrauschter, sprunghafter Höhe.
#[test]
fn bed_lies_below_the_water_and_banks_above() {
    for (name, scene) in scenes() {
        let input = Input::new(&scene).unwrap();
        let params = Params { res: 2048, ..Params::default() };
        let f = fields(&scene, &params).unwrap();
        let texel = input.n as f32 / params.res as f32;
        for rough in [0.0f32, 0.35] {
            let (mut wet, mut poking, mut dry, mut flooded, mut deepest) = (0u32, 0u32, 0u32, 0u32, 0.0f32);
            let mut worst = [0.0; 5]; // Zelle x, z, W − Meer, Uferabstand, Gelände − W
            for k in 0..f.level.len() {
                let [level, lo] = f.level[k];
                let [depth, shore, _, _] = f.channel[k].map(from_half);
                if shore > 3.0 {
                    continue;
                }
                let hi = level - depth;
                assert!(lo <= hi + 0.02, "{name}: Untergrenze {lo} über Obergrenze {hi}");
                let (x, z) = ((k % params.res) as f32, (k / params.res) as f32);
                let h = input.sample(&input.h, (x + 0.5) * texel - 0.5, (z + 0.5) * texel - 0.5)
                    + rough * noise(x * 0.37, z * 0.37, 99);
                let ground = h.max(lo).min(hi);
                // Seen und Meer fluten ihr Gelände zu Recht.
                let standing = level < input.sea + 0.05
                    || input.sample(&input.filled, (x + 0.5) * texel - 0.5, (z + 0.5) * texel - 0.5) - h > 0.005;
                if shore < -0.03 {
                    wet += 1;
                    poking += (ground > level) as u32;
                } else if shore > 0.02 && !standing {
                    dry += 1;
                    flooded += (ground < level) as u32;
                    if level - ground > deepest {
                        (deepest, worst) =
                            (level - ground, [x * texel, z * texel, level - input.sea, shore, h - level]);
                    }
                }
            }
            let share = |a: u32, b: u32| a as f32 / b.max(1) as f32;
            println!(
                "{name} (rau {rough}): {wet} nass, {:.3} % ragen heraus; {dry} trocken, {:.3} % geflutet, höchstens {deepest:.3} tief {worst:.2?}",
                100.0 * share(poking, wet),
                100.0 * share(flooded, dry)
            );
            assert!(wet > 200, "{name}");
            // Rest: Kiesinseln an Riffeln, und Stellen, an denen ein tieferer Lauf
            // die Rampe eines Sees anschneidet (gemessen 0,002 % und 0,007 %).
            assert!(share(poking, wet) < 0.005, "{name}: {poking} von {wet}");
            assert!(share(flooded, dry) < 0.001, "{name}: {flooded} von {dry}");
        }
    }
}
