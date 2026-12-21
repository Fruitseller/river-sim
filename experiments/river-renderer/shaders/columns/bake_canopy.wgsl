// Baumslots, Kronen-Pyramide und Licht im Kronenraum.
#import "material.wgsl"
#import "canopy.wgsl"

@bind var src: texture_2d<f32>;
@bind var src3: texture_3d<f32>;
@bind var out_slots: texture_storage_2d<rgba32float, write>;
@bind var out_canpyr: texture_storage_2d<r32float, write>;
@bind var out_trees: texture_storage_3d<rgba8unorm, write>;
@bind var out_cangnd: texture_storage_2d<r8unorm, write>;
@bind var out_cansun: texture_storage_2d<rgba8unorm, write>;
@bind var out_cansky: texture_storage_2d<rgba8unorm, write>;

// Ob und welcher Baum hier steht, folgt nur aus Feldern und Hash.
@compute @workgroup_size(8, 8)
fn slot_bake(@builtin(global_invocation_id) g: vec3u) {
    let res = f32(textureDimensions(out_slots).x);
    let c = vec2i(g.xy);
    let r = hash32(c, 71u + u32(W.seed));
    let q = hash32(c, 113u + u32(W.seed));
    let o = vec2u(r.xy * 255.0);
    let uv = (vec2f(c) + 0.5 + (vec2f(o) / 255.0 - 0.5) * 0.7) / res;
    let xz = from_uv(uv);
    let b = textureSampleLevel(bio, lin, uv, 0.0);
    let s = textureSampleLevel(surface, lin, uv, 0.0);
    let ge = textureSampleLevel(geo, lin, uv, 0.0);
    let n = bed_normal(uv, 2.0);
    let slope = sqrt(1.0 - n.y * n.y) / n.y;
    let y = bed_h(uv, 0.0);
    let shore = textureSampleLevel(river_s, lin, uv, 0.0).x;
    let ra = textureSampleLevel(river_a, lin, uv, 0.0);
    let patch_ = n2(xz, 0.7, 0.02);
    // Bestand aus der Waldmaske, dazwischen Einzelbäume und Büsche nach Vegetation.
    var p = smoothstep(0.30, 0.75, b.x + 0.35 * (patch_.x - 0.5)) * 0.92;
    let open = b.y * (0.05 + 0.32 * smoothstep(0.55, 0.75, patch_.w)) * (1.0 - s.z);
    let lone = p < open;
    p = max(p, open);
    let room = max(shore - 0.09 * ra.w, 0.0);
    p *= smoothstep(1.9, 1.0, slope) * smoothstep(0.03, 0.07, room) * smoothstep(0.05, 0.16, y - W.sea) * (1.0 - smoothstep(0.2, 0.5, s.z));
    p *= 1.0 - smoothstep(0.35, 0.7, b.w);
    let wl = water_h(uv);
    if (wl > -50.0 && y < wl + 0.012) { p = 0.0; }
    if (r.z >= p * $trees) { textureStore(out_slots, c, vec4f(0.0)); return; }

    // Nadelwald oben und an steilen Hängen, Laub in Aue und Tal.
    let cold = smoothstep(9.3, 5.6, ge.w + 3.0 * (patch_.w - 0.45)) + 0.35 * smoothstep(0.4, 1.0, slope) - 0.4 * b.z;
    let conifer = q.x < cold;
    var h = select(mix(0.17, 0.30, q.y), mix(0.21, 0.42, q.y * q.y), conifer);
    // Baumgrenze: kleiner und krüppeliger.
    h *= mix(1.0, 0.55, smoothstep(3.5, 0.5, ge.w)) * mix(0.8, 1.1, patch_.x);
    var w = h * select(mix(0.44, 0.56, q.z), mix(0.34, 0.42, q.z), conifer);
    let bush = lone && hash22(c, 5u).x < 0.62;
    if (bush) { h *= 0.36; w = h * 1.15; }
    w = min(w, 1.28 / res * W.span);
    h = max(h, w * 0.55);
    let kind = u32(floor(hash22(c, 9u).x * 7.999)) + select(0u, 8u, conifer && !bush);
    let tone = u32(hash22(c, 12u).y * 255.0);
    let pack = o.x | (o.y << 8u) | (kind << 16u) | (tone << 20u);
    textureStore(out_slots, c, vec4f(bitcast<f32>(pack), y - 0.006, h, w));
}

@compute @workgroup_size(8, 8)
fn canpyr_base(@builtin(global_invocation_id) g: vec3u) {
    var m = -100.0;
    let top = vec2i(textureDimensions(slots)) - 1;
    for (var k = 0; k < 4; k++) {
        let s = textureLoad(slots, min(vec2i(g.xy) + vec2i(k & 1, k >> 1), top), 0);
        if (s.z > 0.0) { m = max(m, s.y + s.z); }
    }
    textureStore(out_canpyr, g.xy, vec4f(m, 0.0, 0.0, 0.0));
}
@compute @workgroup_size(8, 8)
fn canpyr_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = max(max(textureLoad(src, c, 0).x, textureLoad(src, c + vec2i(1, 0), 0).x), max(textureLoad(src, c + vec2i(0, 1), 0).x, textureLoad(src, c + vec2i(1, 1), 0).x));
    textureStore(out_canpyr, g.xy, vec4f(v, 0.0, 0.0, 0.0));
}
// Licht und Ton werden mit der Dichte gewichtet, sonst zöge leere Luft sie hoch.
@compute @workgroup_size(4, 4, 4)
fn trees_mip(@builtin(global_invocation_id) g: vec3u) {
    var v = vec4f(0.0); var w = 0.0;
    for (var k = 0; k < 8; k++) {
        let s = textureLoad(src3, vec3i(g) * 2 + vec3i(k & 1, (k >> 1) & 1, k >> 2), 0);
        let q = s.x + 1e-3;
        v += vec4f(s.x, s.yzw * q); w += q;
    }
    textureStore(out_trees, g, vec4f(v.x * 0.125, v.yzw / w));
}

@compute @workgroup_size(8, 8)
fn cangnd_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_cangnd));
    let xz = from_uv(uv);
    let y = max(bed_h(uv, 0.0), water_h(uv)) + 0.004;
    textureStore(out_cangnd, g.xy, vec4f(canopy_transmit(vec3f(xz.x, y, xz.y), W.sun, 0.0, 1.2, 0.012, 1.0)));
}

@compute @workgroup_size(8, 8)
fn cansun_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_cansun));
    let xz = from_uv(uv);
    let y = bed_h(uv, 1.0);
    var v = vec4f(0.0);
    for (var k = 0; k < 4; k++) {
        v[k] = canopy_transmit(vec3f(xz.x, y + 0.004 + CAN_H * f32(k) / 3.0, xz.y), W.sun, TREE_NEAR, 1.2, 0.02, 2.0);
    }
    textureStore(out_cansun, g.xy, v);
}

@compute @workgroup_size(8, 8)
fn cansky_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_cansky));
    let xz = from_uv(uv);
    let y = bed_h(uv, 2.0);
    var v = vec4f(0.0);
    for (var k = 0; k < 4; k++) {
        var s = 0.0; var w = 0.0;
        for (var i = 0; i < 12; i++) {
            let c = sqrt((f32(i) + 0.5) / 12.0);
            let a = f32(i) * 2.39996;
            let r = sqrt(1.0 - c * c);
            let d = vec3f(r * cos(a), c, r * sin(a));
            s += canopy_transmit(vec3f(xz.x, y + 0.01 + CAN_H * f32(k) / 3.0, xz.y), d, select(TREE_NEAR, 0.0, k == 0), 0.8, 0.025, 2.0);
            w += 1.0;
        }
        v[k] = s / w;
    }
    textureStore(out_cansky, g.xy, v);
}
