// Wolken: EINE Dichte für Körper, Selbstschatten, Schatten auf Land und Meer
// und Lichtschächte im Dunst.
//
// Kumuli: `cloud_shape` (fields/light/cloud_shape.wgsl) hält eine Kachel voller
// Wolken als Abstandsfeld; zur Laufzeit kommen nur Zug, die Lichtung über der
// Insel und feines Rauschen dazu. `cloud_od` ist die optische Tiefe zur Sonne in
// Scherkoordinaten: jede Säule läuft entlang eines Sonnenstrahls, benannt nach
// dem Punkt, an dem er die Wolkenbasis trifft. Unter der Basis liest man damit
// ohne Marsch den Schatten jedes Punkts.
//
// Hangwolken: `cloud_bank` (fields/light/cloud_bank.wgsl), aus Westwind, Feuchte
// und Anstieg des Geländes.
#import "common/light_fields.wgsl"

@group(4) @binding(14) var cloud_bank: texture_2d<f32>;       // s. cloud_bank.wgsl
@group(4) @binding(17) var cloud_shape: texture_3d<f32>;      // Abstand zur Wolke (Welteinheiten), z = Höhe
@group(4) @binding(18) var cloud_od: texture_3d<f32>;         // optische Tiefe zur Sonne, geschert
@group(4) @binding(19) var noise_volume: texture_3d<f32>;     // s. fields/light/noise.wgsl
@group(4) @binding(20) var samp_wrap: sampler;

const CLOUD_TILE: f32 = 384.0;
const CLOUD_THICK: f32 = 12.0;
// Amplitude des Laufzeit-Rauschens: so weit außerhalb ist sicher nichts.
const CLOUD_DETAIL: f32 = 1.0;

fn cloud_base() -> f32 {
    return sw(SW_CLOUD_BASE);
}

// Zug mit dem Westwind der Simulation (+x), leicht nach Süden drehend.
fn cloud_drift() -> vec2<f32> {
    return vec2<f32>(1.0, 0.22) * (frame.time.x * sw(SW_CLOUD_WIND) + sw(SW_CLOUD_SHIFT));
}

// Um so viele Einheiten schrumpfen (> 0) oder wachsen (< 0) die Kumuli an xz:
// Thermik, Lee und freie Gipfel aus `cloud_bank`; weit draußen unverändert.
fn cloud_clearing(xz: vec2<f32>) -> f32 {
    let c = frame.field_rect.xy + 0.5 * frame.field_rect.w;
    let d = distance(xz, c) / (0.5 * frame.field_rect.w);
    if (d > 1.9) {
        return 0.0;
    }
    return sw(SW_CLOUD_CLEAR) * textureSampleLevel(cloud_bank, samp_linear, sim_uv(xz), 0.0).a * (1.0 - smoothstep(1.1, 1.9, d));
}

// Abstand zur groben Form: < 0 innen.
fn cloud_distance(p: vec3<f32>) -> f32 {
    let y = p.y - cloud_base();
    let n = f32(textureDimensions(cloud_shape).z);
    let uvw = vec3<f32>((p.xz - cloud_drift()) / CLOUD_TILE, (clamp(y / CLOUD_THICK, 0.0, 1.0) * (n - 1.0) + 0.5) / n);
    let d = textureSampleLevel(cloud_shape, samp_wrap, uvw, 0.0).r + cloud_clearing(p.xz) - sw(SW_CLOUD_GROW);
    // Die Basis bleibt auf dem Kondensationsniveau, wie sehr die Wolke auch wächst.
    return max(d, 0.7 - y);
}

// Tiefe unter der Wolkenoberfläche (> 0 innen). `detail` 0…1 blendet das feinste
// Rauschen aus, wo ein Schritt es überspringt.
fn cloud_inside(p: vec3<f32>, d: f32, detail: f32) -> f32 {
    let h = (p.y - cloud_base()) / CLOUD_THICK;
    if (d > CLOUD_DETAIL || h < 0.0 || h > 1.0) {
        return -1.0;
    }
    let drift = cloud_drift();
    let q = (p - vec3<f32>(drift.x, 0.0, drift.y)) / 7.0;
    // Quellkuppen: runde Zellen in drei Größen (1,8 / 0,5 / 0,2 Einheiten), die
    // Zellwände schneiden scharfe Kerben ein. Zur Basis hin glatt.
    let up = smoothstep(0.015, 0.16, h);
    let a = textureSampleLevel(noise_volume, samp_wrap, q, 0.0);
    var inside = -d + (a.g - 0.56) * mix(0.5, 2.0, up);
    if (inside < -0.75 || inside > 1.6) {
        return inside;
    }
    let b = textureSampleLevel(noise_volume, samp_wrap, q * 3.1 + 0.37, 0.0);
    inside += (b.g - 0.56) * mix(0.55, 0.85, up);
    if (detail > 0.0) {
        let c = textureSampleLevel(noise_volume, samp_wrap, q * 7.3 + vec3<f32>(0.11, 0.53, 0.29), 0.0);
        // Fransen nur außen, wo trockene Luft einmischt.
        inside -= (1.0 - c.b) * 0.34 * detail * (1.0 - smoothstep(0.0, 0.7, inside));
    }
    return inside;
}

// Dichte 0…1.
fn cloud_density(p: vec3<f32>, d: f32, detail: f32) -> f32 {
    return smoothstep(0.0, 0.16, cloud_inside(p, d, detail));
}

// Optische Tiefe der Kumuli von p zur Sonne.
fn cloud_sun_depth(p: vec3<f32>) -> f32 {
    let base = cloud_base();
    let h = (p.y - base) / CLOUD_THICK;
    if (h >= 1.0 || !sw_on(SW_CLOUDS)) {
        return 0.0;
    }
    let s = frame.sun_dir.xyz;
    // `cloud_od` steht auf dem Zug des letzten Rechnens; der Rest wird verschoben.
    let at = p.xz + s.xz / max(s.y, 0.02) * (base - p.y) - (cloud_drift() - light_info.cloud.xy);
    let n = f32(textureDimensions(cloud_od).z);
    return textureSampleLevel(cloud_od, samp_wrap, vec3<f32>(at / CLOUD_TILE, (max(h, 0.0) * (n - 1.0) + 0.5) / n), 0.0).r;
}

// Sonne nach den Kumuli für Flächen und Luft: ein Rest kommt gestreut durch.
fn cloud_sun_transmit(p: vec3<f32>) -> f32 {
    if (!sw_on(SW_CLOUD_SHADOW) || !sw_on(SW_CLOUDS)) {
        return 1.0;
    }
    return mix(1.0, mix(0.1, 1.0, exp(-cloud_sun_depth(p))), sw(SW_CLOUD_SHADOW));
}

// Sonnenlicht im Wolkeninneren bei optischer Tiefe `depth` zur Sonne. Einfach
// gestreutes Licht mit scharfer Vorwärtskeule gibt im Gegenlicht den silbernen
// Rand. Das übrige läuft durch viele Streuungen: es folgt dem Lichtfluss durch
// die Oberfläche (`flux`) und nimmt nach der Diffusionstheorie nur mit 1/(1 + τ')
// ab, deshalb sind Unterseiten grau und nicht schwarz.
fn scatter_sun(depth: f32, mu: f32, flux: f32) -> f32 {
    let once = mix(phase_mie(mu, 0.82), phase_mie(mu, -0.15), 0.3) * exp(-depth)
        + 0.45 * phase_mie(mu, 0.45) * exp(-0.35 * depth);
    return 0.85 * once + 0.13 * flux / (1.0 + 0.11 * depth);
}

fn sky_average() -> vec3<f32> {
    return vec3<f32>(light_globals.sky_sh[0].x, light_globals.sky_sh[1].x, light_globals.sky_sh[2].x)
        / 0.282095 / (4.0 * PI);
}

// Hangwolken: Extinktion je Welteinheit. Eine Schicht auf dem Niveau, auf dem
// die am Hang gehobene Luft kondensiert, dicht am Boden, vom Wind gezaust.
fn bank_density(p: vec3<f32>, fine: bool) -> f32 {
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 0.0;
    }
    let bank = textureSampleLevel(cloud_bank, samp_linear, uv, 0.0);
    if (bank.r < 0.02) {
        return 0.0;
    }
    let above = p.y - surface_height_lod(p.xz, 3.0);
    let thick = 1.4 + 2.6 * bank.r;
    let level = p.y - bank.g;
    let band = smoothstep(-0.9, 0.2, level) * (1.0 - smoothstep(0.35 * thick, thick, level));
    let near = exp(-max(above - 0.6, 0.0) / 1.5) * smoothstep(-0.1, 0.6, above);
    let body = band * near * bank.r;
    if (body < 0.02) {
        return 0.0;
    }
    let wind = vec3<f32>(frame.time.x * sw(SW_CLOUD_WIND) * 0.6 + sw(SW_CLOUD_SHIFT) * 0.2, 0.0, 0.0);
    // Entlang des Winds gestreckt. Grobe Wellen entscheiden, wo Schwaden stehen;
    // was davon Wolke wird, entscheidet die Schwelle auf dem ganzen Rauschen:
    // so sind auch die Körper zerrissen, nicht nur ihre Ränder.
    let q = (p - wind) * vec3<f32>(0.75, 1.25, 1.0);
    let patches = textureSampleLevel(noise_volume, samp_wrap, q / 41.0 + 0.21, 0.0).a;
    let cover = body * smoothstep(0.36, 0.60, patches);
    if (cover < 0.05) {
        return 0.0;
    }
    let a = textureSampleLevel(noise_volume, samp_wrap, q / 17.0, 0.0);
    var n = 0.52 * a.a + 0.26;
    if (fine) {
        let warp = (a.rgb - 0.5) * 2.2;
        let b = textureSampleLevel(noise_volume, samp_wrap, (q + warp - 0.5 * wind) / 6.1, 0.0);
        let c = textureSampleLevel(noise_volume, samp_wrap, (q + 1.6 * warp - 0.8 * wind) / 2.3, 0.0);
        n = 0.52 * a.a + 0.32 * b.g + 0.16 * c.g;
    }
    let least = 0.78 - 0.42 * cover;
    let d = smoothstep(least, least + 0.24, n) * (0.25 + 0.75 * cover) * 1.3;
    return max(d, 0.0) * sw(SW_CLOUD_BANKS);
}
