// Gruppe 1, Bindungen 2–4: Wasserspiegel, Gerinne, Strömung. EINE Quelle für das
// Bett (Höhen-Synthese), das Wasser, das Ufermaterial und den Bewuchs. Kanäle und
// Auflösung: renderer/src/fields/water.rs, Querprofil: scene/src/channel/section.rs.
//
//   channel_at(xz) -> Channel          alles auf einmal
//   water_level_at(xz) -> f32          Spiegel W (Welt-Y), NO_WATER wo keiner ist
//   bar_position(c, halbbreite)        0 Uferlinie … 1 Kante der Kiesbank
//   flow_at(xz) -> vec4                xy Geschwindigkeit, z Weißwasser, w Halbbreite
//   channel_carve(h, xz) -> f32        letzter Schritt der Höhen-Synthese
#import "common/frame.wgsl"

@group(1) @binding(2) var water_level_field: texture_2d<f32>;
@group(1) @binding(3) var channel_field: texture_2d<f32>;
@group(1) @binding(4) var flow_velocity_field: texture_2d<f32>;

// Spiegel darunter heißt: hier gibt es weit und breit kein Wasser.
const NO_WATER: f32 = -50.0;

struct Channel {
    level: f32,   // Wasserspiegel W (Welt-Y); jenseits des Ufers fällt er unter das Gelände
    depth: f32,   // Solltiefe des Betts unter W; negativ = Gelände höchstens −depth über W
    shore: f32,   // Abstand zur Uferlinie (Welt), negativ im Wasser, ab 4 gekappt
    side: f32,    // −1 Gleithang (Kiesbank) … +1 Prallhang; unter −1 der Kies eines verlassenen Betts
    riffle: f32,  // 0 Kolk … 1 Riffel
    boil: f32,    // brodelndes Becken unter einem Fall: 1 am Aufprall … 0 (im Feld Riffel − 1)
}

fn channel_uv(xz: vec2<f32>) -> vec2<f32> {
    return (xz - frame.field_rect.xy) * frame.field_rect.z;
}

fn channel_at(xz: vec2<f32>) -> Channel {
    let uv = channel_uv(xz);
    let c = textureSampleLevel(channel_field, samp_linear, uv, 0.0);
    return Channel(textureSampleLevel(water_level_field, samp_linear, uv, 0.0).r, c.r, c.g, c.b, min(c.a, 1.0), max(c.a - 1.0, 0.0));
}

// Lage auf der Bank: 0 an der Uferlinie, 1 an der Kante zur Aue. Breite wie
// `bar` in scene/src/channel/station.rs: am Gleithang breit, sonst ein Saum.
fn bar_position(c: Channel, half_width: f32) -> f32 {
    let inner = max(-c.side, 0.0);
    return c.shore / max(2.0 * half_width * (0.18 + 1.25 * inner * inner), 1e-3);
}

// Außerhalb der Sim-Fläche ist Meer.
fn water_level_at(xz: vec2<f32>) -> f32 {
    let uv = channel_uv(xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return frame.grid.w;
    }
    return textureSampleLevel(water_level_field, samp_linear, uv, 0.0).r;
}

fn flow_at_lod(xz: vec2<f32>, lod: f32) -> vec4<f32> {
    return textureSampleLevel(flow_velocity_field, samp_linear, channel_uv(xz), lod);
}

fn flow_at(xz: vec2<f32>) -> vec4<f32> {
    return flow_at_lod(xz, 0.0);
}

// Schneidet Bett und Ufer in die Geländehöhe `h` (Welt-Y) am Punkt xz: im Wasser
// Bett = W − Solltiefe, am Ufer mindestens knapp über W, höchstens die Böschung.
// Nur klemmen, nichts addieren: gilt für jede Verfeinerung von `h`.
fn channel_carve(h: f32, xz: vec2<f32>) -> f32 {
    if (!sw_on(SW_CHANNEL_CARVE)) {
        return h;
    }
    let uv = channel_uv(xz);
    let level = textureSampleLevel(water_level_field, samp_linear, uv, 0.0).rg;
    let depth = textureSampleLevel(channel_field, samp_linear, uv, 0.0).r;
    return min(max(h, level.g), level.r - depth);
}
