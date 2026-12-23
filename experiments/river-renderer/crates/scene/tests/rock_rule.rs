//! Unter einem Strich steht Fels nach derselben Regel an wie im nächsten Stand der Sim: Die Zahlen im
//! Shader sind die aus `MaterialRender`. Der Test liegt in `scene`, weil CI (`rust-sim`) den Renderer
//! nicht testet; ihr Pfadfilter umfasst beide Dateien.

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
