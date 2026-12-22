//! Dauerprüfung der Flussfelder: viele tausend Jahre, alle rund 200 Jahre ein Stand mit dem
//! Gedächtnis des vorigen wie im Zeitraffer, dazu Striche. Ohne GPU, schneller als im Fenster.
//!
//! `dauer [seed] [jahre] [striche je 1000 jahre]`. Endet mit Fehler, wenn ein Stand ausfällt.

use std::panic::{AssertUnwindSafe, catch_unwind};

use simbridge::{Tool, World};

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<f64>().expect("Zahl"));
    let mut next = |default| args.next().unwrap_or(default);
    let (seed, years, strokes) = (next(1337.0) as u32, next(20_000.0), next(3.0));
    let mut world = World::new(seed).unwrap();
    world.recompute_flow().unwrap();
    let mut memory = scene::Memory::default();
    let (mut dice, mut states, mut dead) = (seed | 1, 0, 0);
    let mut roll = move || {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        f64::from(dice) / f64::from(u32::MAX)
    };
    while world.year() < years {
        // Takte wie im Spiel, je Stand verschieden viele.
        for _ in 0..8 + (roll() * 10.0) as usize {
            world.step(15.0).unwrap();
        }
        if roll() < strokes * 0.2 {
            stroke(&mut world, &mut roll);
        }
        let scene = sim::build_scene(&mut world).unwrap();
        let params = scene::channel::Params::default();
        let fields = || scene::channel::fields_with_floodplain(&scene, &params, &mut memory).map(drop);
        states += 1;
        if !matches!(catch_unwind(AssertUnwindSafe(fields)), Ok(Ok(()))) {
            dead += 1;
            println!("Seed {seed}: Stand im Jahr {:.0} ausgefallen", world.year());
            memory = Default::default();
        }
    }
    println!("Seed {seed}: {states} Stände bis Jahr {:.0}, {dead} ausgefallen", world.year());
    std::process::exit((dead > 0) as i32);
}

/// Ein kurzer Strich, heben oder senken, bevorzugt an Flüssen: Dort ändert er Läufe.
fn stroke(world: &mut World, roll: &mut impl FnMut() -> f64) {
    let (area, n) = (world.field::<f32>("sim_area").unwrap(), world.grid_size());
    let most = area.iter().copied().fold(0.0, f32::max);
    let wet: Vec<usize> = (0..n * n).filter(|&k| area[k] > 0.02 * most).collect();
    let k = wet[(roll() * (wet.len() - 1) as f64) as usize];
    let at = |i: usize| i as f64 * world.cell_size() - 0.5 * world.world_size();
    let (x, z) = (at(k % n), at(k / n));
    let tool = if roll() < 0.5 { Tool::Raise } else { Tool::Lower };
    let radius = 1.0 + 9.0 * roll();
    for _ in 0..10 + (roll() * 40.0) as usize {
        world.brush(tool, x, z, radius, 1.0).unwrap();
    }
    world.recompute_flow().unwrap();
}
