// Akkumulation bei stehender Kamera und Ausgabe.
#import "common.wgsl"

@bind var hdr: texture_2d<f32>;
@bind var acc: texture_2d<f32>;
@bind var out_next: texture_storage_2d<rgba32float, write>;
@bind var out_ldr: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn accumulate(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    var c = textureLoad(hdr, g.xy, 0);
    if (any(c.rgb != c.rgb)) { c = vec4f(1.0, 0.0, 1.0, 1.0); }
    // Gewichtung nach Karis: helle Einzelwerte sollen Kanten nicht ausfransen.
    let w = select(1.0, 1.0 / (1.0 + lum(c.rgb)), $karis > 0.0);
    var a = vec4f(c.rgb * w, w);
    if (F.history > 0.0) { a += textureLoad(acc, g.xy, 0); }
    textureStore(out_next, g.xy, a);
}

fn agx(v: vec3f) -> vec3f {
    let m = mat3x3f(vec3f(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
                    vec3f(0.0784335999999992, 0.878468636469772, 0.0784336),
                    vec3f(0.0792237451477643, 0.0791661274605434, 0.879142973793104));
    var x = clamp(log2(max(m * v, vec3f(1e-10))), vec3f(-12.47393), vec3f(4.026069));
    x = (x + 12.47393) / 16.5;
    let x2 = x * x; let x4 = x2 * x2;
    x = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
    // Look: etwas Kontrast und Sättigung.
    x = pow(max(x, vec3f(0.0)), vec3f($contrast));
    let l = lum(x);
    x = l + (x - l) * $saturation;
    let i = mat3x3f(vec3f(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
                    vec3f(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
                    vec3f(-0.0990297440797205, -0.0989611768448433, 1.15107367264116));
    return i * x;   // Ergebnis steht schon in sRGB-Gamma
}

fn shown(c: vec2i) -> vec3f {
    let q = clamp(c, vec2i(0), vec2i(F.size) - 1);
    let a = textureLoad(acc, q, 0);
    return agx(a.rgb / max(a.w, 1e-6) * exp2($exposure));
}

@compute @workgroup_size(8, 8)
fn present(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let p = vec2i(g.xy);
    var c = shown(p);
    if ($sharpen > 0.0) {
        // Schärfen, auf die Spanne der Nachbarn begrenzt: keine Säume.
        let n = shown(p + vec2i(0, -1)); let s = shown(p + vec2i(0, 1));
        let e = shown(p + vec2i(1, 0)); let w = shown(p + vec2i(-1, 0));
        let lo = min(c, min(min(n, s), min(e, w))); let hi = max(c, max(max(n, s), max(e, w)));
        c = clamp(c + (c - 0.25 * (n + s + e + w)) * $sharpen, lo - 0.02, hi + 0.02);
    }
    let d = (ign(vec2f(g.xy), 0u) - 0.5) / 255.0;
    textureStore(out_ldr, g.xy, vec4f(sat3(c + d), 1.0));
}
