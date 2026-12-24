// Optische Tiefe der Wolkentürme zur Sonne, in Scherkoordinaten wie `cloud_od.wgsl`: ihr
// Schatten auf Land, Meer und Dunst und der große Selbstschatten.
#import "common/clouds.wgsl"

@group(3) @binding(0) var od_out: texture_storage_3d<r32float, write>;
@group(3) @binding(9) var<uniform> strip: vec4<u32>;     // x = erste Zeile dieses Streifens

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, strip.x, 0u);
    let size = textureDimensions(od_out);
    if (!sw_on(SW_CLOUD_TOWERS) || !sw_on(SW_CLOUDS)) {
        for (var k = 0u; k < size.z; k++) {
            textureStore(od_out, vec3<u32>(id.xy, k), vec4<f32>(0.0));
        }
        return;
    }
    let drift = light_info.cloud.zw;
    let c = frame.field_rect.xy + 0.5 * frame.field_rect.w;
    var at = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size.xy) * TOWER_TILE;
    at += floor((c - at) / TOWER_TILE + 0.5) * TOWER_TILE;
    let s = frame.sun_dir.xyz;
    let shear = s.xz / max(s.y, 0.02);
    let dy = TOWER_THICK / f32(size.z - 1u);
    let steps = clamp(i32(ceil(length(shear) * dy / 5.0)), 1, 8);
    let ds = dy / f32(steps) / max(s.y, 0.02);
    var od = 0.0;
    for (var k = i32(size.z) - 1; k >= 0; k--) {
        let y0 = f32(k) * dy;
        if (k < i32(size.z) - 1) {
            for (var j = 0; j < steps; j++) {
                let y = y0 + (f32(j) + 0.5) / f32(steps) * dy;
                let p = vec3<f32>(at.x + shear.x * y, cloud_base() + y, at.y + shear.y * y);
                od += smoothstep(2.5, -3.5, tower_distance_at(p, drift).x) * TOWER_SIGMA * ds;
            }
        }
        textureStore(od_out, vec3<u32>(id.xy, u32(k)), vec4<f32>(min(od, 60.0), 0.0, 0.0, 0.0));
    }
}
