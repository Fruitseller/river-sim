// Bewegung eines Bildpixels für alles, was über Bilder hinweg vergleicht
// (TAAU, Flimmer-Messung). Das Wasser liefert seine Bewegung samt Strömung
// selbst (`WaterPass::surface_out`: xy uv, z reaktiv, w Deckung), deckende Wolken
// ebenso, mit ihrer Tiefe negativ in z (`passes/clouds/composite.wgsl`). Andere
// Forward-Flächen liegen vor der opaken Tiefe und bewegen sich nur mit der Kamera.
#import "common/gbuffer_read.wgsl"

struct Moving {
    motion: vec2<f32>,
    reactive: f32,
    forward: bool,
    // Die Tiefe des Pixels gehört zu dem, was sich hier bewegt (nicht bei Wolken).
    solid: bool,
    // Tiefe der Wolke, die hier deckt, 0 = keine.
    cloud: f32,
}

fn visible_motion(pix: vec2<i32>, opaque_depth: f32, water: vec4<f32>) -> Moving {
    let forward = depth_at(pix) > opaque_depth;
    if (water.w > 0.5) {
        // Auch deckende Wolken melden sich hier, ohne Forward-Fläche zu sein.
        return Moving(water.xy, max(water.z, 0.0), forward, forward, max(-water.z, 0.0));
    }
    if (forward) {
        let p = world_at(pix);
        return Moving(motion_between(p, p), 0.5, true, true, 0.0);
    }
    return Moving(motion_at(pix), 0.0, false, true, 0.0);
}
