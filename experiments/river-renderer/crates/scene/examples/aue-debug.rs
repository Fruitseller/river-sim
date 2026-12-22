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
//!
//! `--dump <datei>` schreibt das Relief, `--measure <datei>` prüft ein so geschriebenes
//! statt des eigenen: so misst man zwei Fassungen des Moduls am selben Maß.

use std::path::{Path, PathBuf};

use scene::Scene;
use scene::floodplain::check::{self, Shape};
use scene::floodplain::{self, AueFields, read};

type Any = Box<dyn std::error::Error>;
type Rgb = [f32; 3];

struct Args {
    export: String,
    out: PathBuf,
    crop: Option<[f32; 3]>,
    size: u32,
    dump: Option<PathBuf>,
    measure: Option<PathBuf>,
}

fn args() -> Result<Args, Any> {
    let (mut export, mut out, mut crop, mut size, mut dump, mut measure) = (None, None, None, 1440, None, None);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a}: Wert fehlt"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--dump" => dump = Some(PathBuf::from(value()?)),
            "--measure" => measure = Some(PathBuf::from(value()?)),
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
    Ok(Args { export: export.ok_or(usage)?, out: out.ok_or(usage)?, crop, size, dump, measure })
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
    if let Some(path) = &args.dump {
        std::fs::write(path, Shape::new(&f).relief.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
    }
    if let Some(path) = &args.measure {
        let bytes = std::fs::read(path)?;
        let relief = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        println!("{}", check::check(&scene, &Shape { relief, ..Shape::new(&f) })?);
        return Ok(());
    }
    statistics(&scene, &f)?;
    maps(&scene, &f, &args)
}

fn statistics(scene: &Scene, f: &AueFields) -> Result<(), Any> {
    let w = &scene.manifest.world;
    let info = &f.info;
    println!("Jahr {} · Kanalbreite {:.2} Zellen = {:.2} Welt", w.year, info.width, info.width * w.cell);
    let texel = f.rect[3] / f.res as f32;
    let heights = scene.buffer("heights").and_then(|b| b.f32s())?;
    let (mut land, mut aue, mut bed, mut walls) = (0u32, 0u32, 0u32, 0u32);
    let (mut ages, mut hub) = (Vec::new(), Vec::new());
    for k in 0..f.res * f.res {
        let (i, j) = (k % f.res, k / f.res);
        land += (heights[j / 2 * w.n + i / 2] > w.sea_level) as u32;
        if read::from_half(f.form[k][3]) < 0.5 {
            continue;
        }
        let a = read::aue_at(f, [f.rect[0] + (i as f32 + 0.5) * texel, f.rect[1] + (j as f32 + 0.5) * texel], 0.0);
        aue += 1;
        bed += (a.oxq < 1.0) as u32;
        walls += (a.ridge.abs() > 0.2) as u32;
        if a.oxq >= 1.0 {
            ages.push(a.age);
            hub.push(a.amp * a.ridge.abs());
        }
    }
    let share = |a: u32, b: u32| 100.0 * a as f32 / b.max(1) as f32;
    println!(
        "Fläche: Aue {:.1} % des Lands, davon Altarm-Betten {:.0} %, Wälle und Senken (|ridge| > 0,2) {:.0} %",
        share(aue, land),
        share(bed, aue),
        share(walls, aue)
    );
    let cells = scene.buffer("sim_barAge").and_then(|b| b.f32s()).unwrap_or_default();
    let banks: Vec<usize> = (0..cells.len()).filter(|&k| cells[k] >= 0.0).collect();
    let covered = |k: &&usize| read::from_half(f.form[2 * (**k / w.n) * f.res + 2 * (**k % w.n)][3]) > 0.5;
    println!(
        "Bankzellen im Export {}, davon {:.0} % in der Deckung (Rest: heutiger Fluss, Steilhang, Flecken) · ohne Lappen {} · aufgefüllte Lücken {}",
        banks.len(),
        share(banks.iter().filter(covered).count() as u32, banks.len() as u32),
        info.dropped,
        info.closed
    );
    let with = info.lobes.iter().filter(|l| l.count > 0).count();
    let shores: usize = info.lobes.iter().map(|l| l.count).sum();
    println!(
        "Lappen {} · mit Uferlinien {with} · Uferlinien {shores} (Tabelle bis {}) · {} liefen im Kreis",
        info.lobes.len(),
        info.shores.len(),
        info.rings
    );
    println!("Weg der Bögen (b)   {}", quantiles(&mut info.lobes.iter().map(|l| l.travel).collect::<Vec<_>>()));
    println!("Alter der Bänke (J.) {}", quantiles(&mut ages));
    println!("Hub der Wälle (Welt) {}", quantiles(&mut hub));
    let bows: Vec<usize> =
        info.arms.iter().map(|a| a.index).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    println!(
        "Altarme im Export {} · ab 20 Knoten {} · sichtbar {} in {} Stücken",
        info.all_arms.len(),
        info.all_arms.iter().filter(|a| a.0 >= 20).count(),
        bows.len(),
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
    grounds(f);
    println!("{}", check::check(scene, &Shape::new(f))?);
    Ok(())
}

/// Warum ein Stück Bank keine Wälle trägt, je Texel der erste zutreffende Grund.
fn grounds(f: &AueFields) {
    let texel = f.rect[3] / f.res as f32;
    let info = &f.info;
    let mut count = [0u32; 7];
    for k in (0..f.res * f.res).filter(|&k| read::from_half(f.form[k][3]) > 0.5) {
        let xz = [0, 1].map(|c| f.rect[c] + ([k % f.res, k / f.res][c] as f32 + 0.5) * texel);
        let a = read::aue_at(f, xz, 0.0);
        let phase = f.time[k][1];
        let lobe = info.lobes.partition_point(|l| l.first as f32 <= phase + 2.0).saturating_sub(1);
        let lobe = &info.lobes[lobe];
        let hub = info.shores.get(phase.round().max(0.0) as usize).map_or(0.0, |s| s.hub);
        let why = match () {
            _ if a.oxq < 1.3 => 0,
            _ if lobe.count == 0 && lobe.years[0] - lobe.years[1] < 300.0 => 1,
            _ if lobe.count == 0 => 2,
            _ if a.young_dir == [0.0; 2] => 3,
            _ if hub < 0.4 => 4,
            _ if a.amp * a.ridge.abs() < 0.002 && a.disc.abs() < 3.4 * texel => 5,
            _ => 6,
        };
        count[why] += 1;
    }
    let all = count.iter().sum::<u32>().max(1) as f32;
    let names =
        ["Altarm", "einheitliches Alter", "Weg unter 0,4 b", "ebener Kern", "Lage unsicher", "an der Grenze", "Wälle"];
    let text: Vec<_> = names.iter().zip(count).map(|(n, c)| format!("{n} {:.0} %", 100.0 * c as f32 / all)).collect();
    println!("Aue nach Grund: {}", text.join(" · "));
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
    let water = scene::channel::rivers(scene, &Default::default())?;
    let river = |p: [f32; 2]| {
        water.iter().flatten().any(|s| (s.pos[0] - p[0]).hypot(s.pos[1] - p[1]) < 0.5 * (s.half[0] + s.half[1]))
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
        // Nur das Relief der Aue auf ebenem Grund, Höhe zweifach, Sonne aus
        // Nordwest, 26° hoch wie im Export. Der heutige Fluss blau.
        ("relief", &|p, a| {
            let d = 0.03;
            let h = |x: f32, z: f32| 2.0 * read::aue_relief(f, [p[0] + x * d, p[1] + z * d]);
            let n = [(h(-1.0, 0.0) - h(1.0, 0.0)) / (2.0 * d), (h(0.0, -1.0) - h(0.0, 1.0)) / (2.0 * d)];
            let sun = [-0.636, 0.438, -0.636];
            let lit = (sun[0] * n[0] + sun[1] + sun[2] * n[1]) / (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
            mix([0.12, 0.2, 0.32], [0.95 * lit.max(0.0) + 0.05; 3], if river(p) { 0.0 } else { 0.35 + 0.65 * a.on })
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
