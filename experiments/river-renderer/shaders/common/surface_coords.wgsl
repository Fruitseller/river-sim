// Welt ↔ Feldkoordinaten, ohne Bindung (auch für Erzeuger der Höhe).
#import "common/frame.wgsl"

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
