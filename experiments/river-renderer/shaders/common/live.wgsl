// Wasser, wie es gerade zu sehen ist. Wer es zeichnet, liest Spiegel, Ufer und Breite hier statt
// in common/channel.wgsl; Rechenpässe der Felder nie. Zwei Übergänge:
//
// - Nach einem Pinselstrich läuft es den neuen Weg entlang ein und den alten leer, bis und
//   während der volle Stand übernimmt (renderer/src/fields/live.rs, Weg und Zeiten in
//   scene/src/channel/front.rs). `frame.settle.w` ist null, solange nichts läuft.
// - Nach dem Tausch gleitet es wie das Gelände (`settle_at`) vom Wasser des vorigen Stands ins
//   eigene (renderer/src/fields/past_water.rs).
#import "common/channel.wgsl"
#import "common/lift.wgsl"

// Der Spiegel geht ab B (`frame.time.x`) in `RISE` Sekunden von R nach G (Welt-Y); A Gewicht,
// negativ, wenn die Wasserfelder schon das Ziel zeigen statt des Anfangs. R > G: hier läuft es leer.
@group(1) @binding(12) var live_field: texture_2d<f32>;
// Voriger Stand: x Spiegel, yzw wie gba in `channel_field`.
@group(1) @binding(14) var past_water: texture_2d<f32>;

const RISE: f32 = 0.7;    // wie in front.rs
const EMPTY: f32 = 0.35;  // so tief unter dem vollen Spiegel steht ein leerer Lauf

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
    let here = settle_at(xz);
    // Im neuen Bett steht das Wasser, wenn es halb offen ist: erst der schmale Strom, dann die Ufer.
    let s = min(here.x * (1.0 + here.w), 1.0);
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

// Außerhalb der Sim-Fläche ist Meer, wie in `water_level_at`: Der Randtexel stünde sonst bis zum
// Horizont, wo Land an den Rand grenzt ohne Wasser.
fn past_at(xz: vec2<f32>) -> vec4<f32> {
    let uv = sim_uv(xz);
    var past = textureSampleLevel(past_water, samp_linear, uv, 0.0);
    past.x = select(past.x, frame.grid.w, any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)));
    return past;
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
    // Das Ende, das die Wasserfelder kennen, zeigen sie genauer. Wo kein Wasser war, kommt es aus
    // dem Boden, auch wenn der Strich dort eine Grube neben dem alten Lauf hinterließ.
    var ends = c.xy;
    if (known && later) {
        ends.y = fine;
    } else if (known) {
        ends.x = fine;
    } else if (!later) {
        ends.x = min(c.x, c.y);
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
        let s = settle_at(xz).x;
        c.shore = mix(past.y, c.shore, s);
        c.side = mix(past.z, c.side, s);
        c.riffle = mix(min(past.w, 1.0), c.riffle, s);
        c.boil = mix(max(past.w - 1.0, 0.0), c.boil, s);
    }
    return c;
}

// Laufrichtung der Front mal Tempo 0…1; null, wo alles zugleich steigt (See). Je Zelle nur
// gegen Nachbarn desselben Laufs: Zwischen See und Überlauf oder neuem und versiegendem Lauf
// springen die Zeiten, das ist keine Front.
fn front_flow(xz: vec2<f32>) -> vec2<f32> {
    if (frame.settle.w <= 0.0) { // die Textur behält, was zuletzt lief
        return vec2<f32>(0.0);
    }
    let last = vec2<i32>(textureDimensions(live_field)) - 1;
    let at = sim_uv(xz) * vec2<f32>(last + 1) - 0.5;
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    var t: array<f32, 16>;
    for (var k = 0; k < 16; k++) {
        let c = textureLoad(live_field, clamp(base + vec2<i32>(k & 3, k >> 2u) - 1, vec2<i32>(0), last), 0);
        t[k] = select(NEVER, c.z, c.y > c.x && c.w != 0.0);
    }
    var flow = vec2<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let i = 5 + (k & 1) + 4 * (k >> 1u);
        let g = vec2<f32>(later(t[i - 1], t[i], t[i + 1]), later(t[i - 4], t[i], t[i + 4])) / frame.world.z;
        let steep = length(g);
        let w = select(1.0 - f, f, vec2<bool>((k & 1) == 1, k > 1));
        // Die Front braucht rund 0,4 s je Einheit.
        flow += w.x * w.y * g / max(steep, 1e-4) * smoothstep(0.02, 0.15, steep);
    }
    return flow;
}

const NEVER: f32 = -1e9;
const LEAP: f32 = 0.4;   // so weit (s) liegen Nachbarzellen eines Laufs höchstens auseinander

// Um wie viel später die Front je Zelle kommt, von `a` über `b` nach `c`.
fn later(a: f32, b: f32, c: f32) -> f32 {
    let d = vec2<f32>(b - a, c - b);
    let same = select(vec2<f32>(0.0), vec2<f32>(1.0), abs(d) < vec2<f32>(LEAP));
    return select(dot(d, same) / max(same.x + same.y, 1.0), 0.0, b == NEVER);
}
