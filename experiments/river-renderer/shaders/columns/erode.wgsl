// Verstärkung des Reliefs: Stream-Power-Einschnitt auf dem Feingitter.
//
// Die Sim kennt nur 0,16-Einheiten-Zellen. Hier läuft dieselbe Physik
// (Einschnitt ∝ √Einzugsgebiet · Gefälle, implizit gelöst) kurz auf 2-, 4- und
// 8-facher Auflösung weiter. Danach zieht `erode_bind` die großräumige Höhe auf
// den Sim-Stand zurück: Form der Sim, Rinnen und Grate aus der Verstärkung.
#import "common.wgsl"
#import "terrain_base.wgsl"

@bind var state: texture_2d<f32>;      // Höhe, Einzugsgebiet, Σ Abflussgewichte
@bind var low: texture_2d<f32>;
@bind var out_state: texture_storage_2d<rgba32float, write>;
@bind var out_low: texture_storage_2d<rgba32float, write>;

// Wie stark hier verstärkt wird: Fels und steile Hänge ja, Aue und Ufer nein.
fn erodibility(uv: vec2f) -> f32 {
    let s = textureSampleLevel(surface, lin, uv, 0.0);
    let slope = macro_slope(uv);
    let shore = textureSampleLevel(river_s, lin, uv, 0.0).x;
    let still_ = base_cubic(uv) - W.sea;
    let hard = s.w;
    // In echten Wänden arbeitet die Felsschale (Bänke, Klüfte), nicht die Rinne.
    return smoothstep(0.12, 0.7, slope) * mix(1.0, 0.35, smoothstep(2.2, 4.5, slope)) * (0.55 + 0.45 * s.y) * mix(1.35, 0.65, hard)
         * smoothstep(0.0, 0.25, shore) * smoothstep(0.02, 0.25, still_);
}

@compute @workgroup_size(8, 8)
fn erode_init(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_state));
    let xz = from_uv(uv);
    let e = erodibility(uv);
    let warp = vec2f(gnoise(xz * 0.9, 5u), gnoise(xz * 0.9, 6u)) * 0.35;
    let h = base_cubic(uv) + e * $erode_noise * (fbm2((xz + warp) * 1.1, 6u, 11u) + 0.35 * abs(gnoise((xz + warp) * 3.1, 17u)));
    textureStore(out_state, g.xy, vec4f(h, 1.0, 0.0, e));
}

// Nächstfeinere Stufe: kubisch hochgerechnet plus etwas neues Rauschen.
@compute @workgroup_size(8, 8)
fn erode_up(@builtin(global_invocation_id) g: vec3u) {
    let dim = vec2f(textureDimensions(out_state));
    let uv = (vec2f(g.xy) + 0.5) / dim;
    let e = erodibility(uv);
    let freq = dim.x / W.span;
    let s = textureSampleLevel(state, lin, uv, 0.0);
    let h = s.x + e * 0.35 / freq * gnoise(from_uv(uv) * freq * 0.23, u32(dim.x));
    textureStore(out_state, g.xy, vec4f(h, s.y * 4.0, 0.0, e));
}

const OFF = array<vec2i, 8>(vec2i(1, 0), vec2i(-1, 0), vec2i(0, 1), vec2i(0, -1), vec2i(1, 1), vec2i(-1, 1), vec2i(1, -1), vec2i(-1, -1));

@compute @workgroup_size(8, 8)
fn erode_step(@builtin(global_invocation_id) g: vec3u) {
    let dim = vec2i(textureDimensions(state));
    let c = vec2i(g.xy);
    let s = textureLoad(state, c, 0);
    let dx = W.span / f32(dim.x);
    var low_h = s.x; var low_d = 1.0;
    var steep = 0.0;
    var area = 1.0;
    var sum = 0.0;
    var lap = 0.0;
    for (var k = 0; k < 8; k++) {
        let n = textureLoad(state, clamp(c + OFF[k], vec2i(0), dim - 1), 0);
        let dist = select(1.41421, 1.0, k < 4);
        let grad = (s.x - n.x) / dist;
        if (grad > steep) { steep = grad; low_h = n.x; low_d = dist; }
        // Gewicht ∝ Gefälle⁴: fast D8, aber stetig.
        if (grad > 0.0) { sum += sq(sq(grad / dx)); }
        else if (n.z > 0.0) { area += n.y * sq(sq(grad / dx)) / n.z; }
        if (k < 4) { lap += n.x - s.x; }
    }
    // Implizit: h bleibt über dem Empfänger, egal wie groß der Schritt ist.
    let a = min(area, 4000.0);
    let k = s.w * $erode_k * sqrt(a) * dx * 25.6 / low_d;
    var h = (s.x + k * low_h) / (1.0 + k);
    h += s.w * $erode_diff * lap;
    textureStore(out_state, c, vec4f(h, area, sum, s.w));
}

// Tiefpass der Abweichung vom Sim-Stand, viertelaufgelöst.
@compute @workgroup_size(8, 8)
fn erode_diff(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_low));
    let e = 0.25 / vec2f(textureDimensions(out_low));
    var h = 0.0;
    for (var k = 0; k < 4; k++) {
        h += textureSampleLevel(state, lin, uv + e * vec2f(f32(k & 1) * 2.0 - 1.0, f32(k >> 1) * 2.0 - 1.0), 0.0).x;
    }
    textureStore(out_low, g.xy, vec4f(base_cubic(uv) - h * 0.25, 0.0, 0.0, 0.0));
}

fn blur(g: vec2u, axis: vec2f) -> vec4f {
    let dim = vec2f(textureDimensions(low));
    let uv = (vec2f(g) + 0.5) / dim;
    var s = 0.0; var w = 0.0;
    for (var k = -8; k <= 8; k++) {
        let q = exp(-sq(f32(k) / 4.0));
        s += q * textureSampleLevel(low, lin, uv + axis * f32(k) / dim, 0.0).x;
        w += q;
    }
    return vec4f(s / w, 0.0, 0.0, 0.0);
}
@compute @workgroup_size(8, 8)
fn blur_x(@builtin(global_invocation_id) g: vec3u) { textureStore(out_low, g.xy, blur(g.xy, vec2f(1.0, 0.0))); }
@compute @workgroup_size(8, 8)
fn blur_y(@builtin(global_invocation_id) g: vec3u) { textureStore(out_low, g.xy, blur(g.xy, vec2f(0.0, 1.0))); }

@compute @workgroup_size(8, 8)
fn erode_bind(@builtin(global_invocation_id) g: vec3u) {
    let dim = vec2f(textureDimensions(out_state));
    let uv = (vec2f(g.xy) + 0.5) / dim;
    var s = textureLoad(state, g.xy, 0);
    let b = base_cubic(uv);
    // Grate nicht über den Sim-Stand heben: weich gekappt.
    let up = s.x + textureSampleLevel(low, lin, uv, 0.0).x - b;
    let cap = 0.05 + 0.10 * s.w;
    s.x = b + select(up, cap * (1.0 - exp(-up / cap)), up > 0.0);
    textureStore(out_state, g.xy, s);
}
