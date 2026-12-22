//! Header, Swift und Rust deklarieren dieselben Funktionen. Kein Compiler sieht
//! alle drei; die Signaturen selbst prüft `world.rs` durch Aufrufen.

use std::collections::BTreeSet;

/// Alle Namen `rsb_…`, vor denen `before` steht (nur auf Code-Zeilen).
fn functions(source: &str, before: &str) -> BTreeSet<String> {
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with(['/', '*']))
        .flat_map(|line| line.match_indices(before).map(move |(at, _)| &line[at + before.len()..]))
        .filter(|rest| rest.starts_with("rsb_"))
        .map(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap().to_owned())
        .collect()
}

#[test]
fn header_swift_and_rust_declare_the_same_functions() {
    let swift = functions(include_str!("../../../simbridge/Sources/RiverSimBridge/Bridge.swift"), "@_cdecl(\"");
    let rust = functions(include_str!("../src/ffi.rs"), "fn ");
    let header = include_str!("../../../simbridge/include/river_sim_bridge.h");
    let header = &functions(header, " ") | &functions(header, "*");
    assert!(swift.len() > 20, "{swift:?}");
    assert_eq!(swift, rust);
    assert_eq!(swift, header);
}
