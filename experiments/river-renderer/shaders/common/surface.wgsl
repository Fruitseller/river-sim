// Gruppe 1: die EINE sichtbare Geländefläche. Alle Pässe (Gelände, Bett,
// Wasser, Bewuchs, Strahl-Schatten) lesen die Höhe nur über diese Funktionen.
// Erzeuger: renderer/src/fields/height.rs.
#import "common/surface_coords.wgsl"

@group(1) @binding(0) var height_field: texture_2d<f32>;    // Welt-Y, Mips = Mittel
@group(1) @binding(1) var height_minmax: texture_2d<f32>;   // x min, y max, halbe Auflösung (s. height.rs)

// Kantenlänge eines Texels der Stufe 0 in Welteinheiten.
fn surface_texel() -> f32 {
    return frame.field_rect.w / f32(textureDimensions(height_field).x);
}

fn surface_height_lod(xz: vec2<f32>, lod: f32) -> f32 {
    return textureSampleLevel(height_field, samp_linear, sim_uv(xz), lod).r;
}

fn surface_height(xz: vec2<f32>) -> f32 {
    return surface_height_lod(xz, 0.0);
}

fn surface_normal_lod(xz: vec2<f32>, lod: f32) -> vec3<f32> {
    let e = surface_texel() * exp2(lod);
    let dx = surface_height_lod(xz + vec2<f32>(e, 0.0), lod) - surface_height_lod(xz - vec2<f32>(e, 0.0), lod);
    let dz = surface_height_lod(xz + vec2<f32>(0.0, e), lod) - surface_height_lod(xz - vec2<f32>(0.0, e), lod);
    return normalize(vec3<f32>(-dx, 2.0 * e, -dz));
}

fn surface_normal(xz: vec2<f32>) -> vec3<f32> {
    return surface_normal_lod(xz, 0.0);
}

// Mip-Stufe, deren Texel `size` Welteinheiten groß ist. Für alles, was nicht am
// Bild hängt (Standort, Geometrie).
fn surface_level(size: f32) -> f32 {
    return max(log2(size / surface_texel()), 0.0);
}

// Dasselbe für die Pixelgröße am Ort beim Zeichnen, samt `lod_bias`.
fn surface_lod(footprint: f32) -> f32 {
    return max(log2(footprint / surface_texel()) + lod_bias(), 0.0);
}
