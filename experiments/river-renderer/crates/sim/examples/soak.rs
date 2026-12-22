//! Dauerlauf und Kosten an der Brücke: Zeitraffer-Takte mit regelmäßigen vollen Paketen
//! und Spielständen, dazu der Speicher des Prozesses (Linux: /proc/self/statm).
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example soak -- [Takte, 2000] [n, 0] [Jahre je Takt, 15] [Teile, vsl]
//! ```
//! Alle 5 Takte ein volles Paket (Teil `v`), alle 50 ein Spielstand (`s`), alle 200 ein
//! Laden (`l`, braucht `s`). Weglassen grenzt ein, was den Prozess wachsen lässt.

use std::time::Instant;

use sim::build_scene;
use simbridge::World;

/// (Belegt, Höchststand) in MB.
fn memory() -> (f64, f64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let read = |key: &str| {
        let line = status.lines().find(|l| l.starts_with(key)).unwrap_or("x 0");
        line.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0
    };
    (read("VmRSS:"), read("VmHWM:"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |k: usize, default: f64| args.get(k).map_or(Ok(default), |v| v.parse::<f64>());
    let (ticks, n, years) = (arg(0, 2000.0)? as usize, arg(1, 0.0)? as i32, arg(2, 15.0)?);
    let parts = args.get(3).map_or("vsl", String::as_str);
    let path = std::env::temp_dir().join(format!("soak-{}.rsworld", std::process::id()));

    let names = [
        "Takt (step)",
        "Höhe kopieren (schnelles Paket)",
        "prepare_frame",
        "build_scene gesamt (volles Paket)",
        "  davon sim_flowWeight",
        "Speichern",
        "Laden (nur load)",
        "saved_grid_size (vor jedem Laden)",
        "recompute_flow",
        "Seespiegel kopieren (Strichende)",
        "sim_receiver und sim_area kopieren (Strichende)",
    ];
    let mut times: Vec<Vec<f64>> = vec![Vec::new(); names.len()];
    macro_rules! time {
        ($k:expr, $work:expr) => {{
            let start = Instant::now();
            let out = $work;
            times[$k].push(start.elapsed().as_secs_f64() * 1000.0);
            out
        }};
    }
    let start = Instant::now();
    let mut world = World::with_grid(1337, n, None)?;
    println!("n = {}, erzeugt in {:.1} s", world.grid_size(), start.elapsed().as_secs_f64());
    println!("Takt;RSS MB;Höchststand MB;Jahr");
    for tick in 0..=ticks {
        if tick % 100 == 0 {
            let (now, peak) = memory();
            println!("{tick};{now:.0};{peak:.0};{:.0}", world.year());
        }
        time!(0, world.step(years)?);
        std::hint::black_box(time!(1, world.field::<f32>("sim_h")?));
        std::hint::black_box(time!(9, world.field::<f32>("sim_waterLevel")?));
        std::hint::black_box(time!(10, (world.field_bytes("sim_receiver")?, world.field_bytes("sim_area")?)));
        if tick % 5 == 0 && parts.contains('v') {
            // build_scene ruft prepare_frame selbst; der zweite Ruf kostet dann nichts.
            let whole = Instant::now();
            time!(2, world.prepare_frame()?);
            std::hint::black_box(build_scene(&mut world)?);
            times[3].push(whole.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(time!(4, world.field_bytes("sim_flowWeight")?));
        }
        if tick % 50 == 0 && parts.contains('s') {
            time!(5, world.save(&path)?);
            time!(8, world.recompute_flow()?);
        }
        if tick % 200 == 199 && parts.contains('l') {
            time!(7, simbridge::saved_grid_size(&path)?);
            time!(6, world.load(&path)?);
        }
    }
    if parts.contains('s') {
        println!("Spielstand: {:.1} MB", std::fs::metadata(&path)?.len() as f64 / 1048576.0);
        std::fs::remove_file(&path)?;
    }
    println!("{:<50}{:>9}{:>9}{:>9}{:>7}", "ms", "Median", "p95", "max", "Läufe");
    for (name, times) in names.iter().zip(&mut times) {
        times.sort_by(f64::total_cmp);
        let Some(max) = times.last() else { continue };
        let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
        println!("{name:<50}{:>9.1}{:>9.1}{max:>9.1}{:>7}", at(0.5), at(0.95), times.len());
    }
    Ok(())
}
