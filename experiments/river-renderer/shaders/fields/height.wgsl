// Erzeuger von `height` und `height_minmax` (s. renderer/src/fields/height.rs).
#import "common/surface_coords.wgsl"
#import "common/channel.wgsl"
#import "common/aue.wgsl"
#import "common/noise.wgsl"
#import "generated/delta.wgsl"

// Deltas (scene/src/channel/delta.rs): x Höhe über dem Meer mal Deckung, y Deckung; ein Texel ohne.
@group(1) @binding(18) var delta_field: texture_2d<f32>;

@group(3) @binding(0) var src: texture_2d<f32>;
@group(3) @binding(1) var dst: texture_storage_2d<r32float, write>;
@group(3) @binding(2) var dst_minmax: texture_storage_2d<rg32float, write>;
@group(3) @binding(3) var relief: texture_2d<f32>;

fn load(c: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, clamp(c, vec2<i32>(0), vec2<i32>(textureDimensions(src)) - 1), 0);
}

fn catmull_rom(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * vec4<f32>(-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2);
}

// Sim-Höhe × height_scale, bikubisch, begrenzt auf die vier umgebenden Zellen:
// Catmull-Rom schwingt an Stufen sonst um 7 % über (Lippen an Klippen, Land
// unter dem Meeresspiegel am Wandfuß). Quelle und Ziel decken dasselbe
// Weltquadrat ab (Texelmitten-Konvention, `sim_uv`).
fn sim_surface(uv: vec2<f32>) -> f32 {
    let p = uv * vec2<f32>(textureDimensions(src)) - 0.5;
    let base = floor(p);
    let wx = catmull_rom(p.x - base.x);
    let wy = catmull_rom(p.y - base.y);
    var h = 0.0;
    var lo = 1e9;
    var hi = -1e9;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let v = load(vec2<i32>(base) + vec2<i32>(i - 1, j - 1)).r;
            h += wx[i] * wy[j] * v;
            if (i == 1 || i == 2) && (j == 1 || j == 2) {
                lo = min(lo, v);
                hi = max(hi, v);
            }
        }
    }
    return clamp(h, lo, hi) * frame.world.x;
}

// Letzte Schritte jeder Fassung: Uferwälle, Senken und Altarme der Aue, dann schneidet
// sich das Gerinne ein. In dieser Reihenfolge hält `channel_carve` jeden Wall am Ufer
// zwischen Bett und Uferwall. `unit`: Welt je Einheit von `src`.
fn store(id: vec2<u32>, uv: vec2<f32>, h: f32, unit: f32) {
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    textureStore(dst, id, vec4<f32>(channel_carve(h + aue_relief(xz) * sw(SW_AUE_RELIEF) + delta_relief(xz, uv, h, unit) * sw(SW_DELTA_RELIEF), xz), 0.0, 0.0, 0.0));
}

// Eine Mündung schüttet die Sim als ebene Platte knapp über dem Meer auf, mit steilem Rand: von oben ein glattes Oval.
// In Wirklichkeit ist sie von Rinnen zerteilt, dazwischen liegen Bänke und flache Lagunen. Vor einem Fluss sind es seine
// Arme (`delta_field`), sonst ein Muster (`plate_relief`).
fn delta_relief(xz: vec2<f32>, uv: vec2<f32>, h: f32, unit: f32) -> f32 {
    if (textureDimensions(delta_field).x == 1u) {
        return plate_relief(xz, uv, h, unit);
    }
    let form = delta_form(uv);
    if (form.y >= 0.999) {
        return form.x / form.y - (h - frame.grid.w);
    }
    return plate_relief(xz, uv, h, unit) * (1.0 - form.y) + form.x - form.y * (h - frame.grid.w);
}

// Höhe über dem Meer mal Deckung, Deckung. Als kubischer B-Spline aus vier Abgriffen: Bilinear zeichneten sich die Texel an
// den schmalen Bänken als Treppen ab.
fn delta_form(uv: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(delta_field));
    let at = uv * size - 0.5;
    let f = fract(at);
    let g = 1.0 - f;
    let first = (g * g * g + 4.0 + 3.0 * f * f * (f - 2.0)) / 6.0;
    let low = (floor(at) - 0.5 + (4.0 + 3.0 * f * f * (f - 2.0)) / (6.0 * first)) / size;
    let high = (floor(at) + 1.5 + f * f * f / (6.0 * (1.0 - first))) / size;
    let row_low = mix(delta_tap(vec2<f32>(high.x, low.y)), delta_tap(low), first.x);
    let row_high = mix(delta_tap(high), delta_tap(vec2<f32>(low.x, high.y)), first.x);
    return mix(row_high, row_low, first.y);
}

fn delta_tap(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(delta_field, samp_linear, uv, 0.0).rg;
}

// Ortsfestes Muster aus Rinnen, Bänken und Lagunen für Platten ohne Fluss. Eine wachsende legt es nach und nach frei.
fn plate_relief(xz: vec2<f32>, uv: vec2<f32>, h: f32, unit: f32) -> f32 {
    let up = h - frame.grid.w;
    // Nur so weit, wie das Meer reicht (`plate` in scene/src/channel/still.rs): Hinter einem Strandwall blieben die
    // Lagunen sonst trocken.
    let reached = smoothstep(-0.05, -0.005, water_level_at(xz) - frame.grid.w);
    if (up < -0.6 || up > 2.0 * DELTA_HIGH || reached == 0.0) {
        return 0.0;
    }
    // Wie viel ringsum zur Platte gehört und wie viel höher liegt: Hinter einem Strand steigt das Land an.
    var flat_ = 0.0;
    var high = 0.0;
    for (var k = 0; k < 16; k++) {
        let a = 2.399963 * f32(k);
        let off = vec2<f32>(cos(a), sin(a)) * DELTA_REACH * sqrt((f32(k) + 0.5) / 16.0) / frame.field_rect.w;
        let v = textureSampleLevel(src, samp_linear, uv + off, 0.0).r * unit - frame.grid.w;
        flat_ += smoothstep(-0.05, -0.01, v) * (1.0 - smoothstep(DELTA_HIGH, 1.6 * DELTA_HIGH, v));
        high += smoothstep(1.4 * DELTA_HIGH, 2.2 * DELTA_HIGH, v);
    }
    let on = reached * smoothstep(DELTA_SHARE.x, DELTA_SHARE.y, flat_ / 16.0) * (1.0 - smoothstep(0.3, 2.0, high))
        * smoothstep(-0.6, -0.25, up) * (1.0 - smoothstep(DELTA_HIGH, 2.0 * DELTA_HIGH, up));
    if (on == 0.0) {
        return 0.0;
    }
    let warp = vec2<f32>(fbm(xz * 0.9 + 5.1, 3), fbm(xz * 0.9 + 41.7, 3)) - 0.5;
    let q = xz + 0.9 * warp;
    let way = abs(fbm(q * 0.55 + 19.0, 2) - 0.5);
    let side = abs(fbm(q * 1.5 + 71.0, 2) - 0.5);
    let channels = max(1.0 - smoothstep(0.012, 0.085, way), 0.9 * (1.0 - smoothstep(0.010, 0.080, side)));
    // Zum Rand hin greift das Meer in Buchten ein, sonst bliebe der Umriss ein Oval.
    let rim = 1.0 - smoothstep(0.55, 0.95, flat_ / 16.0);
    let low = smoothstep(0.55, 0.68, fbm(q * 0.8 + 113.0, 3) + 0.04 * rim);
    let bars = fbm(q * 3.0 + 7.0, 3) - 0.18;
    return on * (0.08 * bars - 0.11 * channels - (0.09 + 0.10 * rim) * low);
}

fn dst_uv(id: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(dst));
}

// Stufe 0 aus der Synthese (gleiche Auflösung).
@compute @workgroup_size(8, 8)
fn cs_copy(@builtin(global_invocation_id) id: vec3<u32>) {
    store(id.xy, dst_uv(id.xy), textureLoad(src, id.xy, 0).r, 1.0);
}

// Stufe 0 ohne Synthese: die Sim-Fläche.
@compute @workgroup_size(8, 8)
fn cs_base(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = dst_uv(id.xy);
    store(id.xy, uv, sim_surface(uv), frame.world.x);
}

// Nur Vergleich: Sim-Fläche plus Godots Verfeinerung (R · relief_height_code
// (0,2) + 0,5 = Zuschlag in Welt-Y).
@compute @workgroup_size(8, 8)
fn cs_godot(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = dst_uv(id.xy);
    store(id.xy, uv, sim_surface(uv) + (textureSampleLevel(relief, samp_linear, uv, 0.0).r - 0.5) / 0.2, frame.world.x);
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(dst))) {
        return;  // Stufen unter 8 Texeln: die Arbeitsgruppe ragt hinaus
    }
    let c = vec2<i32>(id.xy) * 2;
    let s = load(c) + load(c + vec2<i32>(1, 0)) + load(c + vec2<i32>(0, 1)) + load(c + vec2<i32>(1, 1));
    textureStore(dst, id.xy, 0.25 * s);
}

// 2×2-Block plus ein Texel Rand: gilt damit auch für bilineares Lesen.
@compute @workgroup_size(8, 8)
fn cs_minmax_base(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(dst_minmax))) {
        return;
    }
    let c = vec2<i32>(id.xy) * 2;
    var lo = 1e30;
    var hi = -1e30;
    for (var j = -1; j < 3; j++) {
        for (var i = -1; i < 3; i++) {
            let h = load(c + vec2<i32>(i, j)).r;
            lo = min(lo, h);
            hi = max(hi, h);
        }
    }
    textureStore(dst_minmax, id.xy, vec4<f32>(lo, hi, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn cs_minmax_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(dst_minmax))) {
        return;
    }
    let c = vec2<i32>(id.xy) * 2;
    let a = load(c);
    let b = load(c + vec2<i32>(1, 0));
    let d = load(c + vec2<i32>(0, 1));
    let e = load(c + vec2<i32>(1, 1));
    let lo = min(min(a.x, b.x), min(d.x, e.x));
    let hi = max(max(a.y, b.y), max(d.y, e.y));
    textureStore(dst_minmax, id.xy, vec4<f32>(lo, hi, 0.0, 0.0));
}
