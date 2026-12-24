// Sand und Schnee je Bildpunkt: was feiner ist als ein Texel des Reliefs (Rippeln, Korn, Spülsaum,
// verwehte Schneekante). Ort und Menge sagt das Gebackene (fields/relief/material.wgsl), hier
// kommt nur die Feinform dazu. Jede Form blendet aus, bevor sie unter zwei Bildpunkte fällt: fern flimmert nichts.
#import "common/noise.wgsl"

struct LooseDetail {
    albedo: vec3<f32>,
    bump: vec3<f32>,     // Neigung der Normalen (Welt)
    rough: f32,
}

// Anteil einer Form der Wellenlänge `size` bei der Bildpunktgröße px.
fn shown(size: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(0.16, 0.42, px / size);
}

// Windrippeln quer zum Wind: verbogene Kämme, die sich gabeln und aussetzen. xy Neigung, z Kamm 0…1.
fn wind_ripples(xz: vec2<f32>, size: f32) -> vec3<f32> {
    let bend = vnoise_d(xz / size * 0.13) + 0.45 * vnoise_d(xz / size * 0.31 + 7.7);
    let dir = vec2<f32>(0.93, 0.37);
    let phase = 6.2831853 * (dot(xz, dir) / size + 2.6 * bend.x);
    let way = dir / size + 2.6 * bend.yz * 0.16 / size;
    // Lee steiler als Luv.
    let lean = sin(phase + 0.45 * sin(phase));
    return vec3<f32>(normalize(way) * cos(phase + 0.45 * sin(phase)), 0.5 + 0.5 * lean);
}

// Sand. `over_sea` Höhe über dem Meer, `wet` schon gebackene Nässe, `grain` Körnung um 1 (Scan).
fn sand_detail(xz: vec2<f32>, over_sea: f32, wet: f32, grain: f32, px: f32, base: vec3<f32>, rough: f32) -> LooseDetail {
    var o = LooseDetail(base, vec3<f32>(0.0), rough);
    let broad = vnoise(xz * 2.7 + 3.0);
    // Wasserlinie: nass und dunkel, weich ins Trockene; sie folgt den Zungen der letzten Welle.
    let tongue = 0.016 * (vnoise(xz * 5.0 + 11.0) - 0.5) + 0.008 * (vnoise(xz * 17.0) - 0.5);
    let level = over_sea + tongue;
    let sea = 1.0 - smoothstep(0.20, 0.40, over_sea);
    let damp = sea * (1.0 - smoothstep(0.004, 0.030, level)) * (1.0 - wet);
    let dry = (1.0 - max(damp, wet)) * smoothstep(0.0, 0.03, over_sea + 1.0 - sea);
    o.albedo *= mix(vec3<f32>(1.0), vec3<f32>(0.56, 0.52, 0.49), damp);
    o.rough = mix(o.rough, 0.38, 0.8 * damp);
    // Sanfte Buckel, darauf Rippeln in zwei Größen, in Feldern.
    let swell = vnoise_d(xz * 4.2 + 23.0);
    o.bump -= vec3<f32>(swell.y, 0.0, swell.z) * 0.10 * shown(0.24, px);
    let fields_ = smoothstep(0.34, 0.62, broad);
    let large = wind_ripples(xz, 0.040);
    let small = wind_ripples(ROT2 * xz + 5.0, 0.013);
    let a = dry * shown(0.040, px) * mix(0.35, 1.0, fields_);
    let b = dry * shown(0.013, px) * mix(1.0, 0.45, fields_);
    let turned = small.xy * ROT2;
    o.bump -= vec3<f32>(large.x, 0.0, large.y) * 0.34 * a + vec3<f32>(turned.x, 0.0, turned.y) * 0.20 * b;
    o.albedo *= 1.0 + 0.20 * a * (large.z - 0.5) + 0.09 * b * (small.z - 0.5);
    // Flecken: gröberer Sand liegt dunkler, verwehter heller.
    o.albedo *= mix(vec3<f32>(0.95, 0.94, 0.92), vec3<f32>(1.14, 1.13, 1.11), smoothstep(0.25, 0.75, broad));
    o.albedo *= mix(1.0, grain, 0.75);
    // Einzelne Quarzkörner blitzen, ortsfest und nur dicht vor der Kamera.
    let spark = step(0.985, hash21(vec2<i32>(floor(xz / 0.0016)))) * (1.0 - smoothstep(0.0004, 0.0011, px)) * dry;
    o.albedo = mix(o.albedo, vec3<f32>(0.72, 0.68, 0.60), 0.6 * spark);
    o.rough = mix(o.rough, 0.25, spark);
    // Spülsaum: Tang, Muscheln und Kiesel dort, wo die höchste Welle liegen blieb.
    let line = sea * exp(-pow((level - 0.046) / 0.006, 2.0)) + 0.45 * sea * exp(-pow((level - 0.080) / 0.006, 2.0));
    let weed = shown(0.030, px) * line * smoothstep(0.50, 0.68, vnoise(xz * 34.0) * 0.6 + vnoise(ROT2 * xz * 88.0) * 0.4);
    o.albedo = mix(o.albedo, vec3<f32>(0.060, 0.046, 0.026), 0.85 * weed);
    for (var k = 0; k < 2; k++) {
        let size = select(0.0055, 0.0105, k == 1);
        let fade = shown(size, px);
        if (fade <= 0.0) {
            continue;
        }
        let t = tussocks(xz / size + 9.1 * f32(k), 611 + k);
        let share = 0.002 + 0.22 * line * smoothstep(0.40, 0.62, vnoise(xz * 8.0 + 13.0)) + 0.045 * smoothstep(0.70, 0.85, vnoise(xz * 6.0 + 40.0));
        let on = fade * step(1.0 - share, t.w) * smoothstep(0.45, 0.62, t.z);
        let kind = fract(t.w * 91.7);
        // Muschelweiß, Ocker und grauer Kiesel.
        let tone = select(select(vec3<f32>(0.21, 0.20, 0.19), vec3<f32>(0.36, 0.22, 0.12), kind > 0.45), vec3<f32>(0.66, 0.60, 0.52), kind > 0.70);
        o.albedo = mix(o.albedo, tone * mix(0.7, 1.1, t.z), on);
        o.bump += vec3<f32>(-t.x, 0.0, -t.y) * 0.22 * on;
        // Der Stein liegt im eigenen Schatten.
        o.albedo *= 1.0 - 0.35 * fade * step(1.0 - share, t.w) * smoothstep(0.20, 0.40, t.z) * (1.0 - smoothstep(0.45, 0.62, t.z));
    }
    return o;
}

// Schnee. `amount` 0…1 gebackene Deckung, `pit` Ritzen des Gesteins darunter, `rock` dessen Farbe.
// Der Rand reißt an der Feinform auf: Schnee hält sich in Ritzen, Kanten wehen frei.
fn snow_cover(xz: vec2<f32>, amount: f32, pit: f32, n_y: f32, px: f32) -> f32 {
    let mixed = 4.0 * amount * (1.0 - amount);
    var streak = 0.5;
    var fine = 0.5;
    if (mixed > 0.02 && px < 0.03) {
        streak = mix(0.5, vnoise(vec2<f32>(xz.x * 9.0, xz.y * 26.0) + 3.0), shown(0.07, px));
        if (px < 0.009) {
            fine = mix(0.5, 0.6 * vnoise(ROT2 * xz * 38.0) + 0.4 * vnoise(xz * 97.0), shown(0.022, px));
        }
    }
    let t = amount + mixed * (0.60 * (streak - 0.5) + 0.62 * (fine - 0.5) + 0.45 * pit + 0.35 * (n_y - 0.75));
    let e = clamp(0.10 + 12.0 * px, 0.10, 0.45);
    return smoothstep(0.5 - e, 0.5 + e, t);
}

fn snow_detail(xz: vec2<f32>, px: f32, base: vec3<f32>, rough: f32) -> LooseDetail {
    var o = LooseDetail(base, vec3<f32>(0.0), rough);
    if (px > 0.042) {
        return o;
    }
    // Windgangeln: lange, schräge Kämme, dazwischen glatte Platten.
    let sastrugi = vnoise_d(vec2<f32>(xz.x * 5.5 + 1.4 * vnoise(xz * 2.0), xz.y * 17.0));
    let small = vnoise_d(ROT2 * vec2<f32>(xz.x * 21.0, xz.y * 58.0) + 4.0);
    let plate = smoothstep(0.35, 0.65, vnoise(xz * 1.7 + 19.0));
    let a = shown(0.10, px) * mix(0.35, 1.0, plate);
    let b = shown(0.030, px) * mix(1.0, 0.4, plate);
    let turned = (vec2<f32>(small.y * 21.0, small.z * 58.0) * ROT2) * 0.0042;
    o.bump -= vec3<f32>(sastrugi.y * 5.5, 0.0, sastrugi.z * 17.0) * 0.016 * a + vec3<f32>(turned.x, 0.0, turned.y) * b;
    // Mulden sammeln Schatten und sind bläulicher, Kämme heller.
    o.albedo *= mix(vec3<f32>(0.86, 0.91, 0.98), vec3<f32>(1.03), clamp(0.5 + (sastrugi.x - 0.5) * 1.3 * a + (small.x - 0.5) * 0.7 * b, 0.0, 1.0));
    // Kristalle: ortsfest, wenige, nur nah.
    let spark = step(0.988, hash21(vec2<i32>(floor(xz / 0.0019)) + 77)) * (1.0 - smoothstep(0.0005, 0.0013, px));
    o.albedo = mix(o.albedo, vec3<f32>(0.95), 0.6 * spark);
    o.rough = mix(o.rough, 0.22, spark);
    return o;
}
