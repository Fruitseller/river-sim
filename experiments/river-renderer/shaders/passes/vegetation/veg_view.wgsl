// Ansicht der Vegetation (Gruppe 3, Bindung 7): EINE Stelle für die Matrix,
// mit der Pflanzen ausgewählt und gezeichnet werden (view.rs).
#import "passes/vegetation/veg.wgsl"

struct View {
    view_proj: mat4x4<f32>,
    params: vec4<f32>,       // x 1 = eigene Matrix, y Pixel je Welteinheit
}

@group(3) @binding(7) var<uniform> view: View;

fn veg_view_proj() -> mat4x4<f32> {
    if (view.params.x > 0.5) {
        return view.view_proj;
    }
    return frame.view_proj;
}

// Pixel je Welteinheit am Ort der Pflanze, für die LOD-Wahl. Gezählt in
// Pixeln, wie das TAAU sie auflöst: sonst zeigte es gröbere Stufen als nativ.
fn veg_pixels(dist: f32) -> f32 {
    if (view.params.x > 0.5) {
        return view.params.y;
    }
    return frame.proj[1][1] * frame.viewport.y * 0.5 / dist * exp2(-lod_bias());
}
