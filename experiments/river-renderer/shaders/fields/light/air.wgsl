// Luft-Volumen im Kamerakegel: eine Säule je Kachel, von vorn nach hinten
// integriert. Die Sonne scheint nur in besonnte Luft (`sun_visibility_lod`):
// Bergschatten und Lichtschächte im Dunst sind derselbe Schatten wie am Boden.
#import "common/light.wgsl"
#import "common/air.wgsl"

@group(3) @binding(0) var scatter_out: texture_storage_3d<rgba16float, write>;
@group(3) @binding(1) var transmit_out: texture_storage_3d<rgba16float, write>;

struct Sample {
    source: vec3<f32>,      // Einstreuung je Welteinheit
    extinction: vec3<f32>,
}

fn air_at(p: vec3<f32>, mu: f32, footprint: f32) -> Sample {
    let h = altitude_km(p.y);
    let m = atm_medium(h);
    let k = sw(SW_AIR_AP) * ATM_KM_PER_UNIT;
    let sun = sun_light(p.y) * PI;
    let texel = light_info.sun_map.w / f32(textureDimensions(field_sun_h).x);
    var v = 1.0;
    if (sw_on(SW_AIR_SHAFTS)) {
        v = sun_visibility_lod(p, clamp(log2(footprint / texel), 0.0, 4.0));
    }
    let single = m.scatter_r * phase_rayleigh(mu) + m.scatter_m * phase_mie(mu, ATM_HAZE_G);
    let multi = (m.scatter_r + m.scatter_m) * atm_multi(h, light_info.sun_disc.w) * ATM_SUN_E * PI;
    return Sample((sun * v * single + multi) * k, m.extinction * k);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(scatter_out);
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size.xy);
    let dir = view_ray(uv);
    let mu = dot(dir, frame.sun_dir.xyz);
    let cam = frame.camera_pos.xyz;
    let r = air_range();
    let spread = 2.0 * tan(0.5 * frame.camera.y) / f32(size.y);
    var light = vec3<f32>(0.0);
    var through = vec3<f32>(1.0);
    var t0 = 0.0;
    for (var k = 0u; k < size.z; k++) {
        let t1 = air_distance(f32(k) / f32(size.z - 1u), r);
        let steps = select(2, 10, k == 0u);
        let dt = (t1 - t0) / f32(steps);
        for (var j = 0; j < steps; j++) {
            let t = t0 + (f32(j) + 0.5) * dt;
            let s = air_at(cam + dir * t, mu, max(spread * t, dt));
            let step_t = exp(-s.extinction * dt);
            light += through * s.source * (1.0 - step_t) / max(s.extinction, vec3<f32>(1e-9));
            through *= step_t;
        }
        t0 = t1;
        textureStore(scatter_out, vec3<u32>(id.xy, k), vec4<f32>(light, 1.0));
        textureStore(transmit_out, vec3<u32>(id.xy, k), vec4<f32>(through, 1.0));
    }
}
