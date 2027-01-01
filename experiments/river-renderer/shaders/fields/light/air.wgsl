// Luft-Volumen im Kamerakegel: eine Säule je Kachel, von vorn nach hinten
// integriert. Die Sonne scheint nur in besonnte Luft (`sun_visibility_air`):
// Bergschatten und Lichtschächte im Dunst sind derselbe Schatten wie am Boden.
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "common/wind.wgsl"

@group(3) @binding(0) var scatter_out: texture_storage_3d<rgba16float, write>;
@group(3) @binding(1) var transmit_out: texture_storage_3d<rgba16float, write>;

struct Sample {
    source: vec3<f32>,      // Einstreuung je Welteinheit
    extinction: vec3<f32>,
}

// `blur`: senkrechte Ausdehnung des Abschnitts, für den der Punkt steht.
// `thick`: Verdichtung der Luft hinter der Insel (`air_far`).
fn air_at(p: vec3<f32>, mu: f32, footprint: f32, blur: f32, thick: f32) -> Sample {
    let h = altitude_km(p.y);
    let m = atm_medium(h);
    let k = sw(SW_AIR_AP) * ATM_KM_PER_UNIT * thick;
    let sun = sun_light(p.y) * PI;
    let texel = light_info.sun_map.w / f32(textureDimensions(field_sun_h).x);
    var v = 1.0;
    var ridge = 1.0;    // nur der Berg: Kaltluft liegt, wo er die Sonne nimmt, nicht unter Wolken
    if (sw_on(SW_AIR_SHAFTS)) {
        ridge = sun_visibility_air(p, clamp(log2(footprint / texel), 0.0, 4.0));
        v = ridge * cloud_sun_transmit(p);
    }
    let single = m.scatter_r * phase_rayleigh(mu) + m.scatter_m * phase_mie(mu, ATM_HAZE_G);
    // Unter der Decke des Schauers fehlt auch der Luft das meiste Licht von oben.
    let multi = (m.scatter_r + m.scatter_m) * atm_multi(h, light_info.sun_disc.w) * ATM_SUN_E * PI * mix(0.45, 1.0, sky_open(p));
    var s = Sample((sun * v * single + multi) * k, m.extinction * k);
    // Tröpfchen und Dunst: hell, kräftig nach vorn gestreut; dazu Himmelslicht.
    let fog = select(0.0, mist_at(p, ridge, blur) * sw(SW_AIR_MIST), sw_on(SW_AIR_MIST))
        + select(0.0, river_mist(p, blur) * sw(SW_AIR_RIVER), sw_on(SW_AIR_RIVER));
    let layer = select(0.0, layer_at(p), sw_on(SW_AIR_LAYER));
    if (fog + layer > 0.0) {
        let sky = weather_average(p);
        s.source += fog * (sun * v * (0.75 * phase_mie(mu, 0.6) + 0.25 / (4.0 * PI)) + sky)
            // Nach vorn streuen die groben Teilchen, farbneutral (weißer Hof der
            // Sonne), rundum die feinen, bläulich.
            + layer * (sun * v * phase_mie(mu, 0.74) + 0.55 * sky * ATM_FINE_TINT);
        s.extinction += fog + layer * ATM_FINE_TINT;
    }
    if (shower_strength() > 0.0) {
        let sky = weather_average(p);
        let rain = rain_veil(p) * sw(SW_SHOWER_RAIN);
        let steam = steam_at(p) * sw(SW_SHOWER_STEAM);
        s.source += rain * (sun * v * phase_mie(mu, 0.75) + sky) + steam * (sun * v * phase_mie(mu, 0.6) + sky);
        s.extinction += rain + steam;
    }
    return s;
}

// Regenschleier: Fallstreifen im Muster, sie ziehen mit dem Regen und fallen nicht. Die
// Extinktion gilt für 1 bis 4 mm/h (Atlas 1953); überall 4 löschte das Bild.
fn rain_veil(p: vec3<f32>) -> f32 {
    let rate = rain_at(p);
    if (rate <= 0.0) {
        return 0.0;
    }
    let g = p.xz - RAIN_LEAN * p.y - WIND_DIR * light_info.shower.x;
    let n = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(g.x / 13.0, p.y / 60.0, g.y / 13.0), 0.0).a;
    return rate * (0.006 + 0.045 * smoothstep(0.50, 0.70, n));
}

// Dampf über nassem Boden, den die Sonne eben trifft: einzelne Schwaden, die an festen
// Stellen aus dem Boden steigen, sich im Wind neigen und mit der Höhe zerfasern. Der
// Nachlauf in der Karte lässt sie hinter dem Licht noch stehen, eine Böe reißt sie ab.
// Breit und dünn: feinere Fetzen löst das Volumen (9 Pixel je Säule) nicht auf, sie
// stünden als Wattebäusche da.
fn steam_at(p: vec3<f32>) -> f32 {
    let above = p.y - air_ground(p.xz, 3.0);
    if (above > 1.8) {
        return 0.0;
    }
    let late = shower_at(p, sun_lean(), light_info.shower.x, 0.0).b;
    if (late < 0.3) {
        return 0.0;
    }
    let up = max(above, 0.0);
    let w = wind_at(p.xz, up, frame.time.x);
    // Zurück zum Fuß der Schwade: oben ist sie weiter verweht.
    let foot = p.xz - w.dir * up * (0.5 + 1.5 * w.gust);
    let lit = sun_visibility_lod(vec3<f32>(foot.x, p.y - above + 0.1, foot.y), 2.0);
    let source = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(foot.x, 0.0, foot.y) / 13.0, 0.0).a;
    // Aufstieg 0,25 Einheiten je Sekunde, gerafft wie der Schauer.
    let q = vec3<f32>(foot.x, 0.35 * (p.y - 0.25 * frame.time.x), foot.y);
    let n = textureSampleLevel(noise_volume, samp_wrap, q / 6.5, 0.0);
    let least = mix(0.34, 0.58, up / 1.8);
    let wisp = smoothstep(least, least + 0.30, n.a);
    return 0.75 * shower_strength() * smoothstep(0.3, 0.85, late) * lit * smoothstep(0.50, 0.68, source) * wisp
        * exp(-up / 0.8) * (1.0 - 0.6 * w.gust) * light_field_weight(p.xz);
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
    // Die Schwaden ziehen mit der Luft, jede Böe schiebt sie ein Stück weiter und reißt
    // sie dabei auf.
    let w = wind_at(p.xz, max(above, 0.0), frame.time.x);
    let drift = wind_drift(p.xz, frame.time.x, 1.6);
    let q = (p - vec3<f32>(drift.x, 0.0, drift.y)) * vec3<f32>(1.0, 1.7, 1.0);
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
    let body = bank * torn * mix(0.35, 1.0, pool.a) 
        // Am Tag bleiben Schwaden, kein Schleier über der ganzen Aue.
        * smoothstep(mix(0.50, 0.30, min(2.0 * lie, 1.0)), mix(0.62, 0.52, min(2.0 * lie, 1.0)), broad.a + 0.35 * lie);
    return body * mix(1.0 - v, 1.0, max(lie, 0.08)) * (0.45 + 0.75 * fine.g) * light_field_weight(p.xz) * (1.0 - 0.7 * w.gust);
}

// Abends dampft das noch warme Wasser in die kühle Talluft: dünne Schleier eine halbe Einheit
// über den Flüssen, die mit dem Wind den Lauf entlangziehen und in der Böe reißen. Höher stand
// er als Ballen am Zusammenfluss.
fn river_mist(p: vec3<f32>, blur: f32) -> f32 {
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 0.0;
    }
    let pool = textureSampleLevel(fog_pool, samp_linear, uv, 0.0);
    let above = p.y - pool.r;
    if (pool.b < 0.02 || above > 1.4 + blur || above < -1.5) {
        return 0.0;
    }
    let drift = wind_drift(p.xz, frame.time.x, 1.0);
    let q = (p - vec3<f32>(drift.x, 0.12 * frame.time.x, drift.y)) * vec3<f32>(1.0, 1.6, 1.0);
    let n = textureSampleLevel(noise_volume, samp_wrap, q / 7.3, 0.0);
    let wisp = smoothstep(0.42, 0.68, n.a + 0.35 * (n.g - 0.55));
    let soft = 0.35 + 0.5 * blur;
    return 0.20 * smoothstep(0.02, 0.6, pool.b) * (0.25 + 0.75 * wisp) * smoothstep(0.30 + soft, 0.30 - soft, above + 0.5 * (0.5 - n.a))
        * (1.0 - 0.6 * wind_at(p.xz, 0.5, frame.time.x).gust);
}

// Dunstschicht unter der Inversion: Aerosol, das der Tag nicht über diese Höhe
// hebt. In ihr stehen die Lichtfinger, die Scharten und Wolkenlücken werfen.
fn layer_at(p: vec3<f32>) -> f32 {
    let wave = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(p.x - 0.1 * frame.time.x, 0.0, p.z) / 90.0, 0.0).a;
    let top = frame.grid.w + sw(SW_AIR_LAYER_TOP) + 3.0 * (wave - 0.5);
    return sw(SW_AIR_LAYER) * smoothstep(1.2, -1.2, p.y - top) * (0.6 + 0.8 * wave);
}

// Liegt der Strahl an `p` samt seinen Nachbarn (zweieinhalb Säulen, das Lesen filtert) unter
// Land oder Meer? Dahinter sieht ihn niemand. `wide`: Breite einer Säule an p.
fn buried(p: vec3<f32>, wide: f32) -> bool {
    let y = p.y + 2.5 * wide + 1.0;
    if (y > SUN_H_LOW + SUN_H_SPAN) {
        return false;
    }
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return y < frame.grid.w;
    }
    let lod = clamp(ceil(log2(2.0 * wide / surface_texel())), 2.0, f32(textureNumLevels(height_minmax)) - 1.0);
    let size = vec2<f32>(textureDimensions(height_minmax, i32(lod)));
    let least = textureLoad(height_minmax, vec2<i32>(min(uv * size, size - 1.0)), i32(lod)).x;
    return y < max(least + lift_at(p.xz).x, frame.grid.w);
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
    var hidden = false;
    // Auf einer langsamen GPU (`frame.camera.w` über 1) genügt ein Abgriff je Scheibe.
    let fine = select(2, 1, frame.camera.w > 1.0);
    for (var k = 0u; k < size.z; k++) {
        let t1 = air_distance(f32(k) / f32(size.z - 1u), r);
        // Der Rest der Säule behält die letzten Werte.
        hidden = hidden || buried(cam + dir * t0, spread * t0);
        let steps = select(select(fine, 10, k == 0u), 0, hidden);
        let dt = (t1 - t0) / f32(max(steps, 1));
        for (var j = 0; j < steps; j++) {
            let t = t0 + (f32(j) + 0.5) * dt;
            let s = air_at(cam + dir * t, mu, max(spread * t, dt), dt * abs(dir.y),
                1.0 + sw(SW_AIR_FAR) * smoothstep(r.y, 3.5 * r.y, t));
            let step_t = exp(-s.extinction * dt);
            light += through * s.source * (1.0 - step_t) / max(s.extinction, vec3<f32>(1e-9));
            through *= step_t;
        }
        t0 = t1;
        textureStore(scatter_out, vec3<u32>(id.xy, k), vec4<f32>(light, 1.0));
        textureStore(transmit_out, vec3<u32>(id.xy, k), vec4<f32>(through, 1.0));
    }
}
