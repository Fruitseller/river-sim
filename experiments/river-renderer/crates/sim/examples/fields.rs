//! Was ein neuer Weltstand auf der CPU kostet (LIVE_PLAN § M0): Felder über die Brücke
//! holen, dann alles, was der Feld-Worker daraus rechnet. Median und Spanne je Zeile.
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example fields -- [Läufe, 5] [Seed, 1337]
//! ```

use std::time::Instant;

use renderer::fields::{synth, wind};
use scene::{channel, floodplain};
use sim::build_scene;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let runs: usize = args.next().map_or(Ok(5), |v| v.parse())?;
    let seed: u32 = args.next().map_or(Ok(1337), |v| v.parse())?;

    let mut world = simbridge::World::new(seed)?;
    let mut names: Vec<&str> = Vec::new();
    let mut times: Vec<Vec<f64>> = Vec::new();
    let mut record = |k: usize, name: &'static str, start: Instant| {
        if k == names.len() {
            names.push(name);
            times.push(Vec::new());
        }
        times[k].push(start.elapsed().as_secs_f64() * 1000.0);
    };
    macro_rules! time {
        ($k:expr, $name:expr, $work:expr) => {{
            let start = Instant::now();
            let out = $work;
            record($k, $name, start);
            out
        }};
    }
    let params = channel::Params::default();
    // Je Lauf ein neuer Stand, und alt neben neu: gleiche Bedingungen für beide.
    for _ in 0..runs {
        time!(0, "Sim-Schritt, 200 Jahre", world.step(200.0)?);
        time!(1, "schnelles Paket: Höhe kopieren", world.field::<f32>("sim_h")?);
        time!(2, "Frame-Felder in Swift (prepare_frame)", world.prepare_frame()?);
        let scene = time!(3, "alle Felder kopieren, from_parts", build_scene(&mut world).map_err(anyhow::Error::msg)?);
        time!(4, "  davon sim_flowWeight", world.field_bytes("sim_flowWeight")?);
        time!(5, "Gerinne allein (channel::fields)", channel::fields(&scene, &params)?);
        time!(6, "Aue allein (floodplain::fields)", floodplain::fields(&scene)?);
        time!(
            7,
            "beide mit geteiltem past",
            channel::fields_with_floodplain(&scene, &params, &mut Default::default())?
        );
        time!(8, "Synthese-Vorbereitung", synth::Prepared::new(&scene, params.min_discharge)?);
        let w = &scene.manifest.world;
        let heights: Vec<f32> = scene.buffer("heights")?.f32s()?.iter().map(|h| h * w.height_scale).collect();
        time!(9, "Wind (wind::flow)", wind::flow(&heights, w.n, w.cell, w.sea_level * w.height_scale));
    }

    let threads = std::thread::available_parallelism()?;
    println!("Seed {seed}, Jahr {}, {runs} Läufe, {threads} Threads", world.year());
    println!("{:<42}{:>10}{:>10}{:>10}", "ms", "Median", "min", "max");
    for (name, times) in names.iter().zip(&mut times) {
        times.sort_by(f64::total_cmp);
        let (median, max) = (times[times.len() / 2], times[times.len() - 1]);
        println!("{name:<42}{median:>10.1}{:>10.1}{max:>10.1}", times[0]);
    }
    Ok(())
}
