// Ufer: Höhe über dem örtlichen Wasserspiegel, Kies, Nässe, Anbruch. DIE Stelle,
// an der das Material des Geländes vom Wasser erfährt; Quelle sind die
// Gerinnefelder (common/channel.wgsl).
#import "fields/relief/fields.wgsl"
#import "common/channel.wgsl"

struct Shore {
    gravel: f32,   // Kies/Sand statt Boden 0…1
    grain: f32,    // 0 Sand … 1 Geröll
    wet: f32,      // 0…1
    cut: f32,      // frisch angerissene Erde am Prallhang 0…1
}

// Sand der Sim um xz (A-Kanal der Makrofarbe), über gut eine Zelle gemittelt. Nur über Land: das
// Meer trägt dort 0, zum Wasser hin sänke das Mittel ab, und zwischen Sand und Brandung
// stünden Keile aus Gras. Weiter gemittelt läge auf flachen Mündungen überall Sand.
fn beach_supply(xz: vec2<f32>) -> f32 {
    var s = 2.0 * field(f_color, sim_uv(xz)).a;
    var land = 2.0 * land_at(xz);
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.7853982;
        let q = xz + vec2<f32>(cos(a), sin(a)) * 0.18;
        s += field(f_color, sim_uv(q)).a;
        land += land_at(q);
    }
    return clamp(s / max(land, 1.5), 0.0, 1.0);
}

fn land_at(xz: vec2<f32>) -> f32 {
    return smoothstep(-0.01, 0.01, surface_height_lod(xz, 1.0) - frame.grid.w);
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

    // Strand: WO sagt die Sim (Zufuhr, Offenheit), und nur dort liegt Sand. Das Rauschen nimmt
    // seiner Kante das Zellmaß.
    let beach = 1.0 - smoothstep(0.25, 0.7, over_sea);
    let supply = beach_supply(xz);
    s.gravel = beach * smoothstep(0.22, 0.58, supply + (0.30 * ragged + 0.15 * fine) * smoothstep(0.02, 0.3, supply)) * step(-0.5, over_sea);
    // Junge Bank im Binnenland.
    s.gravel = max(s.gravel, (1.0 - beach) * smoothstep(0.25, 0.70, sand + 0.45 * ragged * smoothstep(0.02, 0.3, sand)));
    // Unter Wasser und im Saum stehender Gewässer: Sand und Kies statt Wiese.
    // Trockene Senken neben dem Fluss liegen auf Höhe des Spiegels, ohne je Ufer
    // zu sein (der Damm füllt sie auf): dort zählt der Abstand, nicht die Höhe.
    let inland = smoothstep(0.03, 0.12, c.shore) * step(c.shore, 3.5) * smoothstep(-0.004, 0.0, above);
    s.gravel = max(s.gravel, (1.0 - smoothstep(0.0, 0.04, above + 0.05 * ragged)) * (1.0 - inland));
    var bar = 9.0;
    if (half_width > 1e-3 && c.shore < 3.0) {
        // Gleithang: die Bank bis zur Kante der Aue. Am Prallhang nur bis ans Wasser.
        bar = bar_position(c, half_width);
        let outer = smoothstep(0.05, 0.35, c.side) * smoothstep(0.0, 0.03, c.shore);
        // Im verlassenen Bett ist der Spiegel nur noch der eines Rinnsals und fällt gleich daneben
        // ab: der Kies reicht dort so weit, wie das Feld sagt.
        let abandoned = smoothstep(-1.0, -1.3, c.side);
        s.gravel = max(s.gravel, (1.0 - smoothstep(0.75, 1.05, bar + (0.9 * ragged + 0.5 * fine) * smoothstep(0.0, 0.3, bar)))
            * (1.0 - outer) * max(1.0 - smoothstep(0.25, 0.5, above), abandoned));
        s.cut = smoothstep(0.15, 0.6, c.side) * step(0.0, c.shore) * (1.0 - smoothstep(0.05, 0.16, c.shore + 0.15 * ragged))
            * (1.0 - smoothstep(0.10, 0.25, above + 0.2 * ragged)) * 0.8
            // Kein gleichmäßiges Band: stellenweise reicht das Gras bis ans Wasser.
            * smoothstep(0.30, 0.62, cloud(xz * 0.9 + 60.0, 0.9));
    }
    // Altarme und Tümpel (negatives Riffel): dunkler Schlick, kein Kies. Schneidet ein Tümpel
    // der Sim die Bank eines fließenden Laufs an, bleibt sie Bank: sonst stünde zwischen Kies und
    // Fluss ein Streifen Schlick und Wiese.
    let running = step(0.01, length(flow_at(xz).xy));
    let still = smoothstep(0.0, -0.04, c.riffle) * (1.0 - beach) * (1.0 - running);
    s.gravel *= 1.0 - still;
    s.cut = max(s.cut, still * (1.0 - smoothstep(-0.005, 0.012, above + 0.02 * ragged)));
    // Korn: am Wasser und auf Riffeln grob, zur Aue hin sandig; am Meer Sand.
    let on_bar = clamp(bar, 0.0, 1.0);
    let age = field(f_bar_age, sim_uv(xz)).r;
    s.grain = mix(0.55 + 0.25 * c.riffle, 0.25, on_bar) - 0.2 * smoothstep(50.0, 400.0, age);
    // Strand: Sand. Unter Wasser erst recht, Geröll nur im Gerinne selbst.
    let river_bed = select(0.0, 1.0 - smoothstep(0.0, 0.35, c.shore), half_width > 1e-3);
    let sandy = mix(0.06, -0.45, smoothstep(0.03, -0.08, over_sea));
    s.grain = mix(s.grain, sandy, beach * smoothstep(0.02, 0.2, sand + 1.0 - river_bed));
    // Kapillarsaum und alles darunter; an steilem Ufer reichen Spritzer höher.
    // Am Prallhang steht der Fuß dauernd im Spritzwasser: ein dunkler Sockel.
    let splash = 0.03 + 0.19 * smoothstep(0.05, 0.6, c.side) * smoothstep(0.03, 0.15, half_width);
    s.wet = (1.0 - smoothstep(0.002, splash, above + 0.6 * splash * ragged)) * (1.0 - inland);
    return s;
}
