//! rpath von `riversim` zur Swift-Brücke. Ein Bau-Skript kann ihn nur für Programme
//! der EIGENEN Crate setzen, deshalb steht er hier und nicht in `simbridge`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Zuerst neben dem Programm: scripts/package-macos.sh legt die Dylib nach Contents/Frameworks,
    // scripts/ab.py die Bibliothek einer abgelegten Fassung ebenso, auch unter Linux.
    let own = match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => Some("@executable_path/../Frameworks"),
        "linux" => Some("$ORIGIN/../Frameworks"),
        _ => None,
    };
    if let Some(own) = own {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{own}");
    }
    // Arbeitsplatz: der Bau-Ordner der Bibliothek. Nur gesetzt, wenn `game`
    // von `simbridge` abhängt (dessen Cargo.toml: `links`), und nicht unter Windows: Dort liegt die DLL
    // neben dem Programm.
    println!("cargo:rerun-if-env-changed=DEP_RIVERSIMBRIDGE_LIB_DIR");
    if let Ok(dir) = std::env::var("DEP_RIVERSIMBRIDGE_LIB_DIR") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{dir}");
    }
}
