//! Falschfarben-Karten und Statistik der Aue-Felder, ohne GPU (Issue #344).
//!
//! ```sh
//! cargo run --release -p scene --example aue-debug -- <export|synth> --out aue.png [--crop x,z,kante] [--size 1440]
//! ```
//!
//! Schreibt `aue-alter.png`, `aue-rippen.png`, `aue-form.png`, `aue-altarm.png`,
//! `aue-verlandung.png`, `aue-deckung.png` und `aue-relief.png`, die Statistik
//! nach stdout. `--crop` in Welteinheiten: Mitte und Kante des Ausschnitts;
//! Rippen erkennt man bis etwa 20 Einheiten Kante. `synth` ist die kleine Aue
//! mit bekannter Geschichte aus `floodplain::demo`.

use std::path::{Path, PathBuf};

use scene::Scene;
use scene::floodplain::{self, AueFields, read};

type Any = Box<dyn std::error::Error>;
type Rgb = [f32; 3];

struct Args {
    export: String,
    out: PathBuf,
    crop: Option<[f32; 3]>,
    size: u32,
}

fn args() -> Result<Args, Any> {
    let (mut export, mut out, mut crop, mut size) = (None, None, None, 1440);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a}: Wert fehlt"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--size" => size = value()?.parse()?,
            "--crop" => {
                let v: Vec<f32> = value()?.split(',').map(str::parse).collect::<Result<_, _>>()?;
                crop = Some(<[f32; 3]>::try_from(v).map_err(|_| "--crop erwartet x,z,kante")?);
            }
            _ if a.starts_with("--") => return Err(format!("unbekannter Schalter {a}").into()),
            _ => export = Some(a),
        }
    }
    let usage = "Aufruf: aue-debug <export|synth> --out <png> [--crop x,z,kante] [--size pixel]";
    Ok(Args { export: export.ok_or(usage)?, out: out.ok_or(usage)?, crop, size })
}

fn main() -> Result<(), Any> {
    let args = args()?;
    let dir = if args.export == "synth" {
        let dir = std::env::temp_dir().join("aue-synth");
        floodplain::demo::write(&dir, 0.75)?;
        dir
    } else {
        PathBuf::from(&args.export)
    };
    let scene = Scene::load(&dir)?;
    let start = std::time::Instant::now();
    let f = floodplain::fields(&scene)?;
    println!("Export {} · Felder {}² in {:.2} s", dir.display(), f.res, start.elapsed().as_secs_f32());
    statistics(&scene, &f);
    maps(&scene, &f, &args)
}

fn statistics(scene: &Scene, f: &AueFields) {
    let w = &scene.manifest.world;
    let info = &f.info;
    let width = info.width * w.cell;
    println!(
        "Jahr {} · Kanalbreite {:.2} Zellen = {width:.2} Welt · Altersgradient junger Bänke {:.0} J./Zelle · T0 {:.1} J.",
        w.year, info.width, info.gradient, info.chronicle.t0
    );

    // Flächenanteile und Verteilungen über alle Texel der Aue.
    let texel = f.rect[3] / f.res as f32;
    let (mut land, mut aue, mut bow, mut visible, mut flat) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut ages, mut pace, mut spacing, mut form) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut levels = [0u32; 4];
    let sea = w.sea_level;
    let heights = scene.buffer("heights").and_then(|b| b.f32s()).unwrap_or_default();
    for k in 0..f.res * f.res {
        let (i, j) = (k % f.res, k / f.res);
        land += (heights[j / 2 * w.n + i / 2] > sea) as u32;
        let xz = [f.rect[0] + (i as f32 + 0.5) * texel, f.rect[1] + (j as f32 + 0.5) * texel];
        if read::from_half(f.form[k][3]) < 0.5 {
            continue;
        }
        let a = read::aue_at(f, xz, 0.0);
        aue += 1;
        bow += (a.oxq < 1.0) as u32;
        form.push(read::from_half(f.form[k][0]));
        if a.oxq < 1.0 {
            continue;
        }
        ages.push(a.age);
        pace.push(f.time[k][1] * w.cell);
        flat += (f.time[k][1] < 1.0) as u32;
        if a.ridge.abs() > 0.2 {
            visible += 1;
            spacing.push(a.spacing / width);
            levels[(a.level.round() as usize).min(3)] += 1;
        }
    }
    let share = |a: u32, b: u32| 100.0 * a as f32 / b.max(1) as f32;
    let bank = ages.len() as u32;
    println!("Fläche: Aue {:.2} % des Lands, davon Altarme {:.1} %", share(aue, land), share(bow, aue));
    println!(
        "Bankfläche: ohne Altersgradient {:.1} % · mit Rippen (|ridge| > 0,2) {:.1} %",
        share(flat, bank),
        share(visible, bank)
    );
    println!(
        "Bereinigt: {} Bankzellen verworfen (Säume, Flecken) · {} Zellen mit abweichendem Alter geglättet",
        info.dropped[0], info.dropped[1]
    );
    let cells = scene.buffer("sim_barAge").and_then(|b| b.f32s()).unwrap_or_default();
    let banks: Vec<usize> = (0..cells.len()).filter(|&k| cells[k] >= 0.0).collect();
    let under = banks.iter().filter(|&&k| {
        let t = 2 * (k / w.n) * f.res + 2 * (k % w.n);
        read::from_half(f.form[t][2]) >= 0.0 && read::from_half(f.form[t][1]) < 1.5
    });
    println!(
        "Bankzellen im Export: {}, davon unter Altarm oder Altarm-Saum {:.0} %",
        banks.len(),
        share(under.count() as u32, banks.len() as u32)
    );
    no_ridges(f);
    age_steps(f);
    println!("Alter der Bänke (J.)            {}", quantiles(&mut ages));
    println!("Altersgradient (J./Zelle)       {}", quantiles(&mut pace));
    println!("Rippenabstand aus dem Feld (b)  {}", quantiles(&mut spacing));
    println!("Rippenabstand gemessen (b)      {}", quantiles(&mut crest_distances(f, width)));
    println!("Rippen je Stufe 0…3 (Texel)     {levels:?}");
    println!("Höhenform (Welt)                {}", quantiles(&mut form));
    let edge = f.time.iter().filter(|t| t[2].abs() < 0.5 * texel).count() as f32 * texel;
    println!("Altersdiskordanzen              ~{edge:.0} Welt lang");

    println!(
        "Altarme im Export {} · gezeichnete Stücke {} (≥ 20 Knoten, nicht überschüttet)",
        info.all_arms.len(),
        info.arms.len()
    );
    let class = |lo: f32, hi: f32| info.arms.iter().filter(|a| a.fill >= lo && a.fill < hi).count();
    println!(
        "  Verlandung: offen < 0,3: {} · 0,3–0,6: {} · 0,6–0,85: {} · Narbe > 0,85: {}",
        class(0.0, 0.3),
        class(0.3, 0.6),
        class(0.6, 0.85),
        class(0.85, 2.0)
    );
    println!("  Alter (J.)      alle   ≥ 20 Knoten");
    let bounds = [0.0, 1000.0, 2500.0, 5000.0, 10000.0, 15000.0, 20000.0, 25000.0, f32::INFINITY];
    for b in bounds.windows(2) {
        let count = |min: usize| info.all_arms.iter().filter(|a| a.0 >= min && a.1 >= b[0] && a.1 < b[1]).count();
        println!("  {:>6}–{:<6} {:>6} {:>8}", b[0], b[1], count(0), count(20));
    }
    println!("  Nr. Knotenpunkte Alter Breite  Verlandung gemessen/erwartet");
    for a in &info.arms {
        println!(
            "  {:>3} {:>12} {:>5.0} {:>6.1}  {:.2} / {:.2}",
            a.index,
            a.sections.len(),
            a.age,
            a.width,
            a.fill,
            a.expected_fill
        );
    }
}

/// Warum die Aue keine Rippen trägt, je Texel der erste zutreffende Grund.
fn no_ridges(f: &AueFields) {
    let texel = f.rect[3] / f.res as f32;
    let mut count = [0u32; 7];
    for k in 0..f.res * f.res {
        if read::from_half(f.form[k][3]) < 0.5 {
            continue;
        }
        let xz = [k % f.res, k / f.res].map(|c| (c as f32 + 0.5) * texel);
        let a = read::aue_at(f, [f.rect[0] + xz[0], f.rect[1] + xz[1]], 0.0);
        let spacing0 = f.info.chronicle.t0 / f.time[k][1].max(1e-3);
        let why = match () {
            _ if a.oxq < 1.0 => 0,
            _ if a.oxq < 1.5 => 1,
            _ if f.time[k][1] < 1.0 => 2,
            _ if spacing0 > read::WIDE_FROM => 3,
            _ if a.disc.abs() < 2.2 * texel => 4,
            _ if a.spacing < read::MIN_SPACING => 5,
            _ => 6,
        };
        count[why] += 1;
    }
    let all = count.iter().sum::<u32>().max(1) as f32;
    let names = ["Altarm", "Altarm-Saum", "kein Gradient", "zu breit", "am Bruch", "zu eng", "Rippen möglich"];
    let text: Vec<_> = names.iter().zip(count).map(|(n, c)| format!("{n} {:.1} %", 100.0 * c as f32 / all)).collect();
    println!("Aue nach Grund: {}", text.join(" · "));
}

/// Alterssprünge ab 300 Jahren über vier Texel: wie viele zeigt die Aue als
/// Kante, und liegen sie zwischen Flächen einheitlichen Alters?
fn age_steps(f: &AueFields) {
    let texel = f.rect[3] / f.res as f32;
    let year = |k: usize| f.time[k][0];
    let (mut all, mut flat, mut bow) = ([0u32; 2], [0u32; 2], 0u32);
    for d in [1, f.res] {
        for k in 4 * f.res..f.res * (f.res - 5) {
            let i = k % f.res;
            if i < 4 || i >= f.res - 5 || (0..6).any(|t| read::from_half(f.form[k + t * d - 2 * d][3]) < 0.9) {
                continue;
            }
            // Der Sprung liegt am steilsten zwischen k und k + d.
            let rise = |a: usize| (year(a + d) - year(a)).abs();
            let steepest = (0..5).all(|t| rise(k + t * d - 2 * d) <= rise(k));
            if !steepest || (year(k + 3 * d) - year(k - 2 * d)).abs() < 300.0 {
                continue;
            }
            let at = |t: f32| {
                let step = if d == 1 { [t, 0.0] } else { [0.0, t] };
                let xz = [0, 1].map(|c| f.rect[c] + ([i, k / f.res][c] as f32 + 1.0 + step[c]) * texel);
                read::aue_at(f, xz, 0.0)
            };
            if at(0.0).oxq < 1.5 {
                bow += 1;
                continue;
            }
            let edge = (-8..=8).map(|t| at(0.25 * t as f32).scarp.abs()).fold(0.0, f32::max) > 0.5;
            let calm = |a: usize, b: usize| (year(a) - year(b)).abs() < 5.0;
            let plateau = calm(k - 2 * d, k - 4 * d) && calm(k + 3 * d, k + 5 * d);
            for (sum, on) in [(&mut all, true), (&mut flat, plateau)] {
                sum[0] += on as u32;
                sum[1] += (on && edge) as u32;
            }
        }
    }
    println!("Alterssprünge ≥ 300 J.: {:.0} Welt unter Altarmen (nur fortgesetztes Jahr)", bow as f32 * texel);
    for (name, v) in [("auf der Bank", all), ("davon zwischen einheitlichen Flächen", flat)] {
        let share = 100.0 * v[1] as f32 / v[0].max(1) as f32;
        println!("  {name}: {:.0} Welt, als Kante lesbar {share:.0} %", v[0] as f32 * texel);
    }
}

/// Quer zu den Alterslinien von Kamm zu Kamm gehen, von einem festen Punktraster
/// aus; Abstände in Kanalbreiten.
fn crest_distances(f: &AueFields, width: f32) -> Vec<f32> {
    let step = 0.02;
    let starts = (f.rect[3] / 0.8) as usize;
    let mut out = Vec::new();
    for s in 0..starts * starts {
        let mut p = [0, 1].map(|c| f.rect[c] + 0.8 * ([s % starts, s / starts][c] as f32 + 0.5));
        let (mut before, mut last, mut crest) = (0.0f32, 0.0f32, None);
        let mut dir = [0.0f32; 2];
        for k in 0..(4.0 * width / step) as usize {
            let a = read::aue_at(f, p, 0.0);
            // Außerhalb zusammenhängender Rippen neu ansetzen.
            if a.young_dir == [0.0; 2] || a.on < 0.9 || a.scarp != 0.0 {
                break;
            }
            // Am jüngsten Punkt kehrt die Richtung um: dort pendelte der Weg.
            if dir[0] * a.young_dir[0] + dir[1] * a.young_dir[1] < 0.0 {
                break;
            }
            dir = a.young_dir;
            let top = last > 0.3 && last >= before && last > a.ridge;
            if top && let Some(c) = crest.replace(k) {
                out.push((k - c) as f32 * step / width);
            }
            (before, last) = (last, a.ridge);
            p = [p[0] + step * a.young_dir[0], p[1] + step * a.young_dir[1]];
        }
    }
    out
}

fn quantiles(v: &mut [f32]) -> String {
    if v.is_empty() {
        return "keine".into();
    }
    v.sort_by(f32::total_cmp);
    let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize];
    format!(
        "5 % {:.3} · 25 % {:.3} · 50 % {:.3} · 75 % {:.3} · 95 % {:.3}",
        at(0.05),
        at(0.25),
        at(0.5),
        at(0.75),
        at(0.95)
    )
}

fn maps(scene: &Scene, f: &AueFields, args: &Args) -> Result<(), Any> {
    let ground = floodplain::filtered_heights(scene)?;
    let w = &scene.manifest.world;
    let [cx, cz, edge] = args.crop.unwrap_or([f.rect[0] + 0.5 * f.rect[3], f.rect[1] + 0.5 * f.rect[3], f.rect[3]]);
    let pixel = edge / args.size as f32;
    let height = |p: [f32; 2]| {
        let c = [0, 1].map(|k| ((p[k] - w.grid_origin[k]) / w.cell).clamp(0.0, w.n as f32 - 1.001));
        let (i, j) = (c[0] as usize, c[1] as usize);
        let (u, v) = (c[0] - i as f32, c[1] - j as f32);
        let h = |i: usize, j: usize| ground[j * w.n + i];
        (h(i, j) * (1.0 - u) + h(i + 1, j) * u) * (1.0 - v) + (h(i, j + 1) * (1.0 - u) + h(i + 1, j + 1) * u) * v
    };
    let (sea, now) = (w.sea_level * w.height_scale, w.year as f32);
    // Hintergrund außerhalb der Aue: Geländehöhe in Grau, Meer dunkelblau.
    let back = |p: [f32; 2]| {
        let h = height(p) - sea;
        if h < 0.0 { [0.05, 0.08, 0.18] } else { [0.16 + 0.24 * (h / 20.0).min(1.0); 3] }
    };
    type Map<'a> = &'a dyn Fn([f32; 2], read::Aue) -> Rgb;
    let on = |p, a: read::Aue, c: Rgb| mix(back(p), c, a.on);
    let maps: [(&str, Map); 7] = [
        // Farbton: Ablagerungsjahr, Umlauf je 2000 Jahre. Hell jung, dunkel alt.
        // Weiß: Altersdiskordanz.
        ("alter", &|p, a| {
            let c = hue((now - a.age) / 2000.0).map(|v| v * (0.35 + 0.65 * (-a.age / 6000.0).exp()));
            on(p, a, mix(c, [1.0; 3], a.scarp.abs()))
        }),
        // Orange Kamm, blau Senke, grau keine Rippe.
        ("rippen", &|p, a| on(p, a, diverging(a.ridge))),
        // Mittelform: rot höher, blau tiefer, volle Farbe bei ±0,04 Welt.
        ("form", &|p, a| on(p, a, diverging(read::mean_form(f, p) / 0.04))),
        // Achse gelb, Rand grün, bis zum Saum q = 2,5 auslaufend.
        ("altarm", &|p, a| {
            let c = mix([0.95, 0.85, 0.25], [0.1, 0.45, 0.3], (a.oxq / 1.5).min(1.0));
            if a.oxq < 2.5 { c } else { on(p, a, [0.4, 0.4, 0.36]) }
        }),
        // Blau offen, grün Röhricht, braun verlandet.
        ("verlandung", &|p, a| {
            let c = mix([0.1, 0.35, 0.9], [0.55, 0.42, 0.2], a.fill);
            if a.oxq < 1.2 { c } else { on(p, a, [0.4, 0.4, 0.36]) }
        }),
        ("deckung", &|p, a| mix(back(p), mix([0.2, 0.55, 0.35], [0.9, 0.2, 0.2], a.scarp.abs()), a.on)),
        // Streiflicht aus Nordwest, 14° hoch, Höhe fünffach.
        ("relief", &|p, _| {
            let h = |dx: f32, dz: f32| {
                let q = [p[0] + dx * 0.03, p[1] + dz * 0.03];
                5.0 * (height(q) + read::aue_relief(f, q))
            };
            let n = [(h(-1.0, 0.0) - h(1.0, 0.0)) / 0.06, 1.0, (h(0.0, -1.0) - h(0.0, 1.0)) / 0.06];
            let len = (n[0] * n[0] + 1.0 + n[2] * n[2]).sqrt();
            [((-0.686 * n[0] + 0.242 * n[1] - 0.686 * n[2]) / len).max(0.0) * 1.6 + 0.08; 3]
        }),
    ];
    let stem = args.out.with_extension("");
    for (name, color) in maps {
        let image = image::RgbImage::from_fn(args.size, args.size, |x, y| {
            let p = [cx - 0.5 * edge + (x as f32 + 0.5) * pixel, cz - 0.5 * edge + (y as f32 + 0.5) * pixel];
            image::Rgb(color(p, read::aue_at(f, p, 0.0)).map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
        });
        let path = format!("{}-{name}.png", stem.display());
        image.save(Path::new(&path))?;
        println!("{path}");
    }
    Ok(())
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0))
}

/// −1 blau … 0 grau … +1 orange.
fn diverging(v: f32) -> Rgb {
    mix([0.45, 0.45, 0.42], if v > 0.0 { [0.98, 0.62, 0.2] } else { [0.1, 0.3, 0.75] }, v.abs())
}

fn hue(t: f32) -> Rgb {
    [0.0, 1.0 / 3.0, 2.0 / 3.0].map(|o| 0.55 + 0.4 * (std::f32::consts::TAU * (t + o)).cos())
}
