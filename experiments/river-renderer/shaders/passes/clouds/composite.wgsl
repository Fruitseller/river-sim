// Wolken über das Bild: Ziel · Durchlass + Streulicht (Mischung der Pipeline).
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"

@group(3) @binding(0) var clouds: texture_2d<f32>;

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    return textureLoad(clouds, vec2<i32>(in.pos.xy), 0);
}
