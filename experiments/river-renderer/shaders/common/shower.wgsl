// Ein Schauer zieht ab, die Sonne bricht durch (`--mood schauer`, Konzept:
// research/konzept-schauer.md). Decke, Fenster und Regen sind EIN eingefrorenes Muster
// (`shower_map`, fields/light/shower.wgsl), das mit dem Westwind zieht: die Zeit
// verschiebt es nur (`light_info.shower.x`), es gibt keinen Zustand zwischen Bildern.
//
//   shower_strength()    0 = aus, dann fällt beim Übersetzen jede Schauer-Zeile weg
//   shower_sun(p)        Anteil der direkten Sonne, den die Decke an p durchlässt
//   sky_open(p)          Anteil offenen Himmels über p
//   shower_ground(p)     Rest des Lichts, das besonnte Hänge um p zurückwerfen
//   rain_at(p)           Regenrate 0…1
// Nässe für Flächen: `wet_at` in common/light.wgsl.
#import "common/light_fields.wgsl"
#import "generated/weather.wgsl"

// r Durchlass der Decke, g Sonne seit Regenende (Einheiten Weg), b r mit Nachlauf, a Regen.
@group(4) @binding(30) var shower_map: texture_2d<f32>;

// Karte im Windsystem: x längs (positiv = voraus), y quer. Ecke und Kanten in Einheiten.
const SHOWER_RECT = vec4<f32>(-128.0, -64.0, 256.0, 128.0);
const SHOWER_WIND = vec2<f32>(0.9766, 0.2149);
// Regenschleier hängen am Boden nach: unten bläst es schwächer.
const RAIN_LEAN = vec2<f32>(0.39, 0.086);

// Weltfelder (Abpraller) rechnen ohne Wetter: es zieht, sie stehen.
var<private> without_weather: bool = false;

fn shower_strength() -> f32 {
    if (!SHOWER_BUILT) {
        return 0.0;
    }
    return select(light_info.shower.w, 0.0, without_weather);
}

// `lean`: waagerechter Versatz je Einheit Höhe über der Bezugsebene. Licht läuft schräg
// (`sun_lean`), Regen fast senkrecht (`RAIN_LEAN`), beide lesen dieselbe Karte.
fn shower_at(p: vec3<f32>, lean: vec2<f32>, path: f32, lod: f32) -> vec4<f32> {
    let g = p.xz - lean * (p.y - light_info.shower_axes.x);
    let q = vec2<f32>(dot(g, SHOWER_WIND) - path, dot(g, vec2<f32>(-SHOWER_WIND.y, SHOWER_WIND.x)) - light_info.shower.y);
    return textureSampleLevel(shower_map, samp_linear, (q - SHOWER_RECT.xy) / SHOWER_RECT.zw, lod);
}

fn sun_lean() -> vec2<f32> {
    return frame.sun_dir.xz / max(frame.sun_dir.y, 0.02);
}

fn shower_sun(p: vec3<f32>) -> f32 {
    let k = shower_strength();
    if (k <= 0.0) {
        return 1.0;
    }
    return mix(1.0, shower_at(p, sun_lean(), light_info.shower.x, 0.0).r, k);
}

// Das Loch in der Decke steht sonnenwärts seines Lichtflecks: über dem Fleck selbst hängt
// noch Wolke. Gefragt wird deshalb mit dem Punkt AUF der Decke, gemittelt über 16 × 32
// Einheiten, das Stück Himmel, das einen Punkt beleuchtet.
fn sky_open(p: vec3<f32>) -> f32 {
    let k = shower_strength();
    if (k <= 0.0) {
        return 1.0;
    }
    let deck = vec3<f32>(p.x, light_info.shower_axes.y, p.z);
    return mix(1.0, shower_at(deck, sun_lean(), light_info.shower.x, 6.0).r, k);
}

// Der Abpraller ist für eine freie Sonne gerechnet; unter der Decke bleibt ein Fünftel.
fn shower_ground(p: vec3<f32>) -> f32 {
    let k = shower_strength();
    if (k <= 0.0) {
        return 1.0;
    }
    return mix(1.0, mix(0.2, 1.0, shower_at(p, sun_lean(), light_info.shower.x, 4.0).r), k);
}

fn rain_at(p: vec3<f32>) -> f32 {
    let k = shower_strength();
    if (k <= 0.0) {
        return 0.0;
    }
    return k * shower_at(p, RAIN_LEAN, light_info.shower.x, 0.0).a;
}
