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
@group(3) @binding(9) var foam_tile: texture_2d<f32>;      // Schaum: Gewebe (gleich verteilt), Höhe der Ballen, deren Gefälle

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
var<private> own_age: f32 = 0.0;

// Ein Feld, wie es gerade zu sehen ist: Nach dem Tausch gleitet es vom vorigen Stand ins eigene,
// zugleich mit Spiegel und Ufer (common/live.wgsl).
fn shown_field(now: texture_2d<f32>, past: texture_2d<f32>, uv: vec2<f32>, lod: f32) -> vec4<f32> {
    if (!gliding()) {
        return textureSampleLevel(now, samp_linear, uv, lod);
    }
    return mix(textureSampleLevel(past, samp_linear, uv - settled * adrift, lod),
        textureSampleLevel(now, samp_linear, uv + (1.0 - settled) * adrift, lod), settled);
}

// Derselbe Bildpunkt fragt öfter hintereinander an einem Ort: Der letzte bleibt stehen.
var<private> front_xz: vec2<f32> = vec2<f32>(1e9);
var<private> front_last: Front;

fn front_here(xz: vec2<f32>) -> Front {
    if (any(xz != front_xz)) {
        front_last = front_on_ground(xz, past_height);
        front_xz = xz;
    }
    return front_last;
}

// Trockenes Land: höher, als hier Wasser steigt, samt dem Weg, um den die Suche nach der Uferlinie den
// Punkt noch verschiebt, und weiter vom Ufer weg, als ein Bach in der Totale breit gezeichnet wird.
// Liest beide Stände nur einmal; `front_here` kostet ein Mehrfaches, sein `top` liegt nie höher.
fn is_dry(p: vec3<f32>, footprint: f32) -> bool {
    let at = drifted(p.xz, shift, settled);
    var top = max(water_level_at(at.zw), frame.grid.w);
    var shore = channel_at(at.zw).shore;
    if (gliding()) {
        let past = past_at(at.xy);
        top = max(top, past.x);
        shore = mix(past.y, shore, settled);
    }
    if (frame.settle.w > 0.0) {
        top = max(top, front_here(p.xz).top);
    }
    return shore > 0.15 + 0.5 * (1.0 + sw(SW_WATER_MIN_PX)) * footprint
        && p.y > top + 0.16 + max(stream_at(p.xz).lift, 0.0);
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
// Ein See, der über dem Bett aufstaut, macht es nicht zum Altarm.
fn leaving_at(xz: vec2<f32>) -> f32 {
    if (!gliding()) {
        return 0.0;
    }
    let at = drifted(xz, shift, settled);
    let was = smoothstep(0.01, 0.04, textureSampleLevel(past_flow, samp_linear, channel_uv(at.xy), 0.0).w)
        * smoothstep(-0.04, 0.0, past_at(at.xy).w);
    let bed = smoothstep(0.01, 0.04, textureSampleLevel(flow_velocity_field, samp_linear, channel_uv(at.zw), 0.0).w);
    let left = was * (1.0 - bed * smoothstep(-0.04, 0.0, channel_at(at.zw).riffle)) * sw(SW_WATER_LEAVE);
    if (left <= 0.0) {
        return 0.0;
    }
    let depth = water_level_at(at.zw) - textureSampleLevel(height_field, samp_linear, sim_uv(at.zw), 0.0).r;
    return left * (1.0 - smoothstep(0.02, 0.1, depth) * (1.0 - bed));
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
    crest: f32,      // Stauchung: + am Kamm, − im Tal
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
    (*acc).crest += gain * s.z;
    (*acc).variance += gain * gain * max(s.w - dot(s.xy, s.xy), 0.0);
}

// Höhe der See über dem Spiegel (Welteinheiten), nur die Wellen ab gut einer Einheit Länge. Die
// Kacheln führen den Kamm k·a·sin statt der Höhe a·sin: geteilt durch das k ihrer langen Wellen.
// Überhöht, sonst sähe man vom Strand aus nichts davon.
const SEA_RISE = vec2<f32>(0.85, 0.75);     // Windsee, lange See
const SEA_TOP: f32 = 0.22;

fn sea_height(xz: vec2<f32>, gain: vec2<f32>, lod: f32) -> f32 {
    let r0 = mat2x2<f32>(cos(0.3), sin(0.3), -sin(0.3), cos(0.3));
    let r3 = mat2x2<f32>(cos(3.0), sin(3.0), -sin(3.0), cos(3.0));
    let a = textureSampleLevel(wave_tiles, samp_repeat, (r0 * xz) / tile_size[0].x, 0u, max(lod, 1.5)).z;
    let b = textureSampleLevel(wave_tiles, samp_repeat, (r3 * xz) / tile_size[3].x, 3u, max(lod - 1.9, 1.0)).z;
    return clamp(dot(gain * SEA_RISE, vec2<f32>(a, b)), -SEA_TOP, SEA_TOP);
}

// Wo der Blick die Wellen wirklich trifft, als Versatz auf der Ebene: ein Kamm verdeckt das Tal
// dahinter. `down` Gefälle des Strahls. Nur für ein Auge knapp über dem Meer.
fn sea_relief(xz: vec2<f32>, dir: vec2<f32>, down: f32, gain: vec2<f32>, lod: f32) -> vec2<f32> {
    let run = 1.0 / max(down, 0.035);
    const STEPS: i32 = 14;
    var above = SEA_TOP;            // Strahl über Welle am vorigen Schritt
    var last = SEA_TOP;
    for (var i = 1; i <= STEPS; i++) {
        let y = SEA_TOP * (1.0 - 2.0 * f32(i) / f32(STEPS));
        let gap = y - sea_height(xz - dir * (y * run), gain, lod);
        if (gap <= 0.0) {
            let hit = mix(last, y, above / max(above - gap, 1e-5));
            return -dir * (hit * run);
        }
        above = gap;
        last = y;
    }
    return vec2<f32>(0.0);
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
    (*acc).crest += part.crest * k;
    (*acc).variance += part.variance * k * k;
}

// Kamm der Windsee ohne ihre kurzen Wellen: was davon bricht, bricht am Stück.
// `q` im Bezug des Winds (längs, quer).
fn sea_crest(q: vec2<f32>, footprint: f32) -> f32 {
    let xz = WIND_DIR * q.x + vec2<f32>(-WIND_DIR.y, WIND_DIR.x) * q.y;
    let r = mat2x2<f32>(cos(0.3), sin(0.3), -sin(0.3), cos(0.3));
    let size = tile_size[0].x;
    return textureSampleLevel(wave_tiles, samp_repeat, (r * xz) / size, 0u, max(log2(footprint / size * 256.0) + 0.5, 2.0)).z;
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

// Freie Wasserstrecke gegen den Wind (Welt).
fn open_reach(xz: vec2<f32>, wind: vec2<f32>) -> f32 {
    // Höchstens so weit, wie das nächste Ufer entfernt ist: Feste Schritte sprangen über den Damm
    // in den nächsten Fluss, und mitten im Altarm fehlte der Spiegel.
    var d = 0.0;
    for (var i = 0; i < 9; i++) {
        let shore = shown_channel(xz - wind * d).shore;
        if (shore > -0.02) { break; }
        d += clamp(-shore, 0.05, 0.6);
    }
    return d;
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

// Kann der Strahl das Land überhaupt treffen? Kreis um die Insel (`reaches`: Anteil der Feldkante), höchster Gipfel.
fn may_hit_land(origin: vec3<f32>, dir: vec3<f32>, reaches: f32) -> bool {
    let to = frame.field_rect.xy + 0.5 * frame.field_rect.w - origin.xz;
    let radius = reaches * frame.field_rect.w;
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

// Spiegelbild des Wassers. Die offene See mittelt über ihre Wellen, s. `scene_cone`: Mit einem Strahl je
// Bildpunkt stand der Berg als ausgeschnittene Schollen vor der Küste. `sea`: Anteil offener See, `sea_spread`:
// Öffnung dort. In Flüssen und hinter der Küste geht das stetig ins Bild des übrigen Wassers über.
fn mirror_radiance(origin: vec3<f32>, dir: vec3<f32>, spread: f32, footprint: f32, calm: f32, sea: f32, sea_spread: f32) -> vec3<f32> {
    if (calm > 0.5) {
        return still_mirror(origin, dir);
    }
    let wide = sea * saturate(sw(SW_SEA_MIRROR));
    var light = vec3<f32>(0.0);
    if (wide < 1.0) {
        light = inland_mirror(origin, dir, spread, footprint);
    }
    if (wide > 0.0) {
        light = mix(light, sea_mirror(origin, dir, sea_spread), wide);
    }
    return light;
}

fn sea_mirror(origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    // Der flachste Strahl des Kegels trifft das Land am ehesten. Der Kreis reicht bis an den Rand des Felds: Knapper
    // schnitte er ein Kap ab, und dessen weiches Spiegelbild endete an einer Geraden.
    if (!may_hit_land(origin, vec3<f32>(dir.x, max(dir.y - spread, 0.01), dir.z), 0.50)) {
        return sky_mirror(origin, dir, spread);
    }
    if (mirrors_past) {
        return scene_cone(past_height, past_minmax, origin, dir, spread);
    }
    return scene_cone(height_field, height_minmax, origin, dir, spread);
}

fn sky_mirror(origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    let sky = shower_sky(origin, dir, sky_radiance(vec3<f32>(dir.x, max(dir.y, 0.004), dir.z)), spread);
    return cloud_mirror(origin, dir, spread, sky);
}

// In der Ferne mittelt ein Pixel über viele Wellen: ein Strahl mit grober Stufe genügt, und wo kein
// Land im Weg stehen kann, fragt er nur den Himmel.
fn inland_mirror(origin: vec3<f32>, dir: vec3<f32>, spread: f32, footprint: f32) -> vec3<f32> {
    if (!sw_on(SW_WATER_LEAN) || footprint < 0.03) {
        if (mirrors_past) {
            return scene_radiance(past_height, past_minmax, origin, dir, spread);
        }
        return scene_radiance(height_field, height_minmax, origin, dir, spread);
    }
    if (may_hit_land(origin, dir, 0.46)) {
        return mirror_ray(origin, dir, spread);
    }
    return sky_mirror(origin, dir, spread);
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

// Gewebe des Schaums, mit dem Wasser getragen: Wände von Blasenzellen in zwei Größen, in zwei
// Phasen überblendet. 0 Zellmitte … 1 Wand; `foam_cover` macht daraus die Deckung.
// `foam_bump`: Gefälle und Höhe der Ballen am selben Ort, fürs Licht.
var<private> foam_bump: vec3<f32> = vec3<f32>(0.0, 0.0, 0.5);

fn foam_net(xz: vec2<f32>, v: vec2<f32>, lod: f32) -> f32 {
    let period = 1.5;
    var acc = 0.0;
    var bump = vec3<f32>(0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 2u; i++) {
        let cycle = frame.time.x / period + 0.5 * f32(i);
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph);
        let q = xz - v * (ph - 0.5) * period + vec2<f32>(0.31, 0.77) * (floor(cycle) + f32(i) * 3.0);
        let wide = textureSampleLevel(foam_tile, samp_repeat, q / 2.3, lod + 0.2);
        let fine = textureSampleLevel(foam_tile, samp_repeat, q.yx / 0.71 + 0.3, lod + 1.9);
        acc += w * (0.62 * wide.r + 0.38 * fine.r - 0.5);
        bump += w * vec3<f32>(wide.ba - 0.5 + 0.8 * (fine.ab - 0.5), 0.6 * wide.g + 0.4 * fine.g);
        w2 += w * w;
    }
    foam_bump = bump;
    // Zwei gemischte Muster sind flauer als eins: zurück auf volle Breite, damit die Deckung stimmt.
    return clamp(acc * inverseSqrt(w2) * 1.38 + 0.5, 0.0, 1.0);
}

// Deckung aus der Menge Schaum `d` und dem Gewebe: Wo es dünner wird, reißt der Teppich aus den
// Zellmitten auf, bis nur die Wände als Spitze stehen. In der Ferne, wo die Zellen kleiner sind als
// ein Pixel, zählt die Menge selbst. Beides deckt im Mittel etwa gleich viel.
fn foam_cover(d: f32, net: f32, lod: f32) -> f32 {
    let lost = smoothstep(2.6, 5.0, lod);
    let edge = mix(0.09, 0.30, lost);
    let lace = smoothstep(1.0 - d - edge, 1.0 - d + edge, net) * smoothstep(0.0, 0.14, d);
    return mix(lace, clamp(d, 0.0, 1.0), lost);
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

// Weißwasser im Fluss: Strähnen längs der Strömung, darin feine Blasen, mit eigenem Relief. `d` Menge 0…1: Der
// Schaum steht, wo die Strömung ihn hinträgt, das Muster zerreißt ihn nur. Kein Zellnetz: das bleibt dem alten,
// treibenden Schaum.
struct Froth {
    cover: f32,    // deckt 0…1
    light: f32,    // Relief und Bläschen als Helligkeit um 1
}

fn froth(d: f32, xz: vec2<f32>, v: vec2<f32>, lod: f32) -> Froth {
    if (d < 0.06) {
        return Froth(0.0, 1.0);
    }
    let period = 0.9;
    let along = v / max(length(v), 0.05);
    let side = vec2<f32>(-along.y, along.x);
    var n = vec3<f32>(0.0);      // Strähne, Strähne daneben, Bläschen
    var w2 = 0.0;
    // Fern sind Bläschen und Relief schon gemittelt, kurze Strähnen auch.
    let far = lod > 2.0;
    for (var i = 0u; i < 2u; i++) {
        let cycle = frame.time.x / period + 0.5 * f32(i);
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph);
        w2 += w * w;
        let q = xz - v * (ph - 0.5) * period + vec2<f32>(0.57, 0.23) * (floor(cycle) + f32(i) * 5.0);
        var thread = 0.0;
        let reach = select(2, 1, far);
        for (var k = -reach; k <= reach; k++) {
            thread += textureSampleLevel(noise_tile, samp_repeat, (q + along * 0.031 * f32(k)) / 0.71, lod + 1.4).g / f32(2 * reach + 1);
        }
        if (far) {
            n += w * vec3<f32>(thread - 0.5, thread - 0.5, 0.0);
            continue;
        }
        let beside = textureSampleLevel(noise_tile, samp_repeat, (q + 0.026 * side) / 0.71, lod + 2.4).g;
        let fizz = textureSampleLevel(noise_tile, samp_repeat, q.yx / 0.43, lod + 2.0);
        n += w * (vec3<f32>(thread, beside, 0.5 * (fizz.a + fizz.g)) - vec3<f32>(0.5, 0.5, 0.47));
    }
    n *= inverseSqrt(w2);
    let net = clamp(0.5 + 2.5 * n.x + 1.7 * n.z, 0.0, 1.0);
    var o: Froth;
    o.cover = smoothstep(0.08, 0.72, d * mix(0.32, 1.45, net) - 0.10 * (1.0 - net));
    o.light = clamp(0.86 + 0.9 * n.x + 0.5 * n.z + 1.2 * (n.x - n.y), 0.62, 1.15);
    return o;
}

// Weiß im Abendschatten: Der Himmel darüber ist blau, das Auge gleicht es aus, und Gischt sieht den
// warmen Horizont mit.
fn white_balance(light: vec3<f32>) -> vec3<f32> {
    return mix(light, dot(light, vec3<f32>(0.25, 0.60, 0.15)) * vec3<f32>(0.985, 1.0, 1.01), 0.62);
}

// Fallendes Wasser. Gelesen wird im Raum, nicht von oben: Rauschen, längs der Bahn des Falls
// gemittelt, ergibt Strähnen, gleich ob das Wasser gleitet, stürzt oder frei fällt. Zwei Größen mit
// verschiedenem Raster, damit sich über die Breite nichts wiederholt.
struct Veil {
    motion: vec3<f32>,   // Tempo der Strähnen (Welt/s)
    cover: f32,    // was die Blasen zum Betrachter zurückstreuen 0…1
    shade: f32,    // Eigenschatten der Strähnen
    edge: f32,     // 0 am Rand … 1 im geschlossenen Wasser
}

// Ungleiche Abstände: gleiche zeichneten Sprossen quer über die Strähnen.
const STRAND_TAPS = array<f32, 7>(-0.50, -0.37, -0.17, -0.04, 0.13, 0.29, 0.48);

fn strands(p: vec3<f32>, d: vec3<f32>, tile: f32, len: f32, turn: f32) -> f32 {
    // In der Höhe gestreckt: je steiler, desto länger die Strähne.
    let scale = vec3<f32>(1.0, 0.20, 1.0) / tile;
    let q = p * scale + turn;
    let reach = d * scale * len;
    var n = 0.0;
    for (var k = 0; k < 7; k++) {
        n += textureSampleLevel(noise_volume, samp_wrap, q + reach * STRAND_TAPS[k], 0.0).a;
    }
    return n / 7.0 - 0.5;
}

fn fall_veil(p: vec3<f32>, v: vec2<f32>, shore: f32, half_width: f32, footprint: f32) -> Veil {
    let speed = max(length(v), 0.05);
    let dir = v / speed;
    let drop = level_here(p.xz - dir * 0.10) - level_here(p.xz + dir * 0.10);
    let d = normalize(vec3<f32>(dir.x, -clamp(drop / 0.20, 0.0, 9.0), dir.y));
    // Wie weit es schon gefallen ist: Über die Kante gleitet es noch glatt, dann reißt es auf.
    let fallen = max(level_here(p.xz - dir * 0.30) - p.y, 0.0);
    let torn = smoothstep(0.04, 0.55, fallen);
    let pace = mix(0.9, 2.1, smoothstep(0.0, 1.0, fallen));
    let period = 0.62;
    let far = smoothstep(0.0015, 0.009, footprint);
    let dim = 1.0 - 0.6 * smoothstep(0.015, 0.05, footprint);
    var wide = 0.0;
    var fine = 0.0;
    var w2 = 0.0;
    for (var i = 0u; i < 2u; i++) {
        let cycle = frame.time.x / period + 0.5 * f32(i);
        let ph = fract(cycle);
        let w = sin(PI * ph) * sin(PI * ph);
        let q = p - d * pace * (ph - 0.5) * period + vec3<f32>(0.31, 0.77, 0.53) * (floor(cycle) + f32(i) * 7.0);
        let a = strands(q, d, 0.31, mix(0.35, 0.70, torn), 0.0);
        wide += w * a;
        if (far < 0.7 && sw(SW_WATER_VEIL_COUNT) > 1.5) { fine += w * strands(q, d, 0.145, mix(0.25, 0.50, torn), 0.4); }
        w2 += w * w;
    }
    let gain = inverseSqrt(w2);
    // Felsnasen teilen den Vorhang: Lücken, die stehen bleiben.
    let ledge = strands(p, d, 1.9, 1.3, 0.2);
    let body = clamp(0.5 + gain * dim * (3.6 * wide + 4.2 * fine * (1.0 - far)), 0.0, 1.0);
    var o: Veil;
    o.motion = d * pace;
    o.edge = smoothstep(0.0, 1.0, -shore / (0.03 + 0.55 * half_width) + 2.0 * ledge + 1.6 * gain * wide);
    // Weiß macht die Luft im Wasser: eine Schicht Blasen, deren Rückstreuung aus ihrer optischen Dicke
    // folgt (Zweistrom-Näherung, Vorwärtsstreuung 0,85). So geht der Vorhang ohne Schwelle von
    // durchsichtig über grau in weiß. Idee: Dante83/a-water, waterfall-sheet.glsl (MIT).
    let mass = mix(0.46, 1.0, torn) * mix(0.45, 1.0, o.edge) + 1.7 * ledge
        // Ein Rinnsal hat nicht genug Wasser für einen Vorhang: Fäden mit Lücken.
        - 0.30 * (1.0 - smoothstep(0.05, 0.20, half_width));
    let thick = clamp(0.62 * body + 0.75 * mass - 0.42, 0.0, 1.0);
    let bubbles = 70.0 * thick * thick * thick * smoothstep(0.0, 0.6, o.edge);
    // Was nicht zurückgestreut wird, geht nach vorn hindurch: dort sieht man die nasse Wand, kein Glas.
    o.cover = 0.15 * bubbles / (1.4 + 0.15 * bubbles);
    o.shade = mix(0.62, 1.12, smoothstep(0.30, 0.85, body));
    return o;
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
    let clear = mix(mix(vec3<f32>(13.0, 5.4, 4.2), vec3<f32>(11.0, 3.6, 2.4), lake), vec3<f32>(3.9, 0.74, 0.66), sea);
    let glow = mix(mix(vec3<f32>(0.006, 0.040, 0.047), vec3<f32>(0.004, 0.034, 0.060), lake), vec3<f32>(0.003, 0.037, 0.064), sea);
    // Schwebstoff graubraun, Gesteinsmehl milchig türkis, Huminstoffe nur dunkel.
    let silt = 26.0 * tint.x * tint.x * mix(1.0, 0.5, sea);
    let flour = 30.0 * tint.y;
    let humic = tint.z * (1.0 - 0.9 * sea);
    let peat = humic * vec3<f32>(4.0, 10.0, 21.0);
    let air = 9.0 * bubbles;
    var b: Body;
    b.extinction = clear + silt * vec3<f32>(0.9, 1.0, 1.25) + flour * vec3<f32>(1.25, 0.95, 0.9) + peat + air;
    let light = clear * glow + silt * vec3<f32>(0.17, 0.145, 0.095) + flour * vec3<f32>(0.115, 0.265, 0.27)
        + humic * vec3<f32>(0.10, 0.13, 0.07) + air * vec3<f32>(0.20, 0.30, 0.30);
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

// Bergschatten im Meer, weich über `SEA_SHADE` Höhe. Stufe 4 mittelt Schattenhöhen, vor der Küste auch die
// des Landes selbst. Hart verglichen lief dort rings um die Insel eine dunkle Linie, eine Kante je Abgriff. Weich
// bleibt nur eine leichte Abdunklung.
const SEA_SHADE: f32 = 1.0;

fn soft_land_sun(p: vec3<f32>) -> f32 {
    let y = sun_query_y(p);
    let v = soft_above(sun_heights(p.xz, 4.0), y);
    let left = then_left();
    if (left <= 0.0) {
        return v;
    }
    return mix(v, soft_above(sun_heights_of(then_sun_h, p.xz, 4.0), then_query_y(p.xz, y)), left);
}

// Ab der Schattenhöhe volle Sonne, der Übergang liegt ganz darunter: Im Flachen steht die Schattenhöhe des
// besonnten Grunds dicht unter dem Spiegel, ein Übergang um sie herum verdunkelte es überall.
fn soft_above(h: vec4<f32>, y: f32) -> f32 {
    return smoothstep(-SEA_SHADE, 0.0, y - 0.5 * (h.y + h.z));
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
    own_age = glides.age;
    shift = glides.shift;
    adrift = shift * frame.field_rect.z;
    var dist = distance(cam, p);
    let pixel = 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w * dist;
    let steep = max(-ray.y, 0.08);
    let coarse = pixel / sqrt(steep);
    // Durchs Kronendach schimmert ab 0,016 ein Bach, also dort nur, wo es weit und breit keinen gibt.
    let lean_land = sw_on(SW_WATER_LEAN) && raw_depth > 0.0;
    if (lean_land && (cls != CLASS_VEGETATION || coarse < 0.016 || shown_flow(p.xz, 6.0).w < 1e-4)
        && is_dry(p, coarse)) {
        discard;
    }
    // Ein Fall steht dem Blick entgegen: sein Muster ist nicht verkürzt wie eine Ebene.
    var facing = -ray.y;
    let at_a_fall = shown_flow(p.xz, 3.0).z > 0.4;
    if (at_a_fall) {
        let h = 0.06;
        let tilt = level_tilt(p.xz, h);
        facing = max(facing, dot(-ray, normalize(vec3<f32>(-tilt.x, 1.0, -tilt.y))));
    }
    let footprint = pixel / sqrt(max(facing, 0.08));
    // 1 = Auge knapp über dem Meer (Strand), 0 ab 7 Einheiten Höhe, also in allen Übersichten.
    // Die Wellen sind nur Neigung, keine Form: von so tief zöge sich die lange Dünung zu glatten Bändern
    // und die Brandungsdünung zu Rillen, wo in Wahrheit ein Kamm den nächsten verdeckt.
    let low_eye = smoothstep(7.0, 2.5, cam.y - sea_y);
    let ground_dir = normalize(ray.xz + vec2<f32>(1e-6, 0.0));
    let fp = Footprint(vec2<f32>(-ground_dir.y, ground_dir.x) * pixel, ground_dir * pixel / max(facing, 0.01), footprint);

    // Uferlinie vom Höhenfeld statt vom Geländegitter: ein paar Schritte
    // entlang des Strahls auf die feinste Fläche.
    // Tief unter dem Spiegel liegt keine Uferlinie.
    if (on_ground && footprint < 0.06 && (!sw_on(SW_WATER_LEAN) || p.y > level_here(p.xz) - 0.3)) {
        var t = 0.0;
        // Eingrenzung: zuletzt über und unter dem Boden. Am Fuß einer Wand spränge der Schritt sonst zwischen
        // davor und dahinter hin und her und endete im Fels, wo schon der Spiegel des oberen Laufs gilt.
        var over = -1.0;
        var under = 1.0;
        for (var i = 0; i < 3; i++) {
            let q = p + ray * t;
            let e = 0.5 * surface_texel();
            let gx = ground_at(q.xz + vec2<f32>(e, 0.0)) - ground_at(q.xz - vec2<f32>(e, 0.0));
            let gz = ground_at(q.xz + vec2<f32>(0.0, e)) - ground_at(q.xz - vec2<f32>(0.0, e));
            let slope = min(ray.y - dot(vec2<f32>(gx, gz) / (2.0 * e), ray.xz), -0.1);
            let above = q.y - ground_at(q.xz);
            if (above > 0.0) { over = max(over, t); } else { under = min(under, t); }
            t = clamp(t - above / slope, -0.12, 0.12);
            if (t < over || t > under) {
                t = 0.5 * (max(over, -0.12) + min(under, 0.12));
            }
        }
        p += ray * t;
    }

    // Totale: schmale Läufe scheinen durch das Kronendach, sonst zerfiele das
    // Flussnetz im Wald in Teilstücke. Nah (Lauf breiter als ein paar Pixel)
    // verdecken Bäume wie immer.
    var canopy = 1.0;
    if (cls == CLASS_VEGETATION && footprint > 0.016) {
        // Boden unter der Krone. Wer nicht ankommt, malt nichts, sonst stünde Weißwasser irgendwo im Wald.
        let floor_at = ground_along(p, ray);
        let q = p + ray * floor_at.x;
        let under = shown_flow(q.xz, 0.0).w;
        let slim = select(0.0, 1.0 - smoothstep(2.5, 6.0, 2.0 * under / footprint), under > 1e-3)
            * smoothstep(0.016, 0.024, footprint) * (1.0 - smoothstep(0.02, 0.05, abs(floor_at.y)));
        if (slim > 0.0 && p.y - q.y < 1.3 && shown_channel(q.xz).shore < 1.5 * footprint) {
            canopy = 0.6 * slim;
            p = vec3<f32>(q.x, q.y - floor_at.y, q.z);
            dist = distance(cam, p);
        }
    }

    if (lean_land && cls == CLASS_VEGETATION && canopy == 1.0 && is_dry(p, footprint)) {
        discard;
    }

    let front = front_here(p.xz);
    var level = front.level;
    // Nasser Kies: sobald das Wasser kommt und noch eine Weile, nachdem es gegangen ist.
    var damp = (front.fills + front.drains * (1.0 - smoothstep(1.0, 7.0, front.age)))
        * (1.0 - smoothstep(0.0, 0.03, p.y - front.top)) * select(0.0, 1.0, on_ground);
    // Ein verlassenes Bett fällt nass trocken und ist am Ende des Übergangs so trocken wie im neuen Stand.
    if (on_ground && gliding()) {
        let wet = smoothstep(0.02, 0.15, settled) * (1.0 - smoothstep(0.5, 1.0, settled));
        damp = max(damp, wet * leaving_at(p.xz) * (1.0 - smoothstep(0.0, 0.03, p.y - past_at(drifted(p.xz, shift, settled).xy).x)));
    }
    if (level < NO_WATER) {
        if (damp < 0.01) { discard; }
        return damp_bed(pix, p.xz, footprint, raw_depth, damp, front.fresh);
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
    // Eine Krone, die über den Bach ragt, liegt im Grundriss auf ihm, aber hoch darüber: Dort steht kein Wasser.
    if (cls == CLASS_VEGETATION && canopy == 1.0 && p.y > level + 0.01) {
        cover = 0.0;
    } else if (is_channel) {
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
        return damp_bed(pix, p.xz, footprint, raw_depth, damp, front.fresh);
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
    // An Fällen immer: sonst stünde auf Augenhöhe, wo das Verfahren wechselt, ein waagerechter Schnitt.
    if (!open_sea && (ray.y > 0.0 || (at_a_fall && ray.y > -0.35) || abs(reached.y - max(water_surface_level(reached.xz), p.y)) > 0.012 + 0.5 * footprint)) {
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
        t_in = select(select(t_in, dist, ray.y > 0.0 || at_a_fall), over, found);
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
    let cut = cut_from_flow(own_bed, settled, own_age);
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
    var dammed = 0.0;     // Stau vor der Mündung, nimmt dem Fluss seinen Schaum
    var caps = 0.0;
    var bent = vec2<f32>(0.0);      // weiche Verbiegung, gegen sichtbare Wiederholung und Streifen
    var tone = 1.0;                 // Helligkeit des Flusses nach Kolk, Riffel und Bahn
    var shoal = 0.0;                // Flecken helleren und dunkleren Meers
    var at_fall = vec2<f32>(0.0);   // Gefälle des Spiegels W
    var veil = Veil(vec3<f32>(0.0), 0.0, 1.0, 1.0);
    var veiled = 0.0;               // Anteil fallenden Wassers
    var froth_light = 1.0;          // Relief des Weißwassers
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
        let calm = mix(mix(0.35, 0.65, low_eye), 1.0, smoothstep(0.0, 3.0, mix(4.0, coast.x, inside)));
        // Böen: Felder rauen und glatten Wassers, viel größer als die Wellen.
        let field = (e.xz - WIND_DIR * 0.55 * frame.time.x) / 137.0;
        let rough = textureSampleLevel(noise_tile, samp_repeat, field, tile_lod(footprint, 137.0)).r;
        let wind = mix(0.45, 1.25, smoothstep(0.35, 0.65, rough)) * mix(0.45, 1.0, min(blow.mean, 1.0)) + 0.20 * blow.gust;
        shoal = 0.6 * (rough - 0.5);
        // Ein Hauch verschoben gelesen, damit keine Wiederholung der Kacheln genau auf die nächste
        // passt: Im Glitzern der Sonne sah man ihr Raster als Gewebe. Mehr als rund 0,4 Einheiten
        // zieht die See zu Marmor.
        let slow = textureSampleLevel(noise_tile, samp_repeat, (e.xz - WIND_DIR * 0.3 * frame.time.x) / 71.0 + 0.4, max(tile_lod(footprint, 71.0), 3.0));
        bent = slow.rb - 0.5;
        var sea = e.xz + 0.35 * bent;
        // Die lange See kommt in Gruppen und legt sich in der Ferne: flach gesehen reihten sich
        // ihre Kämme sonst zu Wellblech.
        let group = mix(0.45, 1.35, smoothstep(0.30, 0.70, slow.g));
        let flat_view = (1.0 - 0.45 * smoothstep(0.10, 0.35, footprint)) * mix(1.0, 0.45, low_eye);
        // Knapp über dem Wasser verkürzt sich die Fläche so stark, dass der Filter auch quer zum Blick
        // verwischte: die kurzen Wellen lesen dann weniger tief und tragen das Bild statt der Dünung.
        var near_fp = fp;
        near_fp.along *= mix(1.0, 0.60, low_eye);
        if (low_eye > 0.0) {
            let gain = low_eye * at_sea * calm * vec2<f32>(mix(0.8, 1.35, wind - 0.45), 0.55 * group);
            sea += sea_relief(sea, ground_dir, -ray.y / max(length(ray.xz), 1e-3), gain, log2(max(pixel / tile_size[0].x * 256.0, 1.0)));
        }
        wave_layer(sea, 3u, at_sea * calm * mix(0.9, 1.3, wind - 0.45) * group * flat_view, fp, &w);
        let long = w.crest;
        wave_layer(sea, 0u, at_sea * calm * mix(0.8, 1.35, wind - 0.45) * mix(1.0, 1.25, low_eye), near_fp, &w);
        wave_layer(sea + 0.15 * bent.yx, 1u, at_sea * calm * mix(wind, max(1.5 * wind, 1.05), low_eye), near_fp, &w);
        // Schaumkronen: wo der Kamm sich so staucht, dass er bricht, in Fetzen mit dem Wind.
        let open_sea = at_sea * smoothstep(1.4, 3.5, mix(6.0, coast.x, inside));
        // Eine Böe zieht einen Fleck brechender See mit sich, daneben ist kaum etwas weiß. Der Kamm
        // läuft mit dem Wind weiter, sein Schaum bleibt liegen: Wer in Lee von sich einen Kamm hat, der
        // eben hier war, liegt in dessen Fahne.
        let gusty = smoothstep(0.55, 1.15, wind + 0.55 * (group - 0.9) + 0.25 * blow.gust) * open_sea;
        if (gusty > 0.03) {
            // Im Bezug des Winds gelesen und quer zu ihm gestreckt: schmale Kämme statt Flecken.
            let side = vec2<f32>(-WIND_DIR.y, WIND_DIR.x);
            let at = vec2<f32>(dot(sea, WIND_DIR), dot(sea, side));
            let q = at * vec2<f32>(3.4, 1.15);
            let limit = mix(0.21, 0.070, gusty) - 0.25 * w.crest;
            var brew = smoothstep(limit, limit + 0.13, sea_crest(q, footprint));
            brew = max(brew, 0.50 * smoothstep(limit, limit + 0.13, sea_crest(q + vec2<f32>(0.75, 0.0), footprint)));
            if (brew > 0.04) {
                let l = tile_lod(footprint, 2.7) + 0.7;
                caps = foam_cover(0.72 * brew * smoothstep(0.0, 0.25, gusty), foam_net(at * vec2<f32>(2.6, 1.7), vec2<f32>(0.1, 0.0), l), l);
                caps *= mix(0.45, 0.95, brew);
            }
        }
        wave_layer(sea - 0.25 * bent, 2u, at_sea * calm * mix(wind, max(1.4 * wind, 1.0), low_eye), near_fp, &w);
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
            let ruffle = mix(0.5, 1.9, lane) * mix(0.25, 1.25, smoothstep(0.10, 0.55, speed));
            flow_waves(e.xz, v, 2u, river * ruffle, fp, &w);
            flow_waves(e.xz * 0.45, v * 0.45, 2u, river * ruffle * 0.7, fp, &w);
            // Luftblasen: hinter Schwellen und in schnellen Bahnen streut das
            // Wasser heller.
            // Kolke sind tief und dunkel, Riffel flach und hell, dazwischen zeichnen die Bahnen der
            // Strömung: So liest man den Lauf auch von weitem, ohne ihn weiß zu malen.
            tone = mix(1.0, min(mix(0.72, 1.25, smoothstep(0.15, 0.75, che.riffle)) * mix(0.72, 1.40, lane), 1.35), river);
            aeration = river * clamp(0.40 * smoothstep(0.15, 0.8, shown_flow(e.xz, 3.0).z)
                + 0.20 * smoothstep(0.55, 1.0, lane) * smoothstep(0.12, 0.4, speed), 0.0, 1.0);
        }
        if (sw_on(SW_WATER_RAPIDS)) {
            let white = clamp(fe.z, 0.0, 1.0);
            if (white > 0.02) {
                let lambda = clamp(0.22 * fe.w + 0.035, 0.04, 0.10);
                let visible = 1.0 - smoothstep(0.25, 0.6, footprint / lambda);
                w.slope += river * standing_waves(e.xz, dir, lambda).xy * white * 0.10 * visible;
            }
            var tails = 0.0;
            if (se.on < 1.0) {
                // Dazu der Schaum, der in steilen Strecken liegen bleibt: die Simulation trägt ihn mit.
                tails = (1.3 * foam_tails(e.xz, lod) + 0.55 * smoothstep(0.12, 0.6, fe.z)) * (1.0 - se.on);
            }
            tails += 1.1 * carried.x * se.on;
            // Vor der Mündung staut das Meer den Lauf, sein Schaum reißt auf. Sonst endete das Weiß an der Küste wie
            // abgeschnitten. Gestaut ist er, wo sein Spiegel weniger als 0,15 über dem Meer steht (ab 0,04 voll),
            // zunehmend auf den letzten 0,9 Einheiten (90 m) vor der Küste, seewärts ganz. Wo es steil hinabgeht,
            // bleibt es weiß.
            dammed = 0.9 * smoothstep(0.15, 0.04, arrival.level - sea_y) * smoothstep(-0.9, 0.0, coast.x)
                * (1.0 - max(smoothstep(0.2, 0.5, fall), plunge));
            tails *= 1.0 - dammed;
            // Auf schnellen Strecken zieht der Schaum in Bahnen, dazwischen bleibt
            // grünes Wasser; geschlossen weiß ist erst der Sturz.
            tails *= mix(mix(0.22, 1.15, smoothstep(0.36, 0.64, lane)), 1.0, smoothstep(0.4, 0.9, fall));
            // Auch wo viel Schaum treibt, reißt er auf: Aus der geschlossenen Fläche läse niemand, wohin es fließt.
            // Geschlossen weiß ist nur der Sturz.
            tails = mix(tails / (1.0 + 1.6 * max(tails - 0.30, 0.0)), tails, smoothstep(0.4, 0.9, fall));
            // Dichter Schaum ist geschlossen, dünner reißt in Fäden auf.
            let drop = max(smoothstep(0.30, 0.75, fall), plunge);
            // Schnelle Strecken tragen den Schaum der Simulation, erst der Sturz ist weiß.
            let solid = max(drop, smoothstep(0.75, 1.0, fe.z) * smoothstep(0.15, 0.4, fall));
            // Ein Vorhang steht nur, wo es auf ganzer Strecke stürzt; über Stufen und Blöcke schießt
            // das Wasser als Weißwasser hinab.
            var sheer = 0.0;
            if (solid > 0.02) {
                let way = dir * 0.28;
                let above = level_here(e.xz - way);
                sheer = smoothstep(0.75, 1.35, (above - level_here(e.xz + way)) / 0.56);
                // An der Kante selbst gleitet es noch klar hinüber.
                tails = max(tails, 0.85 * solid * (1.0 - sheer) * smoothstep(0.25, 0.60, (above - level_here(e.xz)) / 0.28));
            }
            // Mit geglätteter Strömung: Hinter jedem Block dreht sie, das zerrte die Muster zu Scherben.
            let fresh = froth(tails, e.xz, mix(se.v, shown_flow(e.xz, 2.5).xy, 0.75), lod);
            // Alter Schaum treibt als dünnes Gewebe auf ruhigerem Wasser.
            var old = smoothstep(0.35, 0.10, fe.z) * smoothstep(0.35, 0.10, tails) * smoothstep(0.02, 0.05, tails);
            if (old > 0.0 && lod < 4.0) {
                old *= 0.45 * foam_cover(0.5 * tails, foam_net(e.xz, se.v, lod), lod);
            }
            foam = river * max(fresh.cover, old);
            froth_light = mix(1.0, fresh.light, river);
            aeration = max(aeration, river * smoothstep(0.03, 0.7, carried.x) * se.on);
            if (solid > 0.02) {
                veil = fall_veil(e, mix(fe.xy, se.v, se.on), che.shore, fe.w, footprint);
                veiled = river * solid * sheer;
                foam = mix(foam, veil.cover, veiled);
                // Fallendes Wasser hat keine Spiegelfläche, nur Strähnen.
                w.slope *= 1.0 - 0.85 * river * solid;
                w.variance += 0.15 * solid;
                aeration = mix(aeration, 0.35 * veil.cover, veiled);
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
        let boiling = froth(0.95 * churn + 0.35 * here.boil, e.xz, se.v, tile_lod(footprint, 2.7));
        froth_light = mix(froth_light, boiling.light, churn);
        w.slope += -grad / max(length(grad), 1e-3) * 0.30 * cos(phase) * smoothstep(0.02, 0.25, here.boil)
            + churn * 1.1 * (vec2<f32>(rough, textureSampleLevel(noise_tile, samp_repeat, e.xz / 0.7 + 0.13 * sin(frame.time.x * vec2<f32>(2.1, 1.9)), l).b) - 0.5);
        w.variance += 0.06 * churn;
        foam = max(foam, max(boiling.cover, 0.45 * ring * smoothstep(0.35, 0.75, lacework)));
        aeration = max(aeration, smoothstep(0.05, 0.6, here.boil));
    }
    // Was das Spiegelbild kurz auflöst: ein Fischring, eine verirrte Katzenpfote.
    if (calm > 0.0) {
        w.slope += calm * fish_ring(e.xz);
        let t = frame.time.x;
        let stray = textureSampleLevel(noise_tile, samp_repeat, (e.xz - 0.30 * t * blow.dir) / 2.3, tile_lod(footprint, 2.3)).r;
        w.variance += calm * 0.006 * blow.gust * smoothstep(0.62, 0.80, stray);
    }
    let near_shore = mix(1.0, smoothstep(1.55, 0.7, coast.x), at_sea);
    if (se.on * near_shore > 0.0) {
        // Steile Fronten brechen, statt den Strand zu spiegeln: gedämpft, der Rest
        // geht als Rauheit in Glanz und Spiegelung.
        // Draußen, wo die Dünung in die Simulation einläuft, zeigt sie nur deren Rand und Kachelnähte.
        let raw = lift_slope(e.xz) * mix(1.0, 0.25, low_eye * at_sea) * se.on * near_shore * (1.0 - 0.85 * river * smoothstep(0.5, 1.2, length(at_fall)));
        let soft = raw / (1.0 + mix(0.6, 2.6, at_sea) * length(raw));
        w.slope += soft * mix(1.6, 1.5, at_sea);
        w.variance += 0.12 * dot(raw, raw);
    }
    var surf = 0.0;
    if (at_sea > 0.0 && se.on > 0.0 && carried.x > 0.01) {
        let net = foam_net(e.xz, se.v, tile_lod(footprint, 2.7));
        surf = at_sea * se.on * foam_cover(0.70 * carried.x, net, tile_lod(footprint, 2.7));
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
        surf = max(surf, (1.0 - se.on) * at_sea * foam_cover(0.85 * density, net, tile_lod(footprint, 2.7)));
        // Steile Front, flacher Rücken: Neigung entlang der Laufzeit.
        let shape = (crest * 1.6 - 0.25) * smoothstep(1.2, 0.1, bed) * (0.3 + 0.7 * b.y);
        w.slope += at_sea * (1.0 - se.on) * 0.05 * shape * g;
    }
    if (surf > 0.01 && inside > 0.0) {
        surf *= surf_share(e.xz);
    }
    foam = max(foam * fed, max(surf, caps));
    aeration *= fed;
    // Totale: ein Bach unter wenigen Pixeln zeigt keine Fahnen mehr, wohl aber
    // deren Mittel. Sonst bliebe nur ein dunkler Faden.
    if (is_channel) {
        let far = 1.0 - smoothstep(2.5, 6.0, 2.0 * half_width / footprint);
        foam = max(foam, fed * far * river * (1.0 - 0.75 * veiled) * (0.10 + 0.35 * smoothstep(0.1, 0.5, fe.z)) * smoothstep(0.08, 0.3, speed) * (1.0 - dammed));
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
    // Anteil des Grunds, der neu beleuchtet ist und die Luft davor noch nicht trägt.
    var airless = 0.0;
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
            // helle Flach daneben und zöge türkise Fäden durchs tiefe Wasser. Der Übergang ist weich, wo
            // der Strahl tiefer trifft als der Blick: mit harter Schwelle blieb am Rand jeder Untiefe eine
            // einzelne dunkle Zeile stehen. Blöcke unter Wasser stehen nicht in `ground_at` und zählen voll.
            let miss = abs(hit.y - q.y) / (0.12 + 0.3 * column);
            if (d > 0.0 && hit.y < e.y + 0.001 && distance(cam, hit) > t_in && miss < 1.0) {
                let k = 1.0 - smoothstep(0.0, 1.0, miss) * smoothstep(0.0, 0.05, p.y - hit.y);
                bed_color = mix(bed_color, textureSampleLevel(image_color, samp_linear, uv, 0.0).rgb, k);
                path = mix(path, distance(e, hit), k);
                column = mix(column, max(e.y - hit.y, 0.0), k);
                bed_at = mix(bed_at, hit.xz, k);
                bed_pix = select(bed_pix, vec2<i32>(uv * frame.viewport.xy), k > 0.5);
            }
        }
        if (at_sea > 0.0 && column > 0.02) {
            airless = at_sea * smoothstep(0.02, 0.15, column);
            bed_color = mix(bed_color, sea_bed(e, bed_at, bed_pix, column, sun), airless);
        }
        if (front.fresh > 0.0) { bed_color = washed(bed_color, p.xz, footprint, front.fresh); }
        if (sw_on(SW_WATER_CAUSTICS) && column > 0.0 && column < 1.0) {
            // Lichtnetz auf dem Grund: zwei gegenläufige Zellgewebe, die Wellen darüber verziehen
            // sie. Nur im klaren Flachen, und solange ein Pixel die Maschen trennt.
            let g = p.xz / 2.2 + 0.05 * w.slope;
            let l = tile_lod(footprint, 2.2);
            let c1 = textureSampleLevel(foam_tile, samp_repeat, g + frame.time.x * vec2<f32>(0.017, 0.012), l).r;
            let c2 = textureSampleLevel(foam_tile, samp_repeat, g.yx * 1.31 - frame.time.x * vec2<f32>(0.013, 0.019), l).r;
            let net = smoothstep(0.55, 0.95, 0.5 * (c1 + c2) + 0.12);
            let gain = smoothstep(0.004, 0.05, column) * exp(-column * mix(5.0, 2.4, at_sea)) * (1.0 - smoothstep(2.2, 4.6, l)) * sun;
            bed_color *= 1.0 + gain * (1.05 * net - 0.28);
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
        // `sun_h` endet bei Stufe 4 (halbe Einheit): drei Abgriffe ringsum machen die Kante breit.
        var land = 0.0;
        for (var i = 0; i < 3; i++) {
            let a = 2.0944 * f32(i);
            land += soft_land_sun(e + 1.4 * vec3<f32>(cos(a), 0.0, sin(a))) / 3.0;
        }
        let soft = land * sea_cumulus_sun(e) * shower_sun(e);
        let flat_up = vec3<f32>(0.0, 1.0, 0.0);
        // Als Helligkeit, nicht je Kanal: bei tiefer Sonne wüchse sonst nur das Rot.
        let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
        let ratio = dot(water_light(e, flat_up, soft), luma) / max(dot(water_light(e, flat_up, sun), luma), 1e-4);
        let deep_enough = at_sea * smoothstep(0.02, 0.35, column) * select(0.0, 1.0, sw_on(SW_SUN));
        bed_color *= mix(1.0, clamp(ratio, 0.35, 3.5), deep_enough);
        // Der Wasserkörper bekommt auch im Kernschatten Licht von der Seite. Der Grund nicht: bei
        // tiefer Sonne leuchtete er dort rot.
        body_sun = mix(sun, mix(0.25, 1.0, land) * sea_cumulus_sun(e) * shower_sun(e), deep_enough);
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
    // Über tiefem Grund ist die offene See klarer als an der Küste: dunkler und blauer, das Türkis
    // bleibt dem Flachen.
    let abyss = at_sea * max(smoothstep(0.7, 3.2, column), max(1.0 - inside, 1.0 - step(1e-6, raw_depth)));
    body.scatter *= mix(vec3<f32>(1.0), vec3<f32>(0.70, 0.62, 0.86), abyss);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let light = water_light(e, up, body_sun);
    // `own` leuchtet ab der Oberfläche und bekommt gleich die Luft davor; der Grund
    // aus `scene_color` trägt seine schon (Anteil `ground`).
    var own = vec3<f32>(0.0);
    var ground = vec3<f32>(1.0);
    if (sw_on(SW_WATER_ABSORB)) {
        // Auch von oben sieht man die Wellen, obwohl das Wasser dort kaum spiegelt: Eine Flanke zur
        // Sonne hin lässt mehr Licht hinein, und durch den dünnen Kamm scheint es türkis heraus,
        // am stärksten gegen die Sonne.
        let facing_sun = clamp(1.0 - 2.6 * dot(w.slope, frame.sun_dir.xz) / max(frame.sun_dir.y, 0.25), 0.25, 2.2);
        let crest = at_sea * (w.crest + 2.5 * se.lift * se.on * near_shore);
        let against = pow(0.5 + 0.5 * dot(normalize(ray.xz + 1e-5), normalize(frame.sun_dir.xz + 1e-5)), 2.0);
        let deep = body.scatter * (light - water_sky(e)) * facing_sun * (1.0 + shoal) * tone + body.scatter * water_sky(e) * (1.0 + shoal) * tone
            + at_sea * vec3<f32>(0.002, 0.034, 0.032) * smoothstep(0.02, 0.42, crest) * (0.6 + 1.4 * against) * light;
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
    slope2 *= mix(1.0, sea_slope2(e.xz + 9.0 * bent) / SEA_SLOPE2_MEAN, 0.6 * at_sea);
    slope2 = mix(slope2, 0.00002 + min(w.variance, 0.2), calm);
    slope2 = max(slope2, 0.012 * river);
    let wavy = water_mirror(n, v, slope2);
    // Gestaltet: senkrecht gesehen spiegelte Wasser nur 2 %. Der Altarm soll auch von oben
    // sein Ufer zeigen, als Gegenpol zum Fluss.
    // Fließendes Wasser ist bis unter den Bildpunkt gekräuselt: Es spiegelt matter als die See.
    let f = mix(wavy.fresnel, 0.20 + 0.80 * wavy.fresnel, calm) * mix(1.0, 0.55, river) * (1.0 - 0.8 * veiled);
    let r = wavy.dir;
    if (sw_on(SW_WATER_REFLECT)) {
        var mirror = sky_radiance(r);
        if (sw_on(SW_WATER_TERRAIN_REFLECTION)) {
            // Schmale Bäche träfen nur ihre eigene Böschung: sie spiegeln das Mittel des
            // sichtbaren Himmels, sonst leuchteten sie im Schatten einer Wand.
            // Auch fern: Vom Bild des Ufers bliebe im Fluss nur ein Hauch.
            let wide = mix(1.0, smoothstep(0.05, 0.16, fe.w) * smoothstep(0.016, 0.008, footprint), river);
            mirror = vec3<f32>(0.0);
            if (wide > 0.0) {
                // In der Brandung spiegelt das Wasser kein Bild, nur einen Ton: sonst stünde
                // der Strand als sandfarbener Fleck in jeder Wellenfront.
                // Steil von oben spiegelt das Meer kaum ein Siebtel: dort genügt der Himmel,
                // Berge und Wolken im Spiegel sähe man nicht.
                let spread = max(wavy.spread, 0.45 * at_sea * se.on);
                // Die offene See nimmt dafür den Abstand zur Küste: `se.on` endet, wo die Simulation nicht mehr rechnet,
                // und dieser Rand wandert mit der Kamera. Auch Tümpel auf Meereshöhe sind `at_sea`, aber weiter
                // im Land nicht offen. Deltas kennt `coast` nur als Land, ihr Rand steht aber unter Wasser: Der Übergang
                // liegt hinter ihnen.
                let open_sea_share = at_sea * smoothstep(-1.3, -1.1, mix(4.0, coast.x, inside));
                // Der Verlauf ist breit: Wo die Öffnung auf kurzer Strecke enger wird, steht das als heller Ring um die Mündungen.
                let sea_spread = max(wavy.spread, 0.36 * at_sea * inside * smoothstep(12.0, 0.7, coast.x));
                let worth = select(1.0, 1.0 - at_sea * smoothstep(0.17, 0.10, f), sw_on(SW_WATER_LEAN));
                if (worth < 1.0) {
                    mirror = shower_sky(e, r, sky_radiance(r), spread) * (1.0 - worth);
                }
                if (worth > 0.0) {
                    mirror += mirror_radiance(e, r, spread, footprint, calm, open_sea_share, sea_spread) * worth;
                }
                mirror *= wide;
            }
            if (wide < 1.0) {
                mirror += terrain_sky_light(e, up) * (1.0 - wide);
            }
            // Kein Bild im Fluss, nur ein Ton davon: Einzeln traf jede kleine Welle entweder den
            // hellen Himmel oder die dunkle Wand, das stand als ausgeschnittene weiße Fläche da.
            mirror = mix(mirror, water_sky(e) * vec3<f32>(0.95, 0.98, 1.0), 0.72 * river);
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

    if (veiled > 0.0) {
        // Ein Fall ist kein Spiegel und kein tiefes Wasser: Zwischen den Strähnen steht nasser,
        // dunkler Fels, und zum Rand hin läuft beides ohne Kante in die Wand aus.
        let seen = mix(1.0, veil.edge, veiled);
        own *= seen * (1.0 - 0.93 * veiled);
        // Glanz des nassen Felsens dringt nicht durch das Wasser.
        bed_color = mix(bed_color, min(bed_color, 0.20 * water_sky(e)), veiled);
        ground = mix(ground, mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.64, 0.66), veil.edge), veiled);
    }
    foam = clamp(foam, 0.0, 1.0) * sw(SW_WATER_FOAM);
    if (foam > 0.0) {
        // Ballen mit eigenem Schatten; dünner Schaum ist ein Film, durch den das Wasser färbt.
        let puffy = normalize(vec3<f32>(-w.slope.x * 0.6 - 1.5 * foam_bump.x, 1.0, -w.slope.y * 0.6 - 1.5 * foam_bump.y));
        let solid = smoothstep(0.25, 0.9, foam);
        let white = mix(mix(vec3<f32>(0.58, 0.74, 0.76), vec3<f32>(0.72, 0.76, 0.76), river), vec3<f32>(0.88, 0.89, 0.87), solid) * mix(mix(0.62, 1.10, foam_bump.z), 1.0, river) * lace;
        let shine = water_light(e, puffy, sun);
        var lit = white * mix(1.0, 0.92 * froth_light, river) * mix(shine, white_balance(shine), 0.75 * river);
        if (veiled > 0.0) {
            // Der Vorhang steht: Er sieht nur den halben Himmel, seine Strähnen beschatten sich, und
            // gegen die Sonne leuchtet er durch, wo er dünn ist.
            let lean = clamp(at_fall, vec2<f32>(-4.0), vec2<f32>(4.0));
            let face = normalize(vec3<f32>(-lean.x, 1.0, -lean.y));
            let around = (terrain_sky_light(e, face) + terrain_bounce_light(e, face)) * sw(SW_SKY_LIGHT);
            let sunny = sun_light(e.y) * sun;
            let front = around + sunny * (0.25 + 0.75 * max(dot(face, frame.sun_dir.xyz), 0.0));
            // Gegen die Sonne leuchtet der Vorhang warm durch.
            let glow = 0.9 * sunny * pow(max(dot(ray, frame.sun_dir.xyz), 0.0), 4.0);
            lit = mix(lit, (white_balance(1.05 * front) + glow) * veil.shade, veiled);
        }
        own = mix(own, lit, foam * 0.94);
        ground *= 1.0 - foam * 0.94;
    }
    let air = air_between(e);
    // Ohne die Luft vor dem neu beleuchteten Grund würde das Flache im Dunst rot: Rot schluckt
    // das Wasser zuerst, der Dunst fehlte also nur in Grün und Blau.
    var color = bed_color * ground * mix(vec3<f32>(1.0), air.transmit, airless) + own * air.transmit
        + air.scatter * (1.0 - ground * (1.0 - airless));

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
    let moved = mix(vec3<f32>(se.v.x, 0.0, se.v.y) * max(river, se.on), veil.motion, veiled) * frame.time.y;
    // Reaktiv: Schaum und schnelles Wasser zeichnen sich jedes Bild neu.
    // Im Fluss und im Fall zieht das Muster mit `moved`: Der Verlauf darf ihm folgen, sonst stünde
    // das Weiß bei halber Auflösung in groben Bildpunkten da. Nicht weniger als hier: Ab etwa 0,2
    // sammelt das TAAU einzelne Proben, und deren Raster steht im bewegten Wasser.
    let restless = clamp(0.25 + 0.7 * foam + 0.5 * speed * max(river, se.on) + 0.3 * paw, 0.0, 1.0);
    let reactive = mix(restless, 0.29, river);
    o.surface = vec4<f32>(motion_between(e, e - moved), reactive, cover);
    // Alpha: zeitliche Verlässlichkeit für die Nachbearbeitung (1 ruhig, 0 reaktiv).
    o.color = vec4<f32>(mix(color_at(pix), color, cover), 1.0 - reactive * cover);
    return o;
}
