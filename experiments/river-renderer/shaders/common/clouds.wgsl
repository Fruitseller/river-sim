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
// Wolkentürme: `tower_shape`, `tower_od`, dasselbe in groß, weit um die Insel.
//
// Hangwolken: `cloud_bank` (fields/light/cloud_bank.wgsl), aus Westwind, Feuchte
// und Anstieg des Geländes.
#import "common/light_fields.wgsl"
#import "common/shower.wgsl"

@group(4) @binding(14) var cloud_bank: texture_2d<f32>;       // s. cloud_bank.wgsl
@group(4) @binding(17) var cloud_shape: texture_3d<f32>;      // Abstand zur Wolke (Welteinheiten), z = Höhe
@group(4) @binding(18) var cloud_od: texture_3d<f32>;         // optische Tiefe zur Sonne, geschert
@group(4) @binding(19) var noise_volume: texture_3d<f32>;     // s. fields/light/noise.wgsl
@group(4) @binding(20) var samp_wrap: sampler;
@group(4) @binding(37) var tower_shape: texture_3d<f32>;      // Wolkentürme, wie `cloud_shape`
@group(4) @binding(38) var tower_od: texture_3d<f32>;         // ihre optische Tiefe, wie `cloud_od`

const CLOUD_TILE: f32 = 384.0;
const CLOUD_THICK: f32 = 7.0;
// Amplitude des Laufzeit-Rauschens: so weit außerhalb ist sicher nichts.
const CLOUD_DETAIL: f32 = 1.4;

fn cloud_base() -> f32 {
    return sw(SW_CLOUD_BASE);
}

// Zug mit dem Wind (`WIND_DIR`, eine Richtung für alles, was weht).
fn cloud_drift() -> vec2<f32> {
    return WIND_DIR * (frame.time.x * sw(SW_CLOUD_WIND) + sw(SW_CLOUD_SHIFT));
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
    return cloud_distance_at(p, cloud_drift());
}

fn cloud_distance_at(p: vec3<f32>, drift: vec2<f32>) -> f32 {
    let y = p.y - cloud_base();
    let n = f32(textureDimensions(cloud_shape).z);
    let uvw = vec3<f32>((p.xz - drift) / CLOUD_TILE, (clamp(y / CLOUD_THICK, 0.0, 1.0) * (n - 1.0) + 0.5) / n);
    let d = textureSampleLevel(cloud_shape, samp_wrap, uvw, 0.0).r + cloud_clearing(p.xz) - sw(SW_CLOUD_GROW);
    // Die Basis bleibt auf dem Kondensationsniveau, wie sehr die Wolke auch wächst.
    return max(d, 0.7 - y);
}

// Tiefe unter der Wolkenoberfläche (> 0 innen). `detail` 0…1 blendet das feinste
// Rauschen aus, wo ein Schritt es überspringt.
fn cloud_inside(p: vec3<f32>, d: f32, detail: f32) -> f32 {
    let y = p.y - cloud_base();
    if (d > CLOUD_DETAIL || y < 0.0 || y > CLOUD_THICK) {
        return -1.0;
    }
    let drift = cloud_drift();
    // Der Wind nimmt mit der Höhe zu: die Oberseiten eilen voraus, die Fransen
    // liegen schräg und längs des Winds.
    let q = vec3<f32>(p.x - drift.x - 0.7 * y, p.y, p.z - drift.y) * vec3<f32>(0.65, 1.3, 1.0) / 7.0;
    let up = smoothstep(0.1, 1.4, y);
    // Zerrissen vom weichen Rauschen (a), etwas aufgequollen von den Zellen (g).
    let a = textureSampleLevel(noise_volume, samp_wrap, q, 0.0);
    var inside = -d + (a.a - 0.5) * 3.2 + (a.g - 0.56) * mix(0.2, 0.9, up);
    if (inside < -1.0 || inside > 2.4) {
        return inside;
    }
    let b = textureSampleLevel(noise_volume, samp_wrap, q * 2.7 + 0.37, 0.0);
    inside += (b.a - 0.5) * 1.7 + (b.g - 0.56) * mix(0.15, 0.55, up);
    if (detail > 0.0) {
        let c = textureSampleLevel(noise_volume, samp_wrap, q * 6.9 + vec3<f32>(0.11, 0.53, 0.29), 0.0);
        // Fransen, wo trockene Luft einmischt: außen stark, im Kern nicht.
        inside -= (1.0 - c.b) * 0.55 * detail * (1.0 - smoothstep(0.0, 1.3, inside));
    }
    return inside;
}

// Dichte 0…1: der Rand läuft über fast eine Einheit aus, das Meer scheint durch.
fn cloud_density(p: vec3<f32>, d: f32, detail: f32) -> f32 {
    return smoothstep(0.0, 0.95, cloud_inside(p, d, detail));
}

// --- Wolkentürme (fields/light/tower_shape.wgsl): dieselbe Basis, bis zu 70 Einheiten hoch. Sie
// stehen im Ring um die Insel und dahinter bis zum Horizont.
const TOWER_TILE: f32 = 1152.0;
const TOWER_THICK: f32 = 72.0;
const TOWER_SIGMA: f32 = 0.85;      // Extinktion je Welteinheit
const TOWER_DETAIL: f32 = 4.2;      // so weit reicht das Laufzeit-Rauschen nach außen

// Um so viele Einheiten schrumpfen die Türme an xz. Über der Insel stehen keine, sie rahmen sie;
// zur Sonne hin bleibt ein Fenster offen, durch das ihr Licht die Insel trifft. Weiter draußen
// ist jeder Turm so tief über dem Horizont, dass er die Sonne nicht mehr erreicht.
fn tower_clearing(xz: vec2<f32>) -> f32 {
    let half_ = 0.5 * frame.field_rect.w;
    let rel = xz - (frame.field_rect.xy + half_);
    let d = length(rel);
    let sun = frame.sun_dir.xz / max(length(frame.sun_dir.xz), 1e-4);
    let toward = dot(rel, sun) / max(d, 1.0);
    let window = smoothstep(0.62, 0.95, toward) * (1.0 - smoothstep(6.0 * half_, 11.0 * half_, d));
    return 72.0 * (1.0 - smoothstep(1.5 * half_, 4.0 * half_, d)) + 34.0 * window + 16.0 * (1.0 - sw(SW_CLOUD_TOWERS));
}

// Abstand zur Oberfläche und `tower_clearing` an diesem Ort.
fn tower_distance(p: vec3<f32>) -> vec2<f32> {
    return tower_distance_at(p, cloud_drift());
}

fn tower_distance_at(p: vec3<f32>, drift: vec2<f32>) -> vec2<f32> {
    let y = p.y - cloud_base();
    let n = f32(textureDimensions(tower_shape).z);
    // Wo sie schrumpfen, sinken sie zugleich unter das Kondensationsniveau: So bleibt die Basis
    // flach. Nur geschrumpft hingen schiefe Reste ohne Boden am Himmel.
    let c = tower_clearing(p.xz);
    let uvw = vec3<f32>((p.xz - drift) / TOWER_TILE, (clamp((y + max(c, 0.0)) / TOWER_THICK, 0.0, 1.0) * (n - 1.0) + 0.5) / n);
    return vec2<f32>(max(textureSampleLevel(tower_shape, samp_wrap, uvw, 0.0).r + 0.45 * c, 0.8 - y), c);
}

// Tiefe unter der Oberfläche samt Blumenkohl; `at` ist `tower_distance(p)`, `fine` 0…1 blendet die kleinen Knollen ein.
fn tower_inside(p: vec3<f32>, at: vec2<f32>, fine: f32) -> f32 {
    if (at.x > TOWER_DETAIL) {
        return -1.0;
    }
    let y = p.y - cloud_base();
    let drift = cloud_drift();
    // Die Knollen steigen langsam auf: die Türme quellen, während sie ziehen.
    let q = vec3<f32>(p.x - drift.x - 0.12 * y, p.y - 0.10 * frame.time.x, p.z - drift.y);
    let up = smoothstep(0.0, 6.0, y);
    let a = textureSampleLevel(noise_volume, samp_wrap, q / 41.0, 0.0);
    var inside = -at.x + (a.g - 0.58) * mix(1.5, 7.0, up) + (a.a - 0.5) * 3.0;
    // Unten fransen sie aus und werden dünn, sonst stünde am Horizont eine gerade helle Kante. Nicht, wo sie zur Lichtung
    // hin unter die Basis sinken: Von den letzten Einheiten darüber blieben nur Fetzen. Ihr Schatten (`tower_od`) rechnet
    // unten weiter mit der vollen Wolke, das fällt bei bis zu 70 Einheiten Höhe nicht auf.
    let fray = 9.0 * a.b * (1.0 - smoothstep(0.0, 12.0, at.y));
    inside = min(inside, 0.25 * (y - 0.8 - fray));
    if (fine <= 0.0 || inside < -2.2 || inside > 4.0) {
        return inside;
    }
    let b = textureSampleLevel(noise_volume, samp_wrap, q / 13.7 + 0.31, 0.0);
    inside += fine * ((b.g - 0.58) * mix(0.6, 2.6, up) + (b.b - 0.58) * mix(0.3, 1.1, up));
    return inside;
}

// Optische Tiefe der Türme von p zur Sonne.
fn tower_sun_depth(p: vec3<f32>) -> f32 {
    let base = cloud_base();
    let h = (p.y - base) / TOWER_THICK;
    if (h >= 1.0 || !sw_on(SW_CLOUD_TOWERS) || !sw_on(SW_CLOUDS)) {
        return 0.0;
    }
    let s = frame.sun_dir.xyz;
    let at = p.xz + s.xz / max(s.y, 0.02) * (base - p.y) - (cloud_drift() - light_info.cloud.xy);
    let n = f32(textureDimensions(tower_od).z);
    return textureSampleLevel(tower_od, samp_wrap, vec3<f32>(at / TOWER_TILE, (max(h, 0.0) * (n - 1.0) + 0.5) / n), 0.0).r;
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
fn cumulus_sun_transmit(p: vec3<f32>) -> f32 {
    if (!sw_on(SW_CLOUD_SHADOW) || !sw_on(SW_CLOUDS)) {
        return 1.0;
    }
    return mix(1.0, mix(0.1, 1.0, exp(-cloud_sun_depth(p) - tower_sun_depth(p))), sw(SW_CLOUD_SHADOW));
}

// Sonne nach allem, was am Himmel steht: Kumuli und die Decke des Schauers.
fn cloud_sun_transmit(p: vec3<f32>) -> f32 {
    return cumulus_sun_transmit(p) * shower_sun(p);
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

// Hangwolken: Extinktion je Welteinheit. Eine Schicht auf dem Niveau, auf dem die am Hang
// gehobene Luft kondensiert, vom Wind gezaust. Sie folgt dem Gelände nur im Großen
// (`bank_lift`): an den nackten Boden geschmiegt läge sie als dünner Film auf jeder Wand und
// läse sich als weißer Fleck im Fels statt als Wolke davor.
fn bank_lift(p: vec3<f32>) -> f32 {
    return p.y - air_ground(p.xz, 6.5);
}

fn bank_density(p: vec3<f32>, fine: bool) -> f32 {
    let uv = sim_uv(p.xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 0.0;
    }
    let bank = textureSampleLevel(cloud_bank, samp_linear, uv, 0.0);
    if (bank.r < 0.02) {
        return 0.0;
    }
    let thick = 1.4 + 2.6 * bank.r;
    let level = p.y - bank.g;
    let band = smoothstep(-0.9, 0.2, level) * (1.0 - smoothstep(0.35 * thick, thick, level));
    if (band <= 0.0) {
        return 0.0;
    }
    // Zum Boden hin läuft sie aus, sonst schnitte jede Leiste eine Kante hinein.
    let near = smoothstep(4.2, 1.4, bank_lift(p)) * smoothstep(0.0, 1.1, p.y - air_ground(p.xz, 3.0));
    let body = band * near * smoothstep(0.0, 0.7, bank.r);
    if (body < 0.02) {
        return 0.0;
    }
    let wind = vec3<f32>(WIND_DIR.x, 0.0, WIND_DIR.y) * (frame.time.x * sw(SW_CLOUD_WIND) * 0.6 + sw(SW_CLOUD_SHIFT) * 0.2);
    // Im System des Winds: längs gestreckt, oben eilt sie voraus. So liegen die Fetzen schräg
    // im Wind statt als runder Ballen am Hang. Die Höhe zählt ÜBER dem Kondensationsniveau.
    let rel = p.xz - wind.xz;
    let along = dot(rel, WIND_DIR) - 0.9 * level;
    let across = dot(rel, vec2<f32>(-WIND_DIR.y, WIND_DIR.x));
    let q = vec3<f32>(0.40 * along, 1.5 * level, 1.05 * across);
    let patches = textureSampleLevel(noise_volume, samp_wrap, vec3<f32>(0.6 * rel.x, 0.0, 0.8 * rel.y) / 43.0 + 0.21, 0.0).a;
    let cover = body * smoothstep(0.44, 0.66, patches);
    if (cover < 0.05) {
        return 0.0;
    }
    let a = textureSampleLevel(noise_volume, samp_wrap, q / 17.0, 0.0);
    var n = 0.50 * a.a + 0.25;
    var frays = 0.5;
    if (fine) {
        // Verwirbelt (a.rgb): Zungen und Löcher statt gleichmäßigem Schleier, darauf Quellkuppen.
        let b = textureSampleLevel(noise_volume, samp_wrap, (q + 4.5 * (a.rgb - 0.5)) / 5.6, 0.0);
        let c = textureSampleLevel(noise_volume, samp_wrap, (q + 1.6 * (b.rgb - 0.5)) / 1.9, 0.0);
        n = 0.42 * a.a + 0.32 * b.a + 0.12 * b.g + 0.14 * c.a;
        frays = 1.0 - c.b;
    }
    // Der Kern deckt, nach außen reißt sie auf: dort frisst trockene Luft Fransen hinein.
    let least = 0.53 - 0.17 * cover;
    let inside = (n - least) / 0.19;
    let d = smoothstep(0.0, 1.0, inside - 0.75 * frays * (1.0 - smoothstep(0.3, 1.5, inside)));
    // Dünne Stellen, durch die der Fels scheint.
    // Der Kern bleibt durchscheinend: dichter
    // wurde er zum weißen Wattebausch vor dem Fels.
    return d * cover * mix(0.12, 0.50, smoothstep(0.46, 0.72, a.g)) * sw(SW_CLOUD_BANKS);
}
