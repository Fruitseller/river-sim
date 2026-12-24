//! Wächter an der Aue mit bekannter Geschichte (`demo`); der Vertrag mit dem Wasser
//! und die Lesbarkeit (`check`) mit `RR_EXPORT_ROOT=<ordner>` auch an der echten
//! Welt `1337-*`. Zahlen in Klammern: gemessen, 2026-12-22.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use super::demo::{self, CELL, N, PACE, WIDTH, YEAR};
use super::read::{self, Aue, aue_at, from_half};
use super::*;

/// Szene mit Altersstufen von einer Dreiviertelzelle, wie die Sim sie stempelt.
fn world() -> &'static (Scene, AueFields) {
    static WORLD: OnceLock<(Scene, AueFields)> = OnceLock::new();
    WORLD.get_or_init(|| {
        let scene = demo::scene(0.75).unwrap();
        let f = fields(&scene).unwrap();
        (scene, f)
    })
}

/// Lesen an Zellkoordinaten.
fn at(p: [f32; 2]) -> Aue {
    let (scene, f) = world();
    aue_at(f, demo::world(scene, p), 0.0)
}

/// Zellen mit Bank, deren Umkreis (`margin` Zellen) ganz zu derselben Fläche gehört.
fn interior(unit: u8, margin: i32) -> Vec<[f32; 2]> {
    let age = world().0.buffer("sim_barAge").unwrap().f32s().unwrap();
    let mut out = Vec::new();
    for j in margin..N as i32 - margin {
        for i in margin..N as i32 - margin {
            let same = (-margin..=margin).all(|b| {
                (-margin..=margin).all(|a| {
                    let k = (j + b) as usize * N + (i + a) as usize;
                    age[k] >= 0.0 && demo::unit([(i + a) as f32, (j + b) as f32]) == unit
                })
            });
            if same {
                out.push([i as f32, j as f32]);
            }
        }
    }
    assert!(out.len() > 100, "Fläche {unit}: nur {} Zellen", out.len());
    out
}

fn correlation(v: &[(f32, f32)]) -> f32 {
    let n = v.len() as f64;
    let mean = |f: fn(&(f32, f32)) -> f32| v.iter().map(|p| f(p) as f64).sum::<f64>() / n;
    let (a, b) = (mean(|p| p.0), mean(|p| p.1));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for p in v {
        let (x, y) = (p.0 as f64 - a, p.1 as f64 - b);
        (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
    }
    (ab / (aa * bb).sqrt()) as f32
}

fn quantile(mut v: Vec<f32>, q: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * q) as usize]
}

#[test]
fn buffers_have_the_documented_size_and_range() {
    let (_, f) = world();
    assert_eq!(f.res, 2 * N);
    assert_eq!((f.time.len(), f.form.len()), (f.res * f.res, 2 * f.res * f.res));
    assert_eq!(f.chron.len(), CHRON_SIZE[0] * CHRON_SIZE[1]);
    assert_eq!(size_of_val(&f.time[0]), 16, "Rgba32Float");
    assert_eq!(size_of_val(&f.form[0]), 8, "Rgba16Float");
    for more in &f.form[f.res * f.res..] {
        let [run, set, bank, cut] = more.map(from_half);
        assert!((0.0..=1.2).contains(&run) && (0.0..=1.0).contains(&set), "{more:?}");
        assert!(bank.abs() <= 1.0 && (0.0..=1.0).contains(&cut), "{more:?}");
    }
    for (t, g) in f.time.iter().zip(&f.form) {
        assert!(t.iter().all(|v| v.is_finite()) && t[0] <= YEAR && t[1] >= 0.0 && t[2].abs() <= 1.0, "{t:?}");
        let [form, q, fill, on] = g.map(from_half);
        assert!(form.abs() <= 0.4 && (0.0..=4.0).contains(&q) && (0.0..=1.0).contains(&on), "{g:?}");
        assert!(fill == -1.0 || (0.0..=1.0).contains(&fill), "{fill}");
    }
}

#[test]
fn same_scene_gives_the_same_bits() {
    let (scene, a) = world();
    let b = fields(scene).unwrap();
    let bits = |v: &[[f32; 4]]| v.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert!(bits(&a.time) == bits(&b.time) && a.form == b.form && bits(&a.chron) == bits(&b.chron));
}

/// Je Lappen: Uferlinien von jung nach alt, im Mittel gut eine halbe Kanalbreite
/// auseinander, aber ungleich weit und ungleich hoch.
#[test]
fn shores_are_irregular_like_floods() {
    let info = &world().1.info;
    let (mut gaps, mut hubs) = (Vec::new(), Vec::new());
    for l in info.lobes.iter().filter(|l| l.shores.len() > 1) {
        assert!(l.shores.windows(2).all(|w| w[1].year < w[0].year && w[1].way > w[0].way), "{l:?}");
        gaps.extend(l.shores.windows(2).map(|w| w[1].way - w[0].way));
        hubs.extend(l.shores.iter().map(|s| s.hub));
    }
    let spread = |v: &[f32]| {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        (mean, (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt() / mean)
    };
    let ((gap, uneven), (_, heights)) = (spread(&gaps), spread(&hubs));
    println!("{} Abstände, Mittel {gap:.2} b, Streuung {uneven:.2}, Höhe {heights:.2}", gaps.len());
    assert!((0.4..0.7).contains(&gap) && uneven > 0.35 && heights > 0.35, "{gap} {uneven} {heights}");
    assert!(gaps.iter().all(|g| (0.15..=2.7).contains(g)), "{gaps:?}");
}

/// Stand das Ufer lange, steht dort ein hoher Wall; wanderte es schnell, liegen die
/// Wälle weiter auseinander und bleiben flacher.
#[test]
fn slow_banks_build_high_walls_and_fast_ones_wide_spacing() {
    // Alter und Steigung: erst schnell (50 J./Zelle), dann langsam (400), je 30 Zellen.
    let samples = (0..6000)
        .map(|k| {
            let x = k as f32 / 100.0;
            if x < 30.0 { [50.0 * x, 50.0] } else { [1500.0 + 400.0 * (x - 30.0), 400.0] }
        })
        .collect::<Vec<_>>();
    let mean = |v: Vec<f32>| v.iter().sum::<f32>() / v.len() as f32;
    let (mut gap, mut hub) = ([Vec::new(), Vec::new()], [Vec::new(), Vec::new()]);
    for seed in 0..40 {
        let w = shores::walls(samples.clone(), 100.0 / 6.0, 6.0, 20_000.0 + 977.0 * seed as f32);
        assert!((w.travel - 10.0).abs() < 1.5, "{}", w.travel);
        for s in w.at.windows(2) {
            let slow = usize::from(s[1].way > 0.5 * w.travel);
            gap[slow].push(s[1].way - s[0].way);
            hub[slow].push(s[1].hub);
        }
    }
    let ([a, b], [c, d]) = (gap.map(mean), hub.map(mean));
    println!("Abstand schnell {a:.2}, langsam {b:.2}; Höhe schnell {c:.2}, langsam {d:.2}");
    assert!(a > 1.5 * b && d > 1.5 * c);
}

/// Wandert das Ufer weiter, bleibt jeder alte Wall, wo und wie hoch er ist: nur am jungen
/// Ende kommen neue dazu.
#[test]
fn walls_stay_when_the_world_moves_on() {
    // 25 Zellen Weg mit 200 Jahren je Zelle, heute und 1000 Jahre (fünf Zellen) später.
    let bank = |cells: f32| (0..(100.0 * cells) as usize).map(|k| [2.0 * k as f32, 200.0]).collect::<Vec<_>>();
    let (then, now) =
        (shores::walls(bank(25.0), 100.0 / 6.0, 6.0, 20_000.0), shores::walls(bank(30.0), 100.0 / 6.0, 6.0, 21_000.0));
    let find = |w: &shores::Shore| now.at.iter().find(|n| n.flood == w.flood).copied();
    // Der Rand der alten Bank darf sich noch ändern.
    let old: Vec<_> = then.at.iter().filter(|w| w.way > 1.3 && w.way < then.travel - 0.3).collect();
    let same = old.iter().filter(|w| find(w).is_some_and(|n| (n.hub / w.hub - 1.0).abs() < 0.1)).count();
    println!("{same} von {} Wällen unverändert, insgesamt {} und {}", old.len(), then.at.len(), now.at.len());
    assert!(old.len() >= 4 && same == old.len());
}

/// Grobe Stufen behalten die hohen Wälle, jede ist eine Auswahl der feineren.
#[test]
fn coarse_levels_keep_the_high_walls() {
    let (_, f) = world();
    let w = CHRON_SIZE[0];
    for level in 1..LEVELS {
        let row = |row: usize, l: usize| -> Vec<f32> { (0..w).map(|k| f.chron[row * w + k][l]).collect() };
        let hub = |l: usize| row(read::WAY_ROWS, l).into_iter().filter(|h| *h > 0.0).collect::<Vec<_>>();
        let grown = 1.0 + 0.15 * level as f32;
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        assert!(hub(level).len() < hub(level - 1).len());
        assert!(mean(&hub(level)) / grown > mean(&hub(0)), "Stufe {level}");
        let all: BTreeSet<i32> = hub(0).iter().map(|h| (h * 1e4).round() as i32).collect();
        for h in hub(level) {
            let key = (h / grown * 1e4).round() as i32;
            assert!((-1..=1).any(|d| all.contains(&(key + d))), "Stufe {level}: {h} ist kein Wall der Stufe 0");
        }
    }
}

/// Das rekonstruierte Jahr trifft das wahre auf Bruchteile einer Zelle, obwohl
/// die Eingabe in Stufen steht (die Stufen selbst irren im Mittel um 0,37 Zellen).
#[test]
fn years_follow_the_true_history() {
    for (unit, pace) in [(0, PACE), (3, 60.0)] {
        let mut error: Vec<f32> = Vec::new();
        for p in interior(unit, 2) {
            // Im Scheitel gilt `pace` je Zelle, an den Flanken wandert der Bogen langsamer.
            let local = [[1.0, 0.0], [0.0, 1.0]]
                .map(|d| demo::true_year([p[0] + d[0], p[1] + d[1]]) - demo::true_year([p[0] - d[0], p[1] - d[1]]));
            let local = (0.5 * local[0].hypot(local[1])).max(pace);
            error.push((YEAR - at(p).age - demo::true_year(p)) / local);
        }
        let bias = quantile(error.clone(), 0.5);
        let spread = quantile(error.iter().map(|e| (e - bias).abs()).collect(), 0.95);
        println!("Fläche {unit}: Versatz {bias:.2} Zellen, 95 % innerhalb {spread:.2}");
        assert!(bias.abs() < 0.75 && spread < 0.5, "Fläche {unit}: {bias} ± {spread}");
    }
}

/// Entlang einer wahren Alterslinie bleibt der Wall derselbe, quer dazu nicht.
#[test]
fn walls_lie_on_lines_of_equal_age() {
    // Junge Bögen: Alterslinien sind z = AXIS + Ausschlag · sin(x).
    let swing = |p: [f32; 2]| (p[1] - 128.0) / (demo::river(p[0]) - 128.0);
    let on_line = |x: f32, s: f32| [x, 128.0 + s * (demo::river(x) - 128.0)];
    let (mut along, mut across) = (Vec::new(), Vec::new());
    for p in interior(0, 2) {
        let a = at(p);
        let q = on_line(p[0] + 4.0, swing(p));
        if demo::unit(q) != 0 || (at(q).level - a.level).abs() > 0.1 || at(q).on < 1.0 {
            continue;
        }
        along.push((a.ridge, at(q).ridge));
        // Einen halben mittleren Abstand weiter.
        across.push((a.ridge, at([p[0], p[1] + 0.3 * WIDTH]).ridge));
    }
    // Schräge, gerade Alterslinien der alten Aue: Richtung (0,8, −0,6).
    let mut old = Vec::new();
    for p in interior(3, 2) {
        let q = [p[0] + 8.0, p[1] - 6.0];
        if demo::unit(q) == 3 && at(q).on == 1.0 && at(q).oxq == 4.0 && at(q).disc == 1.0 && at(p).disc == 1.0 {
            old.push((at(p).ridge, at(q).ridge));
        }
    }
    let r = [&along, &across, &old].map(|v| correlation(v));
    println!("längs {:.3} ({}), quer {:.3}, alte Aue längs {:.3} ({})", r[0], along.len(), r[1], r[2], old.len());
    // Wälle schwellen an und laufen aus, und ihr Weg schwankt: nicht ganz dieselbe Höhe.
    assert!(r[0] > 0.75 && r[2] > 0.6, "längs {} und {}", r[0], r[2]);
    assert!(r[1] < 0.2, "quer {}", r[1]);
}

/// Vom Scheitel zur Startlinie: jeder Wall sitzt auf einem Uferjahr des Lappens.
#[test]
fn walls_sit_on_the_known_shores() {
    let (_, f) = world();
    let step = 0.05;
    let walk: Vec<([f32; 2], f32)> =
        (0..).map(|k| [32.0, 136.0 + k as f32 * step]).take_while(|p| p[1] < 159.0).map(|p| (p, at(p).line)).collect();
    let crests: Vec<[f32; 2]> =
        walk.windows(3).filter(|w| w[1].1 > 0.3 && w[1].1 >= w[0].1 && w[1].1 > w[2].1).map(|w| w[1].0).collect();
    println!("{} Kämme", crests.len());
    assert!(crests.len() >= 4);
    for c in crests {
        let year = demo::true_year(c);
        let off = f.info.lobes.iter().flat_map(|l| &l.shores).map(|s| (s.year - year).abs());
        let off = off.fold(f32::MAX, f32::min) / PACE;
        // Lagefehler des Alters und Schwanken des Ufers entlang der Linie.
        assert!(off < 1.4, "Kamm bei {c:?} liegt {off:.2} Zellen neben der Uferlinie");
    }
}

/// Einheitliches Alter heißt: kein Gradient, keine Rippe, kein Relief.
#[test]
fn no_relief_without_an_age_gradient() {
    let (scene, f) = world();
    for p in interior(2, 3) {
        let a = at(p);
        assert_eq!((a.ridge, a.young_dir), (0.0, [0.0; 2]), "{p:?}");
        let relief = read::aue_relief(f, demo::world(scene, p));
        assert_eq!(relief, read::mean_form(f, demo::world(scene, p)), "{p:?}");
        assert!(relief.abs() < 2e-3, "{p:?}: {relief}");
    }
}

/// Nichts außerhalb von Bank und Altarm-Fußabdruck, auch nicht am zu kurzen Altarm.
#[test]
fn nothing_grows_outside_banks_and_oxbows() {
    let (scene, f) = world();
    let age = scene.buffer("sim_barAge").unwrap().f32s().unwrap();
    let arms: Vec<_> = (0..3).flat_map(demo::arm_nodes).collect();
    let mut outside = 0;
    for j in 0..N {
        for i in 0..N {
            let near = |r: i32| {
                (-r..=r).any(|b| {
                    (-r..=r).any(|a| {
                        let (x, y) = (i as i32 + a, j as i32 + b);
                        x >= 0 && y >= 0 && x < N as i32 && y < N as i32 && age[y as usize * N + x as usize] >= 0.0
                    })
                })
            };
            let p = [i as f32, j as f32];
            if near(4) || arms.iter().any(|a| (a[0] - p[0]).hypot(a[1] - p[1]) < 2.0 * oxbow::HALF * WIDTH + 1.0) {
                continue;
            }
            outside += 1;
            let a = at(p);
            assert_eq!((a.on, a.ridge, a.scarp), (0.0, 0.0, 0.0), "{p:?}");
            assert_eq!(read::aue_relief(f, demo::world(scene, p)), 0.0, "{p:?}");
        }
    }
    assert!(outside > 15000, "{outside}");
    let ([x, z], ..) = demo::ARMS[3];
    assert_eq!(at([x, z]).oxq, 4.0, "Altarm unter 20 Knoten");
}

/// Am Westrand der überschütteten Fläche (x = 127,5) springt das Alter um Jahrtausende:
/// eine Zelle daneben stimmt das Jahr je Seite, die Kante liegt auf der Linie.
#[test]
fn age_discontinuities_stay_sharp() {
    for z in [100.0, 103.0, 106.0, 108.0] {
        let edge = 127.5;
        for (x, older) in [(edge - 1.0, true), (edge + 1.0, false)] {
            let (a, want) = (at([x, z]), demo::true_year([x, z]));
            assert!((YEAR - a.age - want).abs() < 100.0, "({x}, {z}): {} statt {want}", YEAR - a.age);
            assert_eq!(a.disc > 0.0, older, "({x}, {z}): disc {}", a.disc);
            assert!((a.disc.abs() - CELL).abs() < 0.15 * CELL, "({x}, {z}): disc {}", a.disc);
        }
        assert!(at([edge - 0.1, z]).scarp > 0.5 && at([edge + 0.1, z]).scarp < -0.5, "z = {z}");
        assert_eq!(at([edge, z]).ridge, 0.0, "Rippe über die Kante bei z = {z}");
    }
    // Kanten nur dort, wo zwei Flächen aneinandergrenzen.
    for unit in 0..4 {
        for p in interior(unit, 3) {
            assert_eq!(at(p).scarp, 0.0, "Fläche {unit}, {p:?}");
        }
    }
}

/// Zwischen zwei Kanten springt das Vorzeichen, ohne eine dritte zu ergeben.
#[test]
fn midline_between_two_scarps_is_not_a_scarp() {
    let mut scene = demo::scene(0.75).unwrap();
    // Sechs Zellen breiter Streifen, links jünger, rechts älter als er.
    edit_age(&mut scene, |i, j, age| {
        let band = |x: usize| (100..140).contains(&j) && (20..44).contains(&i) && i / 6 == x / 6;
        if band(24) {
            1000.0
        } else if band(30) {
            5000.0
        } else if band(36) {
            9000.0
        } else {
            age
        }
    });
    let f = fields(&scene).unwrap();
    for k in 0..60 {
        let x = 31.0 + k as f32 * 0.05;
        let a = aue_at(&f, demo::world(&scene, [x, 115.0]), 0.0);
        assert_eq!(a.scarp, 0.0, "x = {x}: disc {}", a.disc);
    }
}

fn edit_age(scene: &mut Scene, f: impl Fn(usize, usize, f32) -> f32) {
    let b = scene.buffers.get_mut("sim_barAge").unwrap();
    let age: Vec<f32> = b.f32s().unwrap().iter().enumerate().map(|(k, &a)| f(k % N, k / N, a)).collect();
    b.bytes = bytemuck::cast_slice(&age).to_vec();
}

/// Einzelne Zellen und Flecken zählen nicht zur Aue; einzelne
/// Zellen fremden Alters mitten in der Bank geben keine Kanten.
#[test]
fn speckles_are_removed_from_the_cover() {
    let mut scene = demo::scene(0.75).unwrap();
    let spots = [[40, 20], [60, 21], [61, 22]];
    let odd = [[60, 82], [61, 82], [90, 84]];
    edit_age(&mut scene, |i, j, age| {
        let blob = (140..144).contains(&i) && (18..23).contains(&j);
        let bank = (170..185).contains(&i) && (15..30).contains(&j);
        if spots.contains(&[i, j]) || blob || bank {
            800.0
        } else if odd.contains(&[i, j]) {
            200.0
        } else {
            age
        }
    });
    let f = fields(&scene).unwrap();
    let on = |p: [f32; 2]| aue_at(&f, demo::world(&scene, p), 0.0).on;
    for p in [[40.0, 20.0], [60.5, 21.5], [142.0, 20.0]] {
        assert_eq!(on(p), 0.0, "{p:?}");
    }
    assert_eq!(on([177.0, 22.0]), 1.0, "eine echte Bank bleibt");
    for o in odd {
        for d in 0..9 {
            let p = [o[0] as f32 + (d % 3) as f32 - 1.0, o[1] as f32 + (d / 3) as f32 - 1.0];
            let a = aue_at(&f, demo::world(&scene, p), 0.0);
            assert_eq!((a.on, a.scarp), (1.0, 0.0), "{p:?}");
            assert!((YEAR - a.age - demo::true_year(p)).abs() < 100.0, "{p:?}: {}", a.age);
        }
    }
    assert!(f.info.dropped >= 20 + 3, "{:?}", f.info.dropped);
}

/// Lücken in einer Bank sind Senken, die die Sim nicht aufgefüllt hat: die Linien
/// laufen darüber hinweg.
#[test]
fn gaps_between_strips_belong_to_the_bank() {
    let mut scene = demo::scene(0.75).unwrap();
    let gap = |j: usize| (145..165).contains(&j) && j.is_multiple_of(4);
    edit_age(&mut scene, |i, j, age| if (24..40).contains(&i) && gap(j) { -1.0 } else { age });
    let f = fields(&scene).unwrap();
    assert!(f.info.closed >= 60, "{}", f.info.closed);
    let mut pairs = Vec::new();
    for k in 0..200 {
        let p = [28.0 + (k % 8) as f32, 138.0 + (k / 8) as f32 * 0.7];
        let a = aue_at(&f, demo::world(&scene, p), 0.0);
        assert_eq!(a.on, at(p).on, "{p:?}");
        pairs.push((a.age, at(p).age));
    }
    let off = quantile(pairs.iter().map(|p| (p.0 - p.1).abs() / PACE).collect(), 0.95);
    assert!(off < 0.5, "95 % innerhalb {off} Zellen");
}

/// Ein Kern, um den sich die Alterslinien schließen, gibt keine Baumscheibe.
#[test]
fn closed_age_lines_do_not_become_rings() {
    let mut scene = demo::scene(0.75).unwrap();
    scene.buffers.retain(|name, _| !name.starts_with("sim_oxbow"));
    // Rund wie eine Zielscheibe, jung außen; daneben dieselbe halb angeschnitten.
    edit_age(&mut scene, |i, j, _| {
        let r = |x: f32| (i as f32 - x).hypot(j as f32 - 40.0);
        if r(60.0) < 18.0 {
            4000.0 - 200.0 * r(60.0)
        } else if r(160.0) < 18.0 && j >= 40 {
            4000.0 - 200.0 * r(160.0)
        } else {
            -1.0
        }
    });
    let f = fields(&scene).unwrap();
    let ridge = |x: f32| {
        let p = (0..720).map(|k| [x + (k % 36) as f32 - 17.5, 41.0 + (k / 36) as f32]);
        p.map(|p| aue_at(&f, demo::world(&scene, p), 0.0)).filter(|a| a.on > 0.9 && a.ridge > 0.5).count()
    };
    println!("Kämme rund {}, halb {}; Ringe {}", ridge(60.0), ridge(160.0), f.info.rings);
    assert!(f.info.rings > 0 && ridge(60.0) == 0 && ridge(160.0) > 20);
    let middle = demo::world(&scene, [60.0, 40.0]);
    let rings = check::check(&scene, &check::Shape::new(&f), &f).unwrap().rings;
    let near = rings.iter().filter(|r| (r[0] - middle[0]).hypot(r[1] - middle[1]) < 20.0 * CELL).count();
    assert_eq!(near, 0, "{rings:?}");
}

/// Altarme nur entlang ihrer Linien, nicht unter der jüngeren Bank; Resttiefe und
/// Verlandung wie im Gelände.
#[test]
fn oxbows_come_only_from_their_lines() {
    let (_, f) = world();
    let arms: Vec<_> = (0..3).flat_map(demo::arm_nodes).collect();
    let res = f.res;
    let mut texels = 0;
    for (k, texel) in f.form[..res * res].iter().enumerate() {
        let p = [k % res, k / res].map(|t| 0.5 * (t as f32 + 0.5) - 0.5);
        if from_half(texel[2]) < 0.0 {
            continue;
        }
        texels += 1;
        let d = arms.iter().map(|a| (a[0] - p[0]).hypot(a[1] - p[1])).fold(f32::MAX, f32::min);
        assert!(d < 2.5 * oxbow::HALF * WIDTH + 1.0, "{p:?}: {d} Zellen neben jeder Linie");
        assert!(p[0] < demo::PATCH[0] + 2.0 * WIDTH || p[1] > 128.0, "{p:?}: Altarm unter der jüngeren Bank");
    }
    assert!(texels > 1000);
    assert_eq!(f.info.arms.len(), 3);
    for a in &f.info.arms {
        if a.relict == 0.0 {
            assert!((a.fill - a.expected_fill).abs() < 0.08, "{}: {} statt {}", a.index, a.fill, a.expected_fill);
        }
        let ends = [a.sections[0].fill, a.sections[a.sections.len() - 1].fill];
        assert_eq!(ends, [1.0, 1.0], "Pfropfen");
    }
    // Ohne Altarm-Linien bleibt die Mulde im Gelände unberührt.
    let mut scene = demo::scene(0.75).unwrap();
    scene.buffers.retain(|name, _| !name.starts_with("sim_oxbow"));
    let bare = fields(&scene).unwrap();
    assert!(bare.form[..res * res].iter().all(|g| from_half(g[2]) == -1.0 && from_half(g[1]) == 4.0));
}

/// Ein jüngeres Bett löscht das ältere, das es kreuzt: von beiden Altarmen bleibt der
/// jüngere ganz, der ältere nur außerhalb.
#[test]
fn younger_beds_cut_older_ones() {
    let mut scene = demo::scene(0.75).unwrap();
    let shift = demo::ARMS[0].0[0] + 12.0 - demo::ARMS[1].0[0];
    let first = demo::arm_nodes(0).len();
    let b = scene.buffers.get_mut("sim_oxbow_cell").unwrap();
    let mut cells = b.f32s().unwrap();
    for k in first..first + demo::arm_nodes(1).len() {
        cells[2 * k] += shift;
    }
    b.bytes = bytemuck::cast_slice(&cells).to_vec();
    let moved: Vec<[f32; 2]> = demo::arm_nodes(1).iter().map(|p| [p[0] + shift, p[1]]).collect();
    edit_age(&mut scene, |i, j, age| {
        let bed = moved.iter().any(|p| (p[0] - i as f32).hypot(p[1] - j as f32) < 0.5 * WIDTH + 0.5);
        if bed { -1.0 } else { age }
    });
    let f = fields(&scene).unwrap();
    let young = demo::arm_nodes(0);
    let old: Vec<_> = f.info.arms.iter().filter(|a| a.index == 1).collect();
    let length = |a: &Arm| a.sections.len();
    assert_eq!(f.info.arms.iter().filter(|a| a.index == 0).count(), 1);
    assert!(!old.is_empty() && old.iter().all(|a| length(a) >= (2.5 * WIDTH / 0.5) as usize));
    for s in old.iter().flat_map(|a| &a.sections) {
        let d = young.iter().map(|y| (y[0] - s.pos[0]).hypot(y[1] - s.pos[1])).fold(f32::MAX, f32::min);
        assert!(d > 0.5 * WIDTH, "{:?} liegt {d} Zellen neben dem jüngeren Bett", s.pos);
    }
}

/// Ein junger Bogen des Hauptflusses auf ebenem Grund bleibt als Zeuge stehen: sein Bett
/// reicht unter EINEN Spiegel, beide Enden sind verlandet. Ein uralter ist nur Narbe.
#[test]
fn relicts_keep_an_open_bed_between_two_plugs() {
    let (scene, f) = world();
    let smooth = filtered_heights(scene).unwrap();
    let input = Input::new(scene).unwrap();
    let height = |p: [f32; 2]| input.sample(&smooth, p[0], p[1]) + read::mean_form(f, demo::world(scene, p));
    let arm = |index: usize| f.info.arms.iter().find(|a| a.index == index).unwrap();
    let (young, old) = (arm(0), arm(1));
    assert!(young.relict > 0.9 && old.relict == 0.0, "{} {}", young.relict, old.relict);
    let middle = young.sections[young.sections.len() / 2];
    let depth = |a: &Arm, k: usize| {
        input.sample(&smooth, a.sections[k].pos[0], a.sections[k].pos[1]) - height(a.sections[k].pos)
    };
    println!(
        "Zeuge {:.3} tief, Boden {:.3}, Spiegel {:.3}",
        depth(young, young.sections.len() / 2),
        height(middle.pos),
        young.level
    );
    assert!(depth(young, young.sections.len() / 2) > 0.06 && middle.fill < 0.3);
    assert!(height(middle.pos) < young.level - 0.03, "das Bett reicht nicht unter seinen Spiegel");
    for end in [1, young.sections.len() - 2] {
        assert!(depth(young, end) < 0.03 && young.sections[end].fill > 0.9, "Pfropfen");
    }
    assert!(depth(old, old.sections.len() / 2) < depth(young, young.sections.len() / 2));
}

/// Fällt der alte Lauf, steht das Wasser als Kette von Tümpeln darin. In jedem
/// Querschnitt reicht das Bett unter den Spiegel, und das Ufer hält ihn.
#[test]
fn falling_oxbows_hold_a_chain_of_pools() {
    let mut scene = demo::scene(0.75).unwrap();
    for name in ["heights", "filled"] {
        let b = scene.buffers.get_mut(name).unwrap();
        let h: Vec<f32> = b.f32s().unwrap();
        let h: Vec<f32> = h.iter().enumerate().map(|(k, h)| h + 0.06 * (k % N) as f32 * CELL / 24.0).collect();
        b.bytes = bytemuck::cast_slice(&h).to_vec();
    }
    let check = |scene: &Scene| {
        let input = Input::new(scene).unwrap();
        let sea = input.sea;
        let f = fields(scene).unwrap();
        for a in &f.info.arms {
            assert_eq!(a.fill < 0.6, !a.pools.is_empty(), "{}: {}", a.index, a.fill);
            assert!(a.pools.windows(2).all(|p| p[0].sections.end < p[1].sections.start), "{:?}", a.pools);
            for p in &a.pools {
                assert!(p.level > sea && p.fill < 0.75, "{}: {p:?}", a.index);
                let line = &a.sections[p.sections.clone()];
                for (k, s) in line.iter().enumerate() {
                    // Kein Krater: keine Wand über dem Spiegel, auch nicht am Hang gegenüber.
                    let (b, c) = (line[k.saturating_sub(2)].pos, line[(k + 2).min(line.len() - 1)].pos);
                    let len = (c[0] - b[0]).hypot(c[1] - b[1]);
                    let across = [-(c[1] - b[1]) / len, (c[0] - b[0]) / len].map(|v| 0.75 * a.width * v);
                    let at =
                        |sign: f32| input.sample(&input.h, s.pos[0] + sign * across[0], s.pos[1] + sign * across[1]);
                    assert!(at(1.0).max(at(-1.0)) < p.level + 0.75, "{}: Wand über {p:?}", a.index);
                    let floor = 0.5 * (s.rim[0] + s.rim[1]) - s.depth;
                    assert!(floor <= p.level - oxbow::POOL_LEAST + 1e-4, "{}: Boden {floor}, {p:?}", a.index);
                    assert!(s.rim[0].min(s.rim[1]) >= p.level - oxbow::POOL_BANK - 1e-4, "{}: {s:?} {p:?}", a.index);
                }
            }
        }
        f.info.arms.iter().map(|a| a.pools.len()).collect::<Vec<_>>()
    };
    let chain = check(&scene);
    println!("Tümpel je Bogen {chain:?}");
    assert!(chain.iter().any(|&n| n > 1));
    let Some(root) = std::env::var_os("RR_EXPORT_ROOT") else { return };
    println!("1337-nah {:?}", check(&Scene::load(Path::new(&root).join("1337-nah")).unwrap()));
}

/// Am Fluss trägt die Form nie tiefer ab als bis knapp über seinen Spiegel, auch
/// wenn der höher läge als die Aue. Ausgenommen sind Tümpel: sie haben ihren eigenen.
#[test]
fn mean_form_stays_above_the_river() {
    let scene = &world().0;
    let input = Input::new(scene).unwrap();
    let age = scene.buffer("sim_barAge").unwrap().f32s().unwrap();
    let nodes = belt_nodes(scene).unwrap();
    let (outline, ahead) = lobes::outline(N, CELL, YEAR, &age, &vec![false; N * N], true);
    let banks = lobes::lobes(&outline, ahead.unwrap().origin, |_| WIDTH);
    let flat = vec![[0.0; 2]; N * N];
    let dry = vec![f32::INFINITY; N * N];
    let ground = oxbow::Ground { depth_per_width: 0.0021 * 24.0, slope: &flat, width: WIDTH, flowing: &dry };
    let (arms, _) = oxbow::arms(scene, &input, |_| None, &nodes, ground).unwrap();
    let bows = oxbow::rasterize(&input, 2 * N, &arms);
    let smooth = filtered_heights(scene).unwrap();
    let surface = form::Surface::new(N, &smooth, &vec![[0.0; 2]; N * N], &banks, &bows, YEAR);
    let base = form::Base::new(&input, &smooth, &surface, &bows, YEAR);
    for lift in [-0.2, -0.05, 0.0, 0.3] {
        let level: Vec<f32> = (0..N * N).map(|k| 6.0 - 0.01 * (k % N) as f32 * CELL + lift).collect();
        let form =
            form::mean_form(&input, &base, &surface, &bows, [&level, &vec![0.0; N * N]], &vec![0.0; 4 * N * N], WIDTH);
        for (k, v) in form.iter().enumerate().filter(|(k, _)| bows[*k].pool() == 0.0) {
            let ground = sample2(&smooth, N, k);
            let lowest = ground.min(sample2(&level, N, k) + form::ABOVE_RIVER);
            assert!(ground + v >= lowest - 1e-5, "Spiegel {lift}, Texel {k}: {} unter {lowest}", ground + v);
        }
    }
}

/// Die Aue formt, hebt und senkt aber im Mittel nichts: über 16 Zellen bleibt die
/// Sim-Höhe stehen (die Gelände-Synthese hat selbst nur 0,15 Welt Spielraum).
#[test]
fn relief_is_neutral_on_average() {
    let mut scenes = vec![("synth-aue", demo::scene(0.75).unwrap())];
    if let Some(root) = std::env::var_os("RR_EXPORT_ROOT") {
        scenes.push(("1337-nah", Scene::load(Path::new(&root).join("1337-nah")).unwrap()));
    }
    for (name, scene) in scenes {
        let f = fields(&scene).unwrap();
        let (n, texel) = (f.res / 2, f.rect[3] / f.res as f32);
        let mut means: Vec<f32> = (0..(n / 16) * (n / 16))
            .map(|b| {
                let at = |k: usize| {
                    let c = [b % (n / 16) * 32 + k % 32, b / (n / 16) * 32 + k / 32];
                    read::aue_relief(&f, [0, 1].map(|a| f.rect[a] + (c[a] as f32 + 0.5) * texel))
                };
                (0..1024).map(at).sum::<f32>().abs() / 1024.0
            })
            .collect();
        means.sort_by(f32::total_cmp);
        let q = |p: f32| means[((means.len() - 1) as f32 * p) as usize];
        println!("{name}: Fenstermittel p90 {:.4} p99 {:.4} max {:.4}", q(0.9), q(0.99), q(1.0));
        // Das Größte sind die Betten der Altarme: dort soll die Aue tiefer liegen.
        assert!(q(0.99) < 0.05 && q(1.0) < 0.12, "{name}");
    }
}

/// Bett ↔ Wasser: mit Aue-Relief unter dem Einschnitt liegt nicht mehr Ufer unter
/// Wasser als ohne, und im Fluss ragt nicht mehr Bett heraus.
#[test]
fn relief_keeps_the_water_contract() {
    let mut scenes = vec![("synth-aue".to_string(), demo::scene(0.75).unwrap())];
    if let Some(root) = std::env::var_os("RR_EXPORT_ROOT") {
        for e in std::fs::read_dir(root).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("1337-") {
                scenes.push((name, Scene::load(e.path()).unwrap()));
            }
        }
    }
    let mut broken = Vec::new();
    for (name, scene) in scenes {
        let input = Input::new(&scene).unwrap();
        let smooth = filtered_heights(&scene).unwrap();
        // Ohne Blöcke: die ragen mit Absicht aus dem Wasser und zählten als Fehlstellen.
        let params = channel::Params { res: 2048, boulders: 0.0, ..Default::default() };
        let water = channel::fields(&scene, &params).unwrap();
        let f = fields(&scene).unwrap();
        let scale = input.n as f32 / params.res as f32;
        // [geflutetes Ufer, herausragendes Bett], je ohne und mit Aue.
        let (mut wrong, mut count, mut touched) = ([[0u32; 2]; 2], [0u32; 2], 0u32);
        for k in 0..water.level.len() {
            let [level, lo] = water.level[k];
            let [depth, shore, _, _] = water.channel[k].map(from_half);
            if shore > 3.0 || (-0.03..=0.02).contains(&shore) {
                continue;
            }
            let c = [k % params.res, k / params.res].map(|t| (t as f32 + 0.5) * scale - 0.5);
            let h = input.sample(&smooth, c[0], c[1]);
            let pond = input.sample(&input.filled, c[0], c[1]) - input.sample(&input.h, c[0], c[1]) > 0.005;
            if pond || level < input.sea + 0.05 {
                continue;
            }
            let xz = [0, 1].map(|a| input.origin[a] + c[a] * input.cell);
            // Im Bett eines Altarms darf Wasser stehen.
            if aue_at(&f, xz, 0.0).oxq < 1.3 {
                continue;
            }
            let aue = read::aue_relief(&f, xz);
            touched += (aue != 0.0) as u32;
            let wet = shore < 0.0;
            count[wet as usize] += 1;
            for (with, h) in [h, h + aue].into_iter().enumerate() {
                let ground = h.max(lo).min(level - depth);
                wrong[wet as usize][with] += ((ground > level) == wet) as u32;
            }
        }
        println!("{name}: trocken {}, nass {}, Aue wirkt auf {touched}; Fehler ohne/mit {wrong:?}", count[0], count[1]);
        assert!(count.iter().all(|&c| c > 1000) && touched > 1000, "{name}: {count:?}, {touched}");
        for (w, c) in wrong.iter().zip(count) {
            if w[1] as f32 > w[0] as f32 + 1e-4 * c as f32 {
                broken.push(format!("{name}: {wrong:?} von {count:?}"));
            }
        }
    }
    assert!(broken.is_empty(), "{broken:?}");
}

/// Die Prüffrage in Zahlen (`check`): an der Demo und an der echten Welt.
#[test]
fn the_former_course_can_be_read_from_the_height() {
    let (scene, f) = world();
    let r = check::check(scene, &check::Shape::new(f), f).unwrap();
    println!("Demo\n{r}");
    // „Welcher Punkt ist jünger?“ entscheidet erst die echte Welt: die Demo hat vier Lappen,
    // da überwiegt der Zufall einzelner Hochwasser. Das Altern selbst prüft
    // `age_flattens_and_widens_the_walls`.
    assert!(r.along > 0.85 && r.rings.len() <= 1 && r.invented < 1e-4, "{r:?}");
    let Some(root) = std::env::var_os("RR_EXPORT_ROOT") else { return };
    let scene = Scene::load(Path::new(&root).join("1337-nah")).unwrap();
    let f = fields(&scene).unwrap();
    let r = check::check(&scene, &check::Shape::new(&f), &f).unwrap();
    println!("1337-nah\n{r}");
    assert!(r.along > 0.75 && r.drift < 0.3, "{r:?}");
    assert!((0.4..0.9).contains(&r.spacing[1]) && r.younger > 0.68 && r.fresh[0] > 2.0 * r.fresh[1], "{r:?}");
    assert!(r.uneven[0] > 0.45 && r.uneven[1] > 0.4 && r.waves > 0.7, "{r:?}");
    assert!(r.invented < 1e-3 && r.rings.len() <= 10, "{r:?}");
}

/// Am Hang steigt der Grund steiler als ein Wall: dort steht keiner, sonst bliebe von
/// Kamm und Senke eine Treppenstufe. Längs der Uferlinien darf er fallen.
#[test]
fn walls_never_turn_into_stairs() {
    let tilt = |across: f32, along: f32| {
        let mut scene = demo::scene(0.75).unwrap();
        for name in ["heights", "filled"] {
            let b = scene.buffers.get_mut(name).unwrap();
            let h: Vec<f32> = b
                .f32s()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(k, h)| {
                    // Alterslinien der alten Aue laufen längs (0,8, −0,6).
                    let (x, z) = ((k % N) as f32 * CELL, (k / N) as f32 * CELL);
                    h + (across * (0.6 * x + 0.8 * z) + along * (0.8 * x - 0.6 * z)) / 24.0
                })
                .collect();
            b.bytes = bytemuck::cast_slice(&h).to_vec();
        }
        let f = fields(&scene).unwrap();
        let on = interior(3, 3).into_iter().map(|p| aue_at(&f, demo::world(&scene, p), 0.0).line.abs());
        let v: Vec<f32> = on.collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    let (flat, stairs, valley) = (tilt(0.0, 0.0), tilt(0.25, 0.0), tilt(0.0, 0.2));
    println!("eben {flat:.3}, quer geneigt {stairs:.3}, längs geneigt {valley:.3}");
    assert!(flat > 0.1 && stairs < 0.1 * flat && valley > 0.6 * flat);
}

/// Alte Wälle sind niedriger, breiter und weniger als junge.
#[test]
fn age_flattens_and_widens_the_walls() {
    let (scene, f) = world();
    // Dieselbe Aue 12.000 Jahre später: nur die Gegenwart rückt weiter.
    let mut later = AueFields { chron: f.chron.clone(), ..fields(scene).unwrap() };
    later.chron[(CHRON_SIZE[1] - 1) * CHRON_SIZE[0]][3] += 12_000.0;
    let walls = |f: &AueFields| {
        let on: Vec<Aue> = interior(0, 2).into_iter().map(|p| aue_at(f, demo::world(scene, p), 0.0)).collect();
        let hub = quantile(on.iter().map(|a| a.amp * a.ridge.abs()).collect(), 0.9);
        (hub, on.iter().map(|a| a.level).sum::<f32>() / on.len() as f32, on[0].age01)
    };
    let (young, old) = (walls(f), walls(&later));
    println!("jung {young:?}, alt {old:?}");
    assert!(old.0 < 0.7 * young.0 && old.1 > young.1 + 0.4 && old.2 > young.2);
    assert_eq!([0.0, 1600.0, 5900.0, 30000.0].map(|a| (read::age01(a) * 3.0).round()), [0.0, 1.0, 2.0, 3.0]);
}

/// Wo ein Lappen einen anderen anschneidet, steht ein Absatz: die ältere Seite höher,
/// und höher als jeder Wall.
#[test]
fn cuts_are_the_strongest_lines() {
    let (scene, f) = world();
    let h = |x: f32, z: f32| read::aue_relief(f, demo::world(scene, [x, z]));
    for z in [100.0, 103.0, 106.0] {
        let step = h(127.5 - 0.6, z) - h(127.5 + 1.0, z);
        assert!(step > 0.02 && at([127.5 - 0.3, z]).cut > 0.3, "z = {z}: Absatz {step}");
    }
    let r = check::check(scene, &check::Shape::new(f), f).unwrap();
    println!("{:?}", r.edges);
    assert!(r.edges.0 >= 1 && r.edges.2 > 0.02);
}

/// Das Prallufer eines Altarms ist steiler und höher als sein Gleitufer.
#[test]
fn oxbows_have_a_steep_outer_and_a_gentle_inner_bank() {
    let (scene, f) = world();
    let ([cx, cz], r, _) = demo::ARMS[1];
    // Vom Mittelpunkt des Bogens nach außen, an der Seite gegenüber der Öffnung.
    let form = |d: f32| read::mean_form(f, demo::world(scene, [cx, cz - r - d]));
    let half = oxbow::HALF * WIDTH;
    let steepest = |side: f32| {
        (0..30)
            .map(|k| side * half * k as f32 / 20.0)
            .map(|d| ((form(d + 0.15) - form(d - 0.15)) / 0.3).abs())
            .fold(0.0, f32::max)
    };
    println!("außen {:.3}, innen {:.3}", steepest(1.0), steepest(-1.0));
    assert!(steepest(1.0) > 1.5 * steepest(-1.0));
    let bank = |d: f32| at([cx, cz - r - d]).oxbank;
    assert!(bank(half) > 0.5 && bank(-half) < -0.5, "{} {}", bank(half), bank(-half));
}

/// Grobe Leser bestellen den Abstand der Wälle über `px`.
#[test]
fn coarse_readers_get_the_spacing_they_ask_for() {
    let (scene, f) = world();
    for p in interior(0, 2).into_iter().step_by(7) {
        let a = aue_at(f, demo::world(scene, p), 1.1 / read::MIN_PX);
        assert!(a.level > 0.9 && a.level <= 3.0 && a.spacing > 1.05 || a.level == 3.0, "{p:?}: {a:?}");
    }
}

/// Ohne Bänke und Altarme (die kleine Synth-Szene) bleibt alles, wie es war.
#[test]
fn a_world_without_history_stays_flat() {
    let dir = std::env::temp_dir().join(format!("aue-leer-{}", std::process::id()));
    crate::synth::write(&dir, 64).unwrap();
    let mut scene = Scene::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for strip in [false, true] {
        if strip {
            scene.buffers.retain(|name, _| !name.starts_with("sim_"));
        }
        let f = fields(&scene).unwrap();
        for k in 0..64 * 64 {
            let p = [(k % 64) as f32, (k / 64) as f32].map(|v| -50.0 + v * 1.5);
            assert_eq!((read::aue_relief(&f, p), aue_at(&f, p, 0.0).on), (0.0, 0.0), "{p:?}");
        }
    }
}

/// `aue.wgsl` mit allen Imports, geprüft wie in `renderer/tests/shaders.rs`; die
/// Schalter-Konstanten sind hier Platzhalter.
#[test]
fn wgsl_reader_validates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    let mut seen = BTreeSet::new();
    let mut code = String::new();
    include(&root, "common/aue.wgsl", &mut seen, &mut code);
    let switches: BTreeSet<&str> = code
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| w.len() > 3 && w.starts_with("SW_"))
        .collect();
    let own = std::fs::read_to_string(root.join("common/aue.wgsl")).unwrap();
    assert!(!own.contains("SW_"), "aue.wgsl darf keinen Schalter voraussetzen");
    let consts: String = switches.iter().map(|s| format!("const {s}: u32 = 0u;\n")).collect();
    let code = consts + &code;
    let module = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
}

fn include(root: &Path, name: &str, seen: &mut BTreeSet<String>, out: &mut String) {
    if name.starts_with("generated/") || !seen.insert(name.into()) {
        return;
    }
    for line in std::fs::read_to_string(root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")).lines() {
        match line.trim_start().strip_prefix("#import") {
            Some(path) => include(root, path.trim().trim_matches('"'), seen, out),
            None => out.extend([line, "\n"]),
        }
    }
}

/// Der Rust-Spiegel rechnet mit denselben Zahlen wie `aue.wgsl`.
#[test]
fn wgsl_and_rust_share_their_constants() {
    let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    let wgsl = std::fs::read_to_string(shaders.join("common/aue.wgsl")).unwrap();
    let rust = include_str!("read.rs");
    let consts = |text: &str, prefix: &str| -> Vec<(String, f32)> {
        text.lines()
            .filter_map(|l| {
                let (name, rest) = l.strip_prefix(prefix)?.split_once(": f32 = ")?;
                Some((name.to_string(), rest.split(';').next()?.parse().ok()?))
            })
            .collect()
    };
    let (a, b) = (consts(&wgsl, "const AUE_"), consts(rust, "pub const "));
    assert!(a.len() >= 12, "{a:?}");
    assert_eq!(a, b);
}

/// `channel::fields_with_floodplain` rechnet Flüsse und Auengeschichte nur einmal und
/// liefert Bit für Bit, was die beiden einzelnen Wege liefern, auch bei verstelltem Bachmaß.
#[test]
fn shared_past_equals_the_separate_paths() {
    use bytemuck::cast_slice;
    fn raw<'a>(w: &'a channel::WaterFields, a: &'a AueFields) -> [&'a [u8]; 11] {
        [
            cast_slice(&w.level),
            cast_slice(&w.channel),
            cast_slice(&w.flow),
            cast_slice(&w.quality),
            cast_slice(&w.coast.data),
            cast_slice(&w.sim),
            cast_slice(&w.spray),
            cast_slice(&w.delta.data),
            cast_slice(&a.time),
            cast_slice(&a.form),
            cast_slice(&a.chron),
        ]
    }
    let mut scenes = vec![
        ("synth-aue".to_string(), demo::scene(0.75).unwrap()),
        ("delta".to_string(), crate::synth::with_delta(256)),
    ];
    if let Some(root) = std::env::var_os("RR_EXPORT_ROOT") {
        for e in std::fs::read_dir(root).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // Nur Seed 1337: 2718 ist die zurückgehaltene Abnahme-Welt.
            if name.starts_with("1337-") && e.path().join("manifest.json").is_file() {
                scenes.push((name, Scene::load(e.path()).unwrap()));
            }
        }
    }
    for (name, scene) in scenes {
        for min_discharge in [channel::Params::default().min_discharge, 400.0] {
            let params = channel::Params { res: 1024, min_discharge, ..Default::default() };
            let (water, aue) = channel::fields_with_floodplain(&scene, &params, &mut Default::default()).unwrap();
            let (water2, aue2) = (channel::fields(&scene, &params).unwrap(), fields(&scene).unwrap());
            assert!(name != "delta" || !water.delta.data.is_empty(), "kein Delta");
            for (k, (a, b)) in raw(&water, &aue).into_iter().zip(raw(&water2, &aue2)).enumerate() {
                assert!(a == b, "{name}, {min_discharge}: Feld {k}");
            }
        }
    }
}
