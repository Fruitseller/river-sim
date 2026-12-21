// Wolken über das Bild: Ziel · Durchlass + Streulicht (Mischung der Pipeline).
// Aus halber Auflösung kantentreu: Nachbarn anderer Entfernung zählen nicht.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"

@group(3) @binding(0) var clouds: texture_2d<f32>;
@group(3) @binding(1) var cloud_dist: texture_2d<f32>;

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(clouds));
    let pix = vec2<i32>(in.pos.xy);
    if (size.x >= frame.viewport.x) {
        return textureLoad(clouds, pix, 0);
    }
    var dist = 1400.0;
    if (depth_at(pix) > 0.0) {
        dist = min(distance(world_at(pix), frame.camera_pos.xyz), 1400.0);
    }
    let at = in.uv * size - 0.5;
    let base = floor(at);
    let f = at - base;
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1), f32(k >> 1u));
        let c = vec2<i32>(clamp(base + o, vec2<f32>(0.0), size - 1.0));
        let w2 = mix(1.0 - f, f, o);
        let d = textureLoad(cloud_dist, c, 0).r;
        let w = (w2.x * w2.y + 1e-3) / (0.02 + abs(d - dist) / dist);
        sum += textureLoad(clouds, c, 0) * w;
        weight += w;
    }
    return sum / weight;
}
