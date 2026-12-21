// Licht auf eine Fläche: EINE Stelle für Licht-Pass, Forward-Flächen (Meer,
// Wasser, Gischt) und Luft. Weltposition und Normale hinein, Licht heraus.
//
//   irradiance(welt, n)         Sonne + Himmel + Abpraller, E/π (mal Albedo = Leuchtdichte)
//   sun_visibility(punkt)       sichtbarer Anteil der Sonnenscheibe 0…1 (Gelände, Kronen);
//                               `ShadePoint` aus shade_point(welt, n), Bildfelder nach Bedarf
//   sun_light(welt.y)           Sonne auf eine Fläche senkrecht zu ihr, E/π, ohne Schatten
//   sky_light(welt, n)          Himmelslicht nach Verdeckung, E/π
//   bounce_light(welt, n)       Licht von besonnten und hellen Hängen, E/π
//   scene_radiance(p, richtung) Himmel oder Gelände in einer Richtung (Spiegelung)
#import "common/sky.wgsl"

// Was ein beleuchteter Punkt über sich weiß. Neue Schattenquellen bekommen
// neue Felder hier, nicht neue Parameter an den Funktionen.
struct ShadePoint {
    world: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,      // Bildkoordinate, x < 0 = keine (Rechen-Pässe, Luft)
    class_id: u32,      // CLASS_* aus dem G-Buffer, 0 = unbekannt
}

fn shade_point(world: vec3<f32>, normal: vec3<f32>) -> ShadePoint {
    return ShadePoint(world, normal, vec2<f32>(-1.0), 0u);
}

// ---------------------------------------------------------------- Sonne

// Schattenhöhen (Welt-Y) an xz für vier Höhen auf der Sonnenscheibe, x = unterer
// Rand (höchster Schatten). Unter h.w liegt ein Punkt im Kernschatten, über
// h.x in voller Sonne.
fn sun_heights(xz: vec2<f32>, lod: f32) -> vec4<f32> {
    let rel = xz - light_info.sun_map.xy;
    let p = vec2<f32>(dot(rel, light_info.sun_axes.xy), dot(rel, light_info.sun_axes.zw));
    let edge = 0.5 * light_info.sun_map.w;
    if (p.x < -edge || abs(p.y) > edge) {
        return vec4<f32>(-1e3);
    }
    // Hinter der Insel (offenes Meer) fällt der Schatten linear weiter.
    let h = textureSampleLevel(field_sun_h, samp_linear, p * light_info.sun_map.z + 0.5, lod);
    return h - max(p.x - edge, 0.0) * light_info.sun_tan;
}

// Horizont an Höhe y auf der Scheibe: −1 unterer, +1 oberer Rand.
fn sun_horizon(h: vec4<f32>, y: f32) -> f32 {
    if (y >= h.x) {
        return -1.0;
    }
    if (y <= h.w) {
        return 1.0;
    }
    if (y >= h.y) {
        return mix(-1.0 / 3.0, -1.0, (y - h.y) / max(h.x - h.y, 1e-6));
    }
    if (y >= h.z) {
        return mix(1.0 / 3.0, -1.0 / 3.0, (y - h.z) / max(h.y - h.z, 1e-6));
    }
    return mix(1.0, 1.0 / 3.0, (y - h.w) / max(h.z - h.w, 1e-6));
}

// Anteil der Scheibe über einem waagerechten Horizont bei u.
fn disc_above(u: f32) -> f32 {
    let x = clamp(u, -1.0, 1.0);
    return (acos(x) - x * sqrt(1.0 - x * x)) / PI;
}

// Ein Abgriff, für Luft und grobe Empfänger.
fn sun_visibility_lod(world: vec3<f32>, lod: f32) -> f32 {
    return disc_above(sun_horizon(sun_heights(world.xz, lod), world.y));
}

// Gelände-Schatten mit dem Halbschatten der ganzen Scheibe: die Klammer trägt
// ihn entlang der Sonnenhöhe, fünf senkrechte Streifen quer dazu. Die
// Streifen liegen am Boden um Werferabstand × Winkel auseinander, der Abstand
// folgt aus der Breite der Klammer.
fn terrain_sun_visibility(world: vec3<f32>) -> f32 {
    let h = sun_heights(world.xz, 0.0);
    if (!sw_on(SW_SUN_PENUMBRA)) {
        return select(0.0, 1.0, world.y > 0.5 * (h.y + h.z));
    }
    let near = sun_heights(world.xz, 3.0);
    let r = light_info.sun_disc.x;
    let dist = max(near.x - near.w, h.x - h.w) * light_info.sun_disc.z / (2.0 * r);
    let side = light_info.sun_axes.zw * dist * r;
    var sum = 0.0;
    var weight = 0.0;
    for (var k = -2; k <= 2; k++) {
        let s = f32(k) * 0.4;
        let chord = sqrt(1.0 - s * s);
        let u = sun_horizon(select(sun_heights(world.xz + side * s, 0.0), h, k == 0), world.y);
        sum += clamp(chord - u, 0.0, 2.0 * chord) * 0.5;
        weight += chord;
    }
    return sum / weight;
}

// Höchstes Kronendach über Grund, das der Marsch erfasst (Welteinheiten).
const CROWN_TOP: f32 = 0.8;

// Durchlass der Baumkronen zur Sonne: Beer-Lambert durch die Kronenschicht.
fn crown_sun_transmit(world: vec3<f32>) -> f32 {
    if (!sw_on(SW_CROWN_SHADOW)) {
        return 1.0;
    }
    let over = surface_height(world.xz) + CROWN_TOP - world.y;
    if (over <= 0.0) {
        return 1.0;
    }
    let len = min(over / max(light_info.sun_disc.w, 0.05), 3.0);
    let steps = 14;
    let dt = len / f32(steps);
    var tau = 0.0;
    for (var k = 0; k < steps; k++) {
        let p = world + frame.sun_dir.xyz * (dt * (f32(k) + 0.5));
        let uv = sim_uv(p.xz);
        let c = textureSampleLevel(field_crown, samp_linear, uv, 0.0);
        if (c.a > 0.01) {
            let y = p.y - surface_height(p.xz);
            let soft = 0.03;
            tau += c.b * c.a * smoothstep(c.r - soft, c.r + soft, y) * (1.0 - smoothstep(c.g - soft, c.g + soft, y));
        }
    }
    return exp(-tau * dt * sw(SW_CROWN_SHADOW));
}

fn sun_visibility(s: ShadePoint) -> f32 {
    // Entlang der Normalen angehoben: die Fläche beschattet sich nicht selbst.
    let world = s.world + s.normal * 0.02;
    let v = terrain_sun_visibility(world);
    if (v <= 0.0) {
        return 0.0;
    }
    return v * crown_sun_transmit(world);
}

// Sonnenfarbe aus dem Durchlass der Luft: Gipfel stehen in hellerem, weißerem
// Licht als das Meer.
fn sun_light(y: f32) -> vec3<f32> {
    return ATM_SUN_E * atm_transmittance(altitude_km(y), light_info.sun_disc.w);
}

// ------------------------------------------------- Himmel und Abpraller

// 1 über dem Feld, 0 außerhalb (offenes Meer).
fn light_field_weight(xz: vec2<f32>) -> f32 {
    let d = abs(sim_uv(xz) - 0.5);
    return 1.0 - smoothstep(0.47, 0.5, max(d.x, d.y));
}

// Himmel über einem Bestand: was durch das Kronendach senkrecht noch ankommt.
fn crown_sky_transmit(world: vec3<f32>) -> f32 {
    if (!sw_on(SW_CROWN_SHADOW)) {
        return 1.0;
    }
    let c = textureSampleLevel(field_crown, samp_linear, sim_uv(world.xz), 2.0);
    let y = world.y - surface_height(world.xz);
    let depth = max(c.g - max(y, c.r), 0.0);
    return exp(-c.b * c.a * depth * 0.6 * sw(SW_CROWN_SHADOW));
}

fn sky_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let free = sky_irradiance(n);
    let w = light_field_weight(world.xz);
    if (w <= 0.0 || !sw_on(SW_SKY_SH)) {
        return free;
    }
    let uv = sim_uv(world.xz);
    let e = vec3<f32>(
        sh_irradiance(textureSampleLevel(field_irr_sky_r, samp_linear, uv, 0.0), n),
        sh_irradiance(textureSampleLevel(field_irr_sky_g, samp_linear, uv, 0.0), n),
        sh_irradiance(textureSampleLevel(field_irr_sky_b, samp_linear, uv, 0.0), n));
    // Kosinusgewichtet nimmt selbst eine Schlucht ihrem Boden nur ein Fünftel
    // des Himmels; der Exponent hebt den Unterschied Tal gegen Grat an.
    let open = clamp(e.g / max(free.g, 1e-5), 0.0, 1.0);
    return mix(free, e * pow(open, sw(SW_SKY_CONTRAST) - 1.0), w) * crown_sky_transmit(world);
}

fn bounce_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let w = light_field_weight(world.xz);
    if (w <= 0.0 || !sw_on(SW_GI_BOUNCE)) {
        return vec3<f32>(0.0);
    }
    let uv = sim_uv(world.xz);
    return w * sw(SW_GI_GAIN) * vec3<f32>(
        sh_irradiance(textureSampleLevel(field_irr_gi_r, samp_linear, uv, 0.0), n),
        sh_irradiance(textureSampleLevel(field_irr_gi_g, samp_linear, uv, 0.0), n),
        sh_irradiance(textureSampleLevel(field_irr_gi_b, samp_linear, uv, 0.0), n));
}

// Bestrahlung / π: mit der Albedo multipliziert ergibt das die Leuchtdichte.
fn irradiance(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var e = vec3<f32>(0.0);
    if (sw_on(SW_SUN)) {
        let ndl = dot(n, frame.sun_dir.xyz);
        if (ndl > 0.0) {
            e += sun_light(world.y) * ndl * sun_visibility(shade_point(world, n));
        }
    }
    if (sw_on(SW_SKY_LIGHT)) {
        e += sky_light(world, n) + bounce_light(world, n);
    }
    return e;
}

// ------------------------------------------------------------ Spiegelung

fn fresnel_water(cos_v: f32) -> f32 {
    return 0.02 + 0.98 * pow(1.0 - clamp(cos_v, 0.0, 1.0), 5.0);
}

// Leuchtdichte, die aus Richtung `dir` an `origin` ankommt: ein Strahl durch
// das Höhenfeld (hierarchisch über die Maxima), am Treffer die Abstrahlung
// aus dem Lichtfeld, sonst der Himmel. `spread` = Öffnung des Strahls (rad,
// 0 = Spiegel) wählt die Mip-Stufe des Treffers.
fn scene_radiance(origin: vec3<f32>, dir: vec3<f32>, spread: f32) -> vec3<f32> {
    let sky = sky_radiance(vec3<f32>(dir.x, max(dir.y, 0.004), dir.z));
    let t = trace_surface(origin, dir, 160.0);
    if (t < 0.0) {
        return sky;
    }
    let hit = origin.xz + dir.xz * t;
    let texel = frame.field_rect.w / f32(textureDimensions(field_rad).x);
    let lod = log2(max(t * spread / texel, 1.0));
    return textureSampleLevel(field_rad, samp_linear, sim_uv(hit), lod).rgb;
}

// Strecke bis zum Gelände, −1 = verfehlt.
fn trace_surface(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> f32 {
    let flat_len = max(length(dir.xz), 1e-4);
    let top = f32(textureNumLevels(height_minmax)) - 1.0;
    let cell0 = 2.0 * surface_texel();       // Kante eines Texels von height_minmax, Stufe 0
    var t = cell0 / flat_len;
    var level = 3.0;
    for (var k = 0; k < 96 && t < t_max; k++) {
        let p = origin + dir * t;
        let uv = sim_uv(p.xz);
        if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
            return -1.0;
        }
        let size = vec2<f32>(textureDimensions(height_minmax, i32(level)));
        let c = floor(uv * size);
        let hi = textureLoad(height_minmax, vec2<i32>(clamp(c, vec2<f32>(0.0), size - 1.0)), i32(level)).y;
        // Austritt aus dieser Zelle.
        let next = (c + select(vec2<f32>(0.0), vec2<f32>(1.0), dir.xz > vec2<f32>(0.0))) / size;
        let to = (next - uv) * frame.field_rect.w / select(dir.xz, vec2<f32>(1e-6), abs(dir.xz) < vec2<f32>(1e-6));
        let dt = max(min(to.x, to.y), 0.0) + 1e-3 / flat_len;
        let low = min(p.y, p.y + dir.y * dt);
        if (low > hi) {
            t += dt;
            level = min(level + 1.0, top);
        } else if (level > 0.0) {
            level -= 1.0;
        } else {
            let q = p + dir * dt;
            let a = p.y - surface_height(p.xz);
            let b = q.y - surface_height(q.xz);
            if (a <= 0.0) {
                return t;
            }
            if (b <= 0.0) {
                return t + dt * a / (a - b);
            }
            t += dt;
        }
    }
    return -1.0;
}

// Albedo, mit der gerechnet wird (Licht-Pass und Lichtfeld gleich).
// `white_world`: überall Grau, um nur das Licht zu beurteilen. `albedo_raw`:
// Platzhalter, solange das Gelände die Makrofarbe als sRGB liest: Wiese ergibt
// so einen echten Reflexionsgrad (≈ 0,07), grauer Fels aber 0,02 statt 0,15.
// Graue Farben nehmen deshalb den linearen Rohwert.
fn surface_albedo(a: vec3<f32>) -> vec3<f32> {
    if (sw_on(SW_WHITE_WORLD)) {
        return vec3<f32>(sw(SW_WHITE_WORLD));
    }
    if (sw_on(SW_ALBEDO_RAW)) {
        let c = max(a, vec3<f32>(0.0));
        let raw = select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
        let hi = max(raw.r, max(raw.g, raw.b));
        let lo = min(raw.r, min(raw.g, raw.b));
        let gray = 1.0 - smoothstep(0.0, 0.5, (hi - lo) / max(hi, 1e-3));
        return mix(c, raw, gray * sw(SW_ALBEDO_RAW));
    }
    return a;
}
