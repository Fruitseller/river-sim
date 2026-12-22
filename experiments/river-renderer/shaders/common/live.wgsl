// Grobes Wasser nach einem Pinselstrich: Es läuft den neuen Weg entlang ein und den alten leer,
// bis und während der volle Stand übernimmt (renderer/src/fields/live.rs, Weg und Zeiten in
// scene/src/channel/front.rs). `frame.settle.w` ist null, solange nichts läuft.
#import "common/channel.wgsl"
#import "common/surface_coords.wgsl"

// Der Spiegel geht ab B (`frame.time.x`) in `RISE` Sekunden von R nach G (Welt-Y); A Gewicht,
// negativ, wenn die Wasserfelder schon das Ziel zeigen statt des Anfangs.
@group(1) @binding(12) var live_field: texture_2d<f32>;

const RISE: f32 = 0.7;   // wie in front.rs

struct Front {
    level: f32,   // gezeigter Spiegel (Welt-Y), unter NO_WATER wo keiner ist
    top: f32,     // höchster Spiegel der Änderung: so weit wird das Bett nass
    fine: f32,    // Anteil 0…1, zu dem das Gerinne der Wasserfelder gerade steht
    fills: f32,   // Gewicht, wo Wasser kommt
    drains: f32,  // Gewicht, wo es geht
    age: f32,     // Sekunden seit der Ankunft, davor negativ; gilt nur mit `fills` oder `drains`
    fresh: f32,   // Gewicht, wo die Wasserfelder das neue Bett noch nicht kennen
}

fn front_at(xz: vec2<f32>) -> Front {
    let fine = water_level_at(xz);
    var f = Front(fine, fine, 1.0, 0.0, 0.0, 0.0, 0.0);
    if (frame.settle.w == 0.0) {
        return f;
    }
    let c = textureSampleLevel(live_field, samp_linear, sim_uv(xz), 0.0);
    let on = abs(c.w);
    if (on < 0.004) {
        return f;
    }
    let known = fine > NO_WATER;
    let later = c.w < 0.0;
    let fills = c.y > c.x;
    f.age = frame.time.x - c.z;
    let t = smoothstep(0.0, RISE, f.age);
    // Ein Ende der Änderung zeigen die Wasserfelder genauer; ein leeres liegt so tief unter dem
    // vollen wie im groben Stand.
    var ends = c.xy;
    if (known && later) {
        ends = vec2<f32>(select(c.x, fine - (c.y - c.x), fills), fine);
    } else if (known) {
        ends = vec2<f32>(fine, select(fine - (c.x - c.y), c.y, fills));
    }
    let level = mix(ends.x, ends.y, t);
    // Wo es kein feines Wasser gibt, taucht der Rand unter das Gelände.
    f.level = select(level - 0.3 * (1.0 - on), mix(fine, level, on), known);
    if (!known && ((fills && t == 0.0) || (!fills && t == 1.0))) {
        f.level = fine;
    }
    f.top = max(ends.x, ends.y) - 0.3 * (1.0 - on);
    f.fine = mix(1.0, select(select(1.0 - t, 1.0, fills), select(1.0, t, fills), later), on);
    f.fills = select(0.0, on, fills);
    f.drains = on - f.fills;
    f.fresh = select(0.0, on, fills && !later && !known);
    return f;
}

fn shown_level(xz: vec2<f32>) -> f32 {
    return front_at(xz).level;
}

// Laufrichtung der Front mal Tempo 0…1; null, wo alles zugleich steigt (See).
fn front_flow(xz: vec2<f32>) -> vec2<f32> {
    if (frame.settle.w <= 0.0) { // die Textur behält, was zuletzt lief
        return vec2<f32>(0.0);
    }
    let d = frame.world.z;
    var uv = array<vec2<f32>, 4>(sim_uv(xz + vec2<f32>(d, 0.0)), sim_uv(xz - vec2<f32>(d, 0.0)),
        sim_uv(xz + vec2<f32>(0.0, d)), sim_uv(xz - vec2<f32>(0.0, d)));
    let here = textureSampleLevel(live_field, samp_linear, sim_uv(xz), 0.0).z;
    var s = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let c = textureSampleLevel(live_field, samp_linear, uv[i], 0.0);
        // Wo sich nichts ändert, steht keine Zeit: dort zählt die der Stelle selbst.
        s[i] = select(here, c.z, c.x != c.y);
    }
    let g = vec2<f32>(s.x - s.y, s.z - s.w) / (2.0 * d);
    let steep = length(g);
    return g / max(steep, 1e-4) * smoothstep(0.02, 0.15, steep);
}
