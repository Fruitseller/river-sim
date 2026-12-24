// Wind auf der Wiese: DIE Quelle für den Boden (passes/terrain/terrain.wgsl) und für Gras und
// Schilf davor (passes/vegetation/wind.wgsl). Beide fragen `wind_at` in derselben Höhe zur
// selben Zeit: an der Übergabe bei rund 21 Einheiten springt nichts.
#import "common/wind.wgsl"
#import "common/noise.wgsl"

// Höhe über Grund, in der die Wiese den Wind liest.
const MEADOW_WIND_HEIGHT: f32 = 0.02;

// Wellen im Gras, 0…1: kurze, geschwungene Züge quer zum Wind, die mit ihm über die Wiese laufen,
// auch wo gerade keine Böe zieht. Rauschen statt Fronten: nie eine Kante quer durchs Tal. Hängt nicht
// an `wind_flow`, ein neuer Weltstand verschiebt sie also nicht.
fn meadow_wave(xz: vec2<f32>, w: Wind, t: f32) -> f32 {
    let across = dot(xz, vec2<f32>(-WIND_DIR.y, WIND_DIR.x));
    let bow = 2.6 * (vnoise(xz * 0.23 + 31.0) - 0.5);
    let along = dot(xz, WIND_DIR) + bow - 0.58 * WIND_FRONT_SPEED * t;
    let n = 0.66 * vnoise(vec2<f32>(along * 0.62, across * 0.22)) + 0.34 * vnoise(vec2<f32>(along * 1.35 + 7.0, across * 0.47 + 3.0));
    return smoothstep(0.42, 0.74, n) * min(0.65 + 0.50 * w.mean, 1.25) * sw(SW_WIND_GUST) * (1.0 - 0.5 * w.shelter);
}

// Was die Halme umlegt: die Böe oder die Welle, je nachdem, was stärker ist.
fn meadow_push(xz: vec2<f32>, w: Wind, t: f32) -> f32 {
    return max(smoothstep(0.0, 0.55, w.gust), min(0.85 * meadow_wave(xz, w, t), 1.0));
}

// Schimmern der Wiese, 0…1: Halme legen sich in Bahnen, feine Striche in
// Windrichtung, in Flecken, die an- und abschwellen und mit der Luft ziehen. Die Böe hebt es an,
// der Grundwind lässt es nie ganz ruhen. Bewusst ohne eigenen Stärke-Faktor: wie viel
// Böe, sagt allein `wind_at` (Schalter `wind_gust`). `px` Bildpunkt in Welt.
fn meadow_shimmer(xz: vec2<f32>, w: Wind, t: f32, px: f32) -> f32 {
    let along = dot(xz, WIND_DIR);
    let across = dot(xz, vec2<f32>(-WIND_DIR.y, WIND_DIR.x));
    let drift = 0.35 * WIND_FRONT_SPEED * t;
    let swell = vnoise(vec2<f32>((along - drift) * 0.30, across * 0.42));
    let lanes = mix(vnoise(vec2<f32>((along - 0.12 * drift) * 0.9, across * 6.0)), 0.5, smoothstep(0.04, 0.12, px));
    let fine = mix(vnoise(vec2<f32>(along * 2.2 - 0.3 * drift, across * 17.0)), 0.5, smoothstep(0.015, 0.045, px));
    let stroke = 0.52 + 0.60 * lanes + 0.30 * (fine - 0.5);
    let calm = 0.22 * mix(0.6, 1.0, min(w.mean, 1.0)) * smoothstep(0.30, 0.80, swell);
    // Die meisten Böen sind schwach: schon eine mittlere legt die Halme weit um.
    let gust = meadow_push(xz, w, t) * mix(0.65, 1.0, smoothstep(0.25, 0.70, swell));
    // Aus der Übersicht sieht man keinen Halm mehr sich legen: dort trägt allein der Glanz den Wind.
    let far = mix(1.0, 2.0, smoothstep(0.005, 0.014, px));
    return clamp((calm + gust) * stroke * far, 0.0, 1.0);
}

// Liegende Halme zeigen ihre glatte Seite: bis zur Hälfte heller und eine Spur blasser,
// auf der fernen Wiese wie am einzelnen Halm (passes/vegetation/tree.wgsl).
fn meadow_laid(albedo: vec3<f32>, amount: f32) -> vec3<f32> {
    let shimmer = clamp(amount, 0.0, 1.0);
    let light = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    return mix(albedo, light * vec3<f32>(1.02, 1.10, 0.86), 0.20 * shimmer) * (0.88 + 0.62 * shimmer);
}
