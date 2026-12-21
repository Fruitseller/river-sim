// Kachelbares Volumenrauschen für Nebel (später Wolken): r = weiche Ballen
// (Perlin-artig, mit Worley ausgehöhlt), g/b = Worley in zwei Feinheiten,
// a = fBm. Einmal gerechnet.
@group(3) @binding(0) var noise_out: texture_storage_3d<rgba8unorm, write>;

fn hash3(p: vec3<i32>, period: i32) -> vec3<f32> {
    let q = vec3<u32>(((p % period) + period) % period);
    var h = q * vec3<u32>(1597334677u, 3812015801u, 2798796415u);
    let n = (h.x ^ h.y ^ h.z) * vec3<u32>(1597334677u, 3812015801u, 2798796415u);
    return vec3<f32>(n >> vec3<u32>(8u)) / 16777215.0;
}

fn value(p: vec3<f32>, period: i32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var sum = 0.0;
    for (var k = 0; k < 8; k++) {
        let c = vec3<i32>(k & 1, (k >> 1u) & 1, (k >> 2u) & 1);
        let w = mix(1.0 - u, u, vec3<f32>(c));
        // Gradientenrauschen.
        let g = hash3(i + c, period) * 2.0 - 1.0;
        sum += w.x * w.y * w.z * dot(g, f - vec3<f32>(c));
    }
    return clamp(0.5 + 0.9 * sum, 0.0, 1.0);
}

fn worley(p: vec3<f32>, period: i32) -> f32 {
    let i = vec3<i32>(floor(p));
    var best = 1.0;
    for (var k = 0; k < 27; k++) {
        let c = i + vec3<i32>(k % 3, (k / 3) % 3, k / 9) - 1;
        best = min(best, distance(vec3<f32>(c) + hash3(c, period), p));
    }
    return 1.0 - best;
}

fn fbm(p: vec3<f32>, period: i32) -> f32 {
    return (value(p, period) + 0.5 * value(p * 2.0, period * 2) + 0.25 * value(p * 4.0, period * 4)) / 1.75;
}

fn worley_fbm(p: vec3<f32>, period: i32) -> f32 {
    return 0.625 * worley(p, period) + 0.25 * worley(p * 2.0, period * 2) + 0.125 * worley(p * 4.0, period * 4);
}

@compute @workgroup_size(4, 4, 4)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = (vec3<f32>(id) + 0.5) / vec3<f32>(textureDimensions(noise_out));
    let base = fbm(p * 4.0, 4);
    let w = worley_fbm(p * 4.0, 4);
    let billow = clamp((base - (w - 1.0) * 0.35 - 0.35) / 0.75, 0.0, 1.0);
    textureStore(noise_out, id, vec4<f32>(billow, w, worley_fbm(p * 8.0, 8), base));
}
