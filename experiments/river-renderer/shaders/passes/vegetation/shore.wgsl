// Feld `veg_shore`: Abstand zum Wasser in Welteinheiten, gedeckelt auf REACH.
//   r fließendes Wasser (Band, Zubringer)   g stehendes Wasser (See, Altarm, Meer)
//   b Ufer-Korridor                          a Meer allein
// DIE EINE Stelle, an der die Vegetation erfährt, wo Wasser ist. Sobald die
// Felder `water_level`/`channel` des Gerinnes da sind, wird `cs_seed` ersetzt.
#import "passes/vegetation/veg.wgsl"

@group(3) @binding(0) var mask: texture_2d<f32>;       // Bänder/Korridor (shore_mask.wgsl)
@group(3) @binding(1) var field_filled: texture_2d<f32>;
@group(3) @binding(2) var field_water: texture_2d<f32>;
@group(3) @binding(3) var src: texture_2d<f32>;
@group(3) @binding(5) var field_heights: texture_2d<f32>;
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
    let m = textureLoad(mask, id.xy, 0);
    let h = surface_height_lod(xz, 1.0);
    let sea = h < frame.grid.w;
    let level = textureSampleLevel(field_filled, samp_linear, uv, 0.0).r * frame.world.x;
    // See nur, wo auch die Sim einen hat: die Verfeinerung liegt stellenweise
    // unter `filled`, das an Land die Sim-Höhe selbst ist.
    let sim = textureSampleLevel(field_heights, samp_linear, uv, 0.0).r * frame.world.x;
    let lake = level - max(h, sim) > 0.02 && !sea;
    let stream = textureSampleLevel(field_water, samp_linear, uv, 0.0).r;
    let far = f32(2 * REACH_TEXELS);
    let flowing = m.r > 0.5 || stream > 0.30;
    textureStore(dst, id.xy, vec4<f32>(
        select(far, 0.0, flowing && !sea),
        select(far, 0.0, lake || sea || m.b > 0.5),
        select(far, 0.0, m.g > 0.5),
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
