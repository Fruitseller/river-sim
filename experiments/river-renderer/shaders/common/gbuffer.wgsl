// G-Buffer schreiben (Geometrie-Pässe). Ziele s. renderer/src/frame.rs:
// location 0 Albedo (linear, sRGB-gespeichert), location 1 Normale + Material.

const MAT_NONE: f32 = 0.0;   // Himmel / nichts
const MAT_TERRAIN: f32 = 1.0;
const MAT_WATER: f32 = 2.0;  // Fluss-Band
const MAT_BANK: f32 = 3.0;   // Korridor (Ufer, Bett)
const MAT_SEA: f32 = 4.0;

struct GBufferOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
}

fn gbuffer_write(albedo: vec3<f32>, normal: vec3<f32>, material: f32) -> GBufferOut {
    var o: GBufferOut;
    o.albedo = vec4<f32>(albedo, 1.0);
    o.normal = vec4<f32>(normalize(normal), material);
    return o;
}
