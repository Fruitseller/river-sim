//! rpath von `riversim` zur Swift-Brücke. Ein Bau-Skript kann ihn nur für Programme
//! der EIGENEN Crate setzen, deshalb steht er hier und nicht in `simbridge`. Unter Windows dazu das Manifest.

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
    println!("cargo:rerun-if-changed=windows.manifest");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let file = std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("riversim.res");
        std::fs::write(&file, resource(&std::fs::read("windows.manifest").unwrap())).unwrap();
        println!("cargo:rustc-link-arg-bins={}", file.display());
    }
}

/// Das Manifest als Ressourcen-Datei (`RESOURCEHEADER`). `link.exe` und `lld` nehmen sie so, ohne `rc.exe` oder `windres`.
fn resource(manifest: &[u8]) -> Vec<u8> {
    let entry = |kind: u16, name: u16, data: &[u8]| {
        let sizes = [data.len() as u32, 32].map(u32::to_le_bytes).concat();
        // Zahl statt Name.
        let names = [0xffff, kind, 0xffff, name].map(u16::to_le_bytes).concat();
        let mut all = [&sizes[..], &names, &[0; 16], data].concat();
        all.resize(all.len().next_multiple_of(4), 0);
        all
    };
    const MANIFEST: u16 = 24;
    // Ein leerer Eintrag steht am Anfang jeder 32-Bit-Datei.
    [entry(0, 0, &[]), entry(MANIFEST, 1, manifest)].concat()
}
