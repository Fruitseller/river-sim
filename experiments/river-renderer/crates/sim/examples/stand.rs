//! Schreibt einen Spielstand kurz vor einem Ereignis, für Aufnahmen mit `riversim <datei> --lapse …`.
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example stand -- <datei.rsworld> [Jahr, 900] [Seed, 1337]
//! ```
//!
//! Schritte von 15 Jahren, ein Takt des Spiels bei 60 J./s: Größere führten in eine andere Welt.

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let file: std::path::PathBuf = args.next().map(Into::into).ok_or_else(|| anyhow::anyhow!("welche Datei?"))?;
    let year: f64 = args.next().map_or(Ok(900.0), |v| v.parse())?;
    let mut world = simbridge::World::new(args.next().map_or(Ok(1337), |v| v.parse())?)?;
    while world.year() < year {
        world.step(f64::min(15.0, year - world.year()))?;
    }
    println!("Jahr {}: {} Bytes", world.year(), world.save(&file)?);
    Ok(())
}
