// Wind auf der Wiese: DIE Quelle für den Boden (passes/terrain/terrain.wgsl) und für Gras und
// Schilf davor (passes/vegetation/wind.wgsl). Beide fragen `wind_at` in derselben Höhe zur
// selben Zeit: an der Übergabe bei rund 21 Einheiten springt nichts.
#import "common/wind.wgsl"
#import "common/noise.wgsl"

// Höhe über Grund, in der die Wiese den Wind liest.
const MEADOW_WIND_HEIGHT: f32 = 0.02;

// Schimmern der Wiese, 0…1: Halme legen sich in Bahnen, feine Striche in
// Windrichtung, in Flecken, die an- und abschwellen und mit der Luft ziehen. Die Böe hebt es an,
// der Grundwind lässt es nie ganz ruhen. Bewusst ohne eigenen Stärke-Faktor: wie viel
// Böe, sagt allein `wind_at` (Schalter `wind_gust`). `px` Bildpunkt in Welt.
fn meadow_shimmer(xz: vec2<f32>, w: Wind, t: f32, px: f32) -> f32 {
    let along = dot(xz, WIND_DIR);
    let across = dot(xz, vec2<f32>(-WIND_DIR.y, WIND_DIR.x));
    let drift = 0.35 * WIND_FRONT_SPEED * t;
    let swell = vnoise(vec2<f32>((along - drift) * 0.30, across * 0.42));
    let lanes = mix(vnoise(vec2<f32>((along - 0.5 * drift) * 0.9, across * 6.0)), 0.5, smoothstep(0.04, 0.12, px));
    let fine = mix(vnoise(vec2<f32>(along * 2.2 - drift, across * 17.0)), 0.5, smoothstep(0.015, 0.045, px));
    let stroke = 0.40 + 0.75 * lanes + 0.45 * (fine - 0.5);
    let calm = 0.22 * min(w.mean, 1.2) * smoothstep(0.30, 0.80, swell);
    let gust = smoothstep(0.0, 1.0, w.gust) * mix(0.35, 1.0, smoothstep(0.25, 0.70, swell));
    return clamp((calm + gust) * stroke, 0.0, 1.0);
}

// Liegende Halme zeigen ihre glatte Seite: höchstens ein Viertel heller und eine Spur blasser,
// auf der fernen Wiese wie am einzelnen Halm (passes/vegetation/tree.wgsl).
fn meadow_laid(albedo: vec3<f32>, amount: f32) -> vec3<f32> {
    let shimmer = clamp(amount, 0.0, 1.0);
    let light = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    return mix(albedo, light * vec3<f32>(1.02, 1.06, 0.96), 0.20 * shimmer) * (1.0 + 0.25 * shimmer);
}
