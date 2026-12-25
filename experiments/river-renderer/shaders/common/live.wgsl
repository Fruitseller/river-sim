// Wasser, wie es gerade zu sehen ist. Wer es zeichnet, liest Spiegel, Ufer und Breite hier statt
// in common/channel.wgsl; Rechenpässe der Felder nie. Zwei Übergänge:
//
// - Nach einem Pinselstrich füllt sich der neue Lauf, und der alte läuft leer, bis und während
//   der volle Stand übernimmt (renderer/src/fields/live.rs, was sich ändert in
//   scene/src/channel/front.rs). `frame.settle.w` ist null, solange nichts läuft.
// - Nach dem Tausch gleitet es wie das Gelände (`settle_at`) vom Wasser des vorigen Stands ins
//   eigene (renderer/src/fields/past_water.rs).
#import "common/channel.wgsl"
#import "common/lift.wgsl"
#import "common/past_water.wgsl"

// Der Spiegel geht ab B (`frame.time.x`) in `RISE` Sekunden von R nach G (Welt-Y); A Gewicht,
// negativ, wenn die Wasserfelder schon das Ziel zeigen statt des Anfangs. R > G: hier läuft es leer.
@group(1) @binding(12) var live_field: texture_2d<f32>;
// Wasser des vorigen Stands, gelesen über `past_at`.
@group(1) @binding(14) var past_water: texture_2d<u32>;

const RISE: f32 = 0.7;    // wie in front.rs
const EMPTY: f32 = 0.35;  // so tief unter dem vollen Spiegel steht ein leerer Lauf

struct Front {
    level: f32,   // gezeigter Spiegel (Welt-Y), unter NO_WATER wo keiner ist
    top: f32,     // höchster Spiegel der Änderung: so weit wird das Bett nass
    fine: f32,    // Anteil 0…1, zu dem das Gerinne der Wasserfelder gerade steht
    fills: f32,   // Gewicht, wo Wasser kommt
    drains: f32,  // Gewicht, wo es geht
    age: f32,     // Sekunden seit dem Strich; gilt nur mit `fills` oder `drains`
    fresh: f32,   // Gewicht, wo die Wasserfelder das neue Bett noch nicht kennen
    flood: vec2<f32>, // Anteil 0…1, zu dem hier Meer steht, wo die Felder noch Land und Bäche haben:
                  // x die des vorigen Stands, y die eigenen
}

// Wie weit der Spiegel aus dem vorigen Stand im neuen ist. `rise`: um so viel (Welt) steigt er dabei.
fn front_settle(g: Glide, rise: f32) -> f32 {
    // Im neuen Bett steht das Wasser, wenn es halb offen ist: erst der schmale Strom, dann die Ufer. Fallendes eilt dem
    // Boden nicht voraus, sonst läge ein Bett, das vorher wie nachher Wasser führt, unterwegs trocken.
    return min(g.clock.x * (1.0 + g.bed * smoothstep(0.0, 0.05, rise)), 1.0);
}

// Beide Stände des Übergangs an einem Ort, einmal gelesen: Der vorige kostet vier Griffe.
struct Between {
    g: Glide,
    at: vec4<f32>,   // s. `drifted`
    now: f32,        // eigener Spiegel
    past: vec4<f32>, // s. `past_at`
}

fn between_at(xz: vec2<f32>) -> Between {
    let g = glide_at(xz);
    let at = drifted(xz, g.shift, g.clock.x);
    return Between(g, at, water_level_at(at.zw), past_at(at.xy));
}

fn front_at(xz: vec2<f32>) -> Front {
    if (!gliding()) {
        return front_still(xz);
    }
    return front_in(xz, between_at(xz));
}

// Ohne Übergang.
fn front_still(xz: vec2<f32>) -> Front {
    var c = vec4<f32>(0.0);
    if (frame.settle.w > 0.0) {
        c = textureSampleLevel(live_field, samp_linear, sim_uv(xz), 0.0);
    }
    let v = lift_sim(xz).x;
    let level = water_level_at(xz);
    if (v >= 0.0 && c.w == 0.0) {
        return front_of(level, c, false);
    }
    let own = surface_height(xz);
    let coastal = may_flood(own, level);
    // Hat ein Strich den Boden seither gesenkt, sinkt der Fluss mit ihm.
    let depth = select(-EMPTY, level - own, level > NO_WATER);
    let here = front_of(tied(level, own + v, depth, channel_at(xz).shore, coastal), c, c.w < 0.0);
    return at_sea_level(here, own + v, vec2<f32>(flooded(own, own + v)), coastal, v < 0.0);
}

fn front_in(xz: vec2<f32>, b: Between) -> Front {
    var c = vec4<f32>(0.0);
    if (frame.settle.w > 0.0) {
        c = textureSampleLevel(live_field, samp_linear, sim_uv(xz), 0.0);
    }
    var f = front_of(b.now, c, c.w < 0.0);
    // Der vorige Stand kannte die Änderung noch nicht, er zeigte ihren Anfang.
    let past = front_of(b.past.x, c, false);
    let span = span_of(past.level, f.level);
    let s = front_settle(b.g, span.y - span.x);
    f.level = mix(span.x, span.y, s);
    let top = span_of(past.top, f.top);
    f.top = mix(top.x, top.y, s);
    f.fine = mix(past.fine, f.fine, s);
    f.fresh = mix(past.fresh, f.fresh, s);
    return f;
}

// Spiegel `level`, aber höchstens `depth` über dem gezeigten `ground`: Die Wasserfelder kennen nur
// den Boden ihres Stands, über gesenktem hinge der Fluss sonst als Lappen. Seen (kein Ufer eines
// Gerinnes in der Nähe) und das Meer sind waagerecht und bleiben. `coastal`: darf Meer werden.
fn tied(level: f32, ground: f32, depth: f32, shore: f32, coastal: bool) -> f32 {
    let sea = frame.grid.w;
    var out = level;
    if (level > NO_WATER) {
        // Nass etwas Spielraum: Tiefe und Boden des vorigen Stands sind an anderen Stellen gemessen.
        let most = ground + depth + 0.02 * smoothstep(-0.05, 0.02, depth)
            + 10.0 * smoothstep(1.0, 2.0, shore) * smoothstep(0.0, 0.15, depth);
        out = mix(level, min(level, most), smoothstep(0.0, 0.05, level - sea));
    }
    return select(out, max(out, sea), coastal && ground < sea);
}

// Wie weit über dem gezeigten `ground` Meer steht, wo der Stand mit dem Boden `own` noch Land hat.
fn flooded(own: f32, ground: f32) -> f32 {
    return smoothstep(0.0, 0.1, frame.grid.w - ground) * smoothstep(-0.05, 0.05, own - frame.grid.w);
}

// Ob Land eines Stands Meer wird, wenn es unter Normalnull sinkt: Eine Senke, die schon darunter
// liegt und trocken ist, bleibt es.
fn may_flood(own: f32, level: f32) -> bool {
    return own >= frame.grid.w || level > frame.grid.w - 1e-3;
}

// Unter dem Meeresspiegel läuft nichts leer: Was ein Strich absenkt, steht unter Wasser, auch wo
// der Lauf darin versiegt oder der Strich eine Grube im Meeresgrund hinterlässt. `lowered`: Am
// steilen Rand eines Strichs liegt das Geländegitter tiefer als `ground`, der Spiegel reicht
// deshalb in den Hang hinein, das Ufer schneidet das Gelände.
fn at_sea_level(front: Front, ground: f32, flood: vec2<f32>, coastal: bool, lowered: bool) -> Front {
    var f = front;
    if (coastal && ground < frame.grid.w + select(0.0, 1.0, lowered)) {
        f.level = max(f.level, frame.grid.w);
        f.top = max(f.top, f.level); // sonst hält der Wasserpass den Grund für Land abseits des Wassers
        f.flood = flood;
    }
    return f;
}

// `front_at` beim Gleiten auch dort, wo der Boden in derselben Zeit um mehr als `EMPTY` steigt
// oder fällt: Zwischen den Ständen gleitet dann die Tiefe über dem Boden statt des Spiegels.
// Braucht das Höhenfeld des vorigen Stands.
fn front_on_ground(xz: vec2<f32>, past_height: texture_2d<f32>) -> Front {
    if (!gliding()) {
        return front_still(xz);
    }
    return front_between(xz, past_height, between_at(xz));
}

fn front_between(xz: vec2<f32>, past_height: texture_2d<f32>, b: Between) -> Front {
    var f = front_in(xz, b);
    let sea = frame.grid.w;
    let g = b.g;
    let s = g.clock.x;
    let own = surface_height(b.at.zw);
    // Offenes Meer. Land des vorigen Stands nicht: Es ist überflutet, das Küstenfeld kennt dort noch
    // seinen Strand, auch wo sein Spiegel schon auf Meereshöhe stand.
    let old = textureSampleLevel(past_height, samp_linear, sim_uv(b.at.xy), 0.0).r;
    if (max(own, old) < sea && abs(f.level - sea) < 1e-3) {
        return f;
    }
    let now = b.now;
    let past = b.past;
    let ground = ground_in(xz, g);
    let coastal = may_flood(own, now) && may_flood(old, past.x);
    let flood = vec2<f32>(flooded(old, ground), flooded(own, ground));
    // Ein Strich steckt nach der Übernahme im neuen Boden, nicht mehr in `V`: Gesenkt ist, was
    // unter dem liegt, was beide Stände ohne ihre Verschiebung zeigten.
    f = at_sea_level(f, ground, flood, coastal, ground < mix(old, own, s) - 0.01);
    if (f.fills + f.drains > 0.0 || abs(f.level - sea) < 1e-3) {
        return f;
    }
    if (max(past.x, now) > NO_WATER) {
        let water = water_between(g, vec2<f32>(past.x, now), vec2<f32>(old, own));
        f.level = tied(water.x, ground, water.y, past.y, coastal);
    }
    f.top = f.level;
    return f;
}

// Spiegel und seine Tiefe über dem Boden zwischen zwei Ständen, aus Spiegel und Boden im vorigen (x) und neuen (y).
// Über Land nennt ein Stand den Spiegel irgendeines nahen Laufs, oft weit darunter. Von dort käme
// das Wasser zu spät und risse den Fluss auf: Es steigt knapp unter dem Boden auf und sinkt dorthin.
fn water_between(g: Glide, level: vec2<f32>, ground: vec2<f32>) -> vec2<f32> {
    let start = max(level.x, min(level.y, ground.x) - EMPTY);
    let end = max(level.y, min(level.x, ground.y) - EMPTY);
    let t = front_settle(g, end - start);
    return vec2<f32>(mix(start, end, t), mix(start - ground.x, end - ground.y, t));
}

// Von Spiegel (x) zu Spiegel (y); wo nur ein Stand Wasser hat, taucht es aus dem Boden auf oder ab.
fn span_of(past: f32, now: f32) -> vec2<f32> {
    let start = select(now - EMPTY, past, past > NO_WATER);
    let end = select(past - EMPTY, now, now > NO_WATER);
    return select(vec2<f32>(now), vec2<f32>(start, end), max(past, now) > NO_WATER);
}

// Voriger Stand: x Spiegel, genau wie `water_level_at` ihn dort las, yzw wie gba in `channel_field`.
// Außerhalb der Sim-Fläche ist Meer: Der Randtexel stünde sonst bis zum Horizont, wo Land an den
// Rand grenzt ohne Wasser.
fn past_at(xz: vec2<f32>) -> vec4<f32> {
    let uv = sim_uv(xz);
    let last = vec2<i32>(textureDimensions(past_water)) - 1;
    let at = uv * vec2<f32>(last + 1) - 0.5;
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    // Dieselbe Stelle in voller Auflösung: Ihre vier Texel liegen in denselben vier hier.
    let fine = 2.0 * at + 0.5;
    let corner = vec2<i32>(floor(fine));
    let g = fine - floor(fine);
    var out = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let step = vec2<i32>(k & 1, k >> 1u);
        let t = textureLoad(past_water, clamp(base + step, vec2<i32>(0), last), 0);
        let part = mix(1.0 - f, f, vec2<f32>(step));
        // Anteil jedes der vier feinen Texel in diesem: Spalten und Zeilen neben der Stelle.
        let first = vec2<f32>(2 * (base + step) - corner);
        let near = max(vec2<f32>(0.0), 1.0 - abs(first - g));
        let far = max(vec2<f32>(0.0), 1.0 - abs(first + 1.0 - g));
        out.x += dot(past_levels(t), vec4<f32>(near.x * near.y, far.x * near.y, near.x * far.y, far.x * far.y));
        out += vec4<f32>(0.0, part.x * part.y * past_shape(t));
    }
    out.x = select(out.x, frame.grid.w, any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)));
    return out;
}

// `fine`: Spiegel eines Stands, `c`: Änderung hier, `later`: der Stand zeigt schon ihr Ziel.
fn front_of(fine: f32, c: vec4<f32>, later: bool) -> Front {
    var f = Front(fine, fine, 1.0, 0.0, 0.0, 0.0, 0.0, vec2<f32>(0.0));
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

// Führt das Bett im vorigen (x) und im eigenen Stand (y) Wasser? Dann läuft der Fluss einfach weiter.
fn flows_on(runs: vec2<f32>) -> bool {
    return runs.x * runs.y > 0.0;
}

// Gefälle des Wassers im Übergang. Läuft der Fluss weiter, gilt das des gezeigten Spiegels `shown`, sonst
// spränge sein Schaum an Anfang und Ende. Hat nur ein Stand Wasser, gilt dessen eigenes: Der gezeigte
// Spiegel taucht dort ab, und sein Rand läse sich als Wasserfall.
fn tilt_between(runs: vec2<f32>, past: vec2<f32>, now: vec2<f32>, shown: vec2<f32>, s: f32) -> vec2<f32> {
    if (flows_on(runs)) {
        return shown;
    }
    return mix(past * runs.x, now * runs.y, s);
}

fn shown_level(xz: vec2<f32>) -> f32 {
    return front_at(xz).level;
}

// Ohne den Spiegel, den liefert `front_at`.
fn shown_channel(xz: vec2<f32>) -> Channel {
    if (!gliding()) {
        return channel_at(xz);
    }
    let g = glide_at(xz);
    let at = drifted(xz, g.shift, g.clock.x);
    return channel_between(g, at, past_at(at.xy));
}

fn channel_between(g: Glide, at: vec4<f32>, past: vec4<f32>) -> Channel {
    let s = g.clock.x;
    var c = channel_at(at.zw);
    c.shore = mix(past.y, c.shore, s);
    c.side = mix(past.z, c.side, s);
    c.riffle = mix(min(past.w, 1.0), c.riffle, s);
    c.boil = mix(max(past.w - 1.0, 0.0), c.boil, s);
    return c;
}

// Richtung, in der sich das Wasser später ändert, mal Stärke 0…1. Alle Zellen eines Strichs beginnen
// zugleich, dort ist sie null: Unterschiede gibt es nur, wo zwei schnelle Striche aneinandergrenzen. Je
// Zelle nur gegen Nachbarn, die sich kurz davor oder danach ändern (`LEAP`).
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
        // `steep` in Sekunden je Einheit.
        flow += w.x * w.y * g / max(steep, 1e-4) * smoothstep(0.02, 0.15, steep);
    }
    return flow;
}

const NEVER: f32 = -1e9;
const LEAP: f32 = 0.4;   // weiter auseinander (s) gehören Nachbarzellen nicht zusammen

// Um wie viel später die Änderung je Zelle beginnt, von `a` über `b` nach `c`.
fn later(a: f32, b: f32, c: f32) -> f32 {
    let d = vec2<f32>(b - a, c - b);
    let same = select(vec2<f32>(0.0), vec2<f32>(1.0), abs(d) < vec2<f32>(LEAP));
    return select(dot(d, same) / max(same.x + same.y, 1.0), 0.0, b == NEVER);
}
