// Beleuchteter Kronenraum entlang eines Strahls.
#import "canopy.wgsl"
#import "trace.wgsl"
#import "light.wgsl"
#import "sky.wgsl"

struct Leaves { c: vec3f, tr: f32, t: f32 };

fn leaf_albedo(t: Tree, tint: f32, uv: vec2f) -> vec3f {
    if (tint < 0.12) { return vec3f(0.20, 0.155, 0.115); }
    let v = mix(0.62, 1.25, tint);
    if (t.kind > 7.5) {
        return mix(vec3f(0.085, 0.150, 0.080), vec3f(0.155, 0.205, 0.085), t.tone) * v;
    }
    var c = mix(vec3f(0.150, 0.245, 0.070), vec3f(0.300, 0.335, 0.100), t.tone * t.tone);
    // Wenige Bäume stehen schon in Herbstfarbe.
    c = mix(c, vec3f(0.56, 0.33, 0.07), smoothstep(0.975, 0.995, t.tone));
    return c * v;
}

fn canopy(ro: vec3f, rd: vec3f, tmin: f32, tmax: f32, cone: f32, jit: f32) -> Leaves {
    var o = Leaves(vec3f(0.0), 1.0, tmax);
    var w = walk_begin(ro, rd, tmin, tmax, 4u);
    let inv = safe_inv(rd);
    var budget = 160;
    let cs = dot(rd, W.sun);
    // Blätter: isotroper Anteil plus Durchleuchten gegen die Sonne.
    let ph = 1.0 / (4.0 * PI) * (0.75 + 1.4 * pow(sat(0.5 + 0.5 * cs), 6.0) + 0.45 * pow(sat(0.5 - 0.5 * cs), 3.0));
    var ws = 0.0; var wt = 0.0;
    for (var it = 0; it < 40; it++) {
        let c = walk_next(&w, ro, rd, &budget);
        if (!c.full || o.tr < 0.015) { break; }
        var g = grove(c.c, ro, inv, c.ta, c.tb, w.res);
        if (g.n == 0) { continue; }
        let fw = cone * c.ta;
        let lod = clamp(log2(max(fw / 0.0060, 1.0)), 0.0, 4.0);
        let ds = max(0.0085, 0.55 * fw);
        let n = clamp(i32(ceil((g.hi - g.lo) / ds)), 1, 24);
        let h = (g.hi - g.lo) / f32(n);
        let mid = ro + rd * (g.lo + 0.5 * (g.hi - g.lo));
        let uv = to_uv(mid.xz);
        let bh = bed_h(uv, 1.0);
        let sun = sun_e() * sun_terrain(mid);
        let e_sky = irradiance_air(mid, vec3f(0.0, 1.0, 0.0));
        let csun = textureSampleLevel(cansun, lin, uv, 0.0);
        let csky = textureSampleLevel(cansky, lin, uv, 0.0);
        for (var s = 0; s < n; s++) {
            let t = g.lo + (f32(s) + jit) * h;
            let p = ro + rd * t;
            var dens = 0.0; var a = vec3f(0.0); var q = vec2f(0.0);
            for (var k = 0; k < g.n; k++) {
                if (t < g.span[k].x || t > g.span[k].y) { continue; }
                let v = tree_sample(g.t[k], p, lod);
                dens += v.x; a += v.x * leaf_albedo(g.t[k], v.w, uv); q += v.x * v.yz;
            }
            if (dens < 0.004) { continue; }
            a /= dens; q /= dens;
            let tau = dens * TREE_SIGMA * h;
            let op = 1.0 - exp(-tau);
            let ts = q.x * layered(csun, p.y - bh);
            let vs = q.y * layered(csky, p.y - bh);
            // Mehrfachstreuung im Laub: zweite Oktave mit gedämpfter Verschattung.
            let l = a * (sun * (ts * ph + 0.5 * a * pow(max(ts, 1e-4), 0.4) / (4.0 * PI)) * $leaf_sun
                       + e_sky * (vs + 0.35 * a * sqrt(vs)) / PI * $leaf_sky);
            o.c += o.tr * op * l;
            ws += o.tr * op; wt += o.tr * op * t;
            o.tr *= 1.0 - op;
            if (o.tr < 0.015) { break; }
        }
    }
    if (ws > 0.0) { o.t = wt / ws; }
    if (o.tr < 0.015) { o.c /= 1.0 - o.tr; o.tr = 0.0; }
    return o;
}
