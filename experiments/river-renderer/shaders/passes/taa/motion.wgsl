// Bewegung eines Bildpixels für alles, was über Bilder hinweg vergleicht
// (TAAU, Flimmer-Messung). Das Wasser liefert seine Bewegung samt Strömung
// selbst (`WaterPass::surface_out`: xy uv, z reaktiv, w Deckung). Andere
// Forward-Flächen liegen vor der opaken Tiefe und bewegen sich nur mit der Kamera.
#import "common/gbuffer_read.wgsl"

struct Moving {
    motion: vec2<f32>,
    reactive: f32,
    forward: bool,
    // Die Tiefe des Pixels gehört zu dem, was sich hier bewegt (nicht bei Wolken).
    solid: bool,
}

fn visible_motion(pix: vec2<i32>, opaque_depth: f32, water: vec4<f32>) -> Moving {
    let forward = depth_at(pix) > opaque_depth;
    if (water.w > 0.5) {
        // Auch deckende Wolken melden sich hier (`passes/clouds`), ohne Forward-Fläche zu sein.
        return Moving(water.xy, water.z, forward, forward);
    }
    if (forward) {
        let p = world_at(pix);
        return Moving(motion_between(p, p), 0.5, true, true);
    }
    return Moving(motion_at(pix), 0.0, false, true);
}
