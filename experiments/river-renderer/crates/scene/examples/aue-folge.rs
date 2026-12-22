//! Wie stark springt die Aue zwischen den Ständen einer Folge, mit und ohne Gedächtnis?
//!
//! `cargo run --release -p scene --example aue-folge -- <folge-ordner> [von bis]`
//!
//! Gezählt werden Texel, die in einem der beiden Stände zur Aue gehören. Einer springt, wenn
//! sich seine Deckung, sein Alter (über die vergangene Zeit hinaus), seine Schnittkante oder
//! seine Höhe sichtbar ändert.

use std::path::PathBuf;

use scene::channel::{Params, fields_with_floodplain};
use scene::floodplain::{AueFields, read};
use scene::{Memory, Scene};

/// Je Texel: Deckung, Alter, Schnittkante, Höhe, Deckung des Altarm-Betts.
type Seen = Vec<[f32; 5]>;

fn seen(f: &AueFields, year: f64) -> Seen {
    let size = f.rect[3] / f.res as f32;
    let at = |k: usize| [0, 1].map(|c| f.rect[c] + ([k % f.res, k / f.res][c] as f32 + 0.5) * size);
    (0..f.res * f.res)
        .map(|k| {
            let a = read::aue_at(f, at(k), 0.0);
            let cut = if a.disc.abs() < 0.4 { a.cut } else { 0.0 };
            [a.on, (year as f32 - f.time[k][0]).max(0.0), cut, read::aue_relief(f, at(k)), a.oxbow]
        })
        .collect()
}

fn jumps(a: &Seen, b: &Seen, passed: f32) -> (usize, [usize; 5]) {
    let (mut all, mut count) = (0, [0; 5]);
    for (a, b) in a.iter().zip(b).filter(|(a, b)| a[0].max(b[0]) > 0.5) {
        all += 1;
        let both = a[0].min(b[0]) > 0.5;
        let aged = ((b[1] + 50.0) / (a[1] + passed + 50.0)).ln().abs() > 0.3;
        let each = [(a[0] - b[0]).abs() > 0.25, both && aged, (a[2] - b[2]).abs() > 0.25, (a[3] - b[3]).abs() > 0.015];
        count[0] += each.contains(&true) as usize;
        (0..4).for_each(|k| count[k + 1] += each[k] as usize);
    }
    (all, count)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().ok_or("Aufruf: aue-folge <folge-ordner> [von bis]")?;
    let range = match &args[1..] {
        [from, to] => from.parse::<f64>()?..=to.parse()?,
        _ => 0.0..=f64::MAX,
    };
    let mut states: Vec<PathBuf> = std::fs::read_dir(folder)?.flatten().map(|e| e.path()).collect();
    states.retain(|p| p.join("manifest.json").exists());
    states.sort();
    let params = Params { res: 1024, ..Params::default() };
    let (mut memory, mut last): (Memory, Option<(f64, [Seen; 2])>) = Default::default();
    println!("Schritt | Texel der Aue | springt (Deckung, Alter, Kante, Höhe) in %, mit Gedächtnis | ohne");
    for dir in states {
        let scene = Scene::load(&dir)?;
        let year = scene.manifest.world.year;
        if !range.contains(&year) {
            continue;
        }
        let start = std::time::Instant::now();
        let with = fields_with_floodplain(&scene, &params, &mut memory)?.1;
        let ms = start.elapsed().as_millis();
        let now = [seen(&with, year), seen(&fields_with_floodplain(&scene, &params, &mut Memory::default())?.1, year)];
        // AUE_DUMP=<ordner>: das Gesehene je Stand als f32, erst mit, dann ohne Gedächtnis.
        if let Some(to) = std::env::var_os("AUE_DUMP") {
            for (seen, name) in now.iter().zip(["mit", "ohne"]) {
                let bytes: Vec<u8> = seen.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                std::fs::write(std::path::Path::new(&to).join(format!("{name}-{year}.f32")), bytes)?;
            }
        }
        if let Some((before, last)) = &last {
            let side = |k: usize| {
                let (all, c) = jumps(&last[k], &now[k], (year - before) as f32);
                let part = c.map(|c| format!("{:.1}", 100.0 * c as f32 / all.max(1) as f32));
                (all, format!("{} ({}, {}, {}, {})", part[0], part[1], part[2], part[3], part[4]))
            };
            let ((all, with), (_, without)) = (side(0), side(1));
            println!("{before} -> {year} | {all} | {with} | {without} | {ms} ms");
        }
        last = Some((year, now));
    }
    Ok(())
}
