// G-Buffer lesen (Vollbild-Pässe), Gruppe 2.
#import "common/frame.wgsl"
#import "common/gbuffer.wgsl"

@group(2) @binding(0) var gb_albedo: texture_2d<f32>;
@group(2) @binding(1) var gb_normal: texture_2d<f32>;
@group(2) @binding(2) var gb_depth: texture_depth_2d;

struct Surface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    material: f32,
    depth: f32,        // Reverse-Z, 0 = nichts getroffen
    world: vec3<f32>,
}

fn gbuffer_load(pix: vec2<i32>) -> Surface {
    var s: Surface;
    s.albedo = textureLoad(gb_albedo, pix, 0).rgb;
    let n = textureLoad(gb_normal, pix, 0);
    s.normal = n.xyz;
    s.material = n.w;
    s.depth = textureLoad(gb_depth, pix, 0);
    let uv = (vec2<f32>(pix) + 0.5) * frame.viewport.zw;
    s.world = world_from_depth(uv, s.depth);
    return s;
}
