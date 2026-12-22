//! Schreibt eine Folge von Weltständen als Ordner, die `Scene::load` liest, und die
//! Unterschiede je Feld dazwischen als Tabelle (`deltas.md`). Je Ordner alle Felder der
//! Brücke: der Sim-Teil eines Exports und die Frame-Felder (Masken, Wasserfeld, Farben,
//! Höhenbänder), mehr als `Packet::Full` trägt. Ohne das Mesh der Flussbänder,
//! `godot.png` und Spielstand, die Kamera ist ein Platzhalter. `folge.json` nennt die
//! Stände der Reihe nach mit Jahr und Fingerabdruck (nur je Maschine vergleichbar).
//!
//! ```sh
//! cargo run --release -p sim --features bridge --example record -- <ordner> \
//!     [--seed 1337] [--year 20000] [--gaps 15,45,60,120,240] [--step 15] [--settle 500]
//! ```
//!
//! `--gaps`: Jahre zwischen den Ständen. `--step`: Jahre je Schritt dazwischen; 15 ist
//! ein Takt bei 60 J./s. Wie im Spiel folgt auf jeden Schritt ein Frame: daran hängt
//! das Gedächtnis der Waldmaske (Wald wächst langsam nach).
//! `water`, `protect` und `forest` hängen damit an allen früheren Frames. Dieselbe Folge
//! entsteht nur mit derselben Vorgeschichte, also denselben Schaltern; der Fingerabdruck
//! in `folge.json` deckt diese drei Felder NICHT ab.
//!
//! `--settle`: so viele Jahre vor dem ersten Stand laufen schon in kleinen Schritten,
//! davor in 2000ern; beim Wechsel springt die Welt nach. Dort und alle 1000 Jahre danach
//! koppelt der Mäandergürtel in EINEM Schritt neu ans Flussnetz
//! (`meanderBeltCouplingYears`). Mit 500 liegt das außerhalb der Folge, mit 1000 im
//! ersten Abstand: so lässt sich der Ruck eigens aufzeichnen.

use std::fmt::Write;
use std::path::PathBuf;

use anyhow::{Context, bail};
use scene::{Buffer, DType, Scene};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(
        args.next().context("Aufruf: record <ordner> [--seed …] [--year …] [--gaps …] [--step …] [--settle …]")?,
    );
    let (mut seed, mut year, mut gaps, mut tick) =
        (1337u32, 20_000.0f64, vec![15.0f64, 45.0, 60.0, 120.0, 240.0], 15.0f64);
    let mut settle = 500.0f64;
    while let Some(flag) = args.next() {
        let value = args.next().with_context(|| format!("{flag} ohne Wert"))?;
        match flag.as_str() {
            "--seed" => seed = value.parse()?,
            "--year" => year = value.parse()?,
            "--gaps" => gaps = value.split(',').map(str::parse).collect::<Result<_, _>>()?,
            "--step" => tick = value.parse()?,
            "--settle" => settle = value.parse()?,
            _ => bail!("unbekannter Schalter {flag}"),
        }
    }
    anyhow::ensure!(tick > 0.0, "--step muss positiv sein");

    let mut world = simbridge::World::new(seed)?;
    world.recompute_flow()?; // wie das Spiel nach dem Erzeugen
    let timelapse = |world: &mut simbridge::World, years: f64| -> anyhow::Result<()> {
        let end = world.year() + years;
        while end - world.year() > 1e-6 {
            world.step(tick.min(end - world.year()))?;
            world.prepare_frame()?;
        }
        Ok(())
    };
    settle = settle.clamp(0.0, year);
    while year - settle - world.year() > 1e-6 {
        world.step((year - settle - world.year()).min(2000.0))?;
    }
    timelapse(&mut world, settle)?;

    let names: Vec<&str> = simbridge::fields().iter().map(|f| f.name).collect();
    let mut states: Vec<Scene> = Vec::new();
    let mut sequence = Vec::new();
    for gap in std::iter::once(0.0).chain(gaps) {
        timelapse(&mut world, gap)?;
        let scene = sim::build_scene_with(&mut world, &names).map_err(anyhow::Error::msg)?;
        let name = format!("{seed}-{:06.0}", world.year());
        let dir = out.join(&name);
        scene.save(&dir)?;
        Scene::load(&dir)?;
        println!("{}", dir.display());
        let fingerprint = format!("{:016x}", world.fingerprint()?);
        sequence.push(serde_json::json!({ "ordner": name, "jahr": world.year(), "fingerabdruck": fingerprint }));
        states.push(scene);
    }
    let sequence = serde_json::json!({ "seed": seed, "schritt_jahre": tick, "staende": sequence });
    std::fs::write(out.join("folge.json"), serde_json::to_string_pretty(&sequence)?)?;
    let table = table(&states)?;
    std::fs::write(out.join("deltas.md"), &table)?;
    println!("\n{table}");
    Ok(())
}

/// Zeile je Feld, Spalte je Abstand: Anteil geänderter Werte in Prozent, dann p99 und
/// Maximum des Betrags der Änderung über ALLE Werte, in der Einheit des Felds.
fn table(states: &[Scene]) -> anyhow::Result<String> {
    let mut out =
        String::from("Je Abstand: geänderte Werte in % · p99 · Maximum der Änderung (Einheit des Felds).\n\n| Feld |");
    for pair in states.windows(2) {
        write!(out, " {:.0} J. |", pair[1].manifest.world.year - pair[0].manifest.world.year)?;
    }
    write!(out, "\n| --- |{}\n", " ---: |".repeat(states.len() - 1))?;
    // Ein Feld kann in einem Stand leer sein und fehlen.
    let names: std::collections::BTreeSet<&String> = states.iter().flat_map(|s| s.buffers.keys()).collect();
    for name in names {
        write!(out, "| `{name}` |")?;
        for pair in states.windows(2) {
            write!(out, " {} |", delta(pair[0].buffers.get(name), pair[1].buffers.get(name))?)?;
        }
        out.push('\n');
    }
    Ok(out)
}

/// Nummern und Klassen: der Abstand zweier Werte sagt nichts.
const LABELS: [&str; 4] = ["sim_receiver", "sim_floodParent", "sim_order", "sim_vegClass"];

fn delta(a: Option<&Buffer>, b: Option<&Buffer>) -> anyhow::Result<String> {
    let (Some(a), Some(b)) = (a, b) else { return Ok("fehlt".into()) };
    if a.shape != b.shape {
        return Ok(format!("{} → {} Einträge", a.rows(), b.rows()));
    }
    let (a_values, b_values) = (values(a)?, values(b)?);
    let mut change: Vec<f64> =
        a_values.iter().zip(&b_values).map(|(a, b)| if a == b { 0.0 } else { (a - b).abs() }).collect();
    let share = 100.0 * change.iter().filter(|d| **d != 0.0).count() as f64 / change.len() as f64;
    if share == 0.0 {
        return Ok("–".into());
    }
    if LABELS.contains(&a.name.as_str()) {
        return Ok(format!("{share:.1}"));
    }
    change.sort_by(f64::total_cmp);
    let (p99, max) = (change[(change.len() - 1) * 99 / 100], change[change.len() - 1]);
    Ok(format!("{share:.1} · {} · {}", short(p99), short(max)))
}

/// Drei geltende Stellen ohne Zehnerpotenz.
fn short(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return format!("{v}");
    }
    let digits = (2 - v.abs().log10().floor() as i32).clamp(0, 6) as usize;
    format!("{v:.digits$}")
}

fn values(b: &Buffer) -> anyhow::Result<Vec<f64>> {
    Ok(match b.dtype {
        DType::F32 => b.f32s()?.into_iter().map(f64::from).collect(),
        DType::U8 => b.u8s()?.iter().map(|&v| f64::from(v)).collect(),
        // Auch negative i32 (−1 = kein Empfänger).
        _ => b.bytes.as_chunks::<4>().0.iter().map(|c| f64::from(i32::from_le_bytes(*c))).collect(),
    })
}
