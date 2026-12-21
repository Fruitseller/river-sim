// `surface_top`: höchste Fläche über jedem xz NACH der Fels-Verschiebung. Von oben
// gezeichnet (Tiefentest = höchster gewinnt): Überhänge und Leisten decken, was
// unter ihnen liegt. Gitter = Texel der Relief-Stufe 0, Kacheln zu PATCH² Quads.
#import "common/surface.wgsl"

@group(3) @binding(0) var disp: texture_2d<f32>;

const PATCH: u32 = 64u;
// Welt-Y → Tiefe 0…1.
const TOP_LO: f32 = -40.0;
const TOP_RANGE: f32 = 120.0;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) y: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) k: u32, @builtin(instance_index) tile: u32) -> VsOut {
    let n = textureDimensions(disp).x;
    let tiles = n / PATCH;
    let i = min(vec2<u32>(tile % tiles, tile / tiles) * PATCH + vec2<u32>(k % (PATCH + 1u), k / (PATCH + 1u)), vec2<u32>(n - 1u));
    var uv = (vec2<f32>(i) + 0.5) / f32(n);
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let d = textureLoad(disp, i, 0).xyz;
    let y = surface_height(xz) + d.y;
    uv += d.xz * frame.field_rect.z;
    // Randreihen bis an die Kante ziehen.
    uv = select(uv, vec2<f32>(0.0), i == vec2<u32>(0u));
    uv = select(uv, vec2<f32>(1.0), i == vec2<u32>(n - 1u));
    var o: VsOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, (y - TOP_LO) / TOP_RANGE, 1.0);
    o.y = y;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.y, 0.0, 0.0, 0.0);
}
