// Erzeuger von `height` und `height_minmax` (s. renderer/src/fields/height.rs).
#import "common/surface_coords.wgsl"
#import "common/channel.wgsl"
#import "common/aue.wgsl"
#import "common/noise.wgsl"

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

// Letzte Schritte jeder Fassung: Rippen, Senken und Altarme der Aue, dann schneidet
// sich das Gerinne ein. In dieser Reihenfolge hält `channel_carve` jede Rippe am Ufer
// zwischen Bett und Uferwall.
fn store(id: vec2<u32>, uv: vec2<f32>, h: f32) {
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    var y = h;
    if (sw_on(SW_AUE_RELIEF)) {
        // Rippen setzen stückweise aus: Hochwasser räumen sie, lückenlos läsen sie sich
        // als Jahresringe. Die Mittelform (Altarme, junge Flächen) bleibt.
        let a = aue_at(xz, 0.0);
        let gone = smoothstep(0.62, 0.36, vnoise(xz * 0.75 + 19.0));
        y += (aue_relief(xz) - 0.5 * a.amp * a.ridge * gone) * sw(SW_AUE_RELIEF);
    }
    textureStore(dst, id, vec4<f32>(channel_carve(y, xz), 0.0, 0.0, 0.0));
}

fn dst_uv(id: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(dst));
}

// Stufe 0 aus der Synthese (gleiche Auflösung).
@compute @workgroup_size(8, 8)
fn cs_copy(@builtin(global_invocation_id) id: vec3<u32>) {
    store(id.xy, dst_uv(id.xy), textureLoad(src, id.xy, 0).r);
}

// Stufe 0 ohne Synthese: die Sim-Fläche.
@compute @workgroup_size(8, 8)
fn cs_base(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = dst_uv(id.xy);
    store(id.xy, uv, sim_surface(uv));
}

// Nur Vergleich: Sim-Fläche plus Godots Verfeinerung (R · relief_height_code
// (0,2) + 0,5 = Zuschlag in Welt-Y).
@compute @workgroup_size(8, 8)
fn cs_godot(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = dst_uv(id.xy);
    store(id.xy, uv, sim_surface(uv) + (textureSampleLevel(relief, samp_linear, uv, 0.0).r - 0.5) / 0.2);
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
