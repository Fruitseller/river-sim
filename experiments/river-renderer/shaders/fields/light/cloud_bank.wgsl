// Wo Wolken entstehen, einmal je Weltstand und Sonnenstand:
// r, g, b  Hangwolken: der Westwind der Simulation (+x) hebt feuchte Luft an den
//          Hängen, sie kondensiert im Luv, treibt über den Kamm und verdunstet im
//          Absinken (Föhn). Kondensat, Wolkenniveau, Feuchte.
// a        Kumuli: um wie viel sie schrumpfen (> 0) oder wachsen (< 0). Sie
//          leben von Warmluft, die über besonnten Hängen aufsteigt und mit dem
//          Wind ins Lee treibt; über kühlem Tiefland und in dem Ring absinkender
//          Luft um die Insel lösen sie sich auf. Gipfel, die bis ans
//          Kondensationsniveau reichen, stehen frei.
#import "common/clouds.wgsl"

@group(3) @binding(0) var bank_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var rain: texture_2d<f32>;    // Feuchte 0,18…1 (sim_rain)

// Die Feuchte ist zeilenweise gerechnet: quer zum Wind glätten.
fn moisture(uv: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var j = -3; j <= 3; j++) {
        for (var i = -1; i <= 1; i++) {
            sum += textureSampleLevel(rain, samp_linear, uv + vec2<f32>(f32(i), f32(j) * 1.5) / 90.0, 0.0).r;
        }
    }
    return sum / 21.0;
}

// Anteil Land um xz (0…1), grob.
fn land_at(xz: vec2<f32>, lod: f32) -> f32 {
    return smoothstep(-0.2, 0.6, surface_height_lod(xz, lod) - frame.grid.w);
}

// Warmluft an xz: Einstrahlung auf die Hänge stromauf, dazu der Vorsprung hoher
// Heizflächen gegenüber der Luft ihrer Höhe.
fn thermal(xz: vec2<f32>) -> f32 {
    var sum = 0.0;
    var weight = 0.0;
    for (var j = -2; j <= 2; j++) {
        for (var i = 0; i < 7; i++) {
            // 1 bis 13 Einheiten stromauf, seitlich ein Fächer.
            let s = 1.0 + 2.0 * f32(i);
            let q = xz - vec2<f32>(s, f32(j) * (1.2 + 0.25 * s) + 0.22 * s);
            let w = exp(-s / 7.0) * exp(-0.25 * f32(j * j));
            let n = surface_normal_lod(q, 5.0);
            let sun = max(dot(n, frame.sun_dir.xyz), 0.0) * sun_heated(q);
            let ridge = surface_height_lod(q, 6.0) - surface_height_lod(q, 8.0);
            sum += w * land_at(q, 5.0) * (sun + 0.09 * ridge);
            weight += w;
        }
    }
    // Relativ zur ebenen Fläche: der Sonnenstand allein macht keine Wolken.
    return sum / weight / max(frame.sun_dir.y, 0.15);
}

// Bergschatten heizt nicht.
fn sun_heated(xz: vec2<f32>) -> f32 {
    let y = surface_height_lod(xz, 5.0) + 0.3;
    let rel = xz - light_info.sun_map.xy;
    let p = vec2<f32>(dot(rel, light_info.sun_axes.xy), dot(rel, light_info.sun_axes.zw));
    let h = SUN_H_LOW + SUN_H_SPAN * textureSampleLevel(field_sun_h, samp_linear, p * light_info.sun_map.z + 0.5, 4.0);
    return smoothstep(-0.8, 0.8, y - h.y);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(bank_out));
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let lod = 6.0;                      // 1,8 Einheiten: Berge, nicht Rinnen
    let ds = 1.2;
    var water = 0.0;
    for (var k = 0; k < 20; k++) {
        let s = f32(k) * ds;
        // Fächer: die Luft weicht seitlich aus.
        let side = f32((k * 7) % 5 - 2) * 0.12 * s;
        let q = xz - vec2<f32>(s, side);
        let rise = surface_height_lod(q + vec2<f32>(ds, 0.0), lod) - surface_height_lod(q - vec2<f32>(ds, 0.0), lod);
        let m = moisture(sim_uv(q));
        water += (max(rise, 0.0) * m * 0.55 - max(-rise, 0.0) * 0.5) * exp(-s / 6.0);
    }
    // Ein einzelner Kegel hebt zu wenig Luft: ohne das säße auf jeder Spitze ein Ball.
    water *= 1.0 - 0.9 * smoothstep(0.9, 1.7, surface_height_lod(xz, 5.0) - surface_height_lod(xz, 8.0));
    let m = moisture(uv);
    // Kondensationsniveau: feuchte Luft kondensiert tiefer.
    let level = frame.grid.w + mix(8.5, 4.2, m);

    // Kumuli: +1 löst mittlere Wolken auf, −1 lässt sie wachsen.
    let heat = smoothstep(0.55, 1.15, thermal(xz));
    let near_land = land_at(xz, 8.0);
    // Über der Insel und im Ring um sie hält sich nur, was groß ist: Fetzen lägen als
    // Watte vor dem Tal, denn von oben gesehen stehen Wolken vor der Küste über dem Land.
    var shrink = mix(1.5, mix(1.8, 1.0, heat), near_land);
    // Freie Gipfel, über einen Umkreis von sechs Einheiten gemittelt: ein steiles Feld
    // schnitte die Wolken wie mit dem Messer ab. Ihre Ränder umspielen den Berg.
    var summit = 0.0;
    var weight = 0.0;
    for (var k = 0; k < 40; k++) {
        let r = 6.0 * sqrt((f32(k) + 0.5) / 40.0);
        let a = f32(k) * 2.39996;
        let w = 1.0 - 0.7 * r / 6.0;
        let h = surface_height_lod(xz + r * vec2<f32>(cos(a), sin(a)), 5.0);
        summit += w * smoothstep(cloud_base() - 4.5, cloud_base() - 0.5, h);
        weight += w;
    }
    shrink += 2.6 * smoothstep(0.02, 0.45, summit / weight);
    textureStore(bank_out, id.xy, vec4<f32>(smoothstep(0.15, 1.6, water), level, m, shrink));
}
