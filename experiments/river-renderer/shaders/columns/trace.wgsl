// Der eine Tracer: hierarchisch durch die Max-Pyramide der Säulen.
#import "common.wgsl"
#import "shell.wgsl"

@bind var water: texture_2d<f32>;    // 2880²
@bind var pyr: texture_2d<f32>;      // r Bett, g Bett ∪ Wasser, b dazu Felsschale; 2880² + Mips

const MISS: u32 = 0u;
const BED: u32 = 1u;
const WATER: u32 = 2u;
const ROCK: u32 = 3u;

// Schichten, die ein Strahl sieht.
const SOLID_WATER: u32 = 1u;   // Bett und Wasseroberfläche (Primär, Spiegelung)
const SOLID: u32 = 0u;         // nur Bett (Schatten, unter Wasser)
// Ab dieser Pyramidenstufe verlöre das Halbieren Randspalten (2880 = 45 · 2⁶).
const TOP_LEVEL: u32 = 6u;

const MAX_ITER: u32 = 384u;

struct Hit { t: f32, kind: u32, iters: u32 };

fn water_h(uv: vec2f) -> f32 { return textureSampleLevel(water, lin, uv, 0.0).x; }

fn layer_h(uv: vec2f, lod: f32, layers: u32) -> f32 {
    let b = bed_h(uv, lod);
    if (layers == SOLID) { return b; }
    return max(b, water_h(uv));
}

// `cone`: Fußabdruck je Weglänge; bestimmt die Stufe, ab der ein Knoten Blatt ist.
fn trace(ro: vec3f, rd: vec3f, tmin: f32, tmax: f32, cone: f32, layers: u32) -> Hit {
    return march(ro, rd, tmin, tmax, cone, layers, false);
}

// `rocks`: Felsschale mitschneiden (nur Primärstrahl, der Rest sieht das Bett).
fn march(ro: vec3f, rd: vec3f, tmin: f32, tmax: f32, cone: f32, layers: u32, rocks: bool) -> Hit {
    let res = f32(textureDimensions(pyr).x);
    let k = res / W.span;
    let q0 = (ro.xz - W.org) * k;
    let small = abs(rd.xz) < vec2f(1e-9);
    let dq = select(rd.xz, vec2f(1e-9), small) * k;
    let inv = 1.0 / dq;
    let pos = dq > vec2f(0.0);

    // Eintritt in Inselquadrat und Höhenschicht.
    let a = (vec2f(0.0) - q0) * inv;
    let b = (vec2f(res) - q0) * inv;
    let n = min(a, b);
    let f = max(a, b);
    var t = max(tmin, max(n.x, n.y));
    var te = min(tmax, min(f.x, f.y));
    if (rd.y < 0.0) { t = max(t, (W.top - ro.y) / rd.y); }
    else if (rd.y > 0.0) { te = min(te, (W.top - ro.y) / rd.y); }
    if (t >= te) { return Hit(-1.0, MISS, 0u); }

    let nudge = select(vec2f(-1e-3), vec2f(1e-3), pos);
    let ahead = select(vec2i(0), vec2i(1), pos);
    let last = i32(res) - 1;
    let lod0 = log2(max(cone, 1e-9) / W.d);
    var lvl = 5u;
    var i = 0u;
    for (; i < MAX_ITER; i++) {
        let c = clamp(vec2i(floor(q0 + dq * t + nudge)), vec2i(0), vec2i(last)) >> vec2u(lvl);
        let e = (vec2f((c + ahead) << vec2u(lvl)) - q0) * inv;
        let t1 = max(min(e.x, e.y), t + 1e-6 * t);
        let node = textureLoad(pyr, c, i32(lvl))[select(layers, 2u, rocks)];
        if (ro.y + min(rd.y * t, rd.y * t1) <= node) {
            let lod = max(lod0 + log2(t + 1e-6), 0.0);
            if (f32(lvl) > lod) { lvl -= 1u; continue; }
            // Blatt: Fläche in drei Abschnitten, dann zweimal Regula Falsi.
            let tb = min(t1, te);
            if (rocks) {
                let a = shell_a(to_uv(ro.xz + rd.xz * 0.5 * (t + tb)));
                if (a > 0.004) {
                    let fw = cone * t;
                    let least = max(0.011, 0.8 * fw);
                    var lo = t;
                    var x = t;
                    for (var s = 0; s < 14; s++) {
                        let d = rock_sdf(ro + rd * x, fw);
                        if (d <= 0.0) {
                            var hi = x;
                            for (var b = 0; b < 4; b++) {
                                let m = 0.5 * (lo + hi);
                                if (rock_sdf(ro + rd * m, fw) <= 0.0) { hi = m; } else { lo = m; }
                            }
                            if (layers == SOLID_WATER && ro.y + rd.y * hi < water_h(to_uv(ro.xz + rd.xz * hi))) { break; }
                            return Hit(hi, ROCK, i);
                        }
                        if (x >= tb) { break; }
                        lo = x;
                        x = min(x + max(0.75 * d, least), tb);
                    }
                    if (layers == SOLID_WATER) {
                        // Wasser am Wandfuß.
                        let wl = water_h(to_uv(ro.xz + rd.xz * tb));
                        if (ro.y + rd.y * tb <= wl) { return Hit((wl - ro.y) / rd.y, WATER, i); }
                    }
                    if (t1 >= te) { break; }
                    let ax = e.x <= e.y;
                    if (((select(c.y, c.x, ax) & 1) == 1) == select(pos.y, pos.x, ax) && lvl < TOP_LEVEL) { lvl += 1u; }
                    t = t1;
                    continue;
                }
            }
            var s0 = t;
            var f0 = ro.y + rd.y * s0 - layer_h(to_uv(ro.xz + rd.xz * s0), lod, layers);
            if (f0 <= 0.0) { return finish(ro, rd, s0, lod, layers, i); }
            for (var s = 1; s <= 3; s++) {
                let s1 = mix(t, tb, f32(s) / 3.0);
                let f1 = ro.y + rd.y * s1 - layer_h(to_uv(ro.xz + rd.xz * s1), lod, layers);
                if (f1 <= 0.0) {
                    let sm = mix(s0, s1, f0 / (f0 - f1));
                    let fm = ro.y + rd.y * sm - layer_h(to_uv(ro.xz + rd.xz * sm), lod, layers);
                    var r = sm;
                    if (fm > 0.0) { r = mix(sm, s1, fm / (fm - f1)); } else { r = mix(s0, sm, f0 / (f0 - fm)); }
                    return finish(ro, rd, r, lod, layers, i);
                }
                s0 = s1; f0 = f1;
            }
        }
        if (t1 >= te) { break; }
        // Aufwärts, sobald der Schritt den Elternknoten verlässt.
        let axis_x = e.x <= e.y;
        let ci = select(c.y, c.x, axis_x);
        let fwd = select(pos.y, pos.x, axis_x);
        if (((ci & 1) == 1) == fwd && lvl < TOP_LEVEL) { lvl += 1u; }
        t = t1;
    }
    return Hit(-1.0, MISS, i);
}

fn finish(ro: vec3f, rd: vec3f, t: f32, lod: f32, layers: u32, iters: u32) -> Hit {
    var kind = BED;
    if (layers == SOLID_WATER) {
        let uv = to_uv(ro.xz + rd.xz * t);
        if (water_h(uv) >= bed_h(uv, lod)) { kind = WATER; }
    }
    return Hit(t, kind, iters);
}

// Meeresebene außerhalb des Inselquadrats.
fn sea_plane(ro: vec3f, rd: vec3f) -> f32 {
    if (rd.y >= -1e-5) { return -1.0; }
    return (W.sea - ro.y) / rd.y;
}

fn camera_ray(px: vec2f) -> vec3f {
    let ndc = vec2f(2.0, -2.0) * px / F.size + vec2f(-1.0, 1.0);
    return normalize((F.cam * vec4f(ndc * F.tan_half, -1.0, 0.0)).xyz);
}

fn bed_normal(uv: vec2f, lod: f32) -> vec3f {
    let e = exp2(max(lod, 0.0)) / W.fine;
    let dx = bed_h(uv + vec2f(e, 0.0), lod) - bed_h(uv - vec2f(e, 0.0), lod);
    let dz = bed_h(uv + vec2f(0.0, e), lod) - bed_h(uv - vec2f(0.0, e), lod);
    let s = 2.0 * e * W.span;
    return normalize(vec3f(-dx, s, -dz));
}
