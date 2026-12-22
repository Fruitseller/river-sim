// Gruppe 1, Bindungen 5–7: Geschichte der Aue. EINE Quelle für Relief, Material,
// Stillwasser und Bewuchs. Erzeuger: scene/src/floodplain (CPU), Kanäle dort im
// Kopf von mod.rs. Rust-Spiegel für Tests und `aue-debug`:
// scene/src/floodplain/read.rs, gleiche Namen und Zahlen (Wächter in tests.rs).
//
//   aue_at(xz, px) -> Aue     alles; px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
//   aue_relief(xz) -> f32     Höhenbeitrag (Welt-Y), VOR channel_carve addieren
//
// Uferwälle: `aue_time.G` ist die Phase der früheren Uferlinien eines Lappens,
// ganzzahlig auf jedem Wall, im Mittel alle halbe Kanalbreite (Hauptlauf: Breite ≈
// 1 Welt). Stufe L behält jeden 2^L-ten Wall. aue_at nimmt die feinste Stufe mit
// Abstand ≥ max(AUE_MIN_SPACING, AUE_MIN_PX · px) und blendet dazwischen; wo die Linien
// zum Bogenende zusammenlaufen, werden es so weniger statt engere. Grobe Leser
// bestellen den Abstand über px = Abstand / 8: Baumkronen mit Reihen im Abstand
// 0,9–1,3 lesen aue_at(xz, 1.1 / AUE_MIN_PX).
//
// Schalter fragt der Aufrufer ab, damit diese Datei keinen voraussetzt.
#import "common/channel.wgsl"

@group(1) @binding(5) var aue_time: texture_2d<f32>;
@group(1) @binding(6) var aue_form: texture_2d<f32>;
@group(1) @binding(7) var aue_chron: texture_2d<f32>;

const AUE_HUB: f32 = 0.03;           // Kamm bis Senke: 14–30 % der Uferhöhe 0,10–0,22 (Natur ~12 %, Mason & Mohrig 2019)
const AUE_AMP_MAX: f32 = 0.044;      // Vertrag mit dem Wasser: form.rs hält den halben Hub über W frei
const AUE_SLOPE: f32 = 0.22;         // steilste Flanke (mittlere), begrenzt den Hub enger Wälle
const AUE_MIN_SPACING: f32 = 0.2;    // Welt, sieben Texel des Höhenfelds 4096²
const AUE_MIN_PX: f32 = 8.0;         // Bildpunkte je Wall, gegen Flimmern
const AUE_SWALE_AT: f32 = 0.62;      // Senke näher am älteren Wall: steile Seite zum Lauf (nicht belegt)
const AUE_FLAT: f32 = 0.25;          // flacher Senkenboden, schmaler Kamm
const AUE_BURY_FROM: f32 = 1500.0;   // Hochflutlehm verflacht alte Wälle
const AUE_BURY_TO: f32 = 12000.0;
const AUE_BURY_KEEP: f32 = 0.35;
const AUE_ARM_FROM: f32 = 1.0;        // Deckung eines Altarms über seine Lage q
const AUE_ARM_TO: f32 = 1.9;
const AUE_SCARP_FROM: f32 = 0.02;    // Breite einer alten Uferkante (Welt)
const AUE_SCARP_TO: f32 = 0.06;

struct Aue {
    on: f32,              // Deckung 0…1 (Bank oder Altarm; im heutigen Fluss und am Steilhang 0)
    age: f32,             // Jahre seit der Ablagerung, im Altarm-Bett seit dem Abschnüren
    ridge: f32,           // −1 Senke … +1 Kamm, nach Auflösung, Bruch und Alter geblendet
    line: f32,            // wie ridge, aber ohne das Verflachen mit dem Alter: für Material und Bewuchs
    amp: f32,             // Hub Kamm–Senke (Welt-Y), ungeblendet
    young_dir: vec2<f32>, // zur jüngeren Seite (dort lag der Lauf); 0, wo alles gleich alt ist
    disc: f32,            // Abstand zur Grenze gegen einen anderen Lappen (Welt): + ältere Seite, − jüngere, ab ±1 gekappt
    scarp: f32,           // Kante selbst (±0,06 Welt um disc = 0): + ältere Seite, − Fuß
    oxq: f32,             // Altarm-Lage: 0 Achse, 1 Rand, 4 fern
    oxbow: f32,           // 1 Achse … 0 Rand und außerhalb
    fill: f32,            // 0 offen … 1 verlandet
    w_near: f32,          // Spiegel des nächsten Flusses; Höhe über Wasser = Gelände − w_near
}

// Höhe des Walls `k` der Stufe `level` gegenüber dem Mittel.
fn wall_hub(k: i32, level: u32) -> f32 {
    let size = vec2<i32>(textureDimensions(aue_chron));
    let at = k % (size.x * (size.y - 1));
    return textureLoad(aue_chron, vec2<i32>(at % size.x, at / size.x), 0)[level];
}

// Kamm bei p = 0 und 1, Senke bei AUE_SWALE_AT.
fn scroll_profile(p: f32) -> f32 {
    let t = select((1.0 - p) / (1.0 - AUE_SWALE_AT), p / AUE_SWALE_AT, p < AUE_SWALE_AT);
    let c = cos(3.14159265 * t);
    return c - AUE_FLAT * (1.0 - c * c);
}

// Profil und Hub-Faktor. Beides hängt nur an der Phase: jeder Wall liegt auf einer
// Linie gleichen Alters.
fn ridge_level(phase: f32, level: u32) -> vec2<f32> {
    let phi = max(phase, 0.0) / f32(1u << level);
    let k = i32(phi);
    let p = phi - f32(k);
    return vec2<f32>(scroll_profile(p), mix(wall_hub(k, level), wall_hub(k + 1, level), smoothstep(0.2, 0.8, p)));
}

fn aue_at(xz: vec2<f32>, px: f32) -> Aue {
    var a: Aue;
    let uv = channel_uv(xz);
    let t = textureSampleLevel(aue_time, samp_linear, uv, 0.0);
    let f = textureSampleLevel(aue_form, samp_linear, uv, 0.0);
    let now = textureLoad(aue_chron, vec2<i32>(0, 3), 0).w;
    let step_uv = 1.0 / f32(textureDimensions(aue_time).x);
    let texel = frame.field_rect.w * step_uv;
    a.on = f.a;
    a.age = max(now - t.r, 0.0);
    a.w_near = t.a;
    a.oxq = select(4.0, f.g, f.b >= 0.0);
    a.oxbow = 1.0 - clamp(a.oxq, 0.0, 1.0);
    a.fill = clamp(f.b, 0.0, 1.0);

    let e = 1.5 * step_uv;
    let slope = vec2<f32>(textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).g
                        - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).g,
                          textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(0.0, e), 0.0).g
                        - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(0.0, e), 0.0).g) / (3.0 * texel);
    // Wälle je Welteinheit; an der Grenze zweier Lappen springt die Phase.
    let len = length(slope);
    a.young_dir = select(vec2<f32>(0.0), -slope / max(len, 1e-6), len > 0.1 && len < 12.0);

    // Zwischen zwei Kanten springt das Vorzeichen von B auch auf halbem Weg,
    // bilinear gelesen läge dort eine dritte. Eine echte Kante hat ein Texel, das
    // näher als eines an ihr liegt.
    let d4 = textureGather(2, aue_time, samp_linear, uv);
    let near = min(min(abs(d4.x), abs(d4.y)), min(abs(d4.z), abs(d4.w)));
    let flips = min(min(d4.x, d4.y), min(d4.z, d4.w)) * max(max(d4.x, d4.y), max(d4.z, d4.w)) < 0.0;
    let disc = select(abs(t.b), near, flips && near > texel);
    // Wälle und Kanten nur auf der Bank selbst: im Bett eines Altarms ist keine
    // gewachsen, und wo nur sein Ufer die Deckung gibt, ist die Phase fortgesetzt.
    let arm = 1.0 - smoothstep(AUE_ARM_FROM, AUE_ARM_TO, a.oxq);
    let solid = clamp((a.on - arm) / (1.01 - arm), 0.0, 1.0) * smoothstep(0.9, 1.3, a.oxq);
    a.disc = select(-disc, disc, t.b >= 0.0);
    a.scarp = sign(a.disc) * (1.0 - smoothstep(AUE_SCARP_FROM, AUE_SCARP_TO, disc)) * solid;

    // Die feinste Stufe, deren Wälle noch aufgelöst werden.
    let spacing0 = 1.0 / max(len, 1e-3);
    let need = max(AUE_MIN_SPACING, AUE_MIN_PX * px);
    let lf = clamp(log2(need / spacing0), 0.0, 3.0);
    let l0 = u32(lf);
    let r = mix(ridge_level(t.g, l0), ridge_level(t.g, min(l0 + 1u, 3u)), smoothstep(0.0, 1.0, lf - f32(l0)));
    let spacing = spacing0 * exp2(lf);
    a.amp = min(min(AUE_HUB * r.y, AUE_AMP_MAX), AUE_SLOPE * spacing / 3.14159265);
    let resolved = smoothstep(0.7, 1.0, spacing / need);
    let whole = smoothstep(1.4 * texel, 3.4 * texel, disc);
    let alive = mix(1.0, AUE_BURY_KEEP, smoothstep(AUE_BURY_FROM, AUE_BURY_TO, a.age));
    // Ein Wall ohne Höhe (Lage unbekannt) ist auch für Material und Bewuchs keiner.
    let sure = smoothstep(0.0, 0.6, r.y);
    a.line = r.x * sure * resolved * whole * solid;
    a.ridge = a.line * alive;
    return a;
}

fn aue_relief(xz: vec2<f32>) -> f32 {
    let a = aue_at(xz, 0.0);
    return textureSampleLevel(aue_form, samp_linear, channel_uv(xz), 0.0).r + 0.5 * a.amp * a.ridge;
}
