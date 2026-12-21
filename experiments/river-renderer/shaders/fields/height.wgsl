// Erzeuger von `height` und `height_minmax` (s. renderer/src/fields/height.rs).
#import "common/frame.wgsl"

@group(3) @binding(0) var src: texture_2d<f32>;
@group(3) @binding(1) var dst: texture_storage_2d<r32float, write>;
@group(3) @binding(2) var dst_minmax: texture_storage_2d<rg32float, write>;

fn load(c: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, clamp(c, vec2<i32>(0), vec2<i32>(textureDimensions(src)) - 1), 0);
}

fn catmull_rom(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * vec4<f32>(-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2);
}

// Stufe 0: Sim-Höhe × height_scale, bikubisch. Quelle und Ziel decken
// dasselbe Weltquadrat ab (Texelmitten-Konvention, `sim_uv`).
@compute @workgroup_size(8, 8)
fn cs_base(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(dst));
    let p = uv * vec2<f32>(textureDimensions(src)) - 0.5;
    let base = floor(p);
    let wx = catmull_rom(p.x - base.x);
    let wy = catmull_rom(p.y - base.y);
    var h = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            h += wx[i] * wy[j] * load(vec2<i32>(base) + vec2<i32>(i - 1, j - 1)).r;
        }
    }
    textureStore(dst, id.xy, vec4<f32>(h * frame.world.x, 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy) * 2;
    let s = load(c) + load(c + vec2<i32>(1, 0)) + load(c + vec2<i32>(0, 1)) + load(c + vec2<i32>(1, 1));
    textureStore(dst, id.xy, 0.25 * s);
}

// 2×2-Block plus ein Texel Rand: gilt damit auch für bilineares Lesen.
@compute @workgroup_size(8, 8)
fn cs_minmax_base(@builtin(global_invocation_id) id: vec3<u32>) {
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
    let c = vec2<i32>(id.xy) * 2;
    let a = load(c);
    let b = load(c + vec2<i32>(1, 0));
    let d = load(c + vec2<i32>(0, 1));
    let e = load(c + vec2<i32>(1, 1));
    let lo = min(min(a.x, b.x), min(d.x, e.x));
    let hi = max(max(a.y, b.y), max(d.y, e.y));
    textureStore(dst_minmax, id.xy, vec4<f32>(lo, hi, 0.0, 0.0));
}
