//! rpath der eigenen Tests und Beispiele zur Swift-Bibliothek (Feature `bridge`).
//! Programme anderer Crates setzen ihren selbst, s. crates/viewer/build.rs.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEP_RIVERSIMBRIDGE_LIB_DIR");
    if let Ok(dir) = std::env::var("DEP_RIVERSIMBRIDGE_LIB_DIR") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
    }
    // Für den Vergleich mit `simexport` in tests/live.rs.
    for key in ["SWIFT", "SWIFT_LIBS"] {
        if let Ok(value) = std::env::var(format!("DEP_RIVERSIMBRIDGE_{key}")) {
            println!("cargo:rustc-env=SIMBRIDGE_{key}={value}");
        }
    }
}
