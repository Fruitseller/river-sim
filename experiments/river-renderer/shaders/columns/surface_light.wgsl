// Beleuchtetes Bett, über und unter Wasser.
#import "material.wgsl"
#import "light.wgsl"
#import "sky.wgsl"
#import "canopy.wgsl"

fn d_ggx(nh: f32, a2: f32) -> f32 { return a2 / (PI * sq(nh * nh * (a2 - 1.0) + 1.0)); }

// `depth` = Wassersäule über dem Punkt, `sigma` = Auslöschung des Wassers.
fn shade_bed(p: vec3f, rd: vec3f, footprint: f32, depth: f32, sigma: vec3f) -> vec3f {
    let uv = to_uv(p.xz);
    let lod = max(log2(footprint / W.d), 0.0);
    let ng = bed_normal(uv, lod);
    let m = material(p, uv, lod, ng);
    let n = normalize(ng + m.bump);
    var e_sun = sun_e() * max(dot(n, W.sun), 0.0) * sun_terrain(p) * textureSampleLevel(cangnd, lin, uv, 0.0).x;
    var e_sky = irradiance(uv, n) * textureSampleLevel(cansky, lin, uv, 0.0).x;
    if (depth > 0.0) {
        e_sun *= exp(-sigma * depth * 1.15) * 0.95;
        e_sky *= exp(-sigma * depth * 1.3);
    }
    var c = m.albedo / PI * (e_sun + e_sky);
    if (depth <= 0.0) {
        let v = -rd;
        let hv = normalize(v + W.sun);
        let a = sq(m.rough);
        let f = 0.04 + 0.96 * pow(1.0 - sat(dot(hv, v)), 5.0);
        c += e_sun * f * d_ggx(sat(dot(n, hv)), a * a) * 0.25 / max(0.25, sat(dot(n, v)) + 0.1);
    }
    return c;
}

// Billig für Strahlen zweiter Ordnung: Albedo aus dem Atlas.
fn shade_far(p: vec3f, lod: f32) -> vec3f {
    let uv = to_uv(p.xz);
    let n = bed_normal(uv, max(lod, 1.0));
    let e = sun_e() * max(dot(n, W.sun), 0.0) * sun_terrain(p) + irradiance(uv, n);
    return textureSampleLevel(albedo, lin, uv, max(lod - 2.0, 0.0)).rgb / PI * e;
}
