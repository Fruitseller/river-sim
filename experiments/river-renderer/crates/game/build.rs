//! rpath von `riversim` zur Swift-Brücke. Ein Bau-Skript kann ihn nur für Programme
//! der EIGENEN Crate setzen, deshalb steht er hier und nicht in `simbridge`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // App-Bundle: scripts/package-macos.sh legt die Dylib nach Contents/Frameworks.
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/../Frameworks");
    }
    // Arbeitsplatz: der Bau-Ordner der Bibliothek. Nur gesetzt, wenn `game`
    // von `simbridge` abhängt (dessen Cargo.toml: `links`).
    println!("cargo:rerun-if-env-changed=DEP_RIVERSIMBRIDGE_LIB_DIR");
    if let Ok(dir) = std::env::var("DEP_RIVERSIMBRIDGE_LIB_DIR") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{dir}");
    }
}
