// Bewegung eines Bildpixels für alles, was über Bilder hinweg vergleicht
// (TAAU, Flimmer-Messung). Forward-Flächen stehen nicht im G-Buffer, sie
// liegen vor der opaken Tiefe. Das Wasser meldet seine Bewegung samt Strömung
// (`water` = Texel von `WaterPass::surface_out`, w Deckung), sonst folgt sie aus
// Tiefe und Kamera.
#import "common/gbuffer_read.wgsl"

fn visible_motion(pix: vec2<i32>, forward: bool, water: vec4<f32>) -> vec2<f32> {
    if (water.w > 0.5) {
        return water.xy;
    }
    if (forward) {
        let p = world_at(pix);
        return motion_between(p, p);
    }
    return motion_at(pix);
}
