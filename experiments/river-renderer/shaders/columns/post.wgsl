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
    c.a = 1.0;
    // Gewichtung nach Karis: helle Einzelwerte sollen Kanten nicht ausfransen.
    let w = select(1.0, 1.0 / (1.0 + lum(c.rgb)), $karis > 0.0);
    var a = vec4f(c.rgb * w, w);
    if (F.history > 0.0) { a += textureLoad(acc, g.xy, 0); }
    textureStore(out_next, g.xy, a);
}

fn ycc(c: vec3f) -> vec3f { return vec3f(0.25 * c.r + 0.5 * c.g + 0.25 * c.b, 0.5 * (c.r - c.b), -0.25 * c.r + 0.5 * c.g - 0.25 * c.b); }
fn rgb(c: vec3f) -> vec3f { return vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z); }
// Zeitfilter im gestauchten Raum: ein Glanzpunkt soll nicht das Mittel bestimmen.
fn squash(c: vec3f) -> vec3f { return c / (1.0 + lum(c)); }
fn unsquash(c: vec3f) -> vec3f { return c / max(1.0 - lum(c), 1e-3); }

fn history(uv: vec2f) -> vec3f {
    // Catmull-Rom mit fünf bilinearen Lesezugriffen (Jimenez 2016).
    let p = uv * F.size; let c = floor(p - 0.5) + 0.5; let f = p - c;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f)); let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f)); let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = (c - 1.0) / F.size; let t3 = (c + 2.0) / F.size; let t12 = (c + w2 / w12) / F.size;
    var s = vec4f(0.0);
    s += vec4f(textureSampleLevel(acc, lin, vec2f(t12.x, t0.y), 0.0).rgb, 1.0) * w12.x * w0.y;
    s += vec4f(textureSampleLevel(acc, lin, vec2f(t0.x, t12.y), 0.0).rgb, 1.0) * w0.x * w12.y;
    s += vec4f(textureSampleLevel(acc, lin, t12, 0.0).rgb, 1.0) * w12.x * w12.y;
    s += vec4f(textureSampleLevel(acc, lin, vec2f(t3.x, t12.y), 0.0).rgb, 1.0) * w3.x * w12.y;
    s += vec4f(textureSampleLevel(acc, lin, vec2f(t12.x, t3.y), 0.0).rgb, 1.0) * w12.x * w3.y;
    return max(s.rgb / s.a, vec3f(0.0));
}

// Bewegte Kamera: Reprojektion über den exakten Treffer, Vorgeschichte auf die
// Streuung der Nachbarn begrenzt.
@compute @workgroup_size(8, 8)
fn taa(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    let p = vec2i(g.xy);
    var m1 = vec3f(0.0); var m2 = vec3f(0.0);
    var near = 1e9; var sum = vec3f(0.0); var ws = 0.0;
    for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
        let s = textureLoad(hdr, clamp(p + vec2i(x, y), vec2i(0), vec2i(F.size) - 1), 0);
        let c = ycc(squash(max(s.rgb, vec3f(0.0))));
        m1 += c; m2 += c * c;
        near = min(near, s.a);
        // Der Abtastpunkt liegt im Bild versetzt: zurückgewichtet auf die Pixelmitte.
        let o = vec2f(f32(x), f32(y)) + F.jitter;
        let w = exp(-2.2 * dot(o, o));
        sum += c * w; ws += w;
    } }
    m1 /= 9.0; m2 /= 9.0;
    let sd = sqrt(max(m2 - m1 * m1, vec3f(0.0))) * $taa_clip;
    let cur = sum / ws;
    let ndc = vec2f(2.0, -2.0) * (vec2f(g.xy) + 0.5) / F.size + vec2f(-1.0, 1.0);
    let rd = normalize((F.cam * vec4f(ndc * F.tan_half, -1.0, 0.0)).xyz);
    let q = F.prev_view_proj * vec4f(F.pos + rd * near, 1.0);
    let uv = q.xy / q.w * vec2f(0.5, -0.5) + 0.5;
    var out_ = cur;
    if (F.history > 0.0 && q.w > 0.0 && all(uv > vec2f(0.0)) && all(uv < vec2f(1.0))) {
        let h = ycc(squash(history(uv)));
        let d = (h - m1) / max(sd, vec3f(1e-5));
        let k = max(abs(d.x), max(abs(d.y), abs(d.z)));
        let hc = select(h, m1 + (h - m1) / k, k > 1.0);
        out_ = mix(hc, cur, $taa_alpha);
    }
    textureStore(out_next, g.xy, vec4f(unsquash(max(rgb(out_), vec3f(0.0))), 1.0));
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
