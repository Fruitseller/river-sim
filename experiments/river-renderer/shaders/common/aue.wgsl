// Gruppe 1, Bindungen 5–7: Geschichte der Aue. EINE Quelle für Relief, Material,
// Stillwasser und Bewuchs. Erzeuger: scene/src/floodplain (CPU), Kanäle dort im
// Kopf von mod.rs. Rust-Spiegel für Tests und `aue-debug`:
// scene/src/floodplain/read.rs, gleiche Namen und Zahlen (Wächter in tests.rs).
//
//   aue_at(xz, px) -> Aue     alles; px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
//   aue_relief(xz) -> f32     Höhenbeitrag (Welt-Y), VOR channel_carve addieren
//
// Uferwälle: `aue_time.G` ist der WEG, den das Ufer eines Lappens gewandert ist,
// `aue_chron` sagt, wo darauf ein Wall steht und wie hoch. Stufe 0 enthält alle (Abstand
// 0,2–2 Kanalbreiten, Hauptlauf: Breite ≈ 1 Welt), jede weitere nur die höchsten im
// doppelten Mindestabstand. aue_at nimmt die Stufe, deren Wälle ≥ max(AUE_MIN_SPACING,
// AUE_MIN_PX · px) auseinanderstehen, auf alten Flächen eine gröbere. Grobe Leser
// bestellen den Abstand über px = Abstand / 8: Baumkronen mit Reihen im Abstand 0,9–1,3
// lesen aue_at(xz, 1.0 / AUE_MIN_PX).
//
// Schalter fragt der Aufrufer ab, damit diese Datei keinen voraussetzt.
#import "common/channel.wgsl"
#import "common/noise.wgsl"

@group(1) @binding(5) var aue_time: texture_2d<f32>;
@group(1) @binding(6) var aue_form: texture_2d<f32>;
@group(1) @binding(7) var aue_chron: texture_2d<f32>;

const AUE_HUB: f32 = 0.055;          // Kamm bis Senke eines mittleren, frischen Walls (Natur ~12 % der Uferhöhe)
const AUE_AMP_MAX: f32 = 0.115;      // Deckel für den höchsten
const AUE_SLOPE: f32 = 0.45;         // steilste Flanke, begrenzt den Hub enger Wälle
const AUE_LAND: f32 = 0.38;          // Breite eines Walls (Kanalbreiten): flache Seite zum Land,
const AUE_RIVER: f32 = 0.28;          // steile zum Lauf (nicht belegt)
const AUE_FLOOR: f32 = 0.55;         // ab diesem Abstand liegt zwischen zwei Wällen ein breiter Boden
const AUE_SPACING: f32 = 0.5;        // mittlerer Abstand (Kanalbreiten, Strick et al. 2018)
const AUE_MIN_SPACING: f32 = 0.2;    // Welt, sieben Texel des Höhenfelds 4096²
const AUE_MIN_PX: f32 = 8.0;         // Bildpunkte je Wall, gegen Flimmern
const AUE_SWALE_AT: f32 = 0.58;      // Senke zwischen zwei nahen Wällen: näher am älteren
const AUE_AGE_FROM: f32 = 6.37;      // Altersskala: ln(Alter + 300), 284 … 19.800 Jahre
const AUE_AGE_SPAN: f32 = 3.54;
const AUE_OLD_KEEP: f32 = 0.22;       // Auelehm: alte Wälle sind niedriger,
const AUE_OLD_WIDEN: f32 = 0.9;      // breiter
const AUE_OLD_LEVELS: f32 = 1.2;     // und die schwachen verschüttet
const AUE_EDGE: f32 = 0.085;        // Höhe einer frischen Schnittkante
const AUE_ARM_FROM: f32 = 1.0;       // Deckung eines Altarms über seine Lage q
const AUE_ARM_TO: f32 = 1.9;
const AUE_SCARP_FROM: f32 = 0.02;    // Breite einer alten Uferkante (Welt)
const AUE_SCARP_TO: f32 = 0.06;
const AUE_WAY_ROWS: i32 = 8;         // Zeilen von aue_chron: Weg → Phase, dann Höhe und Weg der Wälle
const AUE_WALL_ROWS: i32 = 2;

struct Aue {
    on: f32,              // Deckung 0…1 (Bank oder Altarm; im heutigen Fluss und am Steilhang 0)
    age: f32,             // Jahre seit der Ablagerung, im Altarm-Bett seit dem Abschnüren
    age01: f32,           // dasselbe auf einer Skala: 0 frisch … 1 sehr alt; 1/3 = 1600, 2/3 = 5900 Jahre
    set01: f32,           // Alter des ganzen Lappens auf dieser Skala: < 1/3 jung, > 2/3 alt
    ridge: f32,           // −1 Senke … +1 Kamm, nach Auflösung, Bruch und Alter geblendet
    line: f32,            // wie ridge, aber ohne das Verflachen mit dem Alter: für Material und Bewuchs
    amp: f32,             // Hub Kamm–Senke (Welt-Y), ungeblendet
    young_dir: vec2<f32>, // zur jüngeren Seite (dort lag der Lauf); 0, wo alles gleich alt ist
    disc: f32,            // Abstand zur nächsten Schnittkante (Welt): + ältere Seite, − jüngere, ab ±1 gekappt
    scarp: f32,           // Kante selbst (±0,06 Welt um disc = 0) mal Stärke: + ältere Seite, − Fuß
    cut: f32,             // Stärke der nächsten Schnittkante 0…1, nur mit disc zusammen lesen
    oxq: f32,             // Altarm-Lage: 0 Achse, 1 Rand, 4 fern
    oxbow: f32,           // 1 Achse … 0 Rand und außerhalb
    oxbank: f32,          // +1 steiles Prallufer … −1 flacher Gleithang, 0 Achse oder gerade Strecke
    fill: f32,            // 0 offen … 1 verlandet
    w_near: f32,          // Spiegel des nächsten Flusses; Höhe über Wasser = Gelände − w_near
}

fn aue_age01(age: f32) -> f32 {
    return clamp((log(age + 300.0) - AUE_AGE_FROM) / AUE_AGE_SPAN, 0.0, 1.0);
}

// Jahre, nach denen eine junge Bank hier AUSSIEHT: Boden und Bewuchs lesen dieselben. Wo das Hochwasser
// Feines liegen lässt, wächst sie sofort bis ans Wasser zu, anderswo fegt es sie lange kahl. Nach dem
// Alter allein läge um jeden Bogen ein überall gleich breites Kiesband. Ein Vorsprung in Jahren, kein
// Faktor: Am Wasser ist der Boden noch keine hundert alt.
fn aue_ripe(xz: vec2<f32>, age: f32) -> f32 {
    let spot = 0.65 * vnoise(xz * 0.70 + 17.3) + 0.35 * vnoise(xz * 2.1 + 61.9);
    return age * mix(0.55, 1.6, smoothstep(0.25, 0.45, spot)) + 1400.0 * smoothstep(0.43, 0.58, spot);
}

// Letzte Zeile der Tabelle: ältestes Jahr, Kanalbreiten je Schritt, Zahl der Wälle, heute.
fn aue_info() -> vec4<f32> {
    return textureLoad(aue_chron, vec2<i32>(0, i32(textureDimensions(aue_chron).y) - 1), 0);
}

// Obere (0) oder untere (1) Hälfte von aue_form.
fn aue_form_at(uv: vec2<f32>, part: f32) -> vec4<f32> {
    let edge = 0.5 / f32(textureDimensions(aue_form).x);
    return textureSampleLevel(aue_form, samp_linear, vec2<f32>(uv.x, 0.5 * (clamp(uv.y, edge, 1.0 - edge) + part)), 0.0);
}

fn wall_bump(t: f32, old: f32) -> f32 {
    return pow(max(0.5 + 0.5 * cos(3.14159265 * min(t, 1.0)), 0.0), mix(1.2, 1.0, old));
}

fn wall_value(row: i32, k: i32, level: u32) -> f32 {
    let w = i32(textureDimensions(aue_chron).x);
    return textureLoad(aue_chron, vec2<i32>(k % w, row + k / w), 0)[level];
}

fn wall_girth(hub: vec2<f32>) -> vec2<f32> {
    return clamp(sqrt(hub), vec2<f32>(0.7), vec2<f32>(1.6));
}

// Profil −1…1 und Höhe gegenüber dem Mittel. Beides hängt nur am Weg: jeder Wall liegt
// auf einer Linie gleichen Alters.
fn wall_level(phase: f32, level: u32, old: f32) -> vec2<f32> {
    let k = i32(phase);
    let p = phase - f32(k);
    if (k + 1 >= i32(textureDimensions(aue_chron).x) * AUE_WALL_ROWS) { return vec2<f32>(0.0); }
    let row = AUE_WAY_ROWS + AUE_WALL_ROWS;
    let gap = wall_value(row, k + 1, level) - wall_value(row, k, level);
    let hub = vec2<f32>(wall_value(AUE_WAY_ROWS, k, level), wall_value(AUE_WAY_ROWS, k + 1, level));
    // Ein hoher Wall ist auch breiter.
    let soft = (1.0 + AUE_OLD_WIDEN * old) * wall_girth(hub);
    let land = min(AUE_LAND * soft.x, AUE_SWALE_AT * gap);
    let river = min(AUE_RIVER * soft.y, (1.0 - AUE_SWALE_AT) * gap);
    let wall = max(wall_bump(p * gap / land, old), wall_bump((1.0 - p) * gap / river, old));
    return vec2<f32>(mix(-sqrt(AUE_FLOOR / max(gap, AUE_FLOOR)), 1.0, wall),
                     mix(hub.x, hub.y, smoothstep(0.2, 0.8, p)));
}

// Höhe an einer Schnittkante im Abstand d (Welt, + ältere Seite): oben ein Uferwall,
// eine Böschung, am Fuß eine Senke.
fn edge_profile(d: f32) -> f32 {
    let top = 0.45 * (1.0 - smoothstep(0.06, 0.40, d));
    let foot = -0.55 * (1.0 - smoothstep(0.10, 0.48, -d));
    return mix(foot, top, smoothstep(-0.17, 0.13, d));
}

fn aue_at(xz: vec2<f32>, px: f32) -> Aue {
    var a: Aue;
    let uv = channel_uv(xz);
    let t = textureSampleLevel(aue_time, samp_linear, uv, 0.0);
    let f = aue_form_at(uv, 0.0);
    let more = aue_form_at(uv, 1.0);
    let info = aue_info();
    let step_uv = 1.0 / f32(textureDimensions(aue_time).x);
    let texel = frame.field_rect.w * step_uv;
    a.on = f.a;
    a.age = max(info.w - t.r, 0.0);
    a.age01 = aue_age01(a.age);
    a.set01 = more.g;
    a.w_near = t.a;
    a.oxq = select(4.0, f.g, f.b >= 0.0);
    a.oxbow = 1.0 - clamp(a.oxq, 0.0, 1.0);
    a.oxbank = more.b;
    a.fill = clamp(f.b, 0.0, 1.0);

    // Kanalbreiten Weg je Welteinheit; an der Grenze zweier Lappen springt er.
    let e = 1.5 * step_uv;
    let slope = vec2<f32>(textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).g
                        - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).g,
                          textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(0.0, e), 0.0).g
                        - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(0.0, e), 0.0).g) * info.y / (3.0 * texel);
    let len = length(slope);
    a.young_dir = select(vec2<f32>(0.0), -slope / max(len, 1e-6), len > 0.05 && len < 6.0);

    // Zwischen zwei Kanten springt das Vorzeichen von B auch auf halbem Weg,
    // bilinear gelesen läge dort eine dritte. Eine echte Kante hat ein Texel, das
    // näher als eines an ihr liegt.
    let d4 = textureGather(2, aue_time, samp_linear, uv);
    let near = min(min(abs(d4.x), abs(d4.y)), min(abs(d4.z), abs(d4.w)));
    let flips = min(min(d4.x, d4.y), min(d4.z, d4.w)) * max(max(d4.x, d4.y), max(d4.z, d4.w)) < 0.0;
    let disc = select(abs(t.b), near, flips && near > texel);
    a.disc = select(-disc, disc, t.b >= 0.0);
    a.cut = more.a;
    a.scarp = sign(a.disc) * (1.0 - smoothstep(AUE_SCARP_FROM, AUE_SCARP_TO, disc)) * a.cut;
    // Wälle nur auf der Bank selbst: im Bett eines Altarms ist keine gewachsen, und wo
    // nur sein Ufer die Deckung gibt, ist der Weg fortgesetzt.
    let arm = 1.0 - smoothstep(AUE_ARM_FROM, AUE_ARM_TO, a.oxq);
    let solid = clamp((a.on - arm) / (1.01 - arm), 0.0, 1.0) * smoothstep(0.9, 1.3, a.oxq);

    let spacing0 = AUE_SPACING / max(len, 1e-3);
    let need = max(AUE_MIN_SPACING, AUE_MIN_PX * px);
    let lf = min(max(log2(need / spacing0), 0.0) + AUE_OLD_LEVELS * a.age01, 3.0);
    let l0 = u32(lf);
    let l1 = min(l0 + 1u, 3u);
    let wide = i32(textureDimensions(aue_chron).x);
    let way = max(t.g, 0.0);
    let i = min(i32(way), wide * AUE_WAY_ROWS - 2);
    let phases = mix(textureLoad(aue_chron, vec2<i32>(i % wide, i / wide), 0),
                     textureLoad(aue_chron, vec2<i32>((i + 1) % wide, (i + 1) / wide), 0), way - f32(i));
    let r = mix(wall_level(phases[l0], l0, a.age01), wall_level(phases[l1], l1, a.age01), smoothstep(0.0, 1.0, lf - f32(l0)));
    let hub = r.y * more.r;
    let widest = AUE_RIVER * (1.0 + AUE_OLD_WIDEN * a.age01) * wall_girth(r.yy).x / max(len, 1e-3);
    a.amp = min(min(AUE_HUB * hub, AUE_AMP_MAX), 2.0 * AUE_SLOPE * widest / 3.14159265);
    let resolved = smoothstep(0.7, 1.0, spacing0 * exp2(lf) / need);
    let whole = smoothstep(1.1 * texel, 2.2 * texel, disc);
    // Ein Wall ohne Höhe (Lage unbekannt, ausgelaufen) ist auch für Material und Bewuchs keiner.
    let sure = smoothstep(0.0, 0.5, hub);
    a.line = r.x * sure * resolved * whole * solid;
    a.ridge = a.line * mix(1.0, AUE_OLD_KEEP, a.age01);
    return a;
}

fn aue_relief(xz: vec2<f32>) -> f32 {
    let a = aue_at(xz, 0.0);
    return aue_form_at(channel_uv(xz), 0.0).r + 0.5 * a.amp * a.ridge + AUE_EDGE * a.cut * edge_profile(a.disc);
}
