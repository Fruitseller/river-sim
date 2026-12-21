// Licht auf eine Fläche: EINE Stelle für Licht-Pass, Forward-Flächen (Meer,
// Wasser, Gischt) und Luft. Platzhalter ohne Schatten; `world` ist für
// Schatten und Lichtfelder schon dabei.
#import "common/sky.wgsl"

fn sun_visibility(world: vec3<f32>) -> f32 {
    return 1.0;
}

// Bestrahlung / π: mit der Albedo multipliziert ergibt das die Leuchtdichte
// (Godots Konvention: `sun_energy` enthält das π).
fn irradiance(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var e = vec3<f32>(0.0);
    if (sw_on(SW_SUN)) {
        e += frame.sun_color.rgb * max(dot(n, frame.sun_dir.xyz), 0.0) * sun_visibility(world);
    }
    if (sw_on(SW_SKY_LIGHT)) {
        e += sky_irradiance(n);
    }
    return e;
}

fn fresnel_water(cos_v: f32) -> f32 {
    return 0.02 + 0.98 * pow(1.0 - clamp(cos_v, 0.0, 1.0), 5.0);
}
