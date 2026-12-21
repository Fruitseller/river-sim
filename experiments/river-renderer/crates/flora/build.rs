//! Hash aller Generator-Quellen als `SOURCE_HASH`: Schlüssel des Mesh-Caches
//! (`src/store.rs`). Wortgleich in `flora` und `lithos`.

use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=build.rs");
    let mut files: Vec<_> = std::fs::read_dir(Path::new("src"))
        .expect("src")
        .map(|f| f.expect("Eintrag").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    // FNV-1a; Zeilenenden zählen nicht mit.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for file in files {
        let name = file.file_name().expect("Dateiname").to_string_lossy().into_owned();
        let text = std::fs::read(&file).expect("Quelltext");
        for b in name.bytes().chain(text).filter(|b| *b != b'\r') {
            hash = (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    println!("cargo::rustc-env=SOURCE_HASH={hash:016x}");
}
