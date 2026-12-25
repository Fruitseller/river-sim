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

// Verlässlichkeit eines Pixels mit durchscheinender Luft vor dem Grund (Wolken senken HDR.a): Zieht sie in der
// Kamerafahrt anders als er, passt kein Verlauf zu beiden. Ihr Weg ist unbekannt, auf halber Strecke geschätzt.
fn trust_through_air(trust: f32, world: vec3<f32>) -> f32 {
    if (trust >= 1.0) {
        return trust;
    }
    let air = mix(frame.camera_pos.xyz, world, 0.5);
    let slip = length((motion_between(air, air) - motion_between(world, world)) * frame.viewport.xy);
    return trust * (1.0 - min(16.0 * (1.0 - trust), 1.0) * smoothstep(0.5, 2.0, slip));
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
