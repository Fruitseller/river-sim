// Licht aus dem Weltatlas lesen: Lichtsäulen (Sonne) und Strahlungsatlas.
#import "common.wgsl"
#import "clouds.wgsl"

@bind var sunmap: texture_2d<f32>;    // r Schattenhöhe (Welt-Y), g Abstand zum Verdecker
@bind var irr_r: texture_2d<f32>;     // SH-L1 der einfallenden Strahlung am Bett
@bind var irr_g: texture_2d<f32>;
@bind var irr_b: texture_2d<f32>;
@bind var prb_r: texture_3d<f32>;     // dasselbe als Gitter im Luftraum
@bind var prb_g: texture_3d<f32>;
@bind var prb_b: texture_3d<f32>;
@bind var albedo: texture_2d<f32>;    // mittlere Albedo des Betts

// Sichtbarer Anteil der Sonnenscheibe am Punkt p: Gelände und Wolken.
fn sun_terrain(p: vec3f) -> f32 {
    let s = textureSampleLevel(sunmap, lin, to_uv(p.xz), 0.0).xy;
    // Halbschatten: Scheibenradius × Verdeckerabstand, in der Höhe gemessen.
    let w = 0.008 + s.y * W.sun_w * $sun_soft / (W.sun.y * W.sun.y + 0.2);
    return smoothstep(-w, w, p.y - s.x + 0.006) * cloud_shadow(p);
}

fn sh_eval(r: vec4f, g: vec4f, b: vec4f, n: vec3f) -> vec3f {
    // Kosinus-Faltung: π·Y0·c0 + (2π/3)·Y1·c1.
    let k = vec4f(0.886227, 1.023327 * n);
    return max(vec3f(dot(r, k), dot(g, k), dot(b, k)), vec3f(0.0));
}
// Bestrahlungsstärke am Bett.
fn irradiance(uv: vec2f, n: vec3f) -> vec3f {
    return sh_eval(textureSampleLevel(irr_r, lin, uv, 0.0), textureSampleLevel(irr_g, lin, uv, 0.0), textureSampleLevel(irr_b, lin, uv, 0.0), n);
}
fn probe_uvw(p: vec3f) -> vec3f {
    let uv = to_uv(p.xz);
    return vec3f(uv.x, (p.y - W.sea + 0.2) / (W.top - W.sea + 0.2), uv.y);
}
fn irradiance_air(p: vec3f, n: vec3f) -> vec3f {
    let q = probe_uvw(p);
    return sh_eval(textureSampleLevel(prb_r, lin, q, 0.0), textureSampleLevel(prb_g, lin, q, 0.0), textureSampleLevel(prb_b, lin, q, 0.0), n);
}
