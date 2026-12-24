// EINE Wasserfläche für Fluss, See und Meer: je Pixel wird der Eintritt des
// Sehstrahls in den Spiegel W gesucht (common/channel.wgsl). Die Uferlinie ist
// der Schnitt von W mit dem gezeichneten Bett, es gibt kein Wasser-Mesh.
// Grenze: die Kamera steht über dem Wasser. Aufsteigende Strahlen treffen nur
// Fälle; offene Flächen über Augenhöhe gibt es nicht.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "common/lift.wgsl"
#import "common/live.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "common/wind.wgsl"
#import "passes/water/sim_atlas.wgsl"

@group(3) @binding(0) var wave_tiles: texture_2d_array<f32>;
@group(3) @binding(1) var samp_repeat: sampler;
@group(3) @binding(2) var coast_field: texture_2d<f32>;    // Abstand zur Küste, Laufzeit
@group(3) @binding(3) var plume_field: texture_2d<f32>;    // Sedimentfahne 0…1
@group(3) @binding(4) var noise_tile: texture_2d<f32>;     // Rauschen: grob, fein, Zellen, Zellen fein
@group(3) @binding(5) var<storage, read> tile_size: array<vec4<f32>>;
@group(3) @binding(6) var sim_flow: texture_2d<f32>;       // Atlas: xy Tempo, z Spiegel − W, w 0 außerhalb, sonst 1 + Schaumquelle
@group(3) @binding(7) var sim_tracers: texture_2d<f32>;    // Atlas: Schaum, Fracht, Gletschermilch, Huminstoffe
@group(3) @binding(8) var quality_field: texture_2d<f32>;  // Stoffe des analytischen Felds

@group(3) @binding(10) var sim_share: texture_2d<f32>;     // Anteil der Simulation je Kachel: 0 außer Reichweite oder noch im Einlauf
@group(3) @binding(11) var sim_index: texture_2d<u32>;     // Kachel der Welt → Atlas, s. sim_atlas.wgsl

// Dieselben Felder, wie der vorige Stand sie hatte; gelten nur, solange `gliding()`.
@group(3) @binding(12) var past_coast: texture_2d<f32>;
@group(3) @binding(13) var past_plume: texture_2d<f32>;
@group(3) @binding(14) var past_quality: texture_2d<f32>;
@group(3) @binding(15) var past_flow: texture_2d<f32>;
@group(3) @binding(16) var past_height: texture_2d<f32>;
@group(3) @binding(17) var past_minmax: texture_2d<f32>;

struct Out {
    @location(0) color: vec4<f32>,
    // Für zeitliche Filter: xy Bewegung der Oberfläche (uv), z wie stark sich das
    // Muster selbst ändert (reaktiv, 0…1), w Deckung des Wassers.
    @location(1) surface: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

const SEA_FLOOR: f32 = 3.6;       // Meerestiefe jenseits der Sim-Fläche
const ETA: f32 = 1.0 / 1.333;

fn project(p: vec3<f32>) -> vec3<f32> {
    let c = frame.view_proj * vec4<f32>(p, 1.0);
    let n = c.xyz / c.w;
    return vec3<f32>(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5, n.z);
}

// Fortschritt vom vorigen Stand für alles, was ein Bildpunkt an Feldern liest; `fs_main` setzt ihn
// am Ort des Bildpunkts, seine Schleifen gehen nur ein kleines Stück davon weg.
var<private> settled: f32 = 1.0;
// Versatz des wandernden Laufs dort, in Welt und in Texturkoordinaten.
var<private> shift: vec2<f32> = vec2<f32>(0.0);
var<private> adrift: vec2<f32> = vec2<f32>(0.0);
// Anteil, zu dem hier ein Bett auf- oder zugeht (`Glide.bed`).
var<private> own_bed: f32 = 0.0;

// Ein Feld, wie es gerade zu sehen ist: Nach dem Tausch gleitet es vom vorigen Stand ins eigene,
// zugleich mit Spiegel und Ufer (common/live.wgsl).
fn shown_field(now: texture_2d<f32>, past: texture_2d<f32>, uv: vec2<f32>, lod: f32) -> vec4<f32> {
    if (!gliding()) {
        return textureSampleLevel(now, samp_linear, uv, lod);
    }
    return mix(textureSampleLevel(past, samp_linear, uv - settled * adrift, lod),
        textureSampleLevel(now, samp_linear, uv + (1.0 - settled) * adrift, lod), settled);
}

fn front_here(xz: vec2<f32>) -> Front {
    return front_on_ground(xz, past_height);
}

fn level_here(xz: vec2<f32>) -> f32 {
    return front_here(xz).level;
}

fn shown_flow(xz: vec2<f32>, lod: f32) -> vec4<f32> {
    return shown_field(flow_velocity_field, past_flow, channel_uv(xz), lod);
}

// Geländehöhe der Mip-Stufe `lod`, wie sie gerade zu sehen ist.
fn shown_height(xz: vec2<f32>, lod: f32) -> f32 {
    return shown_field(height_field, past_height, sim_uv(xz), lod).r;
}

// Verlassenes Bett, 0…1: Im vorigen Stand lief hier ein Fluss, im eigenen steht höchstens ein
// Altarm. Beide Felder kennen nur ihren Stand, der Übergang dazwischen gehört diesem Pass.
fn leaving_at(xz: vec2<f32>) -> f32 {
    if (!gliding()) {
        return 0.0;
    }
    let at = drifted(xz, shift, settled);
    let was = smoothstep(0.01, 0.04, textureSampleLevel(past_flow, samp_linear, channel_uv(at.xy), 0.0).w)
        * smoothstep(-0.04, 0.0, past_at(at.xy).w);
    let runs = smoothstep(0.01, 0.04, textureSampleLevel(flow_velocity_field, samp_linear, channel_uv(at.zw), 0.0).w)
        * smoothstep(-0.04, 0.0, channel_at(at.zw).riffle);
    return was * (1.0 - runs) * sw(SW_WATER_LEAVE);
}

// Gefälle eines Spiegels aus seinen vier Nachbarn; null, wo einer davon trocken ist: Dort endet das
// Wasser, es stürzt nicht.
fn tilt_of(l: vec4<f32>, h: f32) -> vec2<f32> {
    return select(vec2<f32>(0.0), vec2<f32>(l.x - l.y, l.z - l.w) / (2.0 * h), min(min(l.x, l.y), min(l.z, l.w)) > NO_WATER);
}

// Gefälle des gezeigten Spiegels über ±`h`. Beim Gleiten das der beiden Stände für sich, wo nur
// einer Wasser hat: Dort taucht der gezeigte Spiegel ab, und sein Rand läse sich als Wasserfall. Läuft
// der Fluss in beiden, gilt der gezeigte, sonst spränge der Schaum an Anfang und Ende jedes Übergangs.
fn level_tilt(xz: vec2<f32>, h: f32) -> vec2<f32> {
    let x = vec2<f32>(h, 0.0);
    let z = vec2<f32>(0.0, h);
    if (gliding() && sw_on(SW_WATER_LEAVE)) {
        let at = drifted(xz, shift, settled);
        let q = at.zw;
        let p = at.xy;
        // Außerhalb des eigenen Betts springt das Spiegelfeld eines Stands von Lauf zu Lauf.
        let runs = vec2<f32>(step(past_at(p).y, -h), step(channel_at(q).shore, -h));
        // Nur in einem Bett, das auf- oder zugeht, geht die Uhr von Ort zu Ort anders, dieser Unterschied ist kein Gefälle: Dort gelten die beider
        // Stände. Draußen, wo sie überall gleich geht, ergibt der gezeigte Spiegel dasselbe, am Saum ist also keine Kante.
        if (flows_on(runs) && own_bed == 0.0) {
            return shown_tilt(xz, h);
        }
        let now = tilt_of(vec4<f32>(water_level_at(q + x), water_level_at(q - x), water_level_at(q + z), water_level_at(q - z)), h);
        let past = tilt_of(vec4<f32>(past_at(p + x).x, past_at(p - x).x, past_at(p + z).x, past_at(p - z).x), h);
        return tilt_between(runs, past, now, mix(past, now, settled), settled);
    }
    return shown_tilt(xz, h);
}

fn shown_tilt(xz: vec2<f32>, h: f32) -> vec2<f32> {
    let x = vec2<f32>(h, 0.0);
    let z = vec2<f32>(0.0, h);
    return vec2<f32>(level_here(xz + x) - level_here(xz - x), level_here(xz + z) - level_here(xz - z)) / (2.0 * h);
}

// Kubischer B-Spline über vier bilineare Abgriffe: das Küstenfeld liegt auf dem
// Sim-Raster, bilinear träten dessen Zellen in den Wellenkämmen hervor.
fn coast_in(field: texture_2d<f32>, xz: vec2<f32>) -> vec2<f32> {
    let n = vec2<f32>(textureDimensions(field));
    let t = sim_uv(xz) * n - 0.5;
    let f = fract(t);
    let b = floor(t);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let p0 = (b - 0.5 + w1 / g0) / n;
    let p1 = (b + 1.5 + w3 / (w2 + w3)) / n;
    return textureSampleLevel(field, samp_linear, vec2<f32>(p0.x, p0.y), 0.0).rg * g0.x * g0.y
        + textureSampleLevel(field, samp_linear, vec2<f32>(p1.x, p0.y), 0.0).rg * (1.0 - g0.x) * g0.y
        + textureSampleLevel(field, samp_linear, vec2<f32>(p0.x, p1.y), 0.0).rg * g0.x * (1.0 - g0.y)
        + textureSampleLevel(field, samp_linear, vec2<f32>(p1.x, p1.y), 0.0).rg * (1.0 - g0.x) * (1.0 - g0.y);
}

// Abstand zur Küste und Laufzeit der Wellen, wie sie gerade zu sehen sind. Jeder Stand rückt sein
// überflutetes Land selbst ins offene Wasser, erst dann wird gemischt: Zwischen tief im alten Land
// und draußen im neuen Meer läge sonst die halbe Übergangszeit ein Strand, der ganze Grund schäumte.
fn coast_at(xz: vec2<f32>, flood: vec2<f32>) -> vec2<f32> {
    let now = off_coast(coast_in(coast_field, xz), flood.y);
    if (!gliding()) {
        return now;
    }
    return mix(off_coast(coast_in(past_coast, xz), flood.x), now, settled);
}

// Wie stark die Brandung hier sein darf, 0…1: am offenen Meer und dicht vor Land, das zu sehen ist. In Rinnen und
// Lagunen eines Deltas und zwischen ihm und dem Ufer brandet nichts. Der Rand der Platte, auf der es liegt, steht oft
// unter Wasser: Dort zöge der Schaum sonst ein Oval ins offene Meer.
fn surf_share(xz: vec2<f32>) -> f32 {
    var open = 0.0;
    var land = -1.0;
    for (var k = 0; k < 6; k++) {
        let a = 1.0472 * f32(k) + 0.3;
        let to = vec2<f32>(cos(a), sin(a));
        let uv = sim_uv(xz + 0.9 * to);
        var off = textureSampleLevel(coast_field, samp_linear, uv, 0.0).r;
        if (gliding()) {
            off = mix(textureSampleLevel(past_coast, samp_linear, uv, 0.0).r, off, settled);
        }
        open += clamp(off, 0.0, 0.9) / 6.0;
        land = max(land, max(shown_height(xz + 0.35 * to, 2.0), shown_height(xz + 0.7 * to, 2.0)) - frame.grid.w);
    }
    return smoothstep(0.12, 0.26, open) * mix(0.12, 1.0, smoothstep(-0.05, 0.01, land));
}

// Frisch überströmter Grund: Das Bild zeigt dort noch die Wiese von vorher, das Wasser hat sie
// zu Kies gewaschen. Die Helligkeit der Beleuchtung bleibt, die Farbe wechselt.
fn washed(color: vec3<f32>, xz: vec2<f32>, footprint: f32, share: f32) -> vec3<f32> {
    let grain = textureSampleLevel(noise_tile, samp_repeat, xz / 0.37, tile_lod(footprint, 0.37)).a
        + textureSampleLevel(noise_tile, samp_repeat, xz / 0.83, tile_lod(footprint, 0.83)).a;
    let light = dot(color, vec3<f32>(0.25, 0.65, 0.10)) / 0.11;
    return mix(color, light * vec3<f32>(0.24, 0.215, 0.18) * (0.55 + 0.5 * grain), share);
}

// Ort in den Feldern der Strömungssimulation. Sie kennt nur den eigenen Stand: Ein wandernder Lauf
// liegt dort schon am Ziel.
fn sim_here(xz: vec2<f32>) -> vec2<f32> {
    return sim_uv(xz) + (1.0 - settled) * adrift;
}

// Strömung am Ort: simuliert, wo es Kacheln gibt, sonst das analytische Feld.
struct Stream {
    v: vec2<f32>,
    lift: f32,     // Spiegel über W
    on: f32,       // Anteil der Simulation 0…1
}

fn stream_at(xz: vec2<f32>) -> Stream {
    let a = shown_flow(xz, 0.0);
    if (!sw_on(SW_WATER_SIM)) {
        return Stream(a.xy, 0.0, 0.0);
    }
    let share = textureSampleLevel(sim_share, samp_linear, sim_here(xz), 0.0).r;
    if (share <= 0.0) {
        return Stream(a.xy, 0.0, 0.0);
    }
    let s = atlas_sample(sim_index, sim_flow, sim_here(xz));
    let on = smoothstep(0.5, 0.95, s.w) * share;
    return Stream(mix(a.xy, s.xy, on), s.z * on, on);
}

// Spiegel samt Wellen der Simulation; `stream_at` ohne die Strömung.
fn water_surface_level(xz: vec2<f32>) -> f32 {
    let front = front_here(xz);
    let level = front.level;
    if (!sw_on(SW_WATER_SIM)) {
        return level;
    }
    let share = textureSampleLevel(sim_share, samp_linear, sim_here(xz), 0.0).r;
    if (share <= 0.0) {
        return level;
    }
    let s = atlas_sample(sim_index, sim_flow, sim_here(xz));
    return level + s.z * smoothstep(0.5, 0.95, s.w) * share * front.fine;
}

// Neigung der simulierten Wellen (Stau vor Blöcken, Sprünge, Brandung).
fn lift_slope(xz: vec2<f32>) -> vec2<f32> {
    let e = surface_texel();
    let uv = sim_here(xz);
    let d = e * frame.field_rect.z;
    let x = atlas_sample(sim_index, sim_flow, uv + vec2<f32>(d, 0.0)).z - atlas_sample(sim_index, sim_flow, uv - vec2<f32>(d, 0.0)).z;
    let z = atlas_sample(sim_index, sim_flow, uv + vec2<f32>(0.0, d)).z - atlas_sample(sim_index, sim_flow, uv - vec2<f32>(0.0, d)).z;
    return clamp(vec2<f32>(x, z) / (2.0 * e), vec2<f32>(-1.5), vec2<f32>(1.5));
}

fn inside_world(xz: vec2<f32>) -> f32 {
    let uv = sim_uv(xz);
    let e = min(uv, 1.0 - uv) * frame.field_rect.w;
    return smoothstep(0.0, 4.0, min(e.x, e.y));
}

// --- Wellen -----------------------------------------------------------------

struct Waves {
    slope: vec2<f32>,
    height: f32,
    variance: f32,   // verlorene Steigungsvarianz unter dem Pixel
}

// Fußabdruck eines Pixels auf der Wasserfläche: Achsen quer und längs zum Blick.
struct Footprint {
    across: vec2<f32>,
    along: vec2<f32>,
    mean: f32,
}

// Mip-Stufe einer Rauschkachel (512²) der Kantenlänge `size`.
fn tile_lod(footprint: f32, size: f32) -> f32 {
    return max(log2(footprint / size * 512.0) + lod_bias(), 0.0);
}

fn wave_layer(xz: vec2<f32>, layer: u32, gain: f32, fp: Footprint, acc: ptr<function, Waves>) {
    // Kleiner als ein Pixel: statt der Kachel gilt ihre mittlere Steigung (`spectrum`).
    if (layer == 2u && sw_on(SW_WATER_LEAN) && fp.mean > 0.10) {
        (*acc).variance += gain * gain * 0.0072;
        return;
    }
    // Je Stufe gedreht, damit sich die Kacheln nicht aufeinander abbilden; die
    // Laufrichtung gleicht `spectrum` in passes/water/mod.rs aus.
    let a = f32(layer) * 0.9 + 0.3;
    let r = mat2x2<f32>(cos(a), sin(a), -sin(a), cos(a));
    let size = tile_size[layer].x;
    let grad = exp2(lod_bias()) / size;
    let s = textureSampleGrad(wave_tiles, samp_repeat, (r * xz) / size, layer, (r * fp.across) * grad, (r * fp.along) * grad);
    (*acc).slope += gain * (transpose(r) * s.xy);
    (*acc).height += gain * s.z;
    (*acc).variance += gain * gain * max(s.w - dot(s.xy, s.xy), 0.0);
}

// Kachel mit der Strömung transportiert: drei Phasen mit sin²-Gewicht, die
// Summe hält die Varianz (kein Pulsieren des Kontrasts).
fn flow_waves(xz: vec2<f32>, v: vec2<f32>, layer: u32, gain: f32, fp: Footprint, acc: ptr<function, Waves>) {
    let period = 1.6;
    var part = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let jump = vec2<f32>(0.37, 0.71) * (floor(cycle) + f32(i) * 5.0);
        wave_layer(xz - v * (ph - 0.5) * period + jump, layer, w * gain, fp, &part);
        w2 += w * w;
    }
    let k = inverseSqrt(w2);
    (*acc).slope += part.slope * k;
    (*acc).height += part.height * k;
    (*acc).variance += part.variance * k * k;
}

fn hash2(p: vec2<f32>) -> vec4<f32> {
    let q = fract(vec4<f32>(p.xyxy) * vec4<f32>(0.1031, 0.1030, 0.0973, 0.1099));
    let r = q + dot(q, q.wzxy + 33.33);
    return fract((r.xxyz + r.yzzw) * r.zywx);
}

// Stehende Wellen im Bezug des Betts: Wellenpakete an festen Orten, Kämme quer
// zur örtlichen Strömung. Die Phase zählt ab dem Paketort, deshalb darf sich die
// Richtung räumlich drehen, ohne dass das Muster schert. xy Steigung, z Höhe.
fn standing_waves(xz: vec2<f32>, dir: vec2<f32>, lambda: f32) -> vec3<f32> {
    // Feste Zellen: hinge ihre Größe am Ort, scherte das Raster fern vom
    // Ursprung zu feinen Riefen. Nur die Wellenlänge im Paket ist örtlich.
    let cell = 0.11;
    let base = floor(xz / cell);
    var out = vec3<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = base + vec2<f32>(f32(i), f32(j));
            let h = hash2(c + 17.0);
            let r = xz - (c + h.xy) * cell;
            let turn = (h.z - 0.5) * 1.5;
            let d = vec2<f32>(dir.x * cos(turn) - dir.y * sin(turn), dir.x * sin(turn) + dir.y * cos(turn));
            let k = 2.0 * PI / lambda * mix(0.8, 1.3, h.w);
            let w = exp(-dot(r, r) / (0.42 * cell * cell));
            // Die Pakete schwanken etwas am Ort, sie wandern nicht mit.
            let phase = k * dot(d, r) + h.w * 40.0 + 0.7 * sin(frame.time.x * mix(1.3, 2.4, h.z) + h.x * 6.3);
            out += w * vec3<f32>(-d * k * sin(phase), cos(phase)) * vec3<f32>(lambda, lambda, 1.0);
        }
    }
    return out;
}

// --- Altarm -----------------------------------------------------------------

// Freie Wasserstrecke gegen den Wind (Welt), grob in vier Schritten.
fn open_reach(xz: vec2<f32>, wind: vec2<f32>) -> f32 {
    var d = 0.15;
    var clear = 0.0;
    for (var i = 0; i < 5; i++) {
        if (shown_channel(xz - wind * d).shore > 0.0) { break; }
        clear = d;
        d *= 2.1;
    }
    return clear;
}

// Ab und zu springt ein Fisch: ein Ring, der ausläuft und vergeht. Steigung.
fn fish_ring(xz: vec2<f32>) -> vec2<f32> {
    let cell = 1.3;
    let c = floor(xz / cell);
    let h = hash2(c + 71.0);
    let period = 9.0 + 8.0 * h.z;
    let age = fract(frame.time.x / period + h.w) * period;
    let to = xz - (c + 0.35 + 0.30 * h.xy) * cell;
    let r = length(to);
    let front = (r - 0.10 * age) / 0.022;
    let gone = exp(-1.1 * age) * smoothstep(0.0, 0.15, age);
    return to / max(r, 1e-3) * gone * 0.35 * exp(-0.5 * front * front) * cos(2.4 * front);
}

// Beim Übergang spiegelt jeder Bildpunkt entweder das Gelände des vorigen oder das des neuen
// Stands, der Anteil folgt der Uhr: ein Strahl wie sonst, das TAAU mittelt die beiden.
var<private> mirrors_past: bool = false;

fn mirror_world(pix: vec2<f32>) {
    let dither = fract(52.9829189 * fract(dot(pix, vec2<f32>(0.06711056, 0.00583715))) + noise_phase());
    mirrors_past = gliding() && dither >= settled;
}

fn mirror_ray(origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    if (mirrors_past) {
        return scene_ray(past_height, past_minmax, origin, dir, spread);
    }
    return scene_ray(height_field, height_minmax, origin, dir, spread);
}

// Spiegelbild aus dem fertigen Bild: so stehen auch Uferbäume und die Kontur des Fels
// darin. Verfehlt der Strahl alles Sichtbare, gilt das Weltfeld.
fn still_mirror(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let cam = frame.camera_pos.xyz;
    let size = vec2<f32>(textureDimensions(image_color));
    let world = mirror_ray(origin, dir, 0.004);
    var before = 0.02;
    var t = 0.05;
    for (var i = 0; i < 26; i++) {
        let p = origin + dir * t;
        let at = project(p);
        if (any(at.xy < vec2<f32>(0.0)) || any(at.xy > vec2<f32>(1.0))) { break; }
        let d = depth_at(vec2<i32>(at.xy * size));
        if (d > 0.0) {
            let behind = distance(cam, p) - distance(cam, world_from_depth(at.xy, d));
            if (behind > 0.004 && behind < 0.12 + 0.35 * (t - before)) {
                // Einschachteln zwischen dem letzten freien Punkt und dem Treffer.
                var lo = before;
                var hi = t;
                for (var k = 0; k < 4; k++) {
                    let mid = 0.5 * (lo + hi);
                    let q = origin + dir * mid;
                    let u = project(q);
                    let hit = distance(cam, q) > distance(cam, world_from_depth(u.xy, max(depth_at(vec2<i32>(u.xy * size)), 1e-7)));
                    lo = select(mid, lo, hit);
                    hi = select(hi, mid, hit);
                }
                let u = project(origin + dir * hi).xy;
                let rim = min(min(u.x, 1.0 - u.x), min(u.y, 1.0 - u.y));
                return mix(world, textureSampleLevel(image_color, samp_linear, u, 0.0).rgb, smoothstep(0.0, 0.06, rim));
            }
        }
        before = t;
        t *= 1.24;
    }
    return world;
}

// --- Spiegel ----------------------------------------------------------------

// Kann der Strahl das Land überhaupt treffen? Kreis um die Insel, höchster Gipfel.
fn may_hit_land(origin: vec3<f32>, dir: vec3<f32>) -> bool {
    let to = frame.field_rect.xy + 0.5 * frame.field_rect.w - origin.xz;
    let radius = 0.46 * frame.field_rect.w;
    let len2 = max(dot(dir.xz, dir.xz), 1e-6);
    let t = dot(to, dir.xz) / len2;
    let side2 = dot(to, to) - t * t * len2;
    if (side2 > radius * radius) {
        return false;
    }
    let reach = sqrt((radius * radius - side2) / len2);
    let enter = max(t - reach, 0.0);
    let peak = textureLoad(height_minmax, vec2<i32>(0), i32(textureNumLevels(height_minmax)) - 1).y;
    return t + reach > 0.0 && origin.y + dir.y * enter < peak;
}

// Spiegelbild des Wassers. In der Ferne mittelt ein Pixel über viele Wellen: ein Strahl
// mit grober Stufe genügt, und wo kein Land im Weg stehen kann, fragt er nur den Himmel.
fn mirror_radiance(origin: vec3<f32>, dir: vec3<f32>, spread: f32, footprint: f32, calm: f32) -> vec3<f32> {
    if (calm > 0.5) {
        return still_mirror(origin, dir);
    }
    if (!sw_on(SW_WATER_LEAN) || footprint < 0.03) {
        if (mirrors_past) {
            return scene_radiance(past_height, past_minmax, origin, dir, spread);
        }
        return scene_radiance(height_field, height_minmax, origin, dir, spread);
    }
    if (may_hit_land(origin, dir)) {
        return mirror_ray(origin, dir, spread);
    }
    let sky = shower_sky(origin, dir, sky_radiance(vec3<f32>(dir.x, max(dir.y, 0.004), dir.z)), spread);
    return cloud_mirror(origin, dir, spread, sky);
}

// --- Schaum -----------------------------------------------------------------

// Schaumfahnen: Quellen sitzen fest am Bett (Steine, Schwellen), der Schaum
// zieht stromab und zerfällt. Statt einer Simulation wird die Stromlinie
// rückwärts abgelaufen und eingesammelt, was sie an Quellen passiert hat, das
// ist die stationäre Lösung der Transportgleichung. Kein Zustand, kein Pulsieren.
fn foam_tails(xz: vec2<f32>, lod: f32) -> f32 {
    var q = xz;
    var sum = 0.0;
    var left = 1.0;
    let turn = frame.time.x * 0.45;
    for (var k = 0; k < 14; k++) {
        let f = shown_flow(q, 0.0);
        let speed = max(length(f.xy), 1e-3);
        let n = textureSampleLevel(noise_tile, samp_repeat, q / 2.7, lod);
        let m = textureSampleLevel(noise_tile, samp_repeat, q / 3.9 + 0.37, lod - 0.5);
        // Stein: Zellmitte; ob er schäumt, entscheidet das Weißwasser am Ort.
        // Die Schwelle wabert langsam, die Fahnen werden mal länger, mal kürzer.
        let stones = 0.75 * smoothstep(0.40, 0.05, n.b) + 0.55 * smoothstep(0.36, 0.05, m.a);
        let gate = smoothstep(0.90, 0.45, n.g - 0.75 * f.z + 0.55 + 0.05 * sin(turn + n.r * 40.0));
        sum += stones * gate * left * smoothstep(0.02, 0.15, f.z);
        let step_len = 0.022;
        left *= exp(-step_len / (0.05 + 0.32 * speed));
        q -= f.xy / speed * step_len;
    }
    return sum * 0.55;
}

// Feine Struktur des Schaums: Blasenränder und Fetzen, längs der Strömung
// verwischt, in drei kurzen Phasen transportiert.
fn foam_net(xz: vec2<f32>, v: vec2<f32>, lod: f32) -> f32 {
    let period = 0.9;
    let along = v / max(length(v), 0.05) * 0.018;
    var acc = 0.0;
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let q = xz - v * (ph - 0.5) * period + vec2<f32>(0.31, 0.77) * (floor(cycle) + f32(i) * 3.0);
        var n = 0.0;
        for (var k = -1; k <= 1; k++) {
            let s = q + along * f32(k);
            n += 0.45 * textureSampleLevel(noise_tile, samp_repeat, s / 0.95, lod + 1.5).a
                + 0.75 * textureSampleLevel(noise_tile, samp_repeat, s / 0.55 + 0.2, lod + 2.3).g;
        }
        // Aus der Nähe Blasen und Fetzen im Zentimetermaß des Bilds.
        let near = textureSampleLevel(noise_tile, samp_repeat, q / 0.21, lod + 3.7);
        acc += w * (n / 3.0 - 0.58 + 0.22 * (near.g - 0.5) + 0.14 * (near.a - 0.45));
        w2 += w * w;
    }
    return clamp(acc * inverseSqrt(w2) * 2.3 + 0.5, 0.0, 1.0);
}

// --- Wind -------------------------------------------------------------------

// Der Wind zeichnet das Wasser unabhängig von der Strömung: Kräuselung quer zu ihm,
// in weichen Katzenpfoten, die entstehen, wandern und vergehen. Schaum, Stromstriche
// und stehende Wellen gehören dem Fluss und wissen nichts davon.
struct Breeze {
    slope: vec2<f32>,
    variance: f32,
    paw: f32,        // 0 glatt … 1 aufgeraut
}

fn breeze(air: Wind, xz: vec2<f32>, footprint: f32) -> Breeze {
    let t = frame.time.x;
    let side = vec2<f32>(-WIND_DIR.y, WIND_DIR.x);
    let at = vec2<f32>(dot(xz, WIND_DIR), dot(xz, side));
    // Zwei Muster ziehen verschieden schnell mit dem Wind: wo sie sich treffen, entsteht
    // eine Pfote, wandert ein Stück und vergeht. Keine Kante läuft als Strich mit.
    let slow = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(at.x - 0.7 * t, at.y) / vec2<f32>(6.1, 3.7), tile_lod(footprint, 3.7)).r;
    let quick = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(at.x - 1.9 * t, at.y) / vec2<f32>(3.3, 1.9) + 0.3, tile_lod(footprint, 1.9)).g;
    let patches = smoothstep(0.30, 0.75, 0.5 * (slow + quick));
    // Wie stark es weht, sagt allein das Windfeld (`wind_gust` ist der eine Regler).
    let paw = smoothstep(0.05, 0.95, (0.12 * air.mean + air.gust) * mix(0.35, 1.25, patches));
    // Kapillarwellen: Kämme quer zum Wind, langsam mit ihm.
    var steep = 0.0;
    var lost = 0.0;
    // Fern sind die Kämme kleiner als ein Pixel: nur ihre Rauheit bleibt.
    let drawn = select(2, 0, sw_on(SW_WATER_LEAN) && footprint > 0.10);
    if (drawn == 0) { lost = 1.0; }
    for (var i = 0; i < drawn; i++) {
        let len = select(0.21, 0.40, i == 0);
        let k = vec2<f32>(at.x - select(0.16, 0.24, i == 0) * t, at.y) / vec2<f32>(len, 1.6 * len);
        let lod = tile_lod(footprint, len);
        let h = 0.012;
        steep += 0.015 * (textureSampleLevel(noise_tile, samp_repeat, k + vec2<f32>(h, 0.0), lod).g
            - textureSampleLevel(noise_tile, samp_repeat, k - vec2<f32>(h, 0.0), lod).g) / h;
        lost += 0.5 * smoothstep(1.0, 4.0, lod);
    }
    // Der Spiegel wird vor allem matt; die einzelnen Kämme bleiben beiläufig.
    let gain = 0.10 * min(air.mean, 1.0) + 0.60 * paw;
    return Breeze(air.dir * steep * gain, paw * (0.020 + 0.012 * lost), paw);
}

// Strähnen im fallenden Wasser: langes, schnelles Rauschen längs der Falllinie.
fn fall_strands(xz: vec2<f32>, v: vec2<f32>, lod: f32) -> f32 {
    let period = 0.45;
    let speed = max(length(v), 0.05);
    let along = v / speed * 0.034;
    var acc = 0.0;
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let cycle = frame.time.x / period + f32(i) / 3.0;
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;
        let q = xz - v / speed * max(speed, 0.9) * (ph - 0.5) * period + vec2<f32>(0.31, 0.77) * (floor(cycle) + f32(i) * 3.0);
        var n = 0.0;
        for (var k = -3; k <= 3; k++) {
            n += textureSampleLevel(noise_tile, samp_repeat, (q + along * f32(k)) / 0.40, lod + 2.2).g;
        }
        acc += w * (n / 7.0 - 0.5);
        w2 += w * w;
    }
    return clamp(acc * inverseSqrt(w2) * 4.5 + 0.5, 0.0, 1.0);
}

// Glatte und gekräuselte Bahnen: entlang der Stromlinie gemitteltes Rauschen.
fn flow_lanes(xz: vec2<f32>, lod: f32) -> f32 {
    var q = xz;
    var s = 0.0;
    for (var k = 0; k < 8; k++) {
        let f = shown_flow(q, 0.0).xy;
        s += textureSampleLevel(noise_tile, samp_repeat, q / 2.1, lod).g;
        q -= f / max(length(f), 1e-3) * 0.075;
    }
    return clamp((s / 8.0 - 0.5) * 2.6 + 0.5, 0.0, 1.0);
}

// Frisch überflutetes Land liegt im Küstenfeld noch hinter dem Strand: dort ist offenes Wasser,
// ohne Brandung und ohne die Ufer seiner Bäche.
fn off_coast(coast: vec2<f32>, flood: f32) -> vec2<f32> {
    return vec2<f32>(mix(coast.x, max(coast.x, 1.1), flood), coast.y);
}

// --- Brandung ---------------------------------------------------------------

// Wellenzüge laufen auf den Isolinien der Laufzeit zur Küste (coast.y): im
// Flachen langsamer, deshalb drehen die Kämme zum Strand. x seit dem Kamm
// vergangene Phase 0…1 am festen Ort, y Stärke des Zugs.
fn breaker(coast: vec2<f32>, xz: vec2<f32>) -> vec2<f32> {
    let period = 3.4;
    let n = textureSampleLevel(noise_tile, samp_repeat, xz / 7.3, 0.0);
    let m = textureSampleLevel(noise_tile, samp_repeat, xz / 2.1 + 0.3, 1.0);
    // Kämme sind nie exakt parallel: Versatz und Lücken längs der Küste.
    let phase = (frame.time.x + coast.y) / period + 0.9 * n.r + 0.22 * m.r;
    let group = textureSampleLevel(noise_tile, samp_repeat, xz / 9.7 + vec2<f32>(0.17, 0.53) * floor(phase), 0.0).g;
    return vec2<f32>(fract(phase), smoothstep(0.38, 0.62, group + 0.25 * (m.g - 0.5)));
}

// Auf- und Ablauf am Strand: der Meeresspiegel hebt sich mit jedem Kamm, die
// Uferlinie wandert über den echten Hang.
fn swash(coast: vec2<f32>, xz: vec2<f32>, level: f32) -> f32 {
    if (!sw_on(SW_WATER_SURF) || abs(coast.x) > 0.6 || abs(level - frame.grid.w) > 0.02) {
        return 0.0;
    }
    let b = breaker(vec2<f32>(coast.x, 0.0), xz);
    let up = pow(1.0 - b.x, 2.0) * smoothstep(0.0, 0.12, b.x);
    return 0.020 * up * (0.4 + 0.6 * b.y) * (1.0 - smoothstep(0.1, 0.6, abs(coast.x)));
}

// --- Optik ------------------------------------------------------------------

struct Body {
    extinction: vec3<f32>,   // je Welteinheit
    scatter: vec3<f32>,      // Rückstreu-Albedo der unendlichen Säule
}

// Wasserkörper: klares Wasser plus, was es mitführt. Jeder Stoff bringt
// Schwächung und Streufarbe mit, die Mischung folgt aus den Summen (Beer-Lambert
// mit Einfachstreuung). `tint` = Fracht, Gletschermilch, Huminstoffe 0…1.
fn water_body(tint: vec3<f32>, sea: f32, lake: f32, bubbles: f32) -> Body {
    let clear = mix(mix(vec3<f32>(13.0, 5.4, 4.2), vec3<f32>(11.0, 3.6, 2.4), lake), vec3<f32>(5.2, 1.15, 0.95), sea);
    let glow = mix(mix(vec3<f32>(0.006, 0.040, 0.047), vec3<f32>(0.004, 0.034, 0.060), lake), vec3<f32>(0.003, 0.030, 0.060), sea);
    // Schwebstoff graubraun, Gesteinsmehl milchig türkis, Huminstoffe nur dunkel.
    let silt = 26.0 * tint.x * tint.x * mix(1.0, 0.5, sea);
    let flour = 30.0 * tint.y;
    let humic = tint.z * (1.0 - 0.9 * sea);
    let peat = humic * vec3<f32>(5.0, 17.0, 38.0);
    let air = 9.0 * bubbles;
    var b: Body;
    b.extinction = clear + silt * vec3<f32>(0.9, 1.0, 1.25) + flour * vec3<f32>(1.25, 0.95, 0.9) + peat + air;
    let light = clear * glow + silt * vec3<f32>(0.17, 0.145, 0.095) + flour * vec3<f32>(0.115, 0.265, 0.27)
        + humic * vec3<f32>(0.34, 0.20, 0.05) + air * vec3<f32>(0.20, 0.30, 0.30);
    b.scatter = light / b.extinction;
    return b;
}

// Sonne auf dem Wasser, EINMAL je Pixel. Den Marsch durch die Baumkronen nur, wo
// deren Schatten hinreicht: auf offener See kostete er mehr als die Wellen.
// Wolkenschatten auf dem Meer: Wasser streut seitlich, und keine Struktur des
// Bodens bricht den Rand. Hart gelesen läge er als Tintenfleck auf der Fläche. Nur
// die Kumuli: die Schauerdecke ist in ihrer Karte schon weich.
var<private> cumulus_known: f32 = -1.0;

fn sea_cumulus_sun(e: vec3<f32>) -> f32 {
    if (cumulus_known >= 0.0) {
        return cumulus_known;
    }
    var sum = cumulus_sun_transmit(e);
    let taps = select(8, 4, sw_on(SW_WATER_LEAN));
    for (var i = 0; i < taps; i++) {
        let a = f32(i) * 2.399963;
        let r = 2.6 * sqrt((f32(i) + 0.7) / f32(taps));
        sum += cumulus_sun_transmit(e + vec3<f32>(cos(a) * r, 0.0, sin(a) * r));
    }
    // Unter Quellwolken bleibt das Meer hell: das Licht streut im Wasser zur Seite.
    cumulus_known = mix(0.30, 1.0, sum / f32(taps + 1));
    return cumulus_known;
}

fn water_sun(e: vec3<f32>, uv: vec2<f32>, from_coast: f32) -> f32 {
    if (!sw_on(SW_SUN)) {
        return 0.0;
    }
    let up = vec3<f32>(0.0, 1.0, 0.0);
    if (from_coast > CROWN_TOP / max(frame.sun_dir.y, 0.15)) {
        // Auf offener See genügt der gemittelte Geländeschatten: Wasser zeigt keine Kante.
        var land = 0.0;
        if (sw_on(SW_WATER_LEAN)) {
            land = then_sun(sun_visibility_lod(e + up * 0.02, 2.0), e.xz, 1.0);
        } else {
            land = terrain_sun_visibility(e + up * 0.02);
        }
        return land * sea_cumulus_sun(e) * shower_sun(e);
    }
    return sun_visibility(ShadePoint(e, up, uv, 0u, 0u));
}

// Himmel und Abpraller auf der waagrechten Fläche, EINMAL je Pixel: Wasserkörper, Grund,
// Linsen und Schaum liegen am selben Ort, und die Neigung der Wellen ändert daran kaum etwas.
var<private> sky_known: vec4<f32> = vec4<f32>(0.0);
var<private> sun_known: vec4<f32> = vec4<f32>(0.0);

fn water_sky(e: vec3<f32>) -> vec3<f32> {
    if (sky_known.w == 0.0) {
        let up = vec3<f32>(0.0, 1.0, 0.0);
        let light = (terrain_sky_light(e, up) + terrain_bounce_light(e, up)) * crown_sky_transmit(shade_point(e, up));
        sky_known = vec4<f32>(light * sw(SW_SKY_LIGHT), 1.0);
    }
    return sky_known.rgb;
}

// Licht auf Wasserkörper und Schaum, E/π, mit der schon bekannten Sonne.
fn water_light(e: vec3<f32>, n: vec3<f32>, sun: f32) -> vec3<f32> {
    if (sun_known.w == 0.0) {
        sun_known = vec4<f32>(sun_light(e.y), 1.0);
    }
    return sun_known.rgb * max(dot(n, frame.sun_dir.xyz), 0.0) * sun + water_sky(e);
}

// Ab dieser Wassersäule (Welt) zeigt das Meer seinen Grund nur noch weich gemittelt.
const BED_BLURRED: f32 = 0.8;

// Meeresgrund bei `at` (Bildpunkt `pix`) in dem Licht, das unter Wasser ankommt. Im Bild liegt er
// da wie trocken: ein Hang zur Sonne hin, samt dem Glanz nassen Sands, leuchtete türkis durchs
// Wasser. Unten steht die Sonne steiler, ist zur Hälfte gestreut und mit der Tiefe ganz.
fn sea_bed(e: vec3<f32>, at: vec2<f32>, pix: vec2<i32>, column: f32, sun: f32) -> vec3<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let direct = 0.5 * (1.0 - smoothstep(0.3, BED_BLURRED, column));
    var tilt = 1.0;
    if (direct > 0.0) {
        let ray = -refract(-frame.sun_dir.xyz, up, ETA);
        let h = 4.0 * surface_texel();
        let slope = vec2<f32>(shown_height(at + vec2<f32>(h, 0.0), 2.0) - shown_height(at - vec2<f32>(h, 0.0), 2.0),
            shown_height(at + vec2<f32>(0.0, h), 2.0) - shown_height(at - vec2<f32>(0.0, h), 2.0)) / (2.0 * h);
        tilt = clamp(dot(normalize(vec3<f32>(-slope.x, 1.0, -slope.y)), ray) / max(ray.y, 0.2), 0.0, 2.0);
    }
    return textureLoad(gb_albedo, pix, 0).rgb * water_light(e, up, sun) * mix(1.0, tilt, direct);
}

// Ausgabe ohne Wasser: nur der Grund, `damp` nass (0…1), `washed_out` von der Strömung freigelegt.
fn damp_bed(pix: vec2<i32>, xz: vec2<f32>, footprint: f32, depth: f32, damp: f32, washed_out: f32) -> Out {
    var o: Out;
    o.color = vec4<f32>(washed(color_at(pix), xz, footprint, damp * washed_out) * mix(1.0, 0.45, damp), 1.0);
    o.surface = vec4<f32>(0.0);
    o.depth = depth;
    return o;
}

@fragment
fn fs_main(in: FullscreenOut) -> Out {
    let pix = vec2<i32>(in.pos.xy);
    let cam = frame.camera_pos.xyz;
    let ray = view_ray(in.uv);
    let raw_depth = depth_at(pix);
    let sea_y = frame.grid.w;

    // Getroffener Grund P; über leerem Himmel der Meeresboden.
    var p: vec3<f32>;
    var on_ground = false;
    var cls = CLASS_NONE;
    if (raw_depth > 0.0) {
        p = world_at(pix);
        cls = textureLoad(gb_id, pix, 0).r >> 28u;
        on_ground = cls == CLASS_TERRAIN || cls == CLASS_ROCK || cls == CLASS_BED;
    } else {
        if (ray.y > -1e-4) { discard; }
        let t = (sea_y - cam.y) / ray.y;
        if (t > frame.camera.x) { discard; }
        p = cam + ray * (t + SEA_FLOOR / -ray.y);
    }
    let glides = glide_at(p.xz);
    settled = glides.clock.x;
    own_bed = glides.bed;
    shift = glides.shift;
    adrift = shift * frame.field_rect.z;
    var dist = distance(cam, p);
    let pixel = 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w * dist;
    let steep = max(-ray.y, 0.08);
    // Land abseits des Wassers: höher als jede Welle reicht und breiter vom Ufer weg, als
    // ein Bach in der Totale gezeichnet wird. Durchs Kronendach schimmert er noch, also nur,
    // wo es weit und breit keinen gibt.
    if (sw_on(SW_WATER_LEAN) && raw_depth > 0.0 && (cls != CLASS_VEGETATION || pixel < 0.006 || shown_flow(p.xz, 6.0).w < 1e-4)
        && p.y > front_here(p.xz).top + 0.5 && shown_channel(p.xz).shore > 0.3 + 6.0 * pixel) {
        discard;
    }
    // Ein Fall steht dem Blick entgegen: sein Muster ist nicht verkürzt wie eine Ebene.
    var facing = -ray.y;
    if (shown_flow(p.xz, 3.0).z > 0.4) {
        let h = 0.06;
        let tilt = level_tilt(p.xz, h);
        facing = max(facing, dot(-ray, normalize(vec3<f32>(-tilt.x, 1.0, -tilt.y))));
    }
    let footprint = pixel / sqrt(max(facing, 0.08));
    let ground_dir = normalize(ray.xz + vec2<f32>(1e-6, 0.0));
    let fp = Footprint(vec2<f32>(-ground_dir.y, ground_dir.x) * pixel, ground_dir * pixel / max(facing, 0.01), footprint);

    // Uferlinie vom Höhenfeld statt vom Geländegitter: ein paar Schritte
    // entlang des Strahls auf die feinste Fläche.
    // Tief unter dem Spiegel liegt keine Uferlinie.
    if (on_ground && footprint < 0.06 && (!sw_on(SW_WATER_LEAN) || p.y > level_here(p.xz) - 0.3)) {
        var t = 0.0;
        for (var i = 0; i < 3; i++) {
            let q = p + ray * t;
            let e = 0.5 * surface_texel();
            let gx = ground_at(q.xz + vec2<f32>(e, 0.0)) - ground_at(q.xz - vec2<f32>(e, 0.0));
            let gz = ground_at(q.xz + vec2<f32>(0.0, e)) - ground_at(q.xz - vec2<f32>(0.0, e));
            let slope = min(ray.y - dot(vec2<f32>(gx, gz) / (2.0 * e), ray.xz), -0.1);
            t = clamp(t - (q.y - ground_at(q.xz)) / slope, -0.12, 0.12);
        }
        p += ray * t;
    }

    // Totale: schmale Läufe scheinen durch das Kronendach, sonst zerfiele das
    // Flussnetz im Wald in Teilstücke. Nah (Lauf breiter als ein paar Pixel)
    // verdecken Bäume wie immer.
    var canopy = 1.0;
    if (cls == CLASS_VEGETATION && footprint > 0.02) {
        var q = p;
        for (var i = 0; i < 3; i++) {
            q += ray * ((q.y - ground_at(q.xz)) / steep);
        }
        let under = shown_flow(q.xz, 0.0).w;
        let slim = select(0.0, 1.0 - smoothstep(2.5, 6.0, 2.0 * under / footprint), under > 1e-3);
        if (slim > 0.0 && p.y - q.y < 1.3 && shown_channel(q.xz).shore < 1.5 * footprint) {
            canopy = 0.6 * slim;
            p = q;
            dist = distance(cam, p);
        }
    }

    let front = front_here(p.xz);
    var level = front.level;
    // Nasser Kies: kurz bevor das Wasser kommt und noch eine Weile, nachdem es gegangen ist.
    var damp = (front.fills * smoothstep(-0.5, -0.1, front.age) + front.drains * (1.0 - smoothstep(1.0, 7.0, front.age)))
        * (1.0 - smoothstep(0.0, 0.03, p.y - front.top)) * select(0.0, 1.0, on_ground);
    // Ein verlassenes Bett fällt nass trocken und ist am Ende des Übergangs so trocken wie im neuen Stand.
    if (on_ground && gliding()) {
        let wet = smoothstep(0.02, 0.15, settled) * (1.0 - smoothstep(0.5, 1.0, settled));
        damp = max(damp, wet * leaving_at(p.xz) * (1.0 - smoothstep(0.0, 0.03, p.y - past_at(drifted(p.xz, shift, settled).xy).x)));
    }
    let new_bed = front.fresh * smoothstep(-0.5, -0.1, front.age);
    if (level < NO_WATER) {
        if (damp < 0.01) { discard; }
        return damp_bed(pix, p.xz, footprint, raw_depth, damp, new_bed);
    }
    // Offene See, weiter draußen als Kacheln und Gerinne reichen: der Spiegel ist eine Ebene,
    // und keines der Felder am Ufer hat dort etwas zu sagen.
    let on_sea = cam + ray * ((sea_y - cam.y) / min(ray.y, -1e-3));
    let offing = shown_field(coast_field, past_coast, sim_uv(on_sea.xz), 0.0).rg;
    let open_sea = sw_on(SW_WATER_LEAN) && ray.y < -0.01 && canopy == 1.0 && abs(level - sea_y) < 1e-3
        && p.y < sea_y - 0.4 && offing.x > 2.6;
    // Den Abstand zur Küste braucht hier nur die Uferlinie und das Gerinne.
    var coast_p = vec2<f32>(9.0, 0.0);
    var ch = Channel(level, 0.0, 4.0, 0.0, 0.0, 0.0);
    var edge = ch;
    var half_width = 0.0;
    if (!open_sea) {
        half_width = shown_flow(p.xz, 0.0).w;
        if (!sw_on(SW_WATER_LEAN) || abs(level - p.y) < 0.3 || half_width > 1e-3) {
            coast_p = coast_at(p.xz, front.flood);
        }
        let at_p = stream_at(p.xz);
        level += mix(swash(coast_p, p.xz, level), at_p.lift, at_p.on * (1.0 - mix(front.flood.x, front.flood.y, settled))) * front.fine;
        ch = shown_channel(p.xz);
    }

    // Deckung: nah der Schnitt mit dem Bett, fern (Lauf unter wenigen Pixeln)
    // analytisch aus Halbbreite und Uferabstand, mit Mindestbreite.
    var depth_p = level - p.y;
    // Steiles Ufer: die Wand ist schmaler als ein Texel und stünde als Treppe im
    // Wasser. Dort zählt der (glatte) Uferabstand an der Stelle, wo der Strahl
    // die Spiegelebene trifft; davor liegendes Gelände verdeckt weiter.
    let plane = cam + ray * ((level - cam.y) / min(ray.y, -1e-3));
    if (!open_sea) { edge = shown_channel(plane.xz); }
    // Ebenso Bäche von zwei, drei Texeln Breite: ihr Bett kennt das Raster nur als
    // Perlenschnur, der Uferabstand ist dagegen linear und bleibt eine Linie.
    let narrow = select(0.0, 1.0 - smoothstep(0.06, 0.11, half_width), half_width > 1e-3);
    // Wo der Fluss erst hinkommt, liegt der gemischte Uferabstand zwischen Land und Fluss: Er schnitte einen
    // Streifen aus dem Wasser. Bis das Bett offen ist, zählt dort allein die Tiefe.
    var opens = 0.0;
    if (own_bed > 0.0 && !open_sea) {
        let shore = channel_at(drifted(plane.xz, shift, settled).zw).shore;
        // Anfangs steht das Wasser noch wie im vorigen Stand, dort gilt dessen Uferlinie.
        let comes = smoothstep(0.0, 0.3, own_bed) * smoothstep(0.0, 0.05, edge.shore - shore) * (1.0 - narrow)
            * smoothstep(0.0, 0.1, settled);
        edge.shore = mix(edge.shore, shore, comes);
        opens = comes * (1.0 - smoothstep(0.8, 1.0, settled));
    }
    let wall = max(smoothstep(0.0, 0.3, edge.side) * select(0.0, 1.0, half_width > 0.04), narrow)
        * (1.0 - smoothstep(1.5, 3.0, abs(edge.shore) / surface_texel()))
        * select(0.0, 1.0, distance(cam, plane) < dist + 2.5 * surface_texel())
        // Im Meer endet das Gerinne ohne Ufer.
        * smoothstep(0.05, -0.15, coast_p.x)
        // Steht das Wasser dort gerade nicht, zählt allein das Bett.
        * front.fine * (1.0 - opens);
    // Ein fallender Spiegel sinkt gleichlaufend mit dem Bett: ohne breiteren Saum zeichneten
    // Millimeter zwischen beiden das Raster ihrer Texel nach.
    var cover = smoothstep(0.0, 0.002 + 0.2 * footprint + 0.03 * (1.0 - front.fine), depth_p);
    cover = mix(cover, clamp(0.5 - edge.shore / footprint, 0.0, 1.0), wall);
    depth_p = max(depth_p, 0.0);
    let is_channel = half_width > 1e-3 && ch.shore < 1.0;
    if (is_channel) {
        let near = smoothstep(2.5, 6.0, 2.0 * half_width / footprint);
        let min_half = 0.5 * sw(SW_WATER_MIN_PX) * footprint;
        let r = ch.shore + half_width;
        let far_cover = clamp((max(half_width, min_half) - r) / footprint + 0.5, 0.0, 1.0)
            // Verbreitert, aber nur wenig blasser: der Lauf soll lesbar bleiben.
            * pow(min(half_width / min_half, 1.0), 0.35) * front.fine;
        // Neben dem schmalen Lauf zählt das Bett im Raster nicht, außer es steht dort das Meer oder ein
        // See: sonst läge um seine Mündung der Grund als helle Schlaufe frei.
        let open_water = max(smoothstep(-0.15, 0.05, coast_p.x), smoothstep(0.05, 0.10, depth_p));
        cover = mix(max(far_cover, cover * max(step(0.05, ch.shore), open_water)), cover, near);
    }
    cover *= canopy;
    if (cover < 0.004) {
        if (damp < 0.01) { discard; }
        return damp_bed(pix, p.xz, footprint, raw_depth, damp, new_bed);
    }

    // Eintritt in den Spiegel, zwei Newton-Schritte (Spiegelgefälle).
    var t_in = select(dist - max(depth_p, 0.0) / steep, distance(cam, on_sea), open_sea);
    for (var i = 0; i < 2 && !open_sea; i++) {
        let q = cam + ray * t_in;
        t_in = clamp(t_in + (q.y - max(water_surface_level(q.xz), p.y)) / steep, max(dist - 40.0, 0.0), dist);
    }
    // Am Fall und beim Blick von unten verfehlt Newton die Fläche: dort rückwärts
    // vom Bett aus dem Wasser heraus, dann einschachteln.
    let reached = cam + ray * t_in;
    if (!open_sea && (ray.y > 0.0 || abs(reached.y - max(water_surface_level(reached.xz), p.y)) > 0.012 + 0.5 * footprint)) {
        var under = dist;
        var over = dist;
        var back = 0.02;
        var found = false;
        for (var i = 0; i < 9 && !found; i++) {
            over = max(dist - back, 0.0);
            let q = cam + ray * over;
            found = q.y > water_surface_level(q.xz);
            under = select(over, under, found);
            back *= 1.7;
        }
        for (var i = 0; i < 5 && found; i++) {
            let mid = 0.5 * (under + over);
            let q = cam + ray * mid;
            let above = q.y > water_surface_level(q.xz);
            over = select(over, mid, above);
            under = select(mid, under, above);
        }
        t_in = select(select(t_in, dist, ray.y > 0.0), over, found);
    }
    let e = cam + ray * t_in;

    // Was für ein Wasser ist das?
    let inside = inside_world(e.xz);
    let arrival = front_here(e.xz);
    var bank = Channel();
    var coast = offing;
    var fe = vec4<f32>(0.0);
    var se = Stream(vec2<f32>(0.0), 0.0, 0.0);
    var carried = vec4<f32>(0.0);
    var near_sea = 1.0;
    var river = 0.0;
    // Altarm: Wasser ohne Strömung in einem Bett mit negativem Riffel.
    var still = 0.0;
    // Ein verlassenes Bett strömt aus, bis sein Zufluss versiegt. Erst dann ist es Altarm.
    let left = leaving_at(e.xz);
    let cut = cut_from_flow(own_bed, settled);
    if (!open_sea) {
        coast = coast_at(e.xz, arrival.flood);
        fe = shown_flow(e.xz, 0.0);
        se = stream_at(e.xz);
        se.on *= 1.0 - mix(arrival.flood.x, arrival.flood.y, settled);
        carried = atlas_sample(sim_index, sim_tracers, sim_here(e.xz));
        near_sea = smoothstep(0.12, 0.03, abs(arrival.level - sea_y));
        bank = shown_channel(e.xz);
        river = select(0.0, 1.0 - smoothstep(-0.02, 0.3, bank.shore), fe.w > 1e-3) * inside
            * (1.0 - near_sea * smoothstep(-0.25, 0.12, coast.x));
        still = select(0.0, smoothstep(0.0, -0.04, bank.riffle), fe.w > 1e-3) * (1.0 - near_sea) * (1.0 - left * (1.0 - cut));
        river *= 1.0 - still;
    }
    // Im neuen Bett weiß noch kein Feld von der Strömung, sie folgt der Front.
    var surge = 0.0;
    if (arrival.fills > 0.0 && arrival.age < 4.0) {
        let run = front_flow(e.xz);
        let fast = length(run);
        // Die Nase schäumt, dahinter beruhigt es sich.
        surge = arrival.fills * fast * smoothstep(0.0, 0.25, arrival.age) * exp(-max(arrival.age - 0.3, 0.0) / 0.9);
    }
    if (arrival.fresh > 0.0) {
        let run = front_flow(e.xz);
        let share = arrival.fresh * length(run);
        se = Stream(mix(se.v, 0.55 * run, share), se.lift * (1.0 - share), se.on * (1.0 - share));
        fe = mix(fe, vec4<f32>(se.v, 0.35, 0.2), share);
        river = max(river, share * inside * (1.0 - near_sea));
        still *= 1.0 - share;
    }
    // Was im leerlaufenden Bett steht, hat keinen Zufluss mehr: es wird langsam und schäumt nicht.
    // Ein verlassener Arm steht erst still und dunkel da, dann sinkt er.
    // Im Meer nicht: Bis dorthin reicht das Feld eines Laufs über seine Mündung hinaus.
    let quiet = left * cut * (1.0 - near_sea);
    let fed = mix(0.1, 1.0, arrival.fine) * (1.0 - quiet);
    se.v *= mix(0.3, 1.0, arrival.fine) * (1.0 - 0.95 * quiet);
    se.on *= 1.0 - quiet;
    still = max(still, quiet);
    river *= 1.0 - quiet;
    let at_sea = near_sea * (1.0 - river) * (1.0 - still);
    let lake = 1.0 - at_sea - river;
    let speed = length(se.v);
    let dir = se.v / max(speed, 1e-4);

    // Oberfläche.
    var w = Waves(vec2<f32>(0.0), 0.0, 0.0);
    var foam = 0.0;
    var lace = 1.0; // Blasenmuster: auch dichter Schaum ist keine glatte Fläche
    var aeration = 0.0;
    var caps = 0.0;
    var at_fall = vec2<f32>(0.0);   // Gefälle des Spiegels W
    // Im Sturz, auch auf dessen flachen Absätzen: dort läge sonst grünes Wasser mitten im Fall.
    var plunge = 0.0;
    if (river > 0.0) { plunge = river * smoothstep(0.5, 0.8, shown_flow(e.xz, 3.0).z); }
    var blow = wind_at(e.xz, 0.05, frame.time.x);
    // Das Windfeld endet mit der Sim-Fläche; draußen und ein Stück vor der Küste weht es
    // wieder frei, sonst stünde sein Rand als Kante auf dem Meer.
    blow.mean = mix(blow.mean, 1.0, at_sea * max(smoothstep(1.0, 9.0, coast.x), 1.0 - inside));
    // Altarm: wie viel Wellen er haben kann, sagt die freie Strecke gegen den Wind.
    var calm = 0.0;
    if (still > 0.0 && sw_on(SW_WATER_STILL)) {
        calm = still * (1.0 - smoothstep(0.7, 3.0, open_reach(e.xz, blow.dir)));
    }
    if (at_sea > 0.0 && sw_on(SW_WATER_WAVES)) {
        // Im Flachen wird die Dünung kürzer und leiser, die Brandung übernimmt.
        let calm = mix(0.35, 1.0, smoothstep(0.0, 3.0, mix(4.0, coast.x, inside)));
        // Böen: Felder rauen und glatten Wassers, viel größer als die Wellen.
        let field = (e.xz - WIND_DIR * 0.55 * frame.time.x) / 137.0;
        let rough = textureSampleLevel(noise_tile, samp_repeat, field, tile_lod(footprint, 137.0)).r;
        let wind = mix(0.45, 1.25, smoothstep(0.35, 0.65, rough)) * mix(0.45, 1.0, min(blow.mean, 1.0)) + 0.20 * blow.gust;
        wave_layer(e.xz, 0u, at_sea * calm * mix(0.8, 1.25, wind - 0.45), fp, &w);
        wave_layer(e.xz, 1u, at_sea * calm * wind, fp, &w);
        // Schaumkronen: wo Böen über hohe Kämme gehen, in Fetzen mit dem Wind.
        let open_sea = at_sea * smoothstep(1.4, 3.5, mix(6.0, coast.x, inside));
        if (open_sea > 0.0) {
            let q = e.xz - frame.time.x * 0.08 * WIND_DIR;
            let shreds = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(dot(q, WIND_DIR), dot(q, vec2<f32>(-WIND_DIR.y, WIND_DIR.x)) * 0.45) / 0.9, tile_lod(footprint, 0.9) + 0.5).g;
            let crest = smoothstep(0.036, 0.054, w.height + 0.030 * (shreds - 0.5));
            let brew = open_sea * crest * smoothstep(0.95, 1.3, wind) * smoothstep(0.42, 0.62, shreds);
            if (brew > 0.0) {
                // Weiß mit Löchern wie die Brandung, in Flocken quer zum Wind. Fern werden sie
                // weniger, nicht durchscheinend: halb deckend stünde ein grauer Fleck da.
                let net = foam_net(e.xz, 0.08 * WIND_DIR, tile_lod(footprint, 2.7));
                let fleck = textureSampleLevel(noise_tile, samp_repeat, vec2<f32>(dot(q, WIND_DIR),
                    0.4 * dot(q, vec2<f32>(-WIND_DIR.y, WIND_DIR.x))) / 0.37, tile_lod(footprint, 0.37)).g;
                caps = smoothstep(0.14, 0.55, brew * smoothstep(0.44, 0.60, fleck) * mix(0.22, 1.4, net)
                    - 0.10 * (1.0 - net) - smoothstep(0.008, 0.026, footprint));
            }
        }
        wave_layer(e.xz, 2u, at_sea * calm * wind, fp, &w);
        // Dünung aus dem Westen, lang und flach, in Gruppen.
        let bend = 2.4 * textureSampleLevel(noise_tile, samp_repeat, e.xz / 61.0, 0.0).r;
        for (var i = 0; i < 2; i++) {
            let k = 6.2831853 / select(3.7, 6.1, i == 0);
            let d = select(vec2<f32>(0.88, 0.47), vec2<f32>(0.97, 0.24), i == 0);
            let fade = exp(-pow(k * footprint, 2.0));
            w.slope += at_sea * calm * fade * 0.028 * d * cos(k * dot(d, e.xz) - sqrt(k) * frame.time.x + 6.0 * bend);
            w.variance += at_sea * 0.0004 * (1.0 - fade * fade);
        }
    }
    if (lake > 0.0 && sw_on(SW_WATER_WAVES)) {
        // Auf Seen und Altarmen ist der Wind die einzige Bewegung.
        let blown = (0.25 + 0.75 * min(blow.mean, 1.0) + 0.8 * blow.gust) * (1.0 - calm);
        wave_layer(e.xz, 1u, lake * 0.12 * blown, fp, &w);
        wave_layer(e.xz, 2u, lake * 0.28 * blown, fp, &w);
    }
    if (river > 0.0) {
        let che = bank;
        // Gefälle des Spiegels selbst: Rutschen und Stufen kippen die Fläche.
        let h = 0.03;
        var tilt = level_tilt(e.xz, h);
        // Wo zwei Spiegel eine Handbreit versetzt aneinanderstoßen (See und Fluss), stürzt nichts: Ein
        // Sturz ist auch über ein längeres Stück der Strömung noch steil.
        if (length(tilt) > 0.15) {
            let reach = 0.14 * dir;
            let over = abs(level_here(e.xz + reach) - level_here(e.xz - reach)) / 0.28;
            tilt *= min(1.0, 1.4 * over / length(tilt));
        }
        // Das neue Bett hat noch keine Uferlinie.
        let bed = max(step(che.shore, -h), smoothstep(0.5, 1.0, arrival.fresh));
        let fall = length(tilt) * bed;
        at_fall = tilt * bed;
        // Kleine Spiegelunterschiede (Zusammenflüsse) bleiben unsichtbar.
        w.slope += river * clamp(tilt, vec2<f32>(-3.0), vec2<f32>(3.0)) * smoothstep(0.15, 0.6, fall);

        let lod = tile_lod(footprint, 2.7);
        let lane = flow_lanes(e.xz, lod);
        if (sw_on(SW_WATER_FLOW)) {
            // Transport mit geglätteter Strömung: an Zusammenflüssen und Ufern
            // staucht das volle Gefälle der Geschwindigkeit das Muster zu Riefen.
            let v = mix(shown_flow(e.xz, 2.5).xy, se.v, se.on);
            // Ruhige Strecken sind glatt: dort zeichnet der Wind, nicht der Fluss.
            let ruffle = mix(0.35, 1.5, lane) * mix(0.12, 1.0, smoothstep(0.18, 0.65, speed));
            flow_waves(e.xz, v, 2u, river * ruffle, fp, &w);
            flow_waves(e.xz * 0.45, v * 0.45, 2u, river * ruffle * 0.7, fp, &w);
            // Luftblasen: hinter Schwellen und in schnellen Bahnen streut das
            // Wasser heller.
            aeration = river * clamp(0.55 * smoothstep(0.05, 0.6, shown_flow(e.xz, 3.0).z)
                + 0.45 * smoothstep(0.55, 1.0, lane) * smoothstep(0.12, 0.4, speed), 0.0, 1.0);
        }
        if (sw_on(SW_WATER_RAPIDS)) {
            let white = clamp(fe.z, 0.0, 1.0);
            if (white > 0.02) {
                let lambda = clamp(0.22 * fe.w + 0.035, 0.04, 0.10);
                let visible = 1.0 - smoothstep(0.25, 0.6, footprint / lambda);
                w.slope += river * standing_waves(e.xz, dir, lambda).xy * white * 0.10 * visible;
            }
            let net = foam_net(e.xz, se.v, lod);
            var tails = 0.0;
            if (se.on < 1.0) {
                // Dazu der Schaum, der in steilen Strecken liegen bleibt: die Simulation trägt ihn mit.
                tails = (1.3 * foam_tails(e.xz, lod) + 0.55 * smoothstep(0.12, 0.6, fe.z)) * (1.0 - se.on);
            }
            tails += 1.1 * carried.x * se.on;
            // Auf schnellen Strecken zieht der Schaum in Bahnen, dazwischen bleibt
            // grünes Wasser; geschlossen weiß ist erst der Sturz.
            tails *= mix(mix(0.22, 1.15, smoothstep(0.36, 0.64, lane)), 1.0, smoothstep(0.4, 0.9, fall));
            // Auch wo viel Schaum treibt, reißt er auf: Aus der geschlossenen Fläche läse niemand, wohin es fließt.
            // Geschlossen weiß ist nur der Sturz.
            tails = mix(tails / (1.0 + 1.6 * max(tails - 0.30, 0.0)), tails, smoothstep(0.4, 0.9, fall));
            // Dichter Schaum ist geschlossen, dünner reißt in Fäden auf.
            foam = river * smoothstep(0.08, 0.72, tails * mix(0.32, 1.45, net) - 0.10 * (1.0 - net));
            lace = mix(1.0, mix(0.62, 1.05, net), river);
            aeration = max(aeration, river * smoothstep(0.03, 0.7, carried.x) * se.on);
            // Im freien Fall ist alles weiß, nur in Strähnen dichter.
            let drop = max(smoothstep(0.30, 0.75, fall), plunge);
            // Schnelle Strecken tragen den Schaum der Simulation, erst der Sturz ist weiß.
            let solid = max(drop, smoothstep(0.75, 1.0, fe.z) * smoothstep(0.15, 0.4, fall));
            if (solid > 0.02) {
                // Dichte Strähnen vor dünnem, durchscheinendem Schleier.
                let strands = fall_strands(e.xz, se.v, lod);
                foam = mix(foam, 0.48 + 0.52 * smoothstep(0.15, 0.75, strands), river * solid);
                lace = mix(lace, 1.05, solid);
                // Fallendes Wasser hat keine Spiegelfläche, nur Strähnen.
                w.slope *= 1.0 - 0.85 * river * solid;
                w.variance += 0.15 * solid;
                aeration = max(aeration, river * solid);
            }
        }
    }
    // Im Weißwasser und im Fall sieht man den Wind nicht; auf dem Meer überlagert er
    // die Windsee nur.
    var paw = 0.0;
    if (sw_on(SW_WATER_WIND) && inside > 0.0) {
        let b = breeze(blow, e.xz, footprint);
        let seen = inside * (1.0 - smoothstep(0.3, 0.8, foam)) * (1.0 - plunge) * mix(1.0, 0.6, at_sea);
        // Im geschützten Altarm bleibt davon fast nichts.
        let felt = seen * (1.0 - 0.97 * calm);
        w.slope += b.slope * felt;
        w.variance += b.variance * felt;
        paw = b.paw * min(felt, 1.0);
    }
    // Becken unter dem Fall: am Aufprall brodelt es, Ringe laufen aus und tragen Schaum,
    // den die Strömung stromab zerreißt (Simulation).
    var here = Channel(level, 0.0, 4.0, 0.0, 0.0, 0.0);
    if (river > 0.0) { here = bank; }
    if (here.boil > 0.02) {
        let d = 0.03;
        let grad = vec2<f32>(shown_channel(e.xz + vec2<f32>(d, 0.0)).boil - shown_channel(e.xz - vec2<f32>(d, 0.0)).boil,
            shown_channel(e.xz + vec2<f32>(0.0, d)).boil - shown_channel(e.xz - vec2<f32>(0.0, d)).boil);
        // Aus der Glocke zurück zum Abstand vom Aufprall.
        let r = sqrt(-log(clamp(here.boil, 0.02, 0.999)));
        let l = tile_lod(footprint, 1.3);
        let rough = textureSampleLevel(noise_tile, samp_repeat, e.xz / 1.3 + 0.11 * sin(frame.time.x * vec2<f32>(1.3, 1.7)), l).g;
        let phase = 8.5 * r - 5.0 * frame.time.x + 7.0 * (rough - 0.5);
        let ring = smoothstep(0.45, 0.95, 0.5 + 0.5 * sin(phase)) * smoothstep(0.02, 0.12, here.boil) * smoothstep(0.25, 0.7, r);
        let churn = smoothstep(0.55, 0.85, here.boil + 0.5 * (rough - 0.5));
        let lacework = foam_net(e.xz, se.v, l);
        w.slope += -grad / max(length(grad), 1e-3) * 0.30 * cos(phase) * smoothstep(0.02, 0.25, here.boil)
            + churn * 1.1 * (vec2<f32>(rough, textureSampleLevel(noise_tile, samp_repeat, e.xz / 0.7 + 0.13 * sin(frame.time.x * vec2<f32>(2.1, 1.9)), l).b) - 0.5);
        w.variance += 0.06 * churn;
        foam = max(foam, max(churn * mix(0.55, 1.0, lacework), ring * smoothstep(0.35, 0.75, lacework) * 0.85));
        aeration = max(aeration, smoothstep(0.05, 0.6, here.boil));
    }
    // Was das Spiegelbild kurz auflöst: ein Fischring, eine verirrte Katzenpfote.
    if (calm > 0.0) {
        w.slope += calm * fish_ring(e.xz);
        let t = frame.time.x;
        let stray = textureSampleLevel(noise_tile, samp_repeat, (e.xz - 0.30 * t * blow.dir) / 2.3, tile_lod(footprint, 2.3)).r;
        w.variance += calm * 0.006 * blow.gust * smoothstep(0.62, 0.80, stray);
    }
    if (se.on > 0.0) {
        // Steile Fronten brechen, statt den Strand zu spiegeln: gedämpft, der Rest
        // geht als Rauheit in Glanz und Spiegelung.
        let raw = lift_slope(e.xz) * se.on * (1.0 - 0.85 * river * smoothstep(0.5, 1.2, length(at_fall)));
        let soft = raw / (1.0 + mix(0.6, 2.6, at_sea) * length(raw));
        w.slope += soft * mix(1.6, 1.5, at_sea);
        w.variance += 0.12 * dot(raw, raw);
    }
    var surf = 0.0;
    if (at_sea > 0.0 && se.on > 0.0) {
        let net = foam_net(e.xz, se.v, tile_lod(footprint, 2.7));
        surf = at_sea * se.on * smoothstep(0.14, 0.95, carried.x * mix(0.22, 1.4, net) - 0.10 * (1.0 - net));
        // Ein Schimmer: wenige Blasen machen tiefes Wasser schon mehrfach heller, und mit den
        // Kacheln der Simulation endete er als Kante.
        aeration = max(aeration, at_sea * se.on * 0.08 * smoothstep(0.1, 0.9, carried.x));
    }
    if (at_sea > 0.0 && se.on < 1.0 && inside > 0.0 && coast.x < 1.0 && sw_on(SW_WATER_SURF)) {
        let b = breaker(coast, e.xz);
        let bed = sea_y - shown_height(e.xz, 2.0);
        // Laufrichtung zum Strand: Gefälle der Laufzeit. Wo sie flach liegt (Mitte einer
        // Bucht), gibt es keine Front, sonst stünde dort der ganze Fleck auf einmal weiß.
        let d = 0.12;
        let g = vec2<f32>(coast_at(e.xz + vec2<f32>(d, 0.0), arrival.flood).y - coast.y, coast_at(e.xz + vec2<f32>(0.0, d), arrival.flood).y - coast.y) / d;
        let front = smoothstep(0.35, 1.0, length(g));
        // Der Kamm bricht, wo das Wasser flacher als etwa seine Höhe wird, und zieht dahinter
        // einen Schaumteppich nach. Auf breiten Bänken ist er nach einer halben Einheit verebbt.
        let gate = front * smoothstep(0.42, 0.12, bed) * smoothstep(1.0, 0.25, coast.x) * mix(0.45, 1.0, b.y) * max(1.0 - fe.w * 2.0, 0.0);
        let crest = smoothstep(0.0, 0.03, b.x) * exp(-b.x * 11.0);
        let wash = smoothstep(0.045, 0.0, depth_p);
        // Dieselbe Zeichnung wie beim Schaum der Simulation, hier aus einer gedachten Dichte.
        let density = gate * (1.7 * crest + 0.95 * exp(-b.x * 2.4)) + 0.5 * wash * front;
        let net = foam_net(e.xz, -0.3 * g / max(length(g), 1e-3), tile_lod(footprint, 2.7));
        surf = max(surf, (1.0 - se.on) * at_sea * smoothstep(0.14, 0.95, density * mix(0.22, 1.4, net) - 0.10 * (1.0 - net)));
        // Steile Front, flacher Rücken: Neigung entlang der Laufzeit.
        let shape = (crest * 1.6 - 0.25) * smoothstep(1.2, 0.1, bed) * (0.3 + 0.7 * b.y);
        w.slope += at_sea * (1.0 - se.on) * 0.05 * shape * g;
    }
    if (surf > 0.01 && inside > 0.0) {
        surf *= surf_share(e.xz);
    }
    foam = max(foam * fed, max(surf, caps));
    aeration *= fed;
    if (surge > 0.01) {
        let net = foam_net(e.xz, se.v, tile_lod(footprint, 2.7));
        foam = max(foam, smoothstep(0.14, 0.95, 1.5 * surge * mix(0.22, 1.4, net) - 0.10 * (1.0 - net)));
        aeration = max(aeration, 0.5 * surge);
        w.variance += 0.05 * surge;
    }
    // Totale: ein Bach unter wenigen Pixeln zeigt keine Fahnen mehr, wohl aber
    // deren Mittel. Sonst bliebe nur ein dunkler Faden.
    if (is_channel) {
        let far = 1.0 - smoothstep(2.5, 6.0, 2.0 * half_width / footprint);
        foam = max(foam, fed * far * river * (0.10 + 0.35 * smoothstep(0.1, 0.5, fe.z)) * smoothstep(0.08, 0.3, speed));
    }

    let n = normalize(vec3<f32>(-w.slope.x, 1.0, -w.slope.y));
    let v = -ray;
    var sun = water_sun(e, in.uv, mix(9.0, coast.x, inside));
    // Fallendes Wasser ist ein Vorhang, keine Fläche: es streut das Licht in sich.
    // Hart beschattet stünden Stufen des Spiegels als grelle Flecken in der Klamm.
    let falling = river * max(smoothstep(0.4, 1.0, length(at_fall)), plunge);
    if (at_sea > 0.0 && inside > 0.0 && coast.x <= CROWN_TOP / max(frame.sun_dir.y, 0.15)) {
        // Vor der Küste (Kronenschatten) steckt der harte Schatten schon in `sun`.
        sun *= mix(1.0, min(sea_cumulus_sun(e) / max(cumulus_sun_transmit(e), 0.05), 6.0), at_sea);
    }
    if (falling > 0.0 && sw_on(SW_SUN)) {
        let soft = then_sun(0.5 * (sun_visibility_lod(e, 3.5) + sun_visibility_lod(e, 5.0)), e.xz, 1.0) * cloud_sun_transmit(e);
        sun = mix(sun, soft, falling);
    }
    var body_sun = sun;

    // Brechung: Sehstrahl unter Wasser verfolgen, im Bild nachsehen, prüfen.
    var bed_color = vec3<f32>(0.0);
    var path = 0.0;
    var column = 0.0;
    // Im tieferen Meer verschwimmt der Grund: dort zählt seine weich gemittelte Tiefe `even`
    // unter dem Eintritt in den Spiegel. Der getroffene Punkt springt an jeder Unterwasserwand,
    // die Fläche nicht, also steht auch keine Kante in der Farbe.
    var even = 0.0;
    var even_path = 0.0;
    if (at_sea > 0.0 && raw_depth > 0.0 && inside > 0.0) {
        let down = refract(ray, vec3<f32>(0.0, 1.0, 0.0), ETA);
        // Zwei Mittel: das breite höbe vor einer steilen Küste den Grund bis an den Spiegel.
        let ground = min(shown_height(e.xz, 5.0), shown_height(e.xz, 3.0));
        even = max(sea_y - ground, 0.05);
        even_path = even / max(-down.y, 0.2);
    }
    if (raw_depth > 0.0 && inside > 0.0) {
        bed_color = color_at(pix);
        var bed_at = p.xz;
        var bed_pix = pix;
        path = max(dist - t_in, 0.0);
        column = max(depth_p, 0.0);
        // Wo `even` allein gilt, kommt vom Grund kaum noch Licht: kein Nachsehen im Bild.
        let murky = sw_on(SW_WATER_LEAN) && at_sea == 1.0 && column > BED_BLURRED;
        if (sw_on(SW_WATER_REFRACTION) && on_ground && !murky) {
            // Hohe Wellen wirken im Bild flacher als gerechnet: sonst bündeln sie
            // den Grund zu dunklen und hellen Linsen.
            let bend = w.slope / (1.0 + 2.5 * length(w.slope));
            let tr = refract(ray, normalize(vec3<f32>(-bend.x, 1.0, -bend.y)), ETA);
            var q = e;
            for (var i = 0; i < 3; i++) {
                let d = max(e.y - ground_at(q.xz), 0.0);
                q = e + tr * (d / max(-tr.y, 0.2));
            }
            // Am Bildrand läuft der Versatz aus, statt ins Leere zu greifen.
            var uv = project(q).xy;
            let margin = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
            let shift = uv - in.uv;
            uv = in.uv + shift * min(1.0, 0.5 * margin / max(max(abs(shift.x), abs(shift.y)), 1e-5));
            let d = depth_at(vec2<i32>(uv * frame.viewport.xy));
            let hit = world_from_depth(uv, d);
            // Nur was dort unter dem Spiegel liegt, nicht Ufer oder Baum davor, und nur der
            // Grund, den der Strahl trifft: an einer Abbruchkante läse die Welle sonst das
            // helle Flach daneben und zöge türkise Fäden durchs tiefe Wasser.
            if (d > 0.0 && hit.y < e.y + 0.001 && distance(cam, hit) > t_in && abs(hit.y - q.y) < 0.12 + 0.3 * column) {
                bed_color = textureSampleLevel(image_color, samp_linear, uv, 0.0).rgb;
                path = distance(e, hit);
                column = max(e.y - hit.y, 0.0);
                bed_at = hit.xz;
                bed_pix = vec2<i32>(uv * frame.viewport.xy);
            }
        }
        if (at_sea > 0.0 && column > 0.02) {
            bed_color = mix(bed_color, sea_bed(e, bed_at, bed_pix, column, sun), at_sea * smoothstep(0.02, 0.15, column));
        }
        if (new_bed > 0.0) { bed_color = washed(bed_color, p.xz, footprint, new_bed); }
        if (sw_on(SW_WATER_CAUSTICS) && column > 0.0 && column < 1.0) {
            // Lichtnetz auf dem Grund: zwei gegenläufige Zellmuster, nur im
            // klaren Flachen und in der Nähe.
            let g = p.xz / 0.8;
            let l = tile_lod(footprint, 0.8);
            let c1 = textureSampleLevel(noise_tile, samp_repeat, g + frame.time.x * vec2<f32>(0.031, 0.022) + 0.25 * w.slope, l).b;
            let c2 = textureSampleLevel(noise_tile, samp_repeat, g * 1.31 - frame.time.x * vec2<f32>(0.024, 0.035), l).b;
            let net = smoothstep(0.38, 0.72, min(c1, c2) + 0.12);
            let gain = smoothstep(0.004, 0.05, column) * exp(-column * 5.0) * (1.0 - smoothstep(0.5, 2.2, l)) * sun;
            bed_color *= 1.0 + gain * (1.3 * net - 0.3);
        }
        if (is_channel && ch.shore < 0.0) {
            // Fern trägt die Solltiefe, das Gitter kennt den Bach nicht mehr.
            column = max(column, ch.depth * (1.0 - smoothstep(2.5, 6.0, 2.0 * half_width / footprint)));
            path = max(path, column);
        }
    }

    if (even > 0.0 && column > 0.0) {
        let blur = at_sea * smoothstep(0.15, BED_BLURRED, column);
        path = mix(path, even_path, blur);
        column = mix(column, even, blur);
    }
    if (at_sea > 0.0) {
        // Wasser streut seitlich: Schatten der Berge haben auf dem Schelf keine
        // Kante. Der Grund im Bild ist hart beleuchtet, das Verhältnis der weichen
        // zur harten Beleuchtung gleicht das aus.
        let soft = then_sun(0.5 * (sun_visibility_lod(e, 5.0) + sun_visibility_lod(e, 6.5)), e.xz, 1.0) * sea_cumulus_sun(e) * shower_sun(e);
        let flat_up = vec3<f32>(0.0, 1.0, 0.0);
        let ratio = water_light(e, flat_up, soft) / max(water_light(e, flat_up, sun), vec3<f32>(1e-4));
        let deep_enough = at_sea * smoothstep(0.02, 0.35, column) * select(0.0, 1.0, sw_on(SW_SUN));
        bed_color *= mix(vec3<f32>(1.0), clamp(ratio, vec3<f32>(0.35), vec3<f32>(3.5)), deep_enough);
        body_sun = mix(sun, soft, deep_enough);
    }
    let plume = shown_field(plume_field, past_plume, sim_uv(e.xz), 0.0).r * inside * at_sea * (1.0 - se.on);
    var tint = vec3<f32>(0.0);
    if (sw_on(SW_WATER_QUALITY)) {
        let fixed = shown_field(quality_field, past_quality, sim_uv(e.xz), 0.0).rgb * (1.0 - at_sea);
        tint = mix(fixed, carried.yzw, se.on) + vec3<f32>(0.6, 0.1, 0.0) * plume;
    }
    // Nur ein Hauch Braun vom Laub, auch im See: Eine moorige Ecke stünde sonst als rostroter Fleck da.
    tint.z *= mix(1.0, 0.40, max(still, lake));
    var body = water_body(tint, at_sea, lake, aeration);
    // Altwasser: klar und dunkel, im Flachen scheint der Grund durch. Schwarz ist es nicht,
    // seine Farbe macht der Spiegel.
    body.extinction *= mix(1.0, 1.5, still);
    body.scatter *= mix(1.0, 0.65, still);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let light = water_light(e, up, body_sun);
    // `own` leuchtet ab der Oberfläche und bekommt gleich die Luft davor; der Grund
    // aus `scene_color` trägt seine schon (Anteil `ground`).
    var own = vec3<f32>(0.0);
    var ground = vec3<f32>(1.0);
    if (sw_on(SW_WATER_ABSORB)) {
        let deep = body.scatter * light;
        // Das Bett im Bild ist beleuchtet, als läge es trocken: der Weg des
        // Sonnenlichts hinab dämpft zusätzlich.
        let through = exp(-body.extinction * (path + 0.8 * column)) * inside;
        ground = through * step(1e-6, raw_depth);
        own = deep * (1.0 - ground);
    }

    // Spiegelung und Glanz.
    mirror_world(in.pos.xy);
    // Neigungsvarianz der Wellen unter einem Pixel, dazu feinste Kräuselung; auf dem
    // Meer ziehen Böen und Lee als rauere und glattere Streifen darüber.
    var slope2 = 0.0015 + min(w.variance, 0.2);
    slope2 *= mix(1.0, sea_slope2(e.xz) / SEA_SLOPE2_MEAN, at_sea);
    slope2 = mix(slope2, 0.00002 + min(w.variance, 0.2), calm);
    let wavy = water_mirror(n, v, slope2);
    // Gestaltet: senkrecht gesehen spiegelte Wasser nur 2 %. Der Altarm soll auch von oben
    // sein Ufer zeigen, als Gegenpol zum Fluss.
    let f = mix(wavy.fresnel, 0.20 + 0.80 * wavy.fresnel, calm);
    let r = wavy.dir;
    if (sw_on(SW_WATER_REFLECT)) {
        var mirror = sky_radiance(r);
        if (sw_on(SW_WATER_TERRAIN_REFLECTION)) {
            // Schmale Bäche träfen nur ihre eigene Böschung: sie spiegeln das Mittel des
            // sichtbaren Himmels, sonst leuchteten sie im Schatten einer Wand.
            let wide = mix(1.0, smoothstep(0.05, 0.16, fe.w), river);
            mirror = vec3<f32>(0.0);
            if (wide > 0.0) {
                // In der Brandung spiegelt das Wasser kein Bild, nur einen Ton: sonst stünde
                // der Strand als sandfarbener Fleck in jeder Wellenfront.
                // Steil von oben spiegelt das Meer kaum ein Siebtel: dort genügt der Himmel,
                // Berge und Wolken im Spiegel sähe man nicht.
                let spread = max(wavy.spread, 0.45 * at_sea * se.on);
                let worth = select(1.0, 1.0 - at_sea * smoothstep(0.17, 0.10, f), sw_on(SW_WATER_LEAN));
                if (worth < 1.0) {
                    mirror = shower_sky(e, r, sky_radiance(r), spread) * (1.0 - worth);
                }
                if (worth > 0.0) {
                    mirror += mirror_radiance(e, r, spread, footprint, calm) * worth;
                }
                mirror *= wide;
            }
            if (wide < 1.0) {
                mirror += terrain_sky_light(e, up) * (1.0 - wide);
            }
        }
        own = own * (1.0 - f) + mirror * f + sun_glint_lit(e, n, v, max(slope2, 0.0006), sun);
        ground *= 1.0 - f;
    }

    // Wasserlinsen: ein matter grüner Teppich, vom Wind ans Lee-Ende und an die Ufer
    // getrieben, mit der Verlandung dichter.
    if (still > 0.0) {
        let c = bank;
        let l = tile_lod(footprint, 1.1);
        let clump = 0.65 * textureSampleLevel(noise_tile, samp_repeat, e.xz / 1.9 + 0.2, l).r
            + 0.35 * textureSampleLevel(noise_tile, samp_repeat, e.xz / 0.55, l + 1.0).g;
        let pushed = 0.26 * smoothstep(0.2, 0.95, c.side) + 0.09 * smoothstep(-0.07, 0.0, c.shore) + 0.16 * smoothstep(-0.2, -0.8, c.riffle);
        let weed = still * smoothstep(0.66, 0.76, clump + pushed);
        let leaf = mix(vec3<f32>(0.034, 0.052, 0.016), vec3<f32>(0.070, 0.096, 0.028), clump);
        own = mix(own, leaf * water_light(e, up, sun), 0.92 * weed);
        ground *= 1.0 - 0.92 * weed;
    }

    foam = clamp(foam, 0.0, 1.0) * sw(SW_WATER_FOAM);
    own = mix(own, vec3<f32>(0.78, 0.82, 0.82) * mix(0.72, 1.0, foam) * lace * water_light(e, normalize(mix(up, n, 0.6)), sun), foam * 0.9);
    ground *= 1.0 - foam * 0.9;
    let air = air_between(e);
    var color = bed_color * ground + own * air.transmit + air.scatter * (1.0 - ground);

    let debug = u32(sw(SW_WATER_DEBUG));
    if (debug == 1u) {
        // W − Bett: blau im Wasser, rot knapp trocken.
        color = mix(vec3<f32>(0.6, 0.9, 1.0), vec3<f32>(0.0, 0.05, 0.6), clamp(depth_p / 0.25, 0.0, 1.0));
    } else if (debug == 2u) {
        color = vec3<f32>(se.v * 0.8 + 0.5, fe.z);
    } else if (debug == 3u) {
        color = n * 0.5 + 0.5;
    } else if (debug == 4u) {
        color = vec3<f32>(carried.x * se.on, foam, se.on * 0.2);
    } else if (debug == 5u) {
        color = tint;
    } else if (debug == 6u) {
        color = vec3<f32>(0.2) + vec3<f32>(max(se.lift, 0.0), se.on * 0.02, max(-se.lift, 0.0)) * 12.0;
    }

    var o: Out;
    o.depth = max(project(e).z, raw_depth);
    let moved = vec3<f32>(se.v.x, 0.0, se.v.y) * max(river, se.on) * frame.time.y;
    // Reaktiv: Schaum und schnelles Wasser zeichnen sich jedes Bild neu.
    let reactive = clamp(0.25 + 0.7 * foam + 0.5 * speed * max(river, se.on) + 0.3 * paw, 0.0, 1.0);
    o.surface = vec4<f32>(motion_between(e, e - moved), reactive, cover);
    // Alpha: zeitliche Verlässlichkeit für die Nachbearbeitung (1 ruhig, 0 reaktiv).
    o.color = vec4<f32>(mix(color_at(pix), color, cover), 1.0 - reactive * cover);
    return o;
}
