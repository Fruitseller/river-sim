// HDR → Ausgabe. Ausgabeziel ist sRGB, also hier linear schreiben.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"

// ACES-Näherung nach Narkowicz (2015).
fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    var c = color_at(vec2<i32>(in.pos.xy));
    if (sw_on(SW_DEBUG_VIEW)) {
        return vec4<f32>(c, 1.0);
    }
    c *= sw(SW_EXPOSURE);
    if (sw_on(SW_TONEMAP)) {
        return vec4<f32>(aces(c), 1.0);
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
