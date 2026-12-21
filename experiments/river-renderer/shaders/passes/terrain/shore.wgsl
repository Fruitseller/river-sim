// Ufer: Höhe über dem örtlichen Wasserspiegel, Kies, Nässe. DIE Stelle, an der
// die Quelle wechselt: sobald das Gerinne `water_level` und `channel` einträgt,
// liest `shore_at` diese statt der Export-Felder.
#import "passes/terrain/fields.wgsl"

struct Shore {
    gravel: f32,   // Kies/Sand statt Boden 0…1
    grain: f32,    // 0 Sand … 1 Geröll
    wet: f32,      // 0…1
}

// `sand` = A-Kanal der Makrofarbe (Strand bzw. frische Gleithang-Bank).
fn shore_at(world: vec3<f32>, xz: vec2<f32>, sand: f32) -> Shore {
    let uv = sim_uv(xz);
    var s: Shore;
    let sea = frame.grid.w;
    let over_sea = world.y - sea;
    let water = field(f_water, uv);
    // Seen: Höhe über dem Spiegel, nur wo das See-Gate offen ist.
    let lake = field(f_filled, uv).r * frame.world.x;
    let lake_near = smoothstep(0.05, 0.4, water.g);
    let over_lake = mix(9.0, world.y - lake, step(0.01, water.g));
    let above = min(over_sea, over_lake);

    // Bankalter: jung blank, dann zieht Pionierflur ein (Alter in Sim-Jahren,
    // die Bank wandert je Jahrhundert um Zellbreiten).
    let age = field(f_bar_age, uv).r;
    let ragged = cloud(xz * 3.3 + 8.0, 3.3) - 0.5;
    s.gravel = smoothstep(0.25, 0.70, sand + 0.45 * ragged * smoothstep(0.02, 0.3, sand));
    // Saum um Seen.
    s.gravel = max(s.gravel, lake_near * (1.0 - smoothstep(0.03, 0.09, over_lake + 0.05 * ragged)));
    // Unter Wasser: Sand und Kies statt Wiese.
    s.gravel = max(s.gravel, 1.0 - smoothstep(0.0, 0.05, above + 0.07 * ragged));
    // Fluss: am Gleithang eine Bank, Breite nach der Flussbreite; am Prallhang nur
    // ein schmaler Saum. Vom Wasser weg wird das Korn feiner und die Bank grün.
    let bank = field(f_bank, uv);
    // Der Saum am Prallhang ist lückig: Gras reicht stellenweise bis ans Wasser.
    let point_bar = smoothstep(0.05, 0.75, bank.g);
    let gaps = smoothstep(0.38, 0.62, cloud(xz * 0.9 + 60.0, 0.9));
    let reach = bank.a * (0.12 * gaps + 1.25 * point_bar) + 0.02;
    let across = bank.r / max(reach, 1e-3);
    let on_bar = 1.0 - smoothstep(0.65, 1.15, across + 0.8 * ragged);
    // Nur nahe am Spiegel: eine Schluchtwand neben dem Lauf bleibt Fels.
    let low = 1.0 - smoothstep(0.10, 0.28, world.y - bank.b + 0.12 * ragged);
    s.gravel = max(s.gravel, on_bar * low);
    let beach = 1.0 - smoothstep(0.25, 0.7, over_sea);
    s.grain = mix(0.72, 0.06, beach) - 0.25 * smoothstep(50.0, 400.0, age);
    s.grain -= 0.40 * clamp(across, 0.0, 1.0) * on_bar * point_bar * (1.0 - beach);
    // Kapillar- und Spritzsaum.
    s.wet = 1.0 - smoothstep(0.0, 0.055, above + 0.03 * ragged);
    s.wet = max(s.wet, low * (1.0 - smoothstep(0.0, 0.05, bank.r + 0.04 * ragged)));
    return s;
}
