// Der Himmel (linear, HDR): eine Tabelle aus derselben Streuung, die auch
// Sonnenfarbe, Himmelslicht und Luftperspektive speist (fields/light/luts.wgsl).
#import "common/light_fields.wgsl"

// Leuchtdichte des wolkenlosen Himmels in Richtung `dir`, ohne Sonnenscheibe.
// Unter dem Horizont: Dunst über dem Meer.
fn sky_radiance(dir: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(lut_sky, samp_linear, sky_view_uv(dir, frame.sun_dir.xyz), 0.0).rgb;
}

// Bestrahlung / π unter freiem Himmel (ohne Verdeckung durch Gelände) für eine
// Fläche mit Normale n.
fn sky_irradiance(n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(sh_irradiance(light_globals.sky_sh[0], n), sh_irradiance(light_globals.sky_sh[1], n),
        sh_irradiance(light_globals.sky_sh[2], n));
}

// Hof der Sonne, additiv: grobe Teilchen beugen das Licht in wenige Grad um die Scheibe. Die
// Himmelstabelle ist dafür zu grob, ohne ihn stünde die Sonne als Loch im Himmel.
fn sun_aureole(dir: vec3<f32>) -> vec3<f32> {
    let k = sw(SW_SUN_GLOW) * sw(SW_AIR_HAZE) / 0.15;
    let d = acos(clamp(dot(dir, frame.sun_dir.xyz), -1.0, 1.0));
    return frame.sun_color.rgb * k * (0.25 * exp(-d / 0.10) + 2.2 * exp(-d / 0.020));
}

// Sonnenscheibe samt Randverdunklung, additiv zu `sky_radiance`.
fn sun_disk(dir: vec3<f32>) -> vec3<f32> {
    let r = light_info.sun_disc.x;
    let d = acos(clamp(dot(dir, frame.sun_dir.xyz), -1.0, 1.0)) / r;
    if (d >= 1.0) {
        return vec3<f32>(0.0);
    }
    // Leuchtdichte = Bestrahlung / Raumwinkel, begrenzt für f16 und Bloom.
    let limb = 0.4 + 0.6 * sqrt(1.0 - d * d);
    return min(frame.sun_color.rgb / (r * r), vec3<f32>(2000.0)) * limb;
}
