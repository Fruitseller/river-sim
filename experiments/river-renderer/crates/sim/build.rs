//! rpath der eigenen Tests und Beispiele zur Swift-Bibliothek (Feature `bridge`).
//! Programme anderer Crates setzen ihren selbst, s. crates/game/build.rs. Unter Windows gibt es
//! keinen, `simbridge` nennt dort keinen Ordner.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DEP_RIVERSIMBRIDGE_LIB_DIR");
    if let Ok(dir) = std::env::var("DEP_RIVERSIMBRIDGE_LIB_DIR") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
    }
}
