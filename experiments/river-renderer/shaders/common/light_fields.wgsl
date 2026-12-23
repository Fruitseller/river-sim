// Gruppe 4: die Licht-Felder (Erzeuger: renderer/src/fields/light/). Gebunden
// in allen Stufen, die beleuchten (`light`, `forward`, `air`, `post`).
// Module lesen sie nur über common/light.wgsl und common/sky.wgsl.
#import "common/surface.wgsl"
#import "common/atmosphere.wgsl"
#import "generated/sun_h.wgsl"

// Spiegel von `LightUniforms` in renderer/src/fields/light/mod.rs.
struct LightInfo {
    sun_axes: vec4<f32>,    // xy: xz-Richtung von der Sonne weg, zw: quer dazu
    sun_map: vec4<f32>,     // Mitte xz, 1/Kante, Kante des Sonnenraums
    sun_tan: vec4<f32>,     // tan der vier Sonnenhöhen der Klammer
    sun_disc: vec4<f32>,    // Winkelradius (rad), tan θ, cos² θ, sin θ
    cloud: vec4<f32>,       // Wolkenzug: xy des gezeigten `cloud_od`, zw des Stands in Arbeit
    tree_map: mat4x4<f32>,  // Welt → Baum-Schattenkarte (Reverse-Z zur Sonne)
    tree_info: vec4<f32>,   // Texelkante, Tiefenbereich, 1 = gültig, Blende des indirekten Lichts
    shower: vec4<f32>,      // Schauer: Weg des Musters, Querlage, Weg seit dem vorigen Bild, Stärke
    shower_axes: vec4<f32>, // Bezugshöhe des Musters, Unterkante der Decke (Welt-Y); z 1 = die Felder `then_*` gelten
}

struct LightGlobals {
    sky_sh: array<vec4<f32>, 3>,  // freier Himmel (samt Meer unten), SH L1 je Farbkanal
    meter: vec4<f32>,             // x Belichtungsmesser: Leuchtdichte einer Graukarte
    balance: vec4<f32>,           // rgb Weißabgleich der Kamera
}

@group(4) @binding(0) var<uniform> light_info: LightInfo;
@group(4) @binding(1) var<storage, read> light_globals: LightGlobals;
@group(4) @binding(2) var lut_transmittance: texture_2d<f32>;
@group(4) @binding(3) var lut_multi: texture_2d<f32>;
@group(4) @binding(4) var lut_sky: texture_2d<f32>;
@group(4) @binding(5) var field_sun_h: texture_2d<f32>;       // Schattenhöhen-Klammer, Welt-Y = SUN_H_LOW + SUN_H_SPAN · Wert
@group(4) @binding(6) var field_irr_sky_r: texture_2d<f32>;   // SH L1 der Strahldichte
@group(4) @binding(7) var field_irr_sky_g: texture_2d<f32>;
@group(4) @binding(8) var field_irr_sky_b: texture_2d<f32>;
@group(4) @binding(9) var field_irr_gi_r: texture_2d<f32>;
@group(4) @binding(10) var field_irr_gi_g: texture_2d<f32>;
@group(4) @binding(11) var field_irr_gi_b: texture_2d<f32>;
@group(4) @binding(12) var field_rad: texture_2d<f32>;        // Abstrahlung, a = Wasser; Mips
@group(4) @binding(13) var field_crown: texture_2d<f32>;      // Kronen: Basis, Dach, Dichte, Deckung

// Voriger Stand des indirekten Lichts, solange überblendet wird (indirect.rs).
@group(4) @binding(22) var prev_irr_sky_r: texture_2d<f32>;
@group(4) @binding(23) var prev_irr_sky_g: texture_2d<f32>;
@group(4) @binding(24) var prev_irr_sky_b: texture_2d<f32>;
@group(4) @binding(25) var prev_irr_gi_r: texture_2d<f32>;
@group(4) @binding(26) var prev_irr_gi_g: texture_2d<f32>;
@group(4) @binding(27) var prev_irr_gi_b: texture_2d<f32>;
@group(4) @binding(28) var prev_rad: texture_2d<f32>;

@group(4) @binding(29) var fog_pool: texture_2d<f32>;       // Kaltluftseen, s. fog_pool.wgsl
@group(4) @binding(31) var then_sun_h: texture_2d<f32>;     // `field_sun_h` des vorigen Stands
@group(4) @binding(32) var field_top: texture_2d<f32>;      // `surface_top`: oberste Fläche samt Fels (Welt-Y)

// Kronenfeld des vorigen Stands, solange der neue ausgleitet; ohne Vorgänger das eigene.
@group(4) @binding(33) var field_crown_then: texture_2d<f32>;
@group(4) @binding(34) var then_ground: texture_2d<f32>;    // Höhe und `surface_top` des vorigen Stands
@group(4) @binding(35) var then_top: texture_2d<f32>;
@group(4) @binding(36) var then_step: texture_2d<f32>;      // Sim-Höhe dieses Stands minus die des vorigen (Welt-Y)

// Boden, an den sich Wolkenbank und Dampf schmiegen. Während das Gelände aus dem vorigen Stand
// herübergleitet (`frame.settle`), geht auch er über: sonst stünde die Bank im Tausch-Bild schon
// auf einem Berg, den der letzte Strich gehoben hat, oder steckte in ihm.
fn air_ground(xz: vec2<f32>, lod: f32) -> f32 {
    let now = surface_height_lod(xz, lod);
    let left = 1.0 - frame.settle.x;
    if (light_info.shower_axes.z == 0.0 || left <= 0.0) {
        return now;
    }
    return mix(now, textureSampleLevel(then_ground, samp_linear, sim_uv(xz), lod).r, left);
}

struct Sh3 {
    r: vec4<f32>,
    g: vec4<f32>,
    b: vec4<f32>,
}

fn irr_sky_at(uv: vec2<f32>) -> Sh3 {
    var s = Sh3(textureSampleLevel(field_irr_sky_r, samp_linear, uv, 0.0),
        textureSampleLevel(field_irr_sky_g, samp_linear, uv, 0.0), textureSampleLevel(field_irr_sky_b, samp_linear, uv, 0.0));
    let t = light_info.tree_info.w;
    if (t < 1.0) {
        s.r = mix(textureSampleLevel(prev_irr_sky_r, samp_linear, uv, 0.0), s.r, t);
        s.g = mix(textureSampleLevel(prev_irr_sky_g, samp_linear, uv, 0.0), s.g, t);
        s.b = mix(textureSampleLevel(prev_irr_sky_b, samp_linear, uv, 0.0), s.b, t);
    }
    return s;
}

fn irr_gi_at(uv: vec2<f32>) -> Sh3 {
    var s = Sh3(textureSampleLevel(field_irr_gi_r, samp_linear, uv, 0.0),
        textureSampleLevel(field_irr_gi_g, samp_linear, uv, 0.0), textureSampleLevel(field_irr_gi_b, samp_linear, uv, 0.0));
    let t = light_info.tree_info.w;
    if (t < 1.0) {
        s.r = mix(textureSampleLevel(prev_irr_gi_r, samp_linear, uv, 0.0), s.r, t);
        s.g = mix(textureSampleLevel(prev_irr_gi_g, samp_linear, uv, 0.0), s.g, t);
        s.b = mix(textureSampleLevel(prev_irr_gi_b, samp_linear, uv, 0.0), s.b, t);
    }
    return s;
}

// Abstrahlung des Geländes, a = Wasser.
fn rad_at(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let now = textureSampleLevel(field_rad, samp_linear, uv, lod);
    let t = light_info.tree_info.w;
    if (t >= 1.0) {
        return now;
    }
    return mix(textureSampleLevel(prev_rad, samp_linear, uv, lod), now, t);
}

// Höhe über dem Meer in km.
fn altitude_km(y: f32) -> f32 {
    return max(y - frame.grid.w, 0.0) * ATM_KM_PER_UNIT;
}

fn atm_transmittance(h: f32, mu: f32) -> vec3<f32> {
    return textureSampleLevel(lut_transmittance, samp_linear, transmittance_uv(ATM_GROUND + h, mu), 0.0).rgb;
}

// Mehrfachstreuung je Einheit Streukoeffizient und Sonnen-Bestrahlung.
fn atm_multi(h: f32, mu: f32) -> vec3<f32> {
    return textureSampleLevel(lut_multi, samp_linear, multi_uv(h, mu), 0.0).rgb;
}

// Bestrahlung / π aus SH-L1-Strahldichte eines Farbkanals, Normale n.
// Nichtlineare Auswertung (Geomerics/Hazel): nie negativ und bei einseitigem
// Licht kontrastreicher als die lineare.
fn sh_irradiance(c: vec4<f32>, n: vec3<f32>) -> f32 {
    let total = c.x / 0.282095;
    if (total <= 1e-7) {
        return 0.0;
    }
    let axis = c.yzw / 0.488603;
    let len = length(axis);
    let r = min(len / total, 0.999);
    let q = clamp(0.5 + 0.5 * dot(axis, n) / max(len, 1e-7), 0.0, 1.0);
    let a = (1.0 - r) / (1.0 + r);
    let p = 1.0 + 2.0 * r;
    return total * 0.25 / PI * (a + (1.0 - a) * (p + 1.0) * pow(q, p));
}
