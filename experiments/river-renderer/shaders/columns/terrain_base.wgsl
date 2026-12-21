// Sim-Höhe auf beliebiger Auflösung lesen (nur Bakes).
#import "common.wgsl"

@bind var base: texture_2d<f32>;       // 720², Welt-Y
@bind var surface: texture_2d<f32>;    // Bewuchs, freier Fels, Schnee, Härte
@bind var river_s: texture_2d<f32>;    // half², Abstand zur Uferlinie

fn base_at(c: vec2i) -> f32 { return textureLoad(base, clamp(c, vec2i(0), vec2i(textureDimensions(base)) - 1), 0).x; }

fn cr(t: f32) -> vec4f {
    let t2 = t * t; let t3 = t2 * t;
    return 0.5 * vec4f(-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2);
}

// Kubisch interpoliert, gegen Überschwinger auf die 2×2-Umgebung geklemmt.
fn base_cubic(uv: vec2f) -> f32 {
    let p = uv * vec2f(textureDimensions(base)) - 0.5;
    let i = vec2i(floor(p));
    let f = p - floor(p);
    let wx = cr(f.x); let wy = cr(f.y);
    var r = 0.0; var lo = 1e9; var hi = -1e9;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let h = base_at(i + vec2i(x - 1, y - 1));
            r += h * wx[x] * wy[y];
            if (x > 0 && x < 3 && y > 0 && y < 3) { lo = min(lo, h); hi = max(hi, h); }
        }
    }
    let m = 0.15 * (hi - lo);
    return clamp(r, lo - m, hi + m);
}

// Steigung über ±2 Sim-Zellen: der Hang, nicht die Rinne.
fn macro_slope(uv: vec2f) -> f32 {
    let e = 2.0 / vec2f(textureDimensions(base));
    let dx = textureSampleLevel(base, lin, uv + vec2f(e.x, 0.0), 0.0).x - textureSampleLevel(base, lin, uv - vec2f(e.x, 0.0), 0.0).x;
    let dz = textureSampleLevel(base, lin, uv + vec2f(0.0, e.y), 0.0).x - textureSampleLevel(base, lin, uv - vec2f(0.0, e.y), 0.0).x;
    return length(vec2f(dx, dz)) / (2.0 * e.x * W.span);
}
