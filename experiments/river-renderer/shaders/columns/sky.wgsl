// Himmel: einmal gerechnet (Sonne steht fest), dann nur noch gelesen.
// Karte: u = Azimut, v = Höhe mit gedehntem Horizont.
#import "common.wgsl"

@bind var skymap: texture_2d<f32>;

fn sky_uv(d: vec3f) -> vec2f {
    let el = asin(clamp(d.y, -1.0, 1.0)) / (0.5 * PI);
    return vec2f(atan2(d.z, d.x) / (2.0 * PI) + 0.5, 0.5 - 0.5 * sign(el) * sqrt(abs(el)));
}
fn sky_dir(uv: vec2f) -> vec3f {
    let e = (0.5 - uv.y) * 2.0;
    let el = sign(e) * e * e * 0.5 * PI;
    let az = (uv.x - 0.5) * 2.0 * PI;
    return vec3f(cos(el) * cos(az), sin(el), cos(el) * sin(az));
}
fn sky(d: vec3f, lod: f32) -> vec3f {
    // Unter dem Horizont liegt Meer: für Strahlen gilt der Rand.
    let q = normalize(vec3f(d.x, max(d.y, 0.002), d.z));
    return textureSampleLevel(skymap, rep, sky_uv(q), lod).rgb;
}
fn sun_e() -> vec3f { return W.sun_rgb * $sun; }
fn sun_disc(d: vec3f) -> vec3f {
    let c = dot(d, W.sun);
    let r = W.sun_w * 1.6;
    return sun_e() * smoothstep(cos(r * 1.15), cos(r * 0.85), c) * 400.0;
}
