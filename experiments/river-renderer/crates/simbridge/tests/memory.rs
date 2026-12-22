//! Speicher bleibt beschränkt. Vor allem für macOS: dort staut sich ohne
//! Autorelease-Pool je ABI-Aufruf (`pooled` in Bridge.swift) auf einem Rust-Thread
//! alles, was Foundation beim Speichern anlegt.

use std::process::Command;

use simbridge::World;

/// Belegter Speicher dieses Prozesses in MB; `ps -o rss=` gibt es auf Linux und macOS.
fn resident() -> f64 {
    let out = Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse::<f64>().unwrap() / 1024.0
}

#[test]
fn saving_and_stepping_does_not_pile_up() {
    let work = || {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("speicher.rsworld");
        let mut world = World::with_grid(1337, 360, Some(0.0)).unwrap();
        let mut round = || {
            world.step(20.0).unwrap();
            world.begin_step(20.0).unwrap();
            world.finish_step().unwrap();
            world.prepare_frame().unwrap();
            world.field::<f32>("sim_flowWeight").unwrap();
            world.save(&path).unwrap() as f64 / 1e6
        };
        for _ in 0..10 {
            round();
        }
        let before = resident();
        let file = (0..60).map(|_| round()).fold(0.0, f64::max);
        let growth = resident() - before;
        println!("Datei {file:.0} MB, vorher {before:.0} MB, nach 60 Runden {growth:+.0} MB");
        let _ = std::fs::remove_file(&path);
        // Ein Stau wäre das Sechzigfache der Datei.
        assert!(growth < 4.0 * file, "{growth:.0} MB mehr nach 60 Runden zu {file:.0} MB");
    };
    // Kein Hauptthread: der hätte auf macOS einen eigenen Pool.
    std::thread::spawn(work).join().unwrap();
}
