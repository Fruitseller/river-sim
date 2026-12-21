// Gelände: Instanz = Kachel aus PATCH² Quads, keine Vertex-Puffer.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"

const PATCH: u32 = 64u;

@group(3) @binding(0) var field_color: texture_2d<f32>;  // RGB Makrofarbe, A Sandgewicht

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32, @builtin(instance_index) tile: u32) -> VsOut {
    let tiles = max(u32(sw(SW_TERRAIN_GRID)) / PATCH, 1u);
    let q = vec2<u32>(tile % tiles, tile / tiles) * PATCH + vec2<u32>(k % (PATCH + 1u), k / (PATCH + 1u));
    let xz = frame.grid.xy + vec2<f32>(q) / f32(tiles * PATCH) * frame.grid.z;
    var o: VsOut;
    o.world = vec3<f32>(xz.x, surface_height(xz), xz.y);
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let xz = in.world.xz;
    let footprint = max(length(dpdx(xz)), length(dpdy(xz)));
    let normal = surface_normal_lod(xz, surface_lod(footprint));
    let albedo = textureSampleLevel(field_color, samp_linear, sim_uv(xz), 0.0).rgb;
    return gbuffer_pack(geo_surface(in.world, normal, albedo, 0.9, CLASS_TERRAIN));
}
