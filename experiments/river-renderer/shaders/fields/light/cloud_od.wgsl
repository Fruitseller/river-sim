// Optische Tiefe der Kumuli zur Sonne in Scherkoordinaten (common/clouds.wgsl): eine
// Säule folgt einem Sonnenstrahl, die Tiefe ist eine laufende Summe von oben.
#import "common/clouds.wgsl"

@group(3) @binding(0) var od_out: texture_storage_3d<r32float, write>;
@group(3) @binding(9) var<uniform> strip: vec4<u32>;     // x = erste Zeile dieses Streifens

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, strip.x, 0u);
    let size = textureDimensions(od_out);
    // Alle Streifen eines Stands rechnen mit demselben Zug, auch über mehrere Bilder.
    let drift = light_info.cloud.zw;
    // Fenster um die Insel; außerhalb wiederholt es sich mit der Kachel.
    let c = frame.field_rect.xy + 0.5 * frame.field_rect.w;
    var at = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size.xy) * CLOUD_TILE;
    at += floor((c - at) / CLOUD_TILE + 0.5) * CLOUD_TILE;
    let s = frame.sun_dir.xyz;
    let shear = s.xz / max(s.y, 0.02);
    let dy = CLOUD_THICK / f32(size.z - 1u);
    // Bei tiefer Sonne überspringt eine Scheibe mehrere Texel: feiner abtasten.
    let steps = clamp(i32(ceil(length(shear) * dy / 0.8)), 1, 24);
    let ds = dy / f32(steps) / max(s.y, 0.02);
    var od = 0.0;
    for (var k = i32(size.z) - 1; k >= 0; k--) {
        let y0 = f32(k) * dy;
        if (k < i32(size.z) - 1) {
            for (var j = 0; j < steps; j++) {
                let y = y0 + (f32(j) + 0.5) / f32(steps) * dy;
                let p = vec3<f32>(at.x + shear.x * y, cloud_base() + y, at.y + shear.y * y);
                // Weicher Rand, etwa so breit wie ein Texel: bei tiefer Sonne wandert
                // die Kante je Scheibe um Bruchteile davon, ein harter Rand
                // zeichnete das als Streifen auf die Wolken.
                od += smoothstep(0.7, -1.1, cloud_distance_at(p, drift)) * sw(SW_CLOUD_DENSITY) * ds;
            }
        }
        textureStore(od_out, vec3<u32>(id.xy, u32(k)), vec4<f32>(min(od, 60.0), 0.0, 0.0, 0.0));
    }
}
