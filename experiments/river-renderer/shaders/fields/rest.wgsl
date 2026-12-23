// Erzeuger von `rest` (renderer/src/fields/rest.rs): feine Form des vorigen Stands minus
// die des neuen, dazu beides samt Sim-Höhe.
#import "common/frame.wgsl"
#import "generated/rest.wgsl"

@group(3) @binding(0) var height_old: texture_2d<f32>;    // Welt-Y mit Mips
@group(3) @binding(1) var heights_old: texture_2d<f32>;   // Sim-Raster, Sim-Einheiten
@group(3) @binding(2) var height_new: texture_2d<f32>;
@group(3) @binding(3) var heights_new: texture_2d<f32>;
@group(3) @binding(4) var dst: texture_storage_2d<rgba16float, write>;

// x feine Form, y ganze Höhe des vorigen Stands über der des neuen. Bezug gelesen wie V (bilinear), sonst
// bliebe ein Rest, wo sich nichts geändert hat.
fn rest_at(uv: vec2<f32>) -> vec2<f32> {
    let lod = log2(f32(textureDimensions(height_new).x) / f32(textureDimensions(dst).x));
    let base = textureSampleLevel(heights_new, samp_linear, uv, 0.0).r
        - textureSampleLevel(heights_old, samp_linear, uv, 0.0).r;
    let whole = textureSampleLevel(height_old, samp_linear, uv, lod).r
        - textureSampleLevel(height_new, samp_linear, uv, lod).r;
    return vec2<f32>(clamp(whole + base * frame.world.x, -REST_MOST, REST_MOST), whole);
}

@compute @workgroup_size(8, 8)
fn cs_rest(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (any(id.xy >= size)) {
        return;
    }
    let e = 1.0 / vec2<f32>(size);
    let uv = (vec2<f32>(id.xy) + 0.5) * e;
    let dx = rest_at(uv + vec2<f32>(e.x, 0.0)).x - rest_at(uv - vec2<f32>(e.x, 0.0)).x;
    let dz = rest_at(uv + vec2<f32>(0.0, e.y)).x - rest_at(uv - vec2<f32>(0.0, e.y)).x;
    let slope = vec2<f32>(dx, dz) / (2.0 * e * frame.field_rect.w);
    let here = rest_at(uv);
    textureStore(dst, id.xy, vec4<f32>(here.x, slope, here.y));
}
