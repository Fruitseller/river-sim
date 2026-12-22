// Wasser, wie es gerade zu sehen ist. Wer es zeichnet, liest Spiegel, Ufer und Breite hier statt
// in common/channel.wgsl; Rechenpässe der Felder nie. Zwei Übergänge:
//
// - Nach einem Pinselstrich läuft es den neuen Weg entlang ein und den alten leer, bis und
//   während der volle Stand übernimmt (renderer/src/fields/live.rs, Weg und Zeiten in
//   scene/src/channel/front.rs). `frame.settle.w` ist null, solange nichts läuft.
// - Nach dem Tausch gleitet es wie das Gelände mit `frame.settle` vom Wasser des vorigen Stands
//   ins eigene (renderer/src/fields/past_water.rs).
#import "common/channel.wgsl"
#import "common/lift.wgsl"

// Der Spiegel geht ab B (`frame.time.x`) in `RISE` Sekunden von R nach G (Welt-Y); A Gewicht,
// negativ, wenn die Wasserfelder schon das Ziel zeigen statt des Anfangs.
@group(1) @binding(12) var live_field: texture_2d<f32>;
// Voriger Stand: x Spiegel, yzw wie gba in `channel_field`.
@group(1) @binding(14) var past_water: texture_2d<f32>;

const RISE: f32 = 0.7;    // wie in front.rs
const EMPTY: f32 = 0.35;  // so tief unter dem vollen Spiegel steht ein leerer Lauf, wie in front.rs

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
    var c = vec4<f32>(0.0);
    if (frame.settle.w > 0.0) {
        c = textureSampleLevel(live_field, samp_linear, sim_uv(xz), 0.0);
    }
    var f = front_of(water_level_at(xz), c, c.w < 0.0);
    if (!gliding()) {
        return f;
    }
    // Der vorige Stand kannte die Änderung noch nicht, er zeigte ihren Anfang.
    let past = front_of(past_at(xz).x, c, false);
    let s = frame.settle.x;
    f.level = glide(past.level, f.level, s);
    f.top = glide(past.top, f.top, s);
    f.fine = mix(past.fine, f.fine, s);
    f.fresh = mix(past.fresh, f.fresh, s);
    return f;
}

// Von Spiegel zu Spiegel; wo nur ein Stand Wasser hat, taucht es aus dem Boden auf oder ab.
fn glide(past: f32, now: f32, s: f32) -> f32 {
    let start = select(now - EMPTY, past, past > NO_WATER);
    let end = select(past - EMPTY, now, now > NO_WATER);
    return select(now, mix(start, end, s), max(past, now) > NO_WATER);
}

fn past_at(xz: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(past_water, samp_linear, sim_uv(xz), 0.0);
}

// `fine`: Spiegel eines Stands, `c`: Änderung hier, `later`: der Stand zeigt schon ihr Ziel.
fn front_of(fine: f32, c: vec4<f32>, later: bool) -> Front {
    var f = Front(fine, fine, 1.0, 0.0, 0.0, 0.0, 0.0);
    let on = abs(c.w);
    if (on < 0.004) {
        return f;
    }
    let known = fine > NO_WATER;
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

// Ohne den Spiegel, den liefert `front_at`.
fn shown_channel(xz: vec2<f32>) -> Channel {
    var c = channel_at(xz);
    if (gliding()) {
        let past = past_at(xz);
        c.shore = mix(past.y, c.shore, frame.settle.x);
        c.side = mix(past.z, c.side, frame.settle.x);
        c.riffle = mix(min(past.w, 1.0), c.riffle, frame.settle.x);
        c.boil = mix(max(past.w - 1.0, 0.0), c.boil, frame.settle.x);
    }
    return c;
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
    // Die Front braucht rund 0,4 s je Einheit. Ein Sprung der Zeiten ist keine schnelle Front,
    // sondern der Rand eines Sees, der erst später überläuft.
    return g / max(steep, 1e-4) * smoothstep(0.02, 0.15, steep) * (1.0 - smoothstep(0.8, 1.6, steep));
}
