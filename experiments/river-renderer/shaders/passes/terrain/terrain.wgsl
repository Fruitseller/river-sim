// Gelände: Vertex k = j·n + i ist Zelle (i, j); keine Vertex-Puffer.
#import "common/fields.wgsl"
#import "common/gbuffer.wgsl"

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32) -> VsOut {
    let n = u32(grid_n());
    let c = vec2<i32>(i32(k % n), i32(k / n));
    let p = cell_world(c);
    var o: VsOut;
    o.pos = frame.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.normal = terrain_normal(c);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let uv = grid_uv(in.world.xz);
    let albedo = textureSampleLevel(field_color, samp_linear, uv, 0.0).rgb;
    return gbuffer_write(albedo, in.normal, MAT_TERRAIN);
}
