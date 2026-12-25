//! Header, Swift und Rust deklarieren dieselben Funktionen. Kein Compiler sieht
//! alle drei: Die Signaturen in `ffi.rs` prüfen die anderen Tests durch Aufrufen, die im
//! Header prüft niemand.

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

#[test]
fn header_swift_and_rust_have_the_same_abi_version() {
    let number = |source: &str, before: &str| -> i32 {
        let rest = source.split(before).nth(1).expect(before);
        rest.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
    };
    let header = number(include_str!("../../../simbridge/include/river_sim_bridge.h"), "#define RSB_ABI_VERSION ");
    let swift = number(include_str!("../../../simbridge/Sources/RiverSimBridge/Bridge.swift"), "abiVersion: Int32 = ");
    let rust = number(include_str!("../src/ffi.rs"), "RSB_ABI_VERSION: i32 = ");
    assert_eq!([swift, rust], [header; 2]);
}
