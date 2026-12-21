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

// `blur`: senkrechte Ausdehnung des Abschnitts, für den der Punkt steht.
fn air_at(p: vec3<f32>, mu: f32, footprint: f32, blur: f32) -> Sample {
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
    // Tröpfchen und Dunst: hell, kräftig nach vorn gestreut; dazu Himmelslicht.
    let fog = select(0.0, mist_at(p, v, blur) * sw(SW_AIR_MIST), sw_on(SW_AIR_MIST));
    let layer = select(0.0, layer_at(p), sw_on(SW_AIR_LAYER));
    if (fog + layer > 0.0) {
        let sky = sky_average();
        s.source += fog * (sun * v * (0.75 * phase_mie(mu, 0.6) + 0.25 / (4.0 * PI)) + sky)
            // Nach vorn streuen die groben Teilchen, farbneutral (weißer Hof der
            // Sonne), rundum die feinen, bläulich.
            + layer * (sun * v * phase_mie(mu, 0.74) + 0.55 * sky * ATM_FINE_TINT);
        s.extinction += fog + layer * ATM_FINE_TINT;
    }
    return s;
}

// Talnebel aus dem Kaltluftsee (fog_pool.wgsl): eine Bank mit gewellter Oberkante,
// aus der Hügel ragen. Er reißt über den Flüssen auf und löst sich auf, wo ihn
// die Sonne erreicht (`air_mist_lie` hält ihn am frühen Morgen auch dort).
// Liefert die Extinktion je Welteinheit.
fn mist_at(p: vec3<f32>, v: f32, blur: f32) -> f32 {
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 0.0;
    }
    let pool = textureSampleLevel(fog_pool, samp_linear, uv, 0.0);
    let lie = sw(SW_AIR_MIST_LIE);
    let depth = pool.g * mix(0.55, 1.25, lie);
    let above = p.y - pool.r;
    if (depth < 0.05 || above > 1.7 * depth + blur) {
        return 0.0;
    }
    let wind = vec3<f32>(0.05, 0.0, 0.012) * frame.time.x;
    let q = (p - wind) * vec3<f32>(1.0, 1.7, 1.0);
    let broad = textureSampleLevel(noise_volume, samp_wrap, q / 23.0, 0.0);
    let fine = textureSampleLevel(noise_volume, samp_wrap, q / 5.9 + 0.31, 0.0);
    // Oberkante: grobe Wellen, daran feine Schwaden.
    let top = depth * (0.55 + 1.3 * (broad.a - 0.5)) + 0.55 * (fine.g - 0.55);
    // Eine Scheibe des Volumens ist oft dicker als die Bank: weiche Kante in ihrer
    // Breite, sonst treten die Scheiben als Rippel hervor.
    let soft = 0.3 + 0.5 * blur;
    let thin = min((top + 0.3) / (2.0 * soft), 1.0);
    let bank = smoothstep(soft, -soft, above - top) * mix(1.0, thin, clamp(blur, 0.0, 1.0));
    let torn = 1.0 - 0.9 * pool.b * smoothstep(0.75, 0.35, fine.a + 0.25 * (broad.a - 0.5));
    let body = bank * torn * mix(0.35, 1.0, pool.a) * smoothstep(0.30, 0.52, broad.a + 0.35 * lie);
    return body * mix(1.0 - v, 1.0, max(lie, 0.08)) * (0.45 + 0.75 * fine.g) * light_field_weight(p.xz);
}

// Dunstschicht unter der Inversion: Aerosol, das der Tag nicht über diese Höhe
// hebt. In ihr stehen die Lichtfinger, die Scharten und Wolkenlücken werfen.
fn layer_at(p: vec3<f32>) -> f32 {
    let wave = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(p.x - 0.1 * frame.time.x, 0.0, p.z) / 90.0, 0.0).a;
    let top = frame.grid.w + sw(SW_AIR_LAYER_TOP) + 3.0 * (wave - 0.5);
    return sw(SW_AIR_LAYER) * smoothstep(1.2, -1.2, p.y - top) * (0.6 + 0.8 * wave);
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
            let s = air_at(cam + dir * t, mu, max(spread * t, dt), dt * abs(dir.y));
            let step_t = exp(-s.extinction * dt);
            light += through * s.source * (1.0 - step_t) / max(s.extinction, vec3<f32>(1e-9));
            through *= step_t;
        }
        t0 = t1;
        textureStore(scatter_out, vec3<u32>(id.xy, k), vec4<f32>(light, 1.0));
        textureStore(transmit_out, vec3<u32>(id.xy, k), vec4<f32>(through, 1.0));
    }
}
