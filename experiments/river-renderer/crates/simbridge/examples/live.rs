//! Treibt eine Welt wie ein Spiel es täte: erzeugen, im Hintergrund rechnen,
//! pinseln, Felder kopieren. Druckt Größen und Laufzeiten.
//!
//! ```sh
//! cargo run --release -p simbridge --example live -- --seed 1337 --years 2000
//! ```
//! Weitere Schalter: `--step <Jahre je Schritt>` (100), `--n <Gitter>` (0 =
//! Produktion).

use simbridge::{ElementType, Tool, World, fields};
use std::error::Error;
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Median und Maximum in ms.
fn summary(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    match times.last() {
        Some(max) => format!("{:.1} ms Median, {max:.1} ms max, {} Läufe", times[times.len() / 2], times.len()),
        None => "kein Lauf".into(),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let (mut seed, mut years, mut step, mut n) = (1337u32, 2000.0f64, 100.0f64, 0i32);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} ohne Wert"))?;
        match flag.as_str() {
            "--seed" => seed = value.parse()?,
            "--years" => years = value.parse()?,
            "--step" => step = value.parse()?,
            "--n" => n = value.parse()?,
            _ => return Err(format!("unbekannter Schalter {flag}").into()),
        }
    }

    let start = Instant::now();
    let mut world = World::with_grid(seed, n, None)?;
    println!(
        "Welt {seed}: {n}×{n} Zellen, Kante {:.1}, Jahr {}, erzeugt samt Einlauf in {:.1} s",
        world.world_size(),
        world.year(),
        start.elapsed().as_secs_f64(),
        n = world.grid_size(),
    );

    // Zeitraffer: der „Bildtakt“ fragt nur nach, die Felder kommen danach.
    let end = world.year() + years;
    let (mut steps, mut longest_poll) = (Vec::new(), Duration::ZERO);
    while world.year() < end {
        let start = Instant::now();
        world.begin_step(step.min(end - world.year()))?;
        loop {
            let poll = Instant::now();
            let ready = world.step_ready();
            longest_poll = longest_poll.max(poll.elapsed());
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        world.finish_step()?;
        steps.push(ms(start.elapsed()));
    }
    println!("Hintergrund-Schritt à {step} Jahre: {}", summary(steps));
    println!("längste step_ready-Abfrage: {:.3} ms", ms(longest_poll));

    // Ein Strich von 30 Hieben über die Weltmitte, danach der Nachzug.
    let mut strokes = Vec::new();
    for k in 0..30 {
        let start = Instant::now();
        world.brush(Tool::Raise, f64::from(k) * 0.1, 0.0, world.world_size() * 0.05, 1.0)?;
        strokes.push(ms(start.elapsed()));
    }
    println!("Pinselhieb: {}", summary(strokes));
    let start = Instant::now();
    world.recompute_flow()?;
    println!("Nachzug (recompute_flow): {:.1} ms", ms(start.elapsed()));

    let start = Instant::now();
    world.prepare_frame()?;
    println!("Frame-Felder rechnen (prepare_frame): {:.1} ms", ms(start.elapsed()));

    println!("\n{:<26}{:>5}{:>12}{:>10}", "Feld", "Typ", "Bytes", "ms");
    let mut total = (0, 0.0);
    for field in fields() {
        let (bytes, time) = match field.element {
            ElementType::F32 => copy::<f32>(&world, field.name)?,
            ElementType::I32 => copy::<i32>(&world, field.name)?,
            ElementType::U32 => copy::<u32>(&world, field.name)?,
            ElementType::U8 => copy::<u8>(&world, field.name)?,
        };
        println!("{:<26}{:>5}{bytes:>12}{time:>10.2}", field.name, format!("{:?}", field.element).to_lowercase());
        total = (total.0 + bytes, total.1 + time);
    }
    println!("{:<31}{:>12}{:>10.2}", "zusammen", total.0, total.1);
    println!("\nJahr {}, Fingerabdruck {:016x}", world.year(), world.fingerprint()?);
    Ok(())
}

/// Bytes und Median-Zeit aus fünf Kopien in denselben Puffer, wie im Spiel.
fn copy<T: simbridge::Element>(world: &World, name: &str) -> Result<(usize, f64), simbridge::Error> {
    let mut buffer = Vec::<T>::new();
    world.read_field(name, &mut buffer)?;
    let mut times = [0.0; 5];
    for time in &mut times {
        let start = Instant::now();
        world.read_field(name, &mut buffer)?;
        *time = ms(start.elapsed());
    }
    times.sort_by(f64::total_cmp);
    Ok((buffer.len() * size_of::<T>(), times[2]))
}
