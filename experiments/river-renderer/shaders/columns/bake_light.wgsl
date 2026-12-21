// Licht in Weltkoordinaten: Sonnenschatten und Strahlungsatlas.
#import "trace.wgsl"
#import "light.wgsl"
#import "sky.wgsl"

@bind var cangnd: texture_2d<f32>;
@bind var cansky: texture_2d<f32>;

@bind var out_sunmap: texture_storage_2d<rg32float, write>;
@bind var sum_r: texture_2d<f32>;
@bind var sum_g: texture_2d<f32>;
@bind var sum_b: texture_2d<f32>;
@bind var out_a_r: texture_storage_2d<rgba16float, write>;
@bind var out_a_g: texture_storage_2d<rgba16float, write>;
@bind var out_a_b: texture_storage_2d<rgba16float, write>;
@bind var psum_r: texture_3d<f32>;
@bind var psum_g: texture_3d<f32>;
@bind var psum_b: texture_3d<f32>;
@bind var out_p_r: texture_storage_3d<rgba16float, write>;
@bind var out_p_g: texture_storage_3d<rgba16float, write>;
@bind var out_p_b: texture_storage_3d<rgba16float, write>;
struct GiU { batch: u32, batches: u32, bounce: u32, pad: u32 };
@bind var<uniform> G: GiU;

// Schattenhöhe: ein Strahl zur Sonne, der bei jedem Treffer angehoben wird und
// weiterläuft. Übrig bleibt die Höhe, ab der die Säule frei steht.
@compute @workgroup_size(8, 8)
fn sun_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_sunmap));
    let l = W.sun.xz / length(W.sun.xz);
    let slope = W.sun.y / length(W.sun.xz);
    let res = f32(textureDimensions(pyr).x);
    let q0 = uv * res;
    let dq = l * res / W.span;
    let inv = 1.0 / dq;
    let pos = dq > vec2f(0.0);
    let nudge = select(vec2f(-1e-3), vec2f(1e-3), pos);
    let ahead = select(vec2i(0), vec2i(1), pos);
    let ex = max(-q0 * inv, (res - q0) * inv);
    let te = min(ex.x, ex.y);
    var best = -50.0;
    var dist = 0.0;
    var t = 1.5 * W.d;
    var lvl = 0u;
    for (var i = 0u; i < 512u && t < te; i++) {
        if (best + slope * t > W.top) { break; }
        let c = clamp(vec2i(floor(q0 + dq * t + nudge)), vec2i(0), vec2i(i32(res) - 1)) >> vec2u(lvl);
        let e = (vec2f((c + ahead) << vec2u(lvl)) - q0) * inv;
        let t1 = max(min(e.x, e.y), t + 1e-4);
        if (textureLoad(pyr, c, i32(lvl)).x - slope * t > best) {
            if (lvl > 0u) { lvl -= 1u; continue; }
            for (var k = 0; k < 2; k++) {
                let s = mix(t, t1, 0.25 + 0.5 * f32(k));
                let h = bed_h(uv + l * s / W.span, 0.0) - slope * s;
                if (h > best) { best = h; dist = s; }
            }
        }
        let ax = e.x <= e.y;
        if (((select(c.y, c.x, ax) & 1) == 1) == select(pos.y, pos.x, ax) && lvl < TOP_LEVEL) { lvl += 1u; }
        t = t1;
    }
    textureStore(out_sunmap, g.xy, vec4f(best, dist, 0.0, 0.0));
}

const PER: u32 = 12u;

// Gleiche Richtung für alle Texel eines Dispatches: kohärent und ohne Rauschen.
fn sphere_dir(k: u32, n: u32) -> vec3f {
    let y = 1.0 - (2.0 * f32(k) + 1.0) / f32(n);
    let a = f32(k) * 2.39996323;
    let r = sqrt(max(0.0, 1.0 - y * y));
    return vec3f(r * cos(a), y, r * sin(a));
}

fn gathered(o: vec3f, d: vec3f) -> vec3f {
    let h = trace(o, d, 0.0, 300.0, 0.05, SOLID_WATER);
    if (h.kind == MISS) {
        if (d.y > 0.0) { return sky(d, 2.0); }
        // Meer außerhalb: Himmel gespiegelt plus etwas Tiefenfarbe.
        return sky(vec3f(d.x, -d.y, d.z), 3.0) * (0.03 + 0.5 * pow(1.0 + d.y, 5.0)) + vec3f(0.004, 0.012, 0.02) * lum(sun_e());
    }
    let p = o + d * h.t;
    let uv = to_uv(p.xz);
    if (h.kind == WATER) {
        return sky(vec3f(d.x, -d.y, d.z), 3.0) * (0.03 + 0.6 * pow(1.0 - abs(d.y), 5.0)) + vec3f(0.006, 0.02, 0.024) * lum(sun_e());
    }
    let n = bed_normal(uv, 2.0);
    var e = sun_e() * max(dot(n, W.sun), 0.0) * sun_terrain(p) * textureSampleLevel(cangnd, lin, uv, 0.0).x;
    if (G.bounce > 0u) { e += irradiance(uv, n) * textureSampleLevel(cansky, lin, uv, 0.0).x; }
    return textureSampleLevel(albedo, lin, uv, 0.0).rgb * e / PI;
}

struct Sh { r: vec4f, g: vec4f, b: vec4f };
fn collect(p: vec3f, n: vec3f, use_n: bool) -> Sh {
    var s = Sh(vec4f(0.0), vec4f(0.0), vec4f(0.0));
    let total = PER * G.batches;
    for (var i = 0u; i < PER; i++) {
        let d = sphere_dir(i * G.batches + G.batch, total);
        if (use_n && dot(n, d) <= 0.02) { continue; }
        let l = gathered(p, d);
        let y = vec4f(0.282095, 0.488603 * d) * (4.0 * PI / f32(total));
        s.r += l.r * y; s.g += l.g * y; s.b += l.b * y;
    }
    return s;
}

@compute @workgroup_size(8, 8)
fn gi_atlas(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_a_r));
    let xz = from_uv(uv);
    var n = bed_normal(uv, 2.0);
    var y = bed_h(uv, 2.0);
    // Unter Wasser zählt, was auf den SPIEGEL fällt; die Auslöschung bis zum
    // Bett rechnet das Bild. Vom Bett aus träfe jeder Strahl sofort Wasser.
    let wl = water_h(uv);
    if (wl > y) { n = vec3f(0.0, 1.0, 0.0); y = wl; }
    let o = vec3f(xz.x, y, xz.y) + n * 0.05;
    var s = collect(o, n, true);
    if (G.batch > 0u) {
        s.r += textureLoad(sum_r, g.xy, 0); s.g += textureLoad(sum_g, g.xy, 0); s.b += textureLoad(sum_b, g.xy, 0);
    }
    textureStore(out_a_r, g.xy, s.r); textureStore(out_a_g, g.xy, s.g); textureStore(out_a_b, g.xy, s.b);
}

@compute @workgroup_size(4, 4, 4)
fn gi_probes(@builtin(global_invocation_id) g: vec3u) {
    let q = (vec3f(g) + 0.5) / vec3f(textureDimensions(out_p_r));
    let xz = from_uv(q.xz);
    // Sonden im Fels rücken an die Oberfläche ihrer Säule, sonst mischten sie Schwarz ein.
    let y = max(W.sea - 0.2 + q.y * (W.top - W.sea + 0.2), max(bed_h(q.xz, 3.0), W.sea) + 0.08);
    var s = collect(vec3f(xz.x, y, xz.y), vec3f(0.0, 1.0, 0.0), false);
    if (G.batch > 0u) {
        s.r += textureLoad(psum_r, g, 0); s.g += textureLoad(psum_g, g, 0); s.b += textureLoad(psum_b, g, 0);
    }
    textureStore(out_p_r, g, s.r); textureStore(out_p_g, g, s.g); textureStore(out_p_b, g, s.b);
}
