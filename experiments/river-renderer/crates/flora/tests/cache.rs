//! Platten-Cache: warm gleich kalt, und jede unbrauchbare Datei wird still
//! ersetzt.

use flora::*;
use std::path::PathBuf;
use std::time::Instant;

#[test]
fn cache_is_transparent_and_heals() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("flora-cache");
    let _ = std::fs::remove_dir_all(&dir);
    let timed = |what: &str| {
        let start = Instant::now();
        let library = library_cached(1, &dir);
        println!("{what}: {:.0} ms", 1e3 * start.elapsed().as_secs_f32());
        library
    };
    let files = || -> Vec<PathBuf> { std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect() };

    let cold = timed("kalt");
    let packed: Vec<_> = library(1).iter().map(|x| x.map(pack)).collect();
    assert!(cold.trees == packed, "Cache ≠ library");
    let packed: Vec<_> = ground_library(1).iter().map(|x| x.map(pack)).collect();
    assert!(cold.ground == packed, "Cache ≠ ground_library");
    let packed: Vec<_> = stand_library(1).iter().map(|x| x.map(pack)).collect();
    assert!(cold.stands == packed, "Cache ≠ stand_library");

    let [file] = &files()[..] else { panic!("genau eine Datei erwartet: {:?}", files()) };
    let good = std::fs::read(file).unwrap();
    println!("{:.1} MB", good.len() as f32 / 1e6);
    assert!(timed("warm") == cold);

    // Beschädigt: neu gerechnet, ersetzt, ohne Reste. Die übrigen Schäden
    // prüft `store.rs` ohne Generator.
    std::fs::write(file, &good[..good.len() / 2]).unwrap();
    assert!(timed("abgeschnitten") == cold);
    assert!(std::fs::read(file).unwrap() == good && files().len() == 1);
}
