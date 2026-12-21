// Gelände: Instanz = Blatt der Zerlegung (renderer/src/passes/terrain/lod.rs).
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"

// Ganzzahl-Einheiten je Weltkante (lod::UNITS).
override LOD_UNITS: f32 = 1.0;

@group(3) @binding(0) var field_color: texture_2d<f32>;  // RGB Makrofarbe, A Sandgewicht

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
}

// Winkel eines Pixels: Pixelgröße in Welt = Abstand · Winkel.
fn pixel_angle() -> f32 {
    return 2.0 * tan(frame.camera.y * 0.5) * frame.viewport.w;
}

@vertex
fn vs_main(@location(0) ab: vec2<f32>, @location(1) v0: vec2<f32>, @location(2) v1: vec2<f32>,
           @location(3) v2: vec2<f32>) -> VsOut {
    // Ganzzahlig, also auf gemeinsamen Kanten bitgleich.
    let q = v0 + ab.x * (v1 - v0) + ab.y * (v2 - v0);
    let xz = frame.grid.xy + q * ((frame.world.w - 1.0) * frame.world.z / LOD_UNITS);
    let h0 = surface_height_lod(xz, 2.0);
    let dist = distance(frame.camera_pos.xyz, vec3<f32>(xz.x, h0, xz.y));
    let spacing = dist * pixel_angle() * sw(SW_TERRAIN_PX);
    var o: VsOut;
    o.world = vec3<f32>(xz.x, surface_height_lod(xz, surface_lod(spacing)), xz.y);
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
