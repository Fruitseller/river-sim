//! Unter einem Strich steht Fels nach derselben Regel an wie im nächsten Stand der Sim: Die Zahlen im
//! Shader sind die aus `MaterialRender`. Auf einem Delta steht keiner. Die Tests liegen in `scene`,
//! weil CI (`rust-sim`) den Renderer nicht testet; ihr Pfadfilter umfasst alle Dateien.

use std::path::Path;

/// Die Zahl hinter `start` am Anfang einer Zeile.
fn value(file: &str, start: &str) -> f32 {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let line = text.lines().find_map(|l| l.trim().strip_prefix(start)).unwrap_or_else(|| panic!("{start} fehlt"));
    line.trim_start_matches(": f32").trim_matches([' ', '=', ';']).parse().unwrap()
}

#[test]
fn the_rock_rule_is_the_one_of_the_sim() {
    for (sim, here) in [
        ("rockSlopeLo", "ROCK_SLOPE_LO"),
        ("rockSlopeHi", "ROCK_SLOPE_HI"),
        ("convexRef", "CONVEX_REF"),
        ("convexSlopeShift", "CONVEX_SLOPE_SHIFT"),
    ] {
        let swift =
            value("../../../../SimCore/Sources/SimCore/MaterialRender.swift", &format!("public static let {sim} "));
        let shader = value("../../shaders/fields/relief/fields.wgsl", &format!("const {here}"));
        assert_eq!(swift, shader, "{sim}");
    }
}

/// Den Fels selbst zählt `no_rock_stands_on_a_delta` in `renderer/tests/gpu.rs`, nur mit GPU.
#[test]
fn a_delta_holds_back_the_rock() {
    let read = |file: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let shader = read("../../shaders/fields/relief/fields.wgsl");
    let body = |file: &str, name: &str| -> Vec<String> {
        let (_, text) = file.split_once(&format!("\nfn {name}(")).unwrap_or_else(|| panic!("{name} fehlt"));
        text.split_once("\n}").unwrap().0.lines().map(|l| l.trim().to_string()).collect()
    };
    let sand = body(&shader, "delta_sand");
    assert!(sand.iter().any(|l| l.starts_with("return ") && l.contains("field(f_delta, sim_uv(xz)).g")), "{sand:?}");
    let blocks = read("../../shaders/fields/relief/boulders.wgsl");
    for (file, name, start) in
        [(&shader, "rock_amount", "return "), (&blocks, "place", "let rocky "), (&blocks, "pile", "let rocky ")]
    {
        let mut out = body(file, name);
        out.retain(|l| l.starts_with(start) && l != "return 0.0;");
        assert!(!out.is_empty() && out.iter().all(|l| l.ends_with(" * (1.0 - delta_sand(xz));")), "{name}: {out:?}");
    }
    // Alle Felder haben dieselbe Art: Ein verrutschtes bände wgpu ohne Fehler.
    let (_, binding) = shader.split_once(") var f_delta: ").map(|(l, _)| l.rsplit_once("@binding(").unwrap()).unwrap();
    let relief = read("../renderer/src/fields/relief/mod.rs");
    let (_, fields) = relief.split_once("\nconst FIELDS: &[&str] = &[\n").expect("FIELDS fehlt");
    let at = fields.lines().take_while(|l| *l != "];").position(|l| l.trim() == "\"delta\",");
    assert_eq!(at, binding.parse().ok(), "f_delta liest ein anderes Feld");
}
