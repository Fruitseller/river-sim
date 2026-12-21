// Stufe `light`: G-Buffer beleuchten; Fluss-Bänder spiegeln den Himmel.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    let s = gbuffer_load(pix);
    if (s.class_id == CLASS_NONE) {
        return vec4<f32>(0.0);
    }
    switch (u32(sw(SW_DEBUG_VIEW))) {
        case 0u: {}
        case 1u: { return vec4<f32>(s.albedo, 1.0); }
        case 2u: { return vec4<f32>(s.normal * 0.5 + 0.5, 1.0); }
        case 3u: { return vec4<f32>(vec3<f32>(pow(s.depth, 0.2)), 1.0); }
        case 4u: { return vec4<f32>(0.5 + 0.5 * cos(f32(s.class_id) * vec3<f32>(1.7, 2.9, 4.1)), 1.0); }
        case 5u: { return vec4<f32>(vec3<f32>(s.roughness), 1.0); }
        default: { return vec4<f32>(abs(motion_at(pix)) * frame.viewport.xy / 16.0, 0.0, 1.0); }
    }
    var c = s.albedo * irradiance(s.world, s.normal);
    if (s.class_id == CLASS_WATER) {
        let v = normalize(frame.camera_pos.xyz - s.world);
        c = mix(c, sky_radiance(reflect(-v, s.normal)), fresnel_water(dot(s.normal, v)));
    }
    return vec4<f32>(c, 1.0);
}
