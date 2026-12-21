// Himmelslicht nach Verdeckung: je Texel 16 Horizontwinkel gegen das
// Höhenfeld (hängen nicht an der Sonne), daraus mit den Himmels-Integralen
// die SH L1 des sichtbaren Himmels (hängt nur an Sonne und Dunst).
#import "common/light_fields.wgsl"
#import "fields/light/hull.wgsl"
#import "fields/light/sky_table.wgsl"

@group(3) @binding(0) var horizon_out: texture_storage_2d<rgba32uint, write>;
@group(3) @binding(1) var horizon_in: texture_2d<u32>;
@group(3) @binding(2) var<storage, read> sky_table: array<vec4<f32>>;
@group(3) @binding(3) var out_r: texture_storage_2d<rgba16float, write>;
@group(3) @binding(4) var out_g: texture_storage_2d<rgba16float, write>;
@group(3) @binding(5) var out_b: texture_storage_2d<rgba16float, write>;

@group(3) @binding(9) var<uniform> strip: vec4<u32>;     // x = erste Zeile dieses Streifens

fn texel_xz(id: vec2<u32>, size: f32) -> vec2<f32> {
    return frame.field_rect.xy + (vec2<f32>(id) + 0.5) / size * frame.field_rect.w;
}

@compute @workgroup_size(8, 8)
fn cs_horizon(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, strip.x, 0u);
    let xz = texel_xz(id.xy, f32(textureDimensions(horizon_out).x));
    let sea = frame.grid.w;
    let y0 = max(hull_height(xz, 1.0), sea) + 0.01;
    let texel = surface_texel();
    var packed = vec4<u32>(0u);
    for (var a = 0; a < SKY_AZIMUTHS; a++) {
        let phi = f32(a) * SKY_DPHI;
        let e = vec2<f32>(cos(phi), sin(phi));
        var top = -10.0;                      // tan der Horizonthöhe
        // Schritte wachsen geometrisch, die Mip-Stufe mit ihnen: die Kegel der
        // 16 Azimute decken die Ebene lückenlos.
        var d = 1.6 * texel;
        for (var k = 0; k < 26 && d < 80.0; k++) {
            let q = xz + e * d;
            let lod = max(log2(0.35 * d / texel), 0.0);
            let h = max(hull_height(q, lod), sea);
            top = max(top, (h - y0) / d);
            d *= 1.36;
        }
        let u = u32(round(table_bin(atan(top)) / f32(SKY_BINS) * 255.0));
        packed[a / 4] |= u << (8u * u32(a % 4));
    }
    textureStore(horizon_out, id.xy, packed);
}

@compute @workgroup_size(8, 8)
fn cs_sky_light(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, strip.x, 0u);
    let packed = textureLoad(horizon_in, id.xy, 0);
    var sh = array<vec4<f32>, 3>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var a = 0; a < SKY_AZIMUTHS; a++) {
        let u = f32((packed[a / 4] >> (8u * u32(a % 4))) & 255u) / 255.0 * f32(SKY_BINS);
        let k = min(i32(u), SKY_BINS - 1);
        let f = u - f32(k);
        let i0 = table_index(a, k);
        let i1 = table_index(a, k + 1);
        for (var c = 0; c < 3; c++) {
            sh[c] += mix(sky_table[i0 + c], sky_table[i1 + c], f);
        }
    }
    textureStore(out_r, id.xy, sh[0]);
    textureStore(out_g, id.xy, sh[1]);
    textureStore(out_b, id.xy, sh[2]);
}
