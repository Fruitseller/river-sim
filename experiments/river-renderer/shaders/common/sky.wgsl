// Platzhalter-Himmelsmodell (linear, HDR), gelesen vom Himmel-Pass und vom
// Himmelslicht im Licht-Pass. Ersetzt die Atmosphäre später an EINER Stelle.
#import "common/frame.wgsl"

fn sky_radiance(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, -1.0, 1.0);
    let zenith = vec3<f32>(0.18, 0.36, 0.75);
    let horizon = vec3<f32>(0.62, 0.74, 0.88);
    let ground = vec3<f32>(0.30, 0.30, 0.30);
    let t = pow(max(up, 0.0), 0.45);
    var c = mix(horizon, zenith, t);
    if (up < 0.0) {
        c = mix(horizon, ground, min(-up * 4.0, 1.0));
    }
    // Aufhellung zur Sonne hin (grob Mie).
    let mu = max(dot(dir, frame.sun_dir.xyz), 0.0);
    c += frame.sun_color.rgb * 0.25 * pow(mu, 8.0);
    return c;
}

// Mittleres Himmelslicht auf eine Fläche mit Normale n (Hemisphäre, grob).
fn sky_irradiance(n: vec3<f32>) -> vec3<f32> {
    let up = sky_radiance(vec3<f32>(0.0, 1.0, 0.0));
    let side = sky_radiance(normalize(vec3<f32>(1.0, 0.1, 0.0)));
    let down = vec3<f32>(0.12, 0.11, 0.10);
    let t = n.y * 0.5 + 0.5;
    return mix(down, mix(side, up, t), t);
}
