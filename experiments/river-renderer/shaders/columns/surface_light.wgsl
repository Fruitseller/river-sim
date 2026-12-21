// Beleuchtetes Bett, über und unter Wasser.
#import "material.wgsl"
#import "light.wgsl"
#import "sky.wgsl"
#import "canopy.wgsl"

fn d_ggx(nh: f32, a2: f32) -> f32 { return a2 / (PI * sq(nh * nh * (a2 - 1.0) + 1.0)); }

// Sonnenglanz der trockenen Oberfläche, bezogen auf die Bestrahlungsstärke.
fn sun_gloss(m: Mat, n: vec3f, v: vec3f) -> f32 {
    let hv = normalize(v + W.sun);
    let r2 = sq(m.rough);
    let f = 0.04 + 0.96 * pow(1.0 - sat(dot(hv, v)), 5.0);
    return f * d_ggx(sat(dot(n, hv)), r2 * r2) * 0.25 / max(0.25, sat(dot(n, v)) + 0.1);
}

// `depth` = Wassersäule über dem Punkt, `sigma` = Auslöschung des Wassers.
fn shade_bed(p: vec3f, rd: vec3f, footprint: f32, depth: f32, sigma: vec3f, rock: bool) -> vec3f {
    let uv = to_uv(p.xz);
    let lod = max(log2(footprint / W.d), 0.0);
    let a = shell_a(uv);
    var ng: vec3f;
    var shade = 1.0; var ao = 1.0;
    let rocky = rock && a > 0.004;
    if (rocky) {
        ng = rock_normal(p, footprint);
        if (dot(ng, W.sun) > 0.0) { shade = rock_sun(p, ng, footprint); }
        ao = rock_ao(p, ng, footprint);
    } else { ng = bed_normal(uv, lod); }
    let m = material(p, uv, lod, ng);
    let n = normalize(ng + m.bump * select(1.0, 0.4, rocky));
    // Eine zurückspringende Lage liegt UNTER der Betthöhe ihrer Säule; die
    // Lichtsäule gilt erst dort, wo der Sonnenstrahl die Schale verlassen hat.
    let q = select(p, p + W.sun * 0.35, rocky);
    var e_sun = shade * sun_e() * max(dot(n, W.sun), 0.0) * sun_terrain(q) * textureSampleLevel(cangnd, lin, uv, 0.0).x;
    // An Wänden liegt der (x, z)-Atlas zu dicht; dort liest das Luftgitter.
    let steep = smoothstep(0.62, 0.38, ng.y);
    var e_sky = ao * mix(irradiance(uv, n), irradiance_air(p + ng * 0.25, n), steep) * textureSampleLevel(cansky, lin, uv, 0.0).x;
    if (depth > 0.0) {
        e_sun *= exp(-sigma * depth * 1.15) * 0.95;
        e_sky *= exp(-sigma * depth * 1.3);
    }
    var c = m.albedo / PI * (e_sun + e_sky);
    if (depth <= 0.0) { c += e_sun * sun_gloss(m, n, -rd); }
    return c;
}

// Billig für Strahlen zweiter Ordnung: Albedo aus dem Atlas.
fn shade_far(p: vec3f, lod: f32) -> vec3f {
    let uv = to_uv(p.xz);
    let n = bed_normal(uv, max(lod, 1.0));
    let e = sun_e() * max(dot(n, W.sun), 0.0) * sun_terrain(p) + irradiance(uv, n);
    return textureSampleLevel(albedo, lin, uv, max(lod - 2.0, 0.0)).rgb / PI * e;
}
