//! Speicher bleibt beschränkt. Vor allem für macOS: dort staut sich ohne
//! Autorelease-Pool je ABI-Aufruf (`pooled` in Bridge.swift) auf einem Rust-Thread
//! alles, was Foundation beim Speichern anlegt.

use simbridge::World;

/// Lebender Heap in MB. Nicht der Prozessspeicher: Freigegebene große Blöcke behält
/// malloc auf macOS als „Malloc Large (empty)" und gibt sie erst bei Speicherdruck ab.
#[cfg(target_os = "macos")]
fn used() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Statistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        /// `zone` NULL = Summe aller Zonen.
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut Statistics);
    }
    let mut stats = Statistics::default();
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    stats.size_in_use as f64 / 1e6
}

/// Belegter Speicher dieses Prozesses in MB.
#[cfg(not(target_os = "macos"))]
fn used() -> f64 {
    use std::process::Command;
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
        let before = used();
        let file = (0..60).map(|_| round()).fold(0.0, f64::max);
        let growth = used() - before;
        println!("Datei {file:.0} MB, vorher {before:.0} MB, nach 60 Runden {growth:+.0} MB");
        let _ = std::fs::remove_file(&path);
        // Ein Stau wäre das Sechzigfache der Datei.
        assert!(growth < 4.0 * file, "{growth:.0} MB mehr nach 60 Runden zu {file:.0} MB");
    };
    // Kein Hauptthread: der hätte auf macOS einen eigenen Pool.
    std::thread::spawn(work).join().unwrap();
}
