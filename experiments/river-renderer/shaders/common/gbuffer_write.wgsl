// G-Buffer schreiben (Stufe `geometry`): einziger Ort der Packung, Gegenstück
// gbuffer_read.wgsl, Formate und Klassen in renderer/src/targets.rs.
#import "common/frame.wgsl"
#import "common/octa.wgsl"
#import "generated/classes.wgsl"

struct GBufferOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec2<f32>,
    @location(2) id: u32,
    @location(3) motion: vec2<f32>,
}

struct GeoSurface {
    world: vec3<f32>,
    world_prev: vec3<f32>,  // derselbe Punkt im Vorbild (Wind, Morph)
    normal: vec3<f32>,
    albedo: vec3<f32>,      // linear
    roughness: f32,
    class_id: u32,          // CLASS_*
    flags: u32,             // 4 Bit
    instance: u32,          // 24 Bit
}

// Ruhende Fläche ohne Flags; bewegte Geometrie setzt danach `world_prev`.
fn geo_surface(world: vec3<f32>, normal: vec3<f32>, albedo: vec3<f32>, roughness: f32, class_id: u32) -> GeoSurface {
    return GeoSurface(world, world, normal, albedo, roughness, class_id, 0u, 0u);
}

fn gbuffer_pack(s: GeoSurface) -> GBufferOut {
    var o: GBufferOut;
    o.albedo = vec4<f32>(s.albedo, s.roughness);
    o.normal = octa_encode(normalize(s.normal));
    o.id = (s.class_id << 28u) | ((s.flags & 15u) << 24u) | (s.instance & 0xffffffu);
    o.motion = motion_between(s.world, s.world_prev);
    return o;
}
