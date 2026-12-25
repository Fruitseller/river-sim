//! Vertrag Bett ↔ Wasser auf Daten: immer an der Synth-Szene, mit
//! `RR_EXPORT_ROOT=<ordner>` zusätzlich an jedem echten Export `1337-*` dort.

use super::raster::half_bits;
use super::station::monotone_downstream;
use super::*;
use crate::Scene;

fn scenes() -> Vec<(String, Scene)> {
    let dir =
        std::env::temp_dir().join(format!("rr-channel-test-{}-{:?}", std::process::id(), std::thread::current().id()));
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

pub(super) fn from_half(b: u16) -> f32 {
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

/// Ein Berg, den der Pinsel auf einen Lauf wirft, bleibt heil: der Fluss endet davor und beginnt
/// dahinter neu. Ohne Pinsel wird kein Lauf zerteilt.
#[test]
fn a_mountain_dropped_on_a_river_is_not_cut_through() {
    for (name, scene) in scenes() {
        let mut input = Input::new(&scene).unwrap();
        let quality = quality::Quality::new(&scene, &input);
        let lines = network::lines(&scene, &input, &Params::default(), &mut Default::default()).unwrap();
        let before = station::build(&input, &quality, &lines, &mut Default::default());
        // So viel ragt das Gelände auf der Mittellinie höchstens über den Spiegel.
        let shaft = |input: &Input, rivers: &[Vec<Station>]| {
            let over = |s: &Station| {
                let c = [0, 1].map(|k| (s.pos[k] - input.origin[k]) / input.cell);
                input.sample(&input.h, c[0], c[1]) - s.level
            };
            rivers.iter().flatten().map(over).fold(0.0, f32::max)
        };
        assert!(shaft(&input, &before) < 1.3, "{name}: {}", shaft(&input, &before));
        let at = before[0][before[0].len() / 2];
        for j in 0..input.n {
            for i in 0..input.n {
                let p = [i, j].map(|c| c as f32 * input.cell);
                let d = (p[0] + input.origin[0] - at.pos[0]).hypot(p[1] + input.origin[1] - at.pos[1]);
                let k = j * input.n + i;
                input.h[k] += 4.0 * smoothstep(12.0 * input.cell, 0.0, d);
                input.filled[k] = input.filled[k].max(input.h[k]);
            }
        }
        let after = station::build(&input, &quality, &lines, &mut Default::default());
        assert!(shaft(&input, &after) < 1.3, "{name}: {}", shaft(&input, &after));
        let near = |s: &Station, reach: f32| (s.pos[0] - at.pos[0]).hypot(s.pos[1] - at.pos[1]) < reach * input.cell;
        assert!(!after.iter().flatten().any(|s| near(s, 4.0)), "{name}: noch Wasser im Berg");
        let ends = |s: Option<&Station>| s.is_some_and(|s| near(s, 16.0) && s.discharge >= 0.5 * at.discharge);
        assert!(after.iter().any(|r| ends(r.last())) && after.iter().any(|r| ends(r.first())), "{name}");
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
            let still = r[0].speed == 0.0;
            for s in r {
                assert!(
                    s.level >= sea - 1e-4 && s.depth > 0.0 && s.half[0] > 0.0 && s.half[1] > 0.0,
                    "{name} {k}: {s:?}"
                );
                // Altarme: ein Spiegel, keine Strömung, Verlandung als negatives Riffel.
                assert!(
                    if still { s.level == r[0].level && s.riffle < 0.0 } else { s.speed > 0.0 },
                    "{name} {k}: {s:?}"
                );
                assert!(s.tint.iter().chain(&s.trib).all(|t| (0.0..=1.0).contains(t)), "{name} {k}: {s:?}");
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
        // Ohne Blöcke: die ragen mit Absicht aus dem Wasser.
        let params = Params { res: 2048, boulders: 0.0, ..Params::default() };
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

/// Blöcke liegen nur in Schnellen und lassen das Wasser durch; Kacheln decken
/// jeden breiten Fluss, und ihre Nachbarschaft stimmt in beide Richtungen.
#[test]
fn boulders_and_simulation_tiles_are_consistent() {
    for (name, scene) in scenes() {
        let bare = fields(&scene, &Params { boulders: 0.0, ..Params::default() }).unwrap();
        let f = fields(&scene, &Params::default()).unwrap();
        let (mut wet, mut rock) = (0u32, 0u32);
        for k in 0..f.level.len() {
            let [_, shore, ..] = f.channel[k].map(from_half);
            if shore < -0.03 {
                wet += 1;
                rock += (from_half(f.channel[k][0]) < 0.0 && from_half(bare.channel[k][0]) >= 0.0) as u32;
            }
        }
        assert!((rock as f32) < 0.04 * wet as f32, "{name}: {rock} von {wet}");
        let count = |bit: u32| f.sim.iter().filter(|t| t.kind & bit != 0).count();
        println!(
            "{name}: {rock} Blocktexel von {wet} nassen; {} Kacheln ({} Fluss, {} Küste)",
            f.sim.len(),
            count(1),
            count(2)
        );
        let grid = f.res / SIM_TILE;
        for (k, t) in f.sim.iter().enumerate() {
            assert!((t.x as usize) < grid && (t.z as usize) < grid);
            for (side, back) in [(0, 1), (1, 0), (2, 3), (3, 2)] {
                if t.near[side] != u32::MAX {
                    assert_eq!(f.sim[t.near[side] as usize].near[back], k as u32, "{name}");
                }
            }
        }
        let all = rivers(&scene, &Params::default()).unwrap();
        let still = all.iter().filter(|r| r[0].speed == 0.0).count();
        println!("{name}: {} Läufe, {still} Altarme", all.len() - still);
    }
}

#[test]
fn spray_sources_follow_falls_and_cliffs() {
    for (name, scene) in scenes() {
        let f = fields(&scene, &Params { res: 512, ..Params::default() }).unwrap();
        let count = |kind: f32| f.spray.iter().filter(|e| e.kind == kind).count();
        println!("{name}: {} Fall, {} Aufschlag, {} Fels", count(0.0), count(1.0), count(2.0));
        assert!(f.spray.iter().all(|e| (0.0..=1.0).contains(&e.strength) && e.pos.iter().all(|v| v.is_finite())));
        assert!(name == "synth" || count(0.0) > 50, "{name}");
    }
}

/// Welcher Altarm Wasser führt, sagt allein die Auengeschichte: jeder offene hat welches,
/// in einer Narbe steht keines, auch nicht über die Pfützen der Sim.
#[test]
fn only_open_arms_hold_water() {
    for (name, scene) in scenes() {
        let input = Input::new(&scene).unwrap();
        let arms = crate::floodplain::visible_arms(&scene, &input, &flowing(&scene, &input).unwrap()).unwrap();
        let params = Params { res: 2048, boulders: 0.0, ..Params::default() };
        let f = fields(&scene, &params).unwrap();
        let scale = params.res as f32 / input.n as f32;
        // Anteil der Achse unter Wasser; wo heute ein Fluss, ein jüngerer Bogen oder das
        // Meer liegt, zählt sie nicht mit.
        let wet = |a: usize| {
            let (mut wet, mut all) = (0, 0);
            // Ein offener Bogen führt nur in seinen Tümpeln Wasser, nicht auf den Schwellen.
            let pools = &arms[a].pools;
            let inside = |k: usize| pools.is_empty() || pools.iter().any(|p| p.sections.contains(&k));
            for s in arms[a].sections.iter().enumerate().filter(|(k, _)| inside(*k)).map(|(_, s)| s) {
                let younger = arms[a + 1..].iter().any(|b| {
                    b.sections.iter().any(|q| super::network::dist(q.pos, s.pos) < 0.6 * (b.width + arms[a].width))
                });
                let c = s.pos.map(|v| (((v + 0.5) * scale) as usize).min(params.res - 1));
                let k = c[1] * params.res + c[0];
                let q = f.flow[c[1] / 2 * (params.res / 2) + c[0] / 2].map(from_half);
                let [depth, shore, _, _] = f.channel[k].map(from_half);
                let sea = input.sample(&input.h, s.pos[0], s.pos[1]) < input.sea + 0.03;
                if younger || sea || (shore < 0.6 && q[0].hypot(q[1]) > 0.0) {
                    continue;
                }
                let [level, lo] = f.level[k];
                let ground = input.sample(&input.h, s.pos[0], s.pos[1]).max(lo).min(level - depth);
                all += 1;
                wet += (ground < level - 0.002) as u32;
            }
            (wet, all)
        };
        let (mut open, mut marsh, mut scars, mut leaks) = (Vec::new(), Vec::new(), 0, Vec::new());
        for (k, a) in arms.iter().enumerate() {
            let (w, all) = wet(k);
            if a.fill >= oxbow::MARSH {
                scars += 1;
                if w > 0 {
                    leaks.push((a.index, a.fill, w, all));
                }
            } else {
                let mid = a.sections[a.sections.len() / 2].pos;
                let at = [0, 1].map(|c| input.origin[c] + mid[c] * input.cell);
                let list = if a.fill < oxbow::OPEN { &mut open } else { &mut marsh };
                list.push((a.index, a.fill, at, w, all));
            }
        }
        println!("{name}: offen {open:.2?}\n{name}: Sumpf {marsh:.2?}\n{name}: {scars} Narben, nass: {leaks:.2?}");
        let relict: Vec<_> = arms.iter().filter(|a| a.relict > 0.5).map(|a| a.index).collect();
        println!("{name}: Sumpf- und offene Bögen, davon Zeugen {relict:?}");
        assert!(leaks.is_empty(), "{name}: Narben mit Wasser (Nummer, Verlandung, nass, Punkte): {leaks:.2?}");
        // Jeder Tümpel hat ein Bett und einen Spiegel, also auch Wasser.
        let empty: Vec<_> = (0..arms.len())
            .filter(|&k| !arms[k].pools.is_empty())
            .map(|k| (arms[k].index, wet(k)))
            .filter(|(_, (w, all))| *all > 8 && 3 * w < *all)
            .collect();
        assert!(empty.is_empty(), "{name}: Tümpel ohne Wasser (Nummer, (nass, Punkte)): {empty:?}");
    }
}

/// Zellgröße der Ebene.
const CELL: f32 = 0.16;

/// Ebene, die nach rechts ins Meer fällt. Entlang `way` (Zellen) entwässert die Sim, wenn es einen gibt.
fn slope(way: &[[usize; 2]]) -> Input {
    let n = 128;
    let h: Vec<f32> = (0..n * n).map(|k| 3.0 - 0.025 * (k % n) as f32).collect();
    let (mut area, mut receiver) = (vec![1.0; n * n], vec![-1; n * n]);
    for w in way.windows(2) {
        area[w[0][1] * n + w[0][0]] = 12_000.0;
        receiver[w[0][1] * n + w[0][0]] = (w[1][1] * n + w[1][0]) as i32;
    }
    Input {
        n,
        cell: CELL,
        origin: [0.0; 2],
        sea: 0.0,
        filled: h.clone(),
        h,
        ice: vec![0.0; n * n],
        floodplain: vec![false; n * n],
        area,
        receiver,
        disturb: Vec::new(),
    }
}

fn line(from: [f32; 2], to: [f32; 2], q: f32) -> network::Line {
    network::resample(&[from, to], &[q; 2], 0)
}

fn built(input: &Input, lines: &[network::Line]) -> Vec<Vec<Station>> {
    station::build(input, &quality::Quality::clear(input.n), lines, &mut Default::default())
}

/// Export, in dem diese Welt mit EINEM Mäander der Sim steht.
pub(super) fn exported(input: &Input, line: &network::Line) -> Scene {
    let mut scene = crate::synth::with_delta(input.n);
    let (height, cell) = (scene.manifest.world.height_scale, scene.manifest.world.cell);
    let mut put = |name: &str, shape: &[usize], bytes: &[u8]| {
        let buffer = scene.buffers.get_mut(name).unwrap();
        (buffer.shape, buffer.bytes) = (shape.to_vec(), bytes.to_vec());
    };
    let grid = |v: &[f32], unit: f32| v.iter().map(|v| v * unit).collect::<Vec<f32>>();
    let (n, m) = (input.n, line.pts.len());
    for (name, v) in [("heights", grid(&input.h, 1.0 / height)), ("sim_area", grid(&input.area, cell * cell))] {
        put(name, &[n, n, 1], bytemuck::cast_slice(&v));
    }
    put("filled", &[n, n], bytemuck::cast_slice(&grid(&input.h, 1.0 / height)));
    put("sim_receiver", &[n, n], bytemuck::cast_slice(&input.receiver));
    put("sim_meander_cell", &[m, 2], bytemuck::cast_slice(&line.pts));
    put("sim_meander_discharge", &[m], bytemuck::cast_slice(&line.q));
    put("sim_meander_strip_starts", &[2], bytemuck::cast_slice(&[0u32, m as u32]));
    scene
}

/// Größter Abfluss, der an (x, z) (Zellen) vorbeikommt, 0 ohne Fluss.
fn flows(rivers: &[Vec<Station>], [x, z]: [f32; 2]) -> f32 {
    let near = |s: &&Station| (s.pos[0] - x * CELL).hypot(s.pos[1] - z * CELL) < 0.3;
    rivers.iter().flatten().filter(near).map(|s| s.discharge).fold(0.0, f32::max)
}

/// Mündet ein größerer Fluss in einen Lauf, der noch das Wasser von früher führt, läuft der dahinter weiter, mit beider
/// Wasser. Im Spiel endete dort sonst der ganze Fluss auf der Wiese.
#[test]
fn a_river_that_takes_in_a_larger_one_flows_on() {
    let input = slope(&[]);
    let larger = || line([60.0, 10.0], [60.0, 64.0], 9000.0);
    // Ob das Stück davor länger ist oder das dahinter.
    for x in [[5.0, 124.0], [30.0, 124.0], [5.0, 100.0]] {
        let rivers = built(&input, &[larger(), line([x[0], 64.0], [x[1], 64.0], 4000.0)]);
        let [before, after] = [flows(&rivers, [48.0, 64.0]), flows(&rivers, [75.0, 64.0])];
        assert!((before - 4000.0).abs() < 1.0 && (after - 13_000.0).abs() < 1.0, "{x:?}: {before} {after}");
    }
}

/// Speist die Sim den Lauf dort, führt er danach so viel wie sie. Ein Arm aus ihrem D8-Netz enthält das Wasser des
/// Flusses schon, der in ihm endet: Zusammengezählt war er im Spiel um die Hälfte zu groß.
#[test]
fn a_river_never_carries_more_than_the_simulation_sends() {
    let input = slope(&(5..127).map(|i| [i, 64]).collect::<Vec<_>>());
    for own in [12_000.0, 4000.0] {
        let lines = [line([60.0, 10.0], [60.0, 64.0], 9000.0), line([5.0, 64.0], [124.0, 64.0], own)];
        let rivers = built(&input, &lines);
        let [before, after] = [flows(&rivers, [48.0, 64.0]), flows(&rivers, [75.0, 64.0])];
        assert!((before - own).abs() < 1.0 && (after - 12_000.0).abs() < 1.0, "{own}: {before} {after}");
    }
    // Es zählt, was er an der Einmündung selbst führt, nicht, was er weiter unten noch aufnimmt.
    let growing = [[5.0, 64.0], [90.0, 64.0], [91.0, 64.0], [124.0, 64.0]];
    let growing = network::resample(&growing, &[4000.0, 4000.0, 8000.0, 8000.0], 0);
    let after = flows(&built(&input, &[line([60.0, 10.0], [60.0, 64.0], 9000.0), growing]), [75.0, 64.0]);
    assert!((after - 12_000.0).abs() < 1.0, "wächst stromab: {after}");
    // Auch zwei Flüsse, die am selben Ort enden, bringen zusammen nicht mehr.
    let both = [line([60.0, 10.0], [60.0, 64.0], 9000.0), line([60.0, 118.0], [60.0, 64.0], 9000.0)];
    let after = flows(&built(&input, &[&both[..], &[line([5.0, 64.0], [124.0, 64.0], 4000.0)]].concat()), [75.0, 64.0]);
    assert!((after - 12_000.0).abs() < 1.0, "zwei Zuflüsse: {after}");
}

/// Endet ein Fluss an Land, folgt er dem Abfluss der Sim bis in den nächsten.
#[test]
fn a_river_that_ends_on_land_follows_the_drainage_to_the_next() {
    let mut way: Vec<[usize; 2]> = (10..=60).map(|i| [i, 30]).collect();
    way.extend((31..=64).map(|j| [60, j]));
    way.extend((61..127).map(|i| [i, 64]));
    let lines = || [line([5.0, 64.0], [124.0, 64.0], 12_000.0), line([10.0, 30.0], [40.0, 30.0], 3000.0)];
    let rivers = built(&slope(&way), &lines());
    assert!((flows(&rivers, [55.0, 30.0]) - 3000.0).abs() < 1.0 && flows(&rivers, [60.0, 50.0]) > 2999.0);
    // Weiß die Sim von keinem Abfluss, bleibt es beim Lauf.
    assert_eq!(flows(&built(&slope(&[]), &lines()), [55.0, 30.0]), 0.0);
}

/// Hinter einem schmalen Rücken fließt ein stärkerer Bach. Der Fluss davor nimmt seinen eigenen Weg, und wo er in einer
/// Senke endet, endet er: Durch den Rücken führt keiner.
#[test]
fn a_river_does_not_break_through_a_ridge_to_a_stronger_brook() {
    let beyond: Vec<[usize; 2]> = (5..127).map(|i| [i, 34]).collect();
    let mut input = slope(&beyond);
    for i in 0..input.n {
        input.h[32 * input.n + i] += 1.5;
        input.filled[32 * input.n + i] += 1.5;
    }
    let lines = || [line([10.0, 30.0], [40.0, 30.0], 3000.0)];
    let rivers = built(&input, &lines());
    assert_eq!([flows(&rivers, [55.0, 30.0]), flows(&rivers, [55.0, 34.0])], [0.0; 2], "Senke");
    for i in 10..126 {
        let k = 30 * input.n + i;
        (input.area[k], input.receiver[k]) = (3000.0, k as i32 + 1);
    }
    let rivers = built(&input, &lines());
    assert_eq!([flows(&rivers, [55.0, 30.0]), flows(&rivers, [55.0, 34.0])], [3000.0, 0.0], "eigener Weg");
}

/// Kreuzt ein Lauf die Mündung eines größeren Flusses, endet er dort: Im Meer führt niemand etwas weiter.
#[test]
fn a_river_that_crosses_a_mouth_does_not_flow_on_into_the_sea() {
    let input = Input { sea: 0.5, ..slope(&[]) };
    let rivers = built(&input, &[line([60.0, 54.0], [99.0, 63.5], 9000.0), line([5.0, 64.0], [125.0, 64.0], 4000.0)]);
    assert_eq!([flows(&rivers, [40.0, 64.0]), flows(&rivers, [115.0, 64.0])], [4000.0, 0.0]);
}

/// Die Rinne der Sim liegt oft neben der Mittellinie. Auch dann mündet der Fluss in den nächsten, statt neben ihm her
/// bis ins Meer zu laufen.
#[test]
fn a_river_joins_the_next_one_beside_its_centre_line() {
    let mut way: Vec<[usize; 2]> = (10..=60).map(|i| [i, 30]).collect();
    way.extend((31..=62).map(|j| [60, j]));
    way.extend((61..127).map(|i| [i, 62]));
    for z in [63.4, 65.0] {
        let lines = [line([5.0, z], [124.0, z], 1000.0), line([10.0, 30.0], [40.0, 30.0], 3000.0)];
        let rivers = built(&slope(&way), &lines);
        assert_eq!(flows(&rivers, [60.0, 45.0]), 3000.0);
        assert!(flows(&rivers, [90.0, 62.0]) < 1500.0, "Doppelgerinne, z = {z}: {}", flows(&rivers, [90.0, 62.0]));
    }
}

/// Enden mehrere Flüsse in demselben Lauf, trägt er sie alle weiter, ob sie sich dort treffen oder kurz hintereinander
/// ankommen.
#[test]
fn a_river_that_takes_in_two_larger_ones_carries_both() {
    for (x, between) in [(60.0, 22_000.0), (66.0, 13_000.0)] {
        let larger = [line([60.0, 10.0], [60.0, 64.0], 9000.0), line([x, 118.0], [x, 64.0], 9000.0)];
        let [a, b] = larger;
        let rivers = built(&slope(&[]), &[a, b, line([5.0, 64.0], [124.0, 64.0], 4000.0)]);
        assert_eq!([flows(&rivers, [40.0, 64.0]), flows(&rivers, [85.0, 64.0])], [4000.0, 22_000.0], "zweiter bei {x}");
        let mut after = rivers.iter().filter(|r| r[0].discharge > 9000.0).map(|r| (r[0].pos[0] / CELL, r[0].discharge));
        assert!(after.any(|(at, q)| (at - 60.0).abs() < 3.0 && (q - between).abs() < 1.0), "zweiter bei {x}");
    }
}

/// Führt der Weg eines Flusses durch das Bett eines Bachs, nimmt er ihn auf: Zwei Spiegel lägen sonst übereinander.
#[test]
fn a_river_on_its_way_takes_the_bed_of_a_brook() {
    let mut way: Vec<[usize; 2]> = (10..=60).map(|i| [i, 30]).collect();
    way.extend((31..=64).map(|j| [60, j]));
    way.extend((61..127).map(|i| [i, 64]));
    let lines = [line([10.0, 30.0], [40.0, 30.0], 3000.0), line([5.0, 64.0], [124.0, 64.0], 500.0)];
    let rivers = built(&slope(&way), &lines);
    assert_eq!([flows(&rivers, [40.0, 64.0]), flows(&rivers, [90.0, 64.0])], [500.0, 3000.0]);
    let near = |r: &&Vec<Station>| r.iter().any(|s| (s.pos[0] / CELL - 90.0).abs() < 1.0 && s.pos[1] / CELL > 60.0);
    assert_eq!(rivers.iter().filter(near).count(), 1, "zwei Läufe in einem Bett");
}

/// Treffen sich die Wege zweier Flüsse vor dem nächsten, führt das gemeinsame Stück das Wasser beider.
#[test]
fn two_rivers_that_meet_on_their_way_flow_on_together() {
    let mut way: Vec<[usize; 2]> = (10..=60).map(|i| [i, 30]).collect();
    way.extend((31..=90).map(|j| [60, j]));
    way.extend((61..127).map(|i| [i, 90]));
    let mut input = slope(&way);
    for i in 10..60 {
        (input.area[50 * input.n + i], input.receiver[50 * input.n + i]) = (12_000.0, (50 * input.n + i + 1) as i32);
    }
    let [first, second] = [line([10.0, 30.0], [40.0, 30.0], 3000.0), line([10.0, 50.0], [40.0, 50.0], 2000.0)];
    for lines in [[first.clone(), second.clone()], [second, first]] {
        let rivers = built(&input, &lines);
        assert_eq!([flows(&rivers, [60.0, 42.0]), flows(&rivers, [60.0, 75.0])], [3000.0, 5000.0]);
    }
}

/// Enden ein Fluss und sein Zubringer am selben Ort, führt der Weg beide in den nächsten Fluss, nicht in den Zubringer
/// zurück: Im Spiel fehlte sonst das letzte Stück vor der Mündung.
#[test]
fn a_river_does_not_flow_back_into_a_tributary_that_ends_with_it() {
    let mut way: Vec<[usize; 2]> = (10..=90).map(|j| [60, j]).collect();
    way.extend((61..127).map(|i| [i, 90]));
    let [river, brook] = [line([60.0, 10.0], [60.0, 40.0], 9000.0), line([75.0, 55.0], [60.0, 40.0], 2000.0)];
    let next = line([5.0, 90.0], [124.0, 90.0], 12_000.0);
    for lines in [[next.clone(), river.clone(), brook.clone()], [next, brook, river]] {
        let rivers = built(&slope(&way), &lines);
        assert_eq!([flows(&rivers, [60.0, 60.0]), flows(&rivers, [60.0, 80.0])], [11_000.0; 2]);
    }
}

/// Mündet der Zubringer etwas oberhalb des Endes in den Fluss, gilt dasselbe: Ihr Wasser liefe im Kreis.
#[test]
fn a_river_does_not_flow_back_into_its_own_tributary() {
    // Das Wasser geht vom Ende des Flusses schräg über den Zubringer hinweg.
    let mut way: Vec<[usize; 2]> = (10..=42).map(|j| [60, j]).collect();
    way.extend((1..=6).map(|i| [60 + i, 42 + i]));
    way.extend((49..=90).map(|j| [66, j]));
    way.extend((67..127).map(|i| [i, 90]));
    let [river, brook] = [line([60.0, 10.0], [60.0, 40.0], 9000.0), line([75.0, 55.0], [60.0, 36.5], 2000.0)];
    let next = line([5.0, 90.0], [124.0, 90.0], 12_000.0);
    for lines in [[next.clone(), river.clone(), brook.clone()], [next, brook, river]] {
        let rivers = built(&slope(&way), &lines);
        assert!(flows(&rivers, [66.0, 70.0]) >= 9000.0, "hinter der Mündung fehlt der Fluss");
    }
}

/// D8-Weg entlang `z` = 30 bis `x`, dann hinab und auf `z` = 90 ins Meer, dazu ein Fluss, der im alten Bett geradeaus
/// weiterläuft und bei `end` auf der Wiese endet.
fn left_behind(x: usize, end: f32) -> (Input, network::Line) {
    let mut way: Vec<[usize; 2]> = (5..=x).map(|i| [i, 30]).collect();
    way.extend((31..=90).map(|j| [x, j]));
    way.extend((x + 1..123).map(|i| [i, 90]));
    (slope(&way), line([5.0, 30.0], [end, 30.0], 9000.0))
}

/// Ein Fluss, den sein Wasser verlassen hat, biegt dort ab, wo es ihn verlässt: kein volles Bett bis zum alten Ende,
/// kein Weg im eigenen Bett zurück.
#[test]
fn a_river_leaves_its_bed_where_its_water_does() {
    let (input, river) = left_behind(50, 90.0);
    // Der schmale Arm, den `network::branches` an einem Durchbruch zeichnet, trägt dann den ganzen Fluss.
    let arm = network::resample(&[[50.0, 32.0], [50.0, 90.0], [124.0, 90.0]], &[900.0; 3], 0);
    for lines in [vec![river.clone()], vec![river.clone(), arm.clone()]] {
        let rivers = built(&input, &lines);
        assert_eq!([flows(&rivers, [62.0, 30.0]), flows(&rivers, [88.0, 30.0])], [0.0; 2], "altes Bett");
        assert!(flows(&rivers, [30.0, 30.0]) == 9000.0 && flows(&rivers, [50.0, 60.0]) >= 9000.0, "{}", lines.len());
        assert!(flows(&rivers, [100.0, 90.0]) >= 9000.0);
        let runs: Vec<_> = rivers.iter().map(|r| (r[0].pos, r[r.len() - 1].pos, r[0].discharge)).collect();
        assert_eq!(runs.len(), 1, "ein Fluss, ein Lauf: {runs:?}");
    }
    // Endet er schon am Abzweig, trägt ihn der Arm ebenso.
    let rivers = built(&input, &[line([5.0, 30.0], [50.0, 30.0], 9000.0), arm]);
    assert!(flows(&rivers, [100.0, 90.0]) >= 9000.0, "{}", flows(&rivers, [100.0, 90.0]));
}

/// Läuft die Zeit, wartet der Fluss, ob sein Wasser fortbleibt. Übernimmt das Spiel denselben Stand noch einmal, wartet er
/// weiter, auch wenn der Spieler anderswo gräbt oder an seinem Abzweig vor Jahrhunderten gegraben hat. Erst ein neuer
/// Strich dort oder in seinem alten Bett gilt sofort.
#[test]
fn a_stroke_elsewhere_does_not_turn_a_waiting_river() {
    let (input, river) = left_behind(50, 90.0);
    /// Störung: Mitte (Zellen) und Stärke.
    type Spot = ([usize; 2], f32);
    let disturb = |spots: &[Spot]| {
        let mut out = vec![0.0f32; input.n * input.n];
        for &([i, j], much) in spots {
            (j - 1..=j + 1).for_each(|j| (i - 1..=i + 1).for_each(|i| out[j * input.n + i] = much));
        }
        out
    };
    let (branch, bed, far) = ([50, 40], [70, 30], [100, 110]);
    // Die alte Spur am Abzweig liegt seit dem ersten Stand, in dem noch alles im Bett lief.
    let turns = |old: f32, states: &[(f64, &[Spot])]| {
        let mut past = station::Left::default();
        past.next(500.0, &disturb(&[(branch, old)]));
        let turned = states.iter().map(|&(year, spots)| {
            let trace = (branch, old * (-(year - 500.0) / 1200.0).exp() as f32);
            let input = Input { disturb: disturb(&[&[trace], spots].concat()), ..input.clone() };
            past.next(year, &input.disturb);
            let quality = quality::Quality::clear(input.n);
            let rivers = station::build(&input, &quality, std::slice::from_ref(&river), &mut past);
            flows(&rivers, [88.0, 30.0]) == 0.0
        });
        turned.collect::<Vec<_>>()
    };
    for old in [0.0, 0.9] {
        let states: [(f64, &[Spot]); 4] = [(600.0, &[]), (600.0, &[]), (600.0, &[(far, 0.5)]), (700.0, &[(far, 0.4)])];
        assert_eq!(turns(old, &states), [false; 4], "alte Spur {old}");
        assert_eq!(turns(old, &[(600.0, &[]), (760.0, &[])]), [false, true], "bleibt fort, alte Spur {old}");
        let beside = [52, 45];
        for (at, what) in
            [(branch, "am Abzweig gegraben"), (beside, "dicht neben dem neuen Weg"), (bed, "Damm im alten Bett")]
        {
            assert_eq!(turns(old, &[(600.0, &[]), (600.0, &[(at, 1.0)])]), [false, true], "{what}, alte Spur {old}");
        }
    }
}

/// Dasselbe Warten durch den ganzen Weg vom Export bis zum gezeichneten Fluss.
#[test]
fn a_river_waits_at_its_old_end_in_the_game() {
    let (input, river) = left_behind(50, 90.0);
    let scene = exported(&input, &river);
    let mut past = station::Left::default();
    past.next(500.0, &[]);
    let there = [600.0, 760.0].map(|year| {
        past.next(year, &[]);
        flows(&running(&scene, &input, &Params::default(), &mut past).unwrap().1, [86.0, 30.0]) > 0.0
    });
    assert_eq!(there, [true, false]);
}

/// Führt die Sim noch ein Drittel seines Wassers, bleibt der Fluss in seinem Bett.
#[test]
fn a_river_stays_in_its_bed_while_the_simulation_feeds_it() {
    let (mut input, river) = left_behind(50, 80.0);
    for i in 51..126 {
        (input.area[30 * input.n + i], input.receiver[30 * input.n + i]) = (3000.0, (30 * input.n + i + 1) as i32);
    }
    let rivers = built(&input, &[river]);
    assert_eq!([flows(&rivers, [70.0, 30.0]), flows(&rivers, [110.0, 30.0])], [9000.0; 2]);
}

/// Speist die Sim das alte Bett weiter unten neu, fließt dort so viel, wie sie hat, nicht noch einmal der ganze Fluss.
/// Dazwischen liegt ein Berg, an dem der Lauf endet.
#[test]
fn an_old_bed_carries_only_the_water_it_still_gets() {
    let (mut input, river) = left_behind(40, 124.0);
    for j in 24..37 {
        for i in 56..60 {
            input.h[j * input.n + i] += 3.0;
            input.filled[j * input.n + i] += 3.0;
        }
    }
    for i in 75..126 {
        (input.area[30 * input.n + i], input.receiver[30 * input.n + i]) = (3500.0, (30 * input.n + i + 1) as i32);
    }
    let rivers = built(&input, &[river]);
    assert_eq!([flows(&rivers, [50.0, 30.0]), flows(&rivers, [66.0, 30.0])], [0.0; 2], "trocken");
    assert!((flows(&rivers, [110.0, 30.0]) - 3500.0).abs() < 1.0, "{}", flows(&rivers, [110.0, 30.0]));
    assert!(flows(&rivers, [40.0, 60.0]) >= 9000.0);
}

/// Verlässt das Wasser einen Fluss zweimal, vor dem Berg und in dem Stück dahinter, biegen beide Stücke ab, jedes an
/// seiner Stelle.
#[test]
fn both_parts_of_a_river_follow_their_own_water() {
    let (mut input, river) = left_behind(40, 112.0);
    let n = input.n;
    for j in 24..37 {
        for i in 56..60 {
            input.h[j * n + i] += 3.0;
            input.filled[j * n + i] += 3.0;
        }
    }
    // Hinter dem Berg wieder Wasser, das bei 92 nach oben ins Meer davonläuft.
    let mut way: Vec<[usize; 2]> = (72..=92).map(|i| [i, 30]).collect();
    way.extend((5..30).rev().map(|j| [92, j]));
    way.extend((93..126).map(|i| [i, 5]));
    for w in way.windows(2) {
        let [a, b] = [w[0], w[1]].map(|[i, j]| j * n + i);
        (input.area[a], input.receiver[a]) = (3500.0, b as i32);
    }
    let rivers = built(&input, &[river]);
    assert_eq!([flows(&rivers, [50.0, 30.0]), flows(&rivers, [104.0, 30.0])], [0.0; 2], "trocken");
    assert!(flows(&rivers, [40.0, 60.0]) >= 9000.0, "oben: {}", flows(&rivers, [40.0, 60.0]));
    let below = [flows(&rivers, [82.0, 30.0]), flows(&rivers, [92.0, 18.0])];
    assert!(below.iter().all(|q| (q - 3500.0).abs() < 1.0), "unten: {below:?}");
}

/// Einen Fluss, den die Sim nirgends speist, übernimmt auch ein schmaler Arm nicht: Es gäbe keine Stelle zum Abbiegen,
/// er verschwände ganz.
#[test]
fn a_river_the_simulation_never_fed_stays_beside_an_arm() {
    let way: Vec<[usize; 2]> = (5..123).map(|i| [i, 110]).collect();
    let arm = network::resample(&[[62.0, 66.0], [62.0, 90.0], [124.0, 90.0]], &[950.0; 3], 0);
    let rivers = built(&slope(&way), &[line([5.0, 64.0], [60.0, 64.0], 9000.0), arm]);
    assert_eq!(flows(&rivers, [30.0, 64.0]), 9000.0);
}

/// Erreicht ein Fluss auf seinem neuen Weg einen anderen kurz vor dessen Mündung ins Meer, mündet er in ihn, statt
/// neben ihm her zu laufen.
#[test]
fn a_turned_river_joins_another_just_before_the_sea() {
    let mut way: Vec<[usize; 2]> = (5..=40).map(|i| [i, 30]).collect();
    way.extend((31..=45).map(|j| [40, j]));
    way.extend((41..=66).map(|i| [i, 45]));
    way.extend((46..=60).map(|j| [66, j]));
    way.extend((67..90).map(|i| [i, 60]));
    let input = Input { sea: 1.0, ..slope(&way) };
    let end = [60.0, 30.0];
    let runs = vec![line([5.0, 30.0], end, 9000.0), line([20.0, 60.0], [70.0, 60.0], 2000.0)];
    let last = *network::turn_off(&input, runs, &[(0, end)])[0].pts.last().unwrap();
    assert!(network::dist(last, [66.0, 60.0]) < 1.5, "endet bei {last:?}");
}

/// Lagert ein Fluss einen Strand vor sich ab, läuft er darüber bis ins Meer.
#[test]
fn a_river_crosses_its_beach_to_the_sea() {
    let way: Vec<[usize; 2]> = (5..127).map(|i| [i, 64]).collect();
    // Das Meer beginnt bei 112, der Strand bei 102.
    let input = Input { sea: 0.2, ..slope(&way) };
    let rivers = built(&input, &[line([5.0, 64.0], [104.0, 64.0], 9000.0)]);
    let end = rivers[0].last().unwrap();
    let h = input.sample(&input.h, end.pos[0] / CELL, end.pos[1] / CELL);
    assert!(h < input.sea, "endet {:.1} Zellen vor dem Meer", (h - input.sea) / 0.025);
}

/// Ist das flache Land davor breit, führt ihn der D8-Weg der Sim darüber. Im Spiel endete ein großer Fluss sonst
/// dreißig Zellen vor dem Meer in der Wiese.
#[test]
fn a_river_crosses_a_wide_plain_to_the_sea() {
    let way: Vec<[usize; 2]> = (5..127).map(|i| [i, 64]).collect();
    let mut input = Input { sea: 0.2, ..slope(&way) };
    // Ab 70 steht das Land nur noch 0,1 über dem Meer, das bei 112 beginnt.
    for k in (0..input.h.len()).filter(|k| (70..112).contains(&(k % input.n))) {
        input.h[k] = 0.3;
        input.filled[k] = 0.3;
    }
    let rivers = built(&input, &[line([5.0, 64.0], [76.0, 64.0], 9000.0)]);
    let missing: Vec<usize> = (70..112).filter(|&i| flows(&rivers, [i as f32, 64.0]) < 9000.0).collect();
    assert!(missing.is_empty(), "kein Fluss bei {missing:?}");
}

/// Mündet er in eine schmale Bucht, reicht er im Bild bis an ihr anderes Ufer. Von dort läuft keiner zurück.
#[test]
fn a_river_that_crosses_an_inlet_does_not_turn_back() {
    // Die Rinne der Sim liegt zwei Zellen neben dem Fluss.
    let way: Vec<[usize; 2]> = (5..=82).map(|i| [i, 62]).collect();
    let mut input = Input { sea: 0.2, ..slope(&way) };
    for k in 0..input.h.len() {
        match k % input.n {
            80 => input.h[k] = 0.1,
            70..112 => input.h[k] = 0.3,
            _ => continue,
        }
        input.filled[k] = input.h[k];
    }
    let ends = |input: &Input, q: f32| -> Vec<_> {
        let rivers = built(input, &[line([5.0, 64.0], [80.0, 64.0], q)]);
        rivers.iter().map(|r| [r[0].pos[0] / CELL, r[r.len() - 1].pos[0] / CELL]).collect()
    };
    let across = |rivers: &[[f32; 2]], bank: usize| rivers.len() == 1 && rivers[0][1] > bank as f32;
    let rivers = ends(&input, 2250.0);
    assert!(across(&rivers, 83), "{rivers:?}");
    // Die Rinne des Flusses endet an seinem Ufer.
    (76..=82).for_each(|x| input.area[62 * input.n + x] = 1.0);
    // Auch nicht mit einem Bach, der drüben neben ihm oder ein Stück weiter in die Bucht mündet. Ein großer Fluss reicht
    // weiter hinüber.
    for (q, bank) in [(2250.0, 83), (9000.0, 86)] {
        for mouth in [64, 67] {
            let mut input = input.clone();
            let mut brook: Vec<[usize; 2]> = (mouth + 1..90).rev().map(|z| [bank, z]).collect();
            brook.extend((80..bank).rev().map(|x| [x, mouth]));
            for w in brook.windows(2) {
                let [from, to] = [w[0], w[1]].map(|[x, z]| z * input.n + x);
                (input.area[from], input.receiver[from]) = (4000.0, to as i32);
            }
            let rivers = ends(&input, q);
            assert!(across(&rivers, bank), "Abfluss {q}, Mündung bei {mouth}: {rivers:?}");
        }
    }
}

/// Endet er kurz vor einer steilen Küste, läuft er die letzten Zellen bis ins Meer.
#[test]
fn a_river_reaches_the_sea_below_a_steep_shore() {
    let way: Vec<[usize; 2]> = (5..127).map(|i| [i, 64]).collect();
    let mut input = Input { sea: 0.2, ..slope(&way) };
    for k in 0..input.h.len() {
        input.h[k] = if k % input.n < 100 { input.h[k].max(0.6) } else { 0.0 };
        input.filled[k] = input.h[k].max(input.sea);
    }
    for end in [95.5, 96.0, 97.0] {
        let rivers = built(&input, &[line([5.0, 64.0], [end, 64.0], 9000.0)]);
        // Kein Stück läuft zurück, und das letzte endet im Meer, das bei 100 beginnt.
        assert!(rivers.iter().all(|r| r.is_sorted_by(|a, b| a.pos[0] < b.pos[0])), "von {end}: läuft zurück");
        let last = rivers.iter().map(|r| r[r.len() - 1].pos[0] / CELL).fold(0.0, f32::max);
        assert!(last > 100.0, "von {end}: endet bei {last}");
    }
}

/// Zweigt mitten aus einem Fluss ein größerer Arm ab, bleibt der Oberlauf, der ihn speist, auch wenn unterhalb das
/// längere Stück liegt.
#[test]
fn a_river_keeps_its_upper_part_above_a_larger_arm() {
    let river = line([5.0, 64.0], [120.0, 64.0], 3000.0);
    let arm = line([40.0, 64.0], [60.0, 110.0], 9000.0);
    let rivers = built(&slope(&[]), &[arm, river]);
    for x in [10.0, 20.0, 30.0, 80.0, 110.0] {
        assert!(flows(&rivers, [x, 64.0]) >= 3000.0, "kein Fluss bei {x}");
    }
}

/// Auch ein kurzer Anschluss führt weiter: Ein Bach, der über das Ende des Flusses läuft, trägt dessen Wasser nicht noch
/// einmal daneben her.
#[test]
fn a_brook_does_not_carry_a_river_that_flows_on_over_a_short_way() {
    let way: Vec<[usize; 2]> = (40..=47).map(|i| [i, 64]).collect();
    let next = line([45.6, 10.0], [45.6, 120.0], 9000.0);
    let lines = [next, line([5.0, 64.0], [40.0, 64.0], 3000.0), line([40.0, 30.0], [40.0, 100.0], 500.0)];
    let rivers = built(&slope(&way), &lines);
    assert!(flows(&rivers, [43.0, 64.0]) >= 3000.0, "der Fluss endet auf der Wiese");
    assert!(flows(&rivers, [40.0, 90.0]) <= 500.0, "der Bach führt den Fluss noch einmal");
}

/// Künstliche Welt, deren Fluss von Stand zu Stand nach +x rückt. Flussab bis z = −5 steht dort eine Wand, dahinter ein
/// sanfter Hang, der bleibt.
struct Undercut {
    dir: std::path::PathBuf,
    /// Mittellinie des ersten Stands (Zellen).
    nodes: Vec<f32>,
    world: crate::World,
}

/// Ein Feld über der Welt (xz), Welteinheiten.
type Over<'a> = &'a dyn Fn(f32, f32) -> f32;

impl Undercut {
    const N: usize = 256;
    /// So weit (Welt) rückt der Fluss je Stand.
    const BY: f32 = 1.6;

    fn new(name: &str) -> Undercut {
        let dir = std::env::temp_dir().join(format!("rr-undercut-{name}-{}", std::process::id()));
        crate::synth::write(&dir, Self::N).unwrap();
        let scene = Scene::load(&dir).unwrap();
        let nodes = scene.buffer("sim_meander_cell").unwrap().f32s().unwrap();
        Undercut { dir, nodes, world: scene.manifest.world }
    }

    /// Mitte des Flusses im ersten Stand, in der Zeile `z`.
    fn middle(&self, z: f32) -> f32 {
        let (j, nodes) = ((z - self.world.grid_origin[1]) / self.world.cell, self.nodes.as_chunks::<2>().0);
        let next = nodes.iter().position(|c| c[1] > j).unwrap_or(nodes.len() - 1).max(1);
        let ([x0, z0], [x1, z1]) = (nodes[next - 1], nodes[next]);
        self.world.grid_origin[0] + self.world.cell * lerp(x0, x1, ((j - z0) / (z1 - z0)).clamp(0.0, 1.0))
    }

    /// Der Fluss um `by` gerückt, das Land dazu, von Hand um `hand` verändert. `told`: Puffer mit Strichen.
    fn state(&self, year: f64, by: f32, hand: Over, told: &[(&str, Over)]) -> Scene {
        let mut scene = Scene::load(&self.dir).unwrap();
        let w = &self.world;
        scene.manifest.world.year = year;
        let over = |f: Over| -> Vec<u8> {
            let at = |k: usize, c: usize| w.grid_origin[c] + w.cell * k as f32;
            let field: Vec<f32> = (0..Self::N * Self::N).map(|k| f(at(k % Self::N, 0), at(k / Self::N, 1))).collect();
            bytemuck::cast_slice(&field).to_vec()
        };
        let height = |x: f32, z: f32| {
            let d = x - self.middle(z);
            let wall = 3.0 * smoothstep(1.2, 2.0, d - by) * smoothstep(-4.0, -6.0, z);
            let hill = 0.25 * d.clamp(-3.0, 6.0) * smoothstep(-2.0, 0.0, z);
            (2.4 - 0.168 * z + wall + hill + hand(x, z)) / w.height_scale
        };
        // So viel Abfluss, dass der Fluss überall bis an den Fuß der Wand reicht.
        let discharge = scene.buffer("sim_meander_discharge").unwrap().f32s().unwrap();
        let discharge: Vec<f32> = discharge.iter().map(|q| 12.0 * q).collect();
        let nodes: Vec<f32> = self.nodes.as_chunks::<2>().0.iter().flat_map(|c| [c[0] + by / w.cell, c[1]]).collect();
        for (name, bytes) in [
            ("heights", over(&height)),
            ("filled", over(&height)),
            ("sim_meander_discharge", bytemuck::cast_slice(&discharge).to_vec()),
            ("sim_meander_cell", bytemuck::cast_slice(&nodes).to_vec()),
        ] {
            scene.buffers.get_mut(name).unwrap().bytes = bytes;
        }
        for (name, field) in told {
            let buffer = crate::Buffer { name: (*name).into(), bytes: over(field), ..scene.buffers["heights"].clone() };
            scene.buffers.insert((*name).into(), buffer);
        }
        scene
    }

    /// Versatz und Ankunft `d` neben der ersten Mitte im Übergang in den letzten dieser Stände.
    fn arrives<'a>(&'a self, states: &[Scene]) -> impl Fn(f32, f32) -> (f32, f32) + use<'a> {
        let (params, mut memory) = (Params { res: 1024, ..Default::default() }, Default::default());
        let fields = states.iter().map(|s| fields_with_floodplain(s, &params, &mut memory).unwrap().0.opening);
        let opening = fields.last().unwrap();
        move |d, z| {
            let t = |v: f32, c: usize| (((v - self.world.grid_origin[c]) / self.world.cell + 0.5) * 2.0) as usize;
            let drift = opening.drift[t(z, 1) * opening.size + t(self.middle(z) + d, 0)].map(from_half);
            (drift[0], drift[2])
        }
    }
}

impl Drop for Undercut {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const NOTHING: Over = &|_, _| 0.0;
/// Orte an der Wand: neben der ersten Mitte des Flusses, und z.
const WALL: [(f32, f32); 9] = [
    (2.0, -16.0),
    (2.6, -16.0),
    (3.2, -16.0),
    (2.0, -13.0),
    (2.6, -13.0),
    (3.2, -13.0),
    (2.0, -9.0),
    (2.6, -9.0),
    (3.2, -9.0),
];

/// Rückt ein Fluss von einem Weltstand zum nächsten gegen einen Hang, kommt dessen Kante überall an, auch wohin das Ufer
/// nie kommt. Jeder weitere Stand misst sich am vorigen, nicht am ersten.
#[test]
fn a_wall_retreats_from_one_world_state_to_the_next() {
    let world = Undercut::new("wand");
    let state = |k: usize| world.state(220.0 * k as f64, Undercut::BY * k as f32, NOTHING, &[]);
    let first = world.arrives(&[state(0), state(1)]);
    for (d, z) in WALL {
        let (by, when) = first(d, z);
        assert!(by > 0.5 && when < 1.0, "Wand {d} neben dem Fluss, z = {z}: rückt um {by}, Kante bei {when}");
    }
    let (long, short) = (world.arrives(&[state(0), state(1), state(2)]), world.arrives(&[state(1), state(2)]));
    for (d, z) in WALL.map(|(d, z)| (d + Undercut::BY, z)) {
        let [(by, when), (_, alone)] = [long(d, z), short(d, z)];
        assert!(by > 0.5 && when < 1.0 && (when - alone).abs() < 0.02, "({d}, {z}): Kante bei {when} statt {alone}");
    }
}

/// Was Striche seit dem vorigen Stand bewegt haben, hat kein Fluss untergraben: Eine Grube neben ihm ist keine Wand, und
/// aufgeschüttetes Land versteckt keine.
#[test]
fn strokes_neither_make_nor_hide_a_wall() {
    let world = Undercut::new("strich");
    const PIT: (f32, f32) = (3.4, 5.0);
    let pit = |x: f32, z: f32| smoothstep(0.3, 0.8, (x - world.middle(PIT.1) - PIT.0).hypot(z - PIT.1)) - 1.0;
    let raised = |_: f32, z: f32| 3.0 * smoothstep(-5.0, -7.0, z);
    let next = |hand: Over, told: &[(&str, Over)]| world.state(220.0, Undercut::BY, hand, told);
    let after = |state: Scene| world.arrives(&[world.state(0.0, 0.0, NOTHING, &[]), state]);
    let plain = after(next(NOTHING, &[]));
    let bank = plain(PIT.0, PIT.1).1;
    assert!(bank > 1.3, "neben der Wand kommt schon das Ufer an: {bank}");
    let untold = after(next(&pit, &[]))(PIT.0, PIT.1).1;
    assert!(untold < 1.0, "der Test gräbt nicht tief genug: {untold}");
    // Auch wenn ein Stand dazwischen, in der Pause, die Grube schon kennt.
    let paused =
        [world.state(0.0, 0.0, NOTHING, &[]), world.state(0.0, 0.0, &pit, &[("struck", &pit)]), next(&pit, &[])];
    for dug in [after(next(&pit, &[("struck", &pit)])), world.arrives(&paused)] {
        let when = dug(PIT.0, PIT.1).1;
        assert!((when - bank).abs() < 0.1, "die Grube bricht bei {when} ab, das Ufer kommt bei {bank}");
    }
    let hidden = after(next(&raised, &[]));
    assert!(WALL.iter().any(|&(d, z)| (hidden(d, z).1 - plain(d, z).1).abs() > 0.2), "der Test hebt nicht genug");
    // Gegraben und wieder aufgefüllt bleibt nur der Abtrag.
    for same in [after(next(&raised, &[("struck", &raised)])), after(next(NOTHING, &[("cut", &raised)]))] {
        for (d, z) in WALL {
            let [when, edge] = [same(d, z).1, plain(d, z).1];
            assert!((when - edge).abs() < 0.05, "({d}, {z}): Kante bei {when} statt {edge}");
        }
    }
}
