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
        v = sun_visibility_lod(p, clamp(log2(footprint / texel), 0.0, 4.0)) * cloud_sun_transmit(p);
    }
    let single = m.scatter_r * phase_rayleigh(mu) + m.scatter_m * phase_mie(mu, ATM_HAZE_G);
    let multi = (m.scatter_r + m.scatter_m) * atm_multi(h, light_info.sun_disc.w) * ATM_SUN_E * PI;
    var s = Sample((sun * v * single + multi) * k, m.extinction * k);
    if (sw_on(SW_AIR_MIST)) {
        let fog = mist_at(p) * sw(SW_AIR_MIST);
        if (fog > 0.0) {
            // Tröpfchen: weiß, kräftig nach vorn; dazu gestreutes Himmelslicht.
            let sky = vec3<f32>(light_globals.sky_sh[0].x, light_globals.sky_sh[1].x, light_globals.sky_sh[2].x)
                / 0.282095 / (4.0 * PI);
            s.source += fog * (sun * v * phase_mie(mu, 0.6) + sky);
            s.extinction += vec3<f32>(fog);
        }
    }
    return s;
}

// Bodennebel: kalte Luft sammelt sich über dem tiefsten Punkt der Umgebung, wo
// das Gelände sie einschließt, und hält sich nur, wo die Sonne noch nicht
// hinkommt. Liefert die Extinktion je Welteinheit.
fn mist_at(p: vec3<f32>) -> f32 {
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 0.0;
    }
    // Über mehrere Texel gemittelt, die groben Minima sind stufig.
    var floor_y = 0.0;
    var rim = 0.0;
    let e = 1.0 / f32(textureDimensions(height_minmax, 5).x);
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1) - 0.5, f32(k >> 1u) - 0.5) * 2.0 * e;
        floor_y += 0.25 * textureSampleLevel(height_minmax, samp_linear, uv + o, 5.0).x;
        rim += 0.25 * textureSampleLevel(height_minmax, samp_linear, uv + o * 2.0, 6.0).y;
    }
    floor_y = max(floor_y, frame.grid.w);
    let above = p.y - floor_y;
    // Früh am Tag liegt der Nebel auch in der Sonne und in offenen Auen.
    let lie = sw(SW_AIR_MIST_LIE);
    let thick = mix(0.9, 0.7, lie);
    if (above > 5.0 * thick) {
        return 0.0;
    }
    let enclosed = smoothstep(1.5, 6.0, rim - floor_y);
    let shade = 1.0 - sun_visibility_lod(vec3<f32>(p.x, p.y - 0.3, p.z), 4.0);
    let wind = vec3<f32>(0.03, 0.0, 0.02) * frame.time.x;
    let n = textureSampleLevel(noise_volume, samp_wrap, (p * vec3<f32>(1.0, 1.6, 1.0) + wind) / 11.0, 0.0);
    let fine = textureSampleLevel(noise_volume, samp_wrap, (p * vec3<f32>(1.0, 1.6, 1.0) + wind * 2.0) / 3.7, 0.0);
    let body = exp(-max(above, 0.0) / thick) * mix(enclosed, 0.5 * smoothstep(0.3, 2.5, rim - floor_y), lie * (1.0 - enclosed))
        * mix(shade, 1.0, max(lie, 0.15)) * light_field_weight(p.xz);
    return max(body * 1.9 * n.a - 0.28 * (1.0 - fine.g) - 0.1, 0.0);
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
