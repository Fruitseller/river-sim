// Referenz: Pfadverfolgung je Pixel durch dieselben Säulen, Materialien und
// Bäume. Nichts kommt aus dem Lichtatlas; damit misst die Differenz genau
// dessen Näherungen. Luftperspektive wie im Echtzeitbild (nicht Gegenstand).
#import "surface_light.wgsl"
#import "canopy_shade.wgsl"
#import "water.wgsl"
#import "air.wgsl"

@bind var out_hdr: texture_storage_2d<rgba16float, write>;
@bind var out_ghit: texture_storage_2d<rgba32float, write>;

const LEAF: u32 = 4u;

fn cosine_dir(n: vec3f) -> vec3f {
    let u = rnd2();
    let r = sqrt(u.x); let a = 2.0 * PI * u.y;
    return normalize(onb(n) * vec3f(r * cos(a), r * sin(a), sqrt(max(1.0 - u.x, 1e-4))));
}
fn sun_sample() -> vec3f {
    let u = rnd2();
    let r = sqrt(u.x) * W.sun_w * $sun_soft; let a = 2.0 * PI * u.y;
    return normalize(W.sun + onb(W.sun) * vec3f(r * cos(a), r * sin(a), 0.0));
}
fn sun_visible(p: vec3f) -> f32 {
    let d = sun_sample();
    let h = march(p, d, 0.0, 60.0, 1e-5, SOLID, $shell > 0.0);
    if (h.kind != MISS) { return 0.0; }
    return canopy_transmit(p, d, 0.0, 1.5, 0.010, 0.0) * cloud_shadow(p);
}

struct Collide { t: f32, albedo: vec3f, hit: bool };

// Erster Stoß im Laub: optische Dicke gegen eine Zufallsschwelle.
fn canopy_collide(ro: vec3f, rd: vec3f, tmax: f32, cone: f32) -> Collide {
    var w = walk_begin(ro, rd, 0.0, tmax, 2u);
    let inv = safe_inv(rd);
    var budget = 220;
    let want = -log(max(1.0 - rnd(), 1e-7));
    var tau = 0.0;
    for (var it = 0; it < 96; it++) {
        let c = walk_next(&w, ro, rd, &budget);
        if (!c.full) { break; }
        var g = grove(c.c, ro, inv, c.ta, c.tb, w.res);
        if (g.n == 0) { continue; }
        let fw = cone * c.ta;
        let lod = clamp(log2(max(fw / 0.0060, 1.0)), 0.0, 4.0);
        let n = clamp(i32(ceil((g.hi - g.lo) / max(0.0055, 0.4 * fw))), 1, 32);
        let h = (g.hi - g.lo) / f32(n);
        for (var s = 0; s < n; s++) {
            let t = g.lo + (f32(s) + rnd()) * h;
            var dens = 0.0; var a = vec3f(0.0);
            for (var k = 0; k < g.n; k++) {
                if (t < g.span[k].x || t > g.span[k].y) { continue; }
                let v = tree_sample(g.t[k], ro + rd * t, lod);
                dens += v.x; a += v.x * leaf_albedo(g.t[k], v.w, vec2f(0.0));
            }
            tau += dens * TREE_SIGMA * h;
            if (tau >= want && dens > 0.0) { return Collide(t, a / dens, true); }
        }
    }
    return Collide(tmax, vec3f(0.0), false);
}

fn leaf_phase(c: f32) -> f32 {
    return 1.0 / (4.0 * PI) * (0.75 + 1.4 * pow(sat(0.5 + 0.5 * c), 6.0) + 0.45 * pow(sat(0.5 - 0.5 * c), 3.0));
}

@compute @workgroup_size(8, 8)
fn reference(@builtin(global_invocation_id) g: vec3u) {
    if (any(vec2f(g.xy) >= F.size)) { return; }
    seed_rng(g.xy, F.index);
    let first = camera_ray(vec2f(g.xy) + rnd2());
    var ro = F.pos;
    var rd = first;
    var thr = vec3f(1.0);
    var sum = vec3f(0.0);
    var depth0 = 1e6;
    var kind0 = 0.0;
    let bounces = i32($ref_bounces);
    for (var b = 0; b <= bounces; b++) {
        let cone = select(0.02, F.pixel, b == 0);
        var far = 1e4;
        let ts = sea_plane(ro, rd);
        if (ts > 0.0 && any(abs(to_uv(ro.xz + rd.xz * ts) - 0.5) > vec2f(0.5))) { far = ts; }
        var h = march(ro, rd, 0.0, far, cone, SOLID_WATER, $shell > 0.0);
        if (h.kind == MISS && ts > 0.0) { h.t = ts; h.kind = WATER; }
        let leaf = canopy_collide(ro, rd, select(200.0, h.t, h.kind != MISS), cone);
        if (leaf.hit) { h.t = leaf.t; h.kind = LEAF; }
        if (b == 0) { kind0 = f32(h.kind); if (h.kind != MISS) { depth0 = h.t; } }
        if (h.kind == MISS) {
            sum += thr * sky(rd, 0.0);
            if (b == 0) { sum += sun_disc(rd); }
            break;
        }
        let p = ro + rd * h.t;
        let uv = to_uv(p.xz);
        if (h.kind == LEAF) {
            let vis = sun_visible(p);
            sum += thr * leaf.albedo * sun_e() * vis * leaf_phase(dot(rd, W.sun));
            let u = rnd2();
            let y = 1.0 - 2.0 * u.x; let r = sqrt(max(1.0 - y * y, 0.0)); let a = 2.0 * PI * u.y;
            let nd = vec3f(r * cos(a), y, r * sin(a));
            thr *= leaf.albedo * leaf_phase(dot(rd, nd)) * 4.0 * PI;
            ro = p; rd = nd;
            continue;
        }
        if (h.kind == WATER) {
            let fw = select(0.05, F.pixel * h.t / sqrt(max(-rd.y, 0.02)), b == 0);
            let bd = water_body(p, uv, fw);
            // Feine Wellen unterhalb des Pixels als zufällige Neigung; aus vier
            // Kandidaten nach sichtbarer Fläche gewählt, abgewandte fallen weg.
            var n = vec3f(0.0, 1.0, 0.0);
            var total = 0.0;
            for (var k = 0; k < 4; k++) {
                let e = sqrt(-log(max(rnd(), 1e-6)) * bd.waves.var_); let ea = 2.0 * PI * rnd();
                let s = bd.waves.slope + e * vec2f(cos(ea), sin(ea));
                let cand = normalize(vec3f(-s.x, 1.0, -s.y));
                let area = max(dot(cand, -rd), 0.0) / cand.y;
                total += area;
                if (rnd() * total < area) { n = cand; }
            }
            if (rnd() < bd.foam) {
                sum += thr * vec3f(0.80, 0.84, 0.86) / PI * sun_e() * max(dot(n, W.sun), 0.0) * sun_visible(p + vec3f(0.0, 0.003, 0.0));
                thr *= vec3f(0.80, 0.84, 0.86);
                ro = p + vec3f(0.0, 0.003, 0.0); rd = cosine_dir(vec3f(0.0, 1.0, 0.0));
                continue;
            }
            let c = max(dot(n, -rd), 0.02);
            if (rnd() < fresnel(c)) {
                var r = reflect(rd, n);
                r.y = max(r.y, 0.01);
                ro = p + vec3f(0.0, 0.003, 0.0); rd = normalize(r);
                continue;
            }
            // Unter Wasser: Bett suchen, sonst Streufarbe des Wasserkörpers.
            let rf = refract(rd, n, 0.75);
            var len = 12.0;
            var hb = Hit(-1.0, MISS, 0u);
            if (all(abs(uv - 0.5) < vec2f(0.4999))) { hb = trace(p - vec3f(0.0, 0.001, 0.0), rf, 0.0, 6.0, cone * 2.0, SOLID); }
            if (hb.kind != MISS) { len = hb.t; }
            let tr = exp(-bd.sigma * len);
            let pick = lum(tr);
            if (hb.kind == MISS || rnd() > pick) {
                thr *= bd.color * (1.0 - tr) / max(1.0 - pick, 1e-3);
                let o = p + vec3f(0.0, 0.003, 0.0);
                sum += thr / PI * sun_e() * W.sun.y * sun_visible(o);
                ro = o; rd = cosine_dir(vec3f(0.0, 1.0, 0.0));
                continue;
            }
            thr *= tr / max(pick, 1e-3);
            let q = p - vec3f(0.0, 0.001, 0.0) + rf * hb.t;
            let d = max(p.y - q.y, 1e-3);
            let quv = to_uv(q.xz);
            let lod = max(log2((fw + cone * len) / W.d), 0.0);
            let ng = bed_normal(quv, lod);
            let m = material(q, quv, lod, ng);
            let nb = normalize(ng + m.bump);
            let up = vec3f(q.x, p.y + 0.003, q.z);
            sum += thr * m.albedo / PI * sun_e() * max(dot(nb, W.sun), 0.0) * exp(-bd.sigma * d * 1.15) * 0.95 * caustic(q, d, fw) * sun_visible(up);
            let nd = cosine_dir(nb);
            if (nd.y <= 0.05) { break; }
            thr *= m.albedo * exp(-bd.sigma * d / nd.y);
            ro = up; rd = nd;
            continue;
        }
        // Boden und Fels.
        let fw = select(0.03, F.pixel * h.t, b == 0);
        let lod = max(log2(fw / W.d), 0.0);
        let a = shell_a(uv);
        var ng: vec3f;
        let rocky = h.kind == ROCK && a > 0.004;
        if (rocky) { ng = rock_normal(p, fw); } else { ng = bed_normal(uv, lod); }
        let m = material(p, uv, lod, ng);
        let n = normalize(ng + m.bump * select(1.0, 0.4, rocky));
        let o = p + ng * (0.004 + 0.3 * fw);
        let nl = dot(n, W.sun);
        if (nl > 0.0) { sum += thr * (m.albedo / PI + sun_gloss(m, n, -rd)) * sun_e() * nl * sun_visible(o); }
        thr *= m.albedo;
        ro = o; rd = cosine_dir(n);
        if (dot(rd, ng) <= 0.0) { break; }
    }
    // Einzelne Ausreißer kappen, sonst brauchte die Mittelung ein Vielfaches.
    sum = min(sum, vec3f(60.0));
    var c = through_air(sum, F.pos, first, depth0, rnd());
    // Wolken wie im Echtzeitbild; verglichen wird das Licht auf den Flächen.
    let up = sky(vec3f(0.0, 1.0, 0.0), 6.0);
    let cl = clouds(F.pos, first, depth0, rnd(), up * 1.6, up * 0.5 + vec3f(0.02, 0.03, 0.035), sun_e());
    if (cl.tr < 1.0) { c = mix(through_air(cl.c / (1.0 - cl.tr), F.pos, first, cl.t, rnd()), c, cl.tr); }
    textureStore(out_hdr, g.xy, vec4f(c, 1.0));
    textureStore(out_ghit, g.xy, vec4f(depth0, kind0, 0.0, 0.0));
}
