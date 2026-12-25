//! Zeiten und Prüfsummen von Gerinne und Aue: ein Umbau, der nichts ändern soll, lässt
//! alle Summen stehen. Sie gelten je Maschine. Mit einem früheren Stand derselben Welt misst es
//! den Schritt von dort.
//!
//! `cargo run --release -p scene --example water-fields -- <export> [läufe] [früherer export]`

use std::hash::{DefaultHasher, Hasher};
use std::time::Instant;

use scene::channel::{Params, fields_with_floodplain};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let scene = scene::Scene::load(args.next().ok_or("Aufruf: water-fields <export> [läufe] [früherer export]")?)?;
    let runs: usize = args.next().map_or(Ok(5), |v| v.parse())?;
    let (params, mut before) = (Params::default(), Default::default());
    if let Some(dir) = args.next() {
        fields_with_floodplain(&scene::Scene::load(dir)?, &params, &mut before)?;
    }
    let mut times = Vec::new();
    let mut result = None;
    for _ in 0..runs.max(1) {
        let mut memory = before.clone();
        let start = Instant::now();
        result = Some(fields_with_floodplain(&scene, &params, &mut memory)?);
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "fields_with_floodplain: Median {:.0} ms, kleinste {:.0}, größte {:.0}",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1]
    );
    let (water, aue) = result.expect("mindestens ein Lauf");
    let sum = |name: &str, bytes: &[u8]| {
        let mut h = DefaultHasher::new();
        h.write(bytes);
        println!("{name:8} {:016x}", h.finish());
    };
    sum("level", bytemuck::cast_slice(&water.level));
    sum("channel", bytemuck::cast_slice(&water.channel));
    sum("flow", bytemuck::cast_slice(&water.flow));
    sum("quality", bytemuck::cast_slice(&water.quality));
    sum("coast", bytemuck::cast_slice(&water.coast.data));
    sum("sim", bytemuck::cast_slice(&water.sim));
    sum("spray", bytemuck::cast_slice(&water.spray));
    sum("silt", &water.silt);
    sum("opening", bytemuck::cast_slice(&water.opening.beds));
    sum("drift", bytemuck::cast_slice(&water.opening.drift));
    sum("delta", bytemuck::cast_slice(&water.delta.data));
    sum("time", bytemuck::cast_slice(&aue.time));
    sum("form", bytemuck::cast_slice(&aue.form));
    sum("chron", bytemuck::cast_slice(&aue.chron));
    // Nur, was mit Deckung in der Nähe überhaupt gelesen wird.
    let (res, half) = (aue.res, aue.res * aue.res);
    let on = |k: usize| aue.form[k][3] != 0;
    let near = |k: usize| {
        let (i, j) = (k % res, k / res);
        (j.saturating_sub(2)..(j + 3).min(res))
            .any(|b| (i.saturating_sub(2)..(i + 3).min(res)).any(|a| on(b * res + a)))
    };
    let seen: Vec<usize> = (0..half).filter(|&k| near(k)).collect();
    let time: Vec<[f32; 4]> = seen.iter().map(|&k| aue.time[k]).collect();
    let form: Vec<[u16; 4]> = seen.iter().flat_map(|&k| [aue.form[k], aue.form[half + k]]).collect();
    sum("sichtbar", [bytemuck::cast_slice::<_, u8>(&time), bytemuck::cast_slice(&form)].concat().as_slice());
    Ok(())
}
