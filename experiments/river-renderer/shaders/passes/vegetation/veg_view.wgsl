// Ansicht der Vegetation (Gruppe 3, Bindung 7): EINE Stelle für die Matrix,
// mit der Pflanzen ausgewählt und gezeichnet werden (view.rs).
#import "passes/vegetation/veg.wgsl"

struct View {
    view_proj: mat4x4<f32>,
    params: vec4<f32>,       // x 1 = eigene Matrix, y Pixel je Welteinheit, z Anteil der Bestands-Körper
}

@group(3) @binding(7) var<uniform> view: View;

// Eine sichtbare Pflanze in einer Zeichenliste (48 Byte), fertig für den Vertex-Shader.
struct Instance {
    pos: vec3<f32>,
    size: f32,
    rot: u32,        // snorm2x16: cos, sin der Drehung × Breite / 2
    mesh: u32,       // 0–7 Mesh, 8–15 Laub-Anteil f, 16–23 Gewicht der Stufe, 24–31 Phase
    tint: u32,       // wie Plant
    extra: u32,      // 0–23 wie Plant, 24–31 Nummer
    lean: vec2<u32>, // wind.wgsl: `Stir`
    air: u32,
    copy: u32,       // 0–7 Nummer der Laub-Kopie (PLANT_SPLIT), 8–31 `pack_moved`
}

fn own_view() -> bool {
    return view.params.x > 0.5;
}

fn veg_view_proj() -> mat4x4<f32> {
    if (own_view()) {
        return view.view_proj;
    }
    return frame.view_proj;
}

// Pixel je Welteinheit am Ort der Pflanze, für die LOD-Wahl. Gezählt in
// Pixeln, wie das TAAU sie auflöst: sonst zeigte es gröbere Stufen als nativ.
fn veg_pixels(dist: f32) -> f32 {
    if (own_view()) {
        return view.params.y;
    }
    return frame.proj[1][1] * frame.viewport.y * 0.5 / dist * exp2(-lod_bias());
}

// Was sich seit dem Vorbild am Fuß änderte: Hub des Bodens (Welt, ±0,5) und Größe im Vorbild
// durch Größe jetzt (0…2). Ruhe (0 und 1) kommt genau so wieder heraus.
fn pack_moved(rise: f32, size: f32) -> u32 {
    let r = u32(clamp(round(rise * 4096.0) + 2048.0, 0.0, 4095.0));
    let g = u32(clamp(round(size * 2048.0), 0.0, 4095.0));
    return (r << 8u) | (g << 20u);
}

fn unpack_moved(copy: u32) -> vec2<f32> {
    return vec2<f32>((f32((copy >> 8u) & 4095u) - 2048.0) / 4096.0, f32(copy >> 20u) / 2048.0);
}
