// Gruppe 1: die EINE sichtbare Geländefläche. Alle Pässe (Gelände, Bett,
// Wasser, Bewuchs, Strahl-Schatten) lesen die Höhe nur über diese Funktionen.
// Erzeuger: renderer/src/fields/height.rs.
#import "common/frame.wgsl"

@group(1) @binding(0) var height_field: texture_2d<f32>;    // Welt-Y, Mips = Mittel
@group(1) @binding(1) var height_minmax: texture_2d<f32>;   // x min, y max, halbe Auflösung (s. height.rs)

// Welt-xz → uv eines Felds mit Abdeckung `rect` (`Field::rect`: Ecke xz, 1/Kante, Kante).
fn world_to_field_uv(xz: vec2<f32>, rect: vec4<f32>) -> vec2<f32> {
    return (xz - rect.xy) * rect.z;
}

// uv aller Felder auf dem Sim-Raster (Export-Puffer n×n, `amplify_*`, `height`):
// Zelle k ist Texel k mit Mitte (k + ½)/n.
fn sim_uv(xz: vec2<f32>) -> vec2<f32> {
    return world_to_field_uv(xz, frame.field_rect);
}

// Sim-Zelle, in der xz liegt, für textureLoad in Klassen-Feldern (u32/i32).
fn sim_cell(xz: vec2<f32>) -> vec2<i32> {
    let n = frame.world.w;
    return clamp(vec2<i32>(floor(sim_uv(xz) * n)), vec2<i32>(0), vec2<i32>(i32(n) - 1));
}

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

// Mip-Stufe, deren Texel `footprint` Welteinheiten groß ist (Pixelgröße am Ort).
fn surface_lod(footprint: f32) -> f32 {
    return max(log2(footprint / surface_texel()), 0.0);
}
