// Gruppe 1, Bindungen 5–7: Geschichte der Aue. EINE Quelle für Relief, Material,
// Stillwasser und Bewuchs. Erzeuger: scene/src/floodplain (CPU), Kanäle dort im
// Kopf von mod.rs. Rust-Spiegel für Tests und `aue-debug`:
// scene/src/floodplain/read.rs, gleiche Namen und Zahlen (Wächter in tests.rs).
//
//   aue_at(xz, px) -> Aue     alles; px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
//   aue_relief(xz) -> f32     Höhenbeitrag (Welt-Y), VOR channel_carve addieren
//
// Stufen der Chronik: Rippenabstand der Stufe L = 2^L · T0 / |∇Jahr|. T0 ist so
// gewählt, dass bei mittlerer Wanderungsrate junger Bänke Stufe 0, 1, 2, 3 gerade
// 0,25, 0,5, 1 und 2 Kanalbreiten ergeben (Hauptlauf: Breite ≈ 1 Welt). aue_at
// nimmt die feinste Stufe mit Abstand ≥ max(AUE_MIN_SPACING, AUE_MIN_PX · px) und
// blendet dazwischen. Grobe Leser bestellen den Abstand über px = Abstand / 8:
// Baumkronen mit Reihen im Abstand 0,9–1,3 lesen aue_at(xz, 1.1 / AUE_MIN_PX).
//
// Schalter fragt der Aufrufer ab, damit diese Datei keinen voraussetzt.
#import "common/channel.wgsl"

@group(1) @binding(5) var aue_time: texture_2d<f32>;
@group(1) @binding(6) var aue_form: texture_2d<f32>;
@group(1) @binding(7) var aue_chron: texture_2d<f32>;

const AUE_HUB: f32 = 0.014;          // Kamm bis Senke: ~12 % der Uferhöhe 0,10–0,22 (Mason & Mohrig 2019)
const AUE_AMP_MAX: f32 = 0.02;       // Vertrag mit dem Wasser: form.rs hält den halben Hub über W frei
const AUE_SLOPE: f32 = 0.12;         // steilste Flanke (mittlere), begrenzt den Hub enger Rippen
const AUE_MIN_SPACING: f32 = 0.14;   // Welt, fünf Texel des Höhenfelds 4096²
const AUE_MIN_PX: f32 = 8.0;         // Bildpunkte je Rippe, gegen Flimmern
const AUE_WIDE_FROM: f32 = 1.2;      // breitere Rippen als das sind keine: hier ist das
const AUE_WIDE_TO: f32 = 2.4;        // Alter fast überall gleich
const AUE_SWALE_AT: f32 = 0.35;      // Senke näher am älteren Kamm: steile Seite zum Lauf (nicht belegt)
const AUE_FLAT: f32 = 0.25;          // flacher Senkenboden, schmaler Kamm
const AUE_BURY_FROM: f32 = 9000.0;   // Hochflutlehm verflacht alte Rippen
const AUE_BURY_TO: f32 = 20000.0;
const AUE_BURY_KEEP: f32 = 0.35;
const AUE_SCARP_FROM: f32 = 0.02;    // Breite einer alten Uferkante (Welt)
const AUE_SCARP_TO: f32 = 0.06;

struct Aue {
    on: f32,              // Deckung 0…1 (Bank oder Altarm; im heutigen Fluss 0)
    age: f32,             // Jahre seit der Ablagerung
    ridge: f32,           // −1 Senke … +1 Kamm, nach Auflösung, Bruch und Alter geblendet
    amp: f32,             // Hub Kamm–Senke (Welt-Y), ungeblendet
    young_dir: vec2<f32>, // zur jüngeren Seite (dort lag der Lauf); 0, wo alles gleich alt ist
    disc: f32,            // Abstand zur Altersdiskordanz (Welt): + ältere Seite, − jüngere, ab ±1 gekappt
    scarp: f32,           // Kante selbst (±0,06 Welt um disc = 0): + ältere Seite, − Fuß
    oxq: f32,             // Altarm-Lage: 0 Achse, 1 Rand, 4 fern
    oxbow: f32,           // 1 Achse … 0 Rand und außerhalb
    fill: f32,            // 0 offen … 1 verlandet
    w_near: f32,          // Spiegel des nächsten Flusses; Höhe über Wasser = Gelände − w_near
}

// Phase φ zum Jahr (ganzzahlig = Ereignis), Jahr des Ereignisses davor und danach.
fn chron(year: f32, level: u32) -> vec3<f32> {
    let info = textureLoad(aue_chron, vec2<i32>(0, 3), 0);
    let last = i32(textureDimensions(aue_chron).x) - 1;
    let x = clamp((year - info.x) / (info.y - info.x), 0.0, 1.0) * f32(last);
    let lo = min(i32(x), last - 1);
    let phi = mix(textureLoad(aue_chron, vec2<i32>(lo, 0), 0)[level],
                  textureLoad(aue_chron, vec2<i32>(lo + 1, 0), 0)[level], x - f32(lo));
    let k = i32(phi);
    return vec3<f32>(phi, textureLoad(aue_chron, vec2<i32>(k, 2), 0)[level],
                     textureLoad(aue_chron, vec2<i32>(k + 1, 2), 0)[level]);
}

// Kamm bei p = 0 und 1, Senke bei AUE_SWALE_AT.
fn scroll_profile(p: f32) -> f32 {
    let t = select((1.0 - p) / (1.0 - AUE_SWALE_AT), p / AUE_SWALE_AT, p < AUE_SWALE_AT);
    let c = cos(3.14159265 * t);
    return c - AUE_FLAT * (1.0 - c * c);
}

// Profil und Hub-Faktor. Beides hängt nur am Jahr: jede Rippe liegt auf einer
// Linie gleichen Alters.
fn ridge_level(year: f32, level: u32) -> vec2<f32> {
    let phi = chron(year, level).x;
    let k = i32(phi);
    let p = phi - f32(k);
    let a = textureLoad(aue_chron, vec2<i32>(k, 1), 0)[level];
    let b = textureLoad(aue_chron, vec2<i32>(k + 1, 1), 0)[level];
    return vec2<f32>(scroll_profile(p), mix(a, b, smoothstep(0.2, 0.8, p)));
}

fn aue_at(xz: vec2<f32>, px: f32) -> Aue {
    var a: Aue;
    let uv = channel_uv(xz);
    let t = textureSampleLevel(aue_time, samp_linear, uv, 0.0);
    let f = textureSampleLevel(aue_form, samp_linear, uv, 0.0);
    let info = textureLoad(aue_chron, vec2<i32>(0, 3), 0);
    let step_uv = 1.0 / f32(textureDimensions(aue_time).x);
    let texel = frame.field_rect.w * step_uv;
    a.on = f.a;
    a.age = max(info.w - t.r, 0.0);
    a.w_near = t.a;
    a.oxq = select(4.0, f.g, f.b >= 0.0);
    a.oxbow = 1.0 - clamp(a.oxq, 0.0, 1.0);
    a.fill = clamp(f.b, 0.0, 1.0);

    let e = 1.5 * step_uv;
    let gy = vec2<f32>(textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).r
                     - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).r,
                       textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(0.0, e), 0.0).r
                     - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(0.0, e), 0.0).r);
    a.young_dir = select(vec2<f32>(0.0), gy / max(length(gy), 1e-6), length(gy) > 1.0);

    // Zwischen zwei Kanten springt das Vorzeichen von B auch auf halbem Weg,
    // bilinear gelesen läge dort eine dritte. Eine echte Kante hat ein Texel, das
    // näher als eines an ihr liegt.
    let d4 = textureGather(2, aue_time, samp_linear, uv);
    let near = min(min(abs(d4.x), abs(d4.y)), min(abs(d4.z), abs(d4.w)));
    let flips = min(min(d4.x, d4.y), min(d4.z, d4.w)) * max(max(d4.x, d4.y), max(d4.z, d4.w)) < 0.0;
    let disc = select(abs(t.b), near, flips && near > texel);
    // Im Bett eines Altarms ist keine Bank gewachsen: dort weder Rippe noch Kante.
    let solid = a.on * smoothstep(1.0, 1.5, a.oxq);
    a.disc = select(-disc, disc, t.b >= 0.0);
    a.scarp = sign(a.disc) * (1.0 - smoothstep(AUE_SCARP_FROM, AUE_SCARP_TO, disc)) * solid;

    // Die feinste Stufe der Chronik, deren Rippen noch aufgelöst werden.
    let spacing0 = info.z / max(t.g, 1e-3);
    let need = max(AUE_MIN_SPACING, AUE_MIN_PX * px);
    let lf = clamp(log2(need / spacing0), 0.0, 3.0);
    let l0 = u32(lf);
    let r = mix(ridge_level(t.r, l0), ridge_level(t.r, min(l0 + 1u, 3u)), smoothstep(0.0, 1.0, lf - f32(l0)));
    let spacing = spacing0 * exp2(lf);
    a.amp = min(min(AUE_HUB * r.y, AUE_AMP_MAX), AUE_SLOPE * spacing / 3.14159265);
    let resolved = smoothstep(0.7, 1.0, spacing / need) * (1.0 - smoothstep(AUE_WIDE_FROM, AUE_WIDE_TO, spacing0));
    let whole = smoothstep(1.2 * texel, 2.2 * texel, disc);
    let alive = mix(1.0, AUE_BURY_KEEP, smoothstep(AUE_BURY_FROM, AUE_BURY_TO, a.age));
    a.ridge = r.x * resolved * whole * alive * solid;
    return a;
}

fn aue_relief(xz: vec2<f32>) -> f32 {
    let a = aue_at(xz, 0.0);
    return textureSampleLevel(aue_form, samp_linear, channel_uv(xz), 0.0).r + 0.5 * a.amp * a.ridge;
}
