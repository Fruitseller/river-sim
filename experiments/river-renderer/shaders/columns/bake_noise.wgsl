// Kachelnde Rauschtexturen mit Mips: gefiltert statt je Pixel gerechnet.
#import "common.wgsl"

@bind var out_noise2: texture_storage_2d<rgba8unorm, write>;
@bind var out_noise3: texture_storage_3d<rgba8unorm, write>;
@bind var out_joints: texture_storage_2d<rgba8unorm, write>;
@bind var src: texture_2d<f32>;
@bind var src3: texture_3d<f32>;

fn h3(c: vec3i, per: i32, s: u32) -> vec3f {
    let q = ((c % per) + per) % per;
    return vec3f(pcg3(vec3u(q) + vec3u(s * 7919u, s * 104729u, s))) * (1.0 / 4294967296.0);
}
fn fade(f: vec3f) -> vec3f { return f * f * f * (f * (f * 6.0 - 15.0) + 10.0); }
fn perlin(p: vec3f, per: i32, s: u32) -> f32 {
    let i = vec3i(floor(p)); let f = fract(p); let u = fade(f);
    var c: array<f32, 8>;
    for (var k = 0; k < 8; k++) {
        let o = vec3i(k & 1, (k >> 1) & 1, k >> 2);
        c[k] = dot(h3(i + o, per, s) * 2.0 - 1.0, f - vec3f(o));
    }
    let a = mix(vec4f(c[0], c[2], c[4], c[6]), vec4f(c[1], c[3], c[5], c[7]), u.x);
    let b = mix(a.xz, a.yw, u.y);
    return mix(b.x, b.y, u.z);
}
// F1 und F2 des nächsten Zellkerns.
fn worley(p: vec3f, per: i32, s: u32) -> vec2f {
    let i = vec3i(floor(p)); let f = fract(p);
    var d = vec2f(9.0);
    for (var z = -1; z <= 1; z++) { for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
        let o = vec3i(x, y, z);
        let r = vec3f(o) + h3(i + o, per, s) - f;
        let q = dot(r, r);
        if (q < d.x) { d = vec2f(q, d.x); } else if (q < d.y) { d.y = q; }
    } } }
    return sqrt(d);
}
fn fbm3(p: vec3f, per: i32, oct: i32, s: u32) -> f32 {
    var a = 0.5; var f = 1; var r = 0.0;
    for (var k = 0; k < oct; k++) { r += a * perlin(p * f32(f), per * f, s + u32(k)); f *= 2; a *= 0.5; }
    return r;
}

// r fBm, g Zellen F1, b feines Korn, a Grat-Rauschen.
@compute @workgroup_size(8, 8)
fn noise2_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_noise2));
    let a = fbm3(vec3f(uv * 6.0, 0.37), 6, 7, 1u);
    let b = worley(vec3f(uv * 24.0, 0.5), 24, 2u);
    let c = fbm3(vec3f(uv * 90.0, 0.71), 90, 3, 3u);
    var ridge = 0.0; var amp = 0.5; var f = 1;
    for (var k = 0; k < 6; k++) { ridge += amp * (1.0 - 2.2 * abs(perlin(vec3f(uv * 5.0 * f32(f), 0.13), 5 * f, 9u + u32(k)))); f *= 2; amp *= 0.5; }
    textureStore(out_noise2, g.xy, vec4f(a * 0.9 + 0.5, b.x, c * 0.9 + 0.5, ridge));
}

// r fBm, g Zellen F1, b F2 − F1 (Klüfte), a feines fBm.
@compute @workgroup_size(4, 4, 4)
fn noise3_bake(@builtin(global_invocation_id) g: vec3u) {
    let p = (vec3f(g) + 0.5) / vec3f(textureDimensions(out_noise3));
    let w = worley(p * 6.0, 6, 21u);
    textureStore(out_noise3, g, vec4f(fbm3(p * 4.0, 4, 5, 20u) * 0.9 + 0.5, w.x, w.y - w.x, fbm3(p * 16.0, 16, 3, 30u) * 0.9 + 0.5));
}

// Kluftnetz im Grundriss: r Abstand zur Kluft, g Zufallswert je Block; ba feiner.
fn block_cells(p: vec2f, per: i32, s: u32) -> vec2f {
    let i = vec2i(floor(p)); let f = fract(p);
    var d = vec2f(9.0); var id = 0.0;
    for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
        let o = vec2i(x, y);
        let h = h3(vec3i(i + o, 0), per, s);
        // Kantennorm zwischen Raute und Quadrat: eckige Blöcke statt Waben.
        let r = abs(vec2f(o) + 0.15 + 0.7 * h.xy - f);
        let q = max(r.x, r.y) + 0.35 * min(r.x, r.y);
        if (q < d.x) { d = vec2f(q, d.x); id = h.z; } else if (q < d.y) { d.y = q; }
    } }
    return vec2f(sat((d.y - d.x) * 1.6), id);
}
@compute @workgroup_size(8, 8)
fn joints_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_joints));
    textureStore(out_joints, g.xy, vec4f(block_cells(uv * 16.0, 16, 51u), block_cells(uv * 48.0, 48, 52u)));
}
@compute @workgroup_size(8, 8)
fn joints_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = textureLoad(src, c, 0) + textureLoad(src, c + vec2i(1, 0), 0) + textureLoad(src, c + vec2i(0, 1), 0) + textureLoad(src, c + vec2i(1, 1), 0);
    textureStore(out_joints, g.xy, v * 0.25);
}

@compute @workgroup_size(8, 8)
fn noise2_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = textureLoad(src, c, 0) + textureLoad(src, c + vec2i(1, 0), 0) + textureLoad(src, c + vec2i(0, 1), 0) + textureLoad(src, c + vec2i(1, 1), 0);
    textureStore(out_noise2, g.xy, v * 0.25);
}
@compute @workgroup_size(4, 4, 4)
fn noise3_mip(@builtin(global_invocation_id) g: vec3u) {
    var v = vec4f(0.0);
    for (var k = 0; k < 8; k++) { v += textureLoad(src3, vec3i(g) * 2 + vec3i(k & 1, (k >> 1) & 1, k >> 2), 0); }
    textureStore(out_noise3, g, v * 0.125);
}
