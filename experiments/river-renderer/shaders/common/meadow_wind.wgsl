// Böe auf der Wiese: DIE Quelle für die ferne Wiese (passes/terrain/terrain.wgsl) und für
// Gras, Schilf und Kronen davor (passes/vegetation/wind.wgsl). Beide fragen `wind_at`
// zur selben Zeit und nehmen dieselbe Kurve: an der Übergabe zum echten Gras springt nichts.
#import "common/wind.wgsl"
#import "common/noise.wgsl"

// Höhe über Grund, in der die Wiese den Wind liest.
const MEADOW_WIND_HEIGHT: f32 = 0.02;
// Silber der Halme (0,5, `center.w` in passes/vegetation/library.rs) mal dem Mittel über ihre Höhe (0,75).
const MEADOW_SILVER: f32 = 0.375;

// Blitz 0…1: die Vorderkante leuchtet auf und klingt ab, ein Rest bleibt, solange die Böe weht.
fn meadow_flash(w: Wind) -> f32 {
    return 0.20 * w.gust + 0.80 * wind_edge(w);
}

// Seidiger Strich in Windrichtung, Mittel 1. `px` Bildpunkt in Welt: fern bleibt das Mittel.
fn meadow_silk(xz: vec2<f32>, dir: vec2<f32>, px: f32) -> f32 {
    let q = vec2<f32>(dot(xz, dir) * 0.7, dot(xz, vec2<f32>(-dir.y, dir.x)) * 4.5);
    return mix(0.6 + 0.8 * vnoise(q), 1.0, smoothstep(0.05, 0.20, px));
}

// Zuschlag der Ferne: dort ist jeder Halm liegen geblieben, den die Nähe einzeln zeigt, und der
// Streifen muss gegen das Muster einer ganzen Landschaft bestehen. Vorn steht echtes Gras: 1.
fn meadow_far(px: f32) -> f32 {
    return mix(1.0, 3.4, smoothstep(0.011, 0.024, px));
}

// Liegende Halme zeigen ihre glatte Seite: heller und silbriger, je stärker die Böe. Der Ton
// bleibt grün, sonst läge ein Schleier darüber.
fn meadow_laid(albedo: vec3<f32>, flash: f32) -> vec3<f32> {
    let sheen = clamp(MEADOW_SILVER * flash, 0.0, 0.6);
    let light = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    return mix(albedo, light * vec3<f32>(1.02, 1.06, 0.96), 0.9 * sheen) * (1.0 + 2.6 * sheen);
}
