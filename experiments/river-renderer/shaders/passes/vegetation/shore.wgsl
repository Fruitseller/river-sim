// Feld `veg_shore`: Abstand zum Wasser in Welteinheiten, gedeckelt auf REACH.
//   r fließendes Wasser                     g stehendes Wasser (See, Altarm, Meer)
//   b umgelagerter Kies samt Gerinne         a Meer allein
// DIE EINE Stelle, an der die Vegetation erfährt, wo Wasser ist
// (common/channel.wgsl).
#import "passes/vegetation/veg.wgsl"
#import "common/channel.wgsl"

@group(3) @binding(3) var src: texture_2d<f32>;
@group(3) @binding(4) var dst: texture_storage_2d<rgba16float, write>;

const REACH_TEXELS: i32 = 16;

fn texel_size() -> f32 {
    return frame.field_rect.w / f32(textureDimensions(dst).x);
}

// Saat: 0 im Wasser, sonst groß (Einheit Texel).
@compute @workgroup_size(8, 8)
fn cs_seed(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(dst));
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let c = channel_at(xz);
    let half_width = flow_at(xz).w;
    let wet = c.level > surface_height_lod(xz, 1.0) + 0.005;
    let sea = wet && c.level < frame.grid.w + 0.01;
    let river = half_width > 1e-3;
    let flowing = river && c.shore < 0.0;
    // Die Bank wird jedes Hochwasser umgelagert, das übrige Ufer bricht nach:
    // erst dahinter fasst etwas Fuß.
    let washed = flowing || (river
        && (c.shore < 0.5 * half_width || (c.side < 0.1 && bar_position(c, half_width) < 0.85)));
    let far = f32(2 * REACH_TEXELS);
    textureStore(dst, id.xy, vec4<f32>(
        select(far, 0.0, flowing && !sea),
        select(far, 0.0, wet && !flowing),
        select(far, 0.0, washed),
        select(far, 0.0, sea)));
}

fn reach(id: vec2<u32>, axis: vec2<i32>) -> vec4<f32> {
    let hi = vec2<i32>(textureDimensions(src)) - 1;
    var best = vec4<f32>(1e6);
    for (var k = -REACH_TEXELS; k <= REACH_TEXELS; k++) {
        let d = textureLoad(src, clamp(vec2<i32>(id) + axis * k, vec2<i32>(0), hi), 0);
        best = min(best, d * d + f32(k * k));
    }
    return sqrt(best);
}

// Euklidischer Abstand, erst entlang x, dann entlang z (exakt im Fenster).
@compute @workgroup_size(8, 8)
fn cs_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    textureStore(dst, id.xy, reach(id.xy, vec2<i32>(1, 0)));
}

@compute @workgroup_size(8, 8)
fn cs_cols(@builtin(global_invocation_id) id: vec3<u32>) {
    let d = min(reach(id.xy, vec2<i32>(0, 1)), vec4<f32>(f32(REACH_TEXELS)));
    textureStore(dst, id.xy, d * texel_size());
}
