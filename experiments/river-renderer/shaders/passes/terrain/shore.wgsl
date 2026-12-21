// Ufer: Höhe über dem örtlichen Wasserspiegel, Kies, Nässe, Anbruch. DIE Stelle,
// an der das Material des Geländes vom Wasser erfährt; Quelle sind die
// Gerinnefelder (common/channel.wgsl).
#import "passes/terrain/fields.wgsl"
#import "common/channel.wgsl"

struct Shore {
    gravel: f32,   // Kies/Sand statt Boden 0…1
    grain: f32,    // 0 Sand … 1 Geröll
    wet: f32,      // 0…1
    cut: f32,      // frisch angerissene Erde am Prallhang 0…1
}

// `sand` = A-Kanal der Makrofarbe (Strand bzw. frische Gleithang-Bank).
fn shore_at(world: vec3<f32>, xz: vec2<f32>, sand: f32) -> Shore {
    var s: Shore;
    let c = channel_at(xz);
    let half_width = flow_at(xz).w;
    let over_sea = world.y - frame.grid.w;
    let above = world.y - c.level;
    let ragged = cloud(xz * 3.3 + 8.0, 3.3) - 0.5;
    let fine = cloud(xz * 9.0 + 3.0, 9.0) - 0.5;

    // Strand und junge Bank der Sim.
    let beach = 1.0 - smoothstep(0.25, 0.7, over_sea);
    s.gravel = beach * smoothstep(0.25, 0.70, sand + 0.45 * ragged * smoothstep(0.02, 0.3, sand));
    // Unter Wasser und im Saum stehender Gewässer: Sand und Kies statt Wiese.
    s.gravel = max(s.gravel, 1.0 - smoothstep(0.0, 0.04, above + 0.05 * ragged));
    var bar = 9.0;
    if (half_width > 1e-3 && c.shore < 3.0) {
        // Gleithang: die Bank bis zur Kante der Aue. Am Prallhang nur bis ans Wasser.
        bar = bar_position(c, half_width);
        let outer = smoothstep(0.05, 0.35, c.side) * smoothstep(0.0, 0.03, c.shore);
        s.gravel = max(s.gravel, (1.0 - smoothstep(0.75, 1.05, bar + (0.9 * ragged + 0.5 * fine) * smoothstep(0.0, 0.3, bar)))
            * (1.0 - outer) * (1.0 - smoothstep(0.25, 0.5, above)));
        s.cut = smoothstep(0.15, 0.6, c.side) * step(0.0, c.shore) * (1.0 - smoothstep(0.05, 0.16, c.shore + 0.15 * ragged))
            * (1.0 - smoothstep(0.10, 0.25, above + 0.2 * ragged)) * 0.8;
    }
    // Korn: am Wasser und auf Riffeln grob, zur Aue hin sandig; am Meer Sand.
    let on_bar = clamp(bar, 0.0, 1.0);
    let age = field(f_bar_age, sim_uv(xz)).r;
    s.grain = mix(0.55 + 0.25 * c.riffle, 0.25, on_bar) - 0.2 * smoothstep(50.0, 400.0, age);
    s.grain = mix(s.grain, 0.06, beach * smoothstep(0.02, 0.2, sand + select(1.0, 0.0, half_width > 1e-3)));
    // Kapillarsaum und alles darunter.
    s.wet = 1.0 - smoothstep(0.002, 0.03, above + 0.02 * ragged);
    return s;
}
