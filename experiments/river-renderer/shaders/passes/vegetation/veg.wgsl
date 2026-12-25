// Gemeinsames der Vegetation: Pflanzen-Datensatz, Hüllen, Hash, Rauschen,
// Kartensymbol. Ohne Bindungen. Bauplan: README § Vegetation.
#import "common/lift.wgsl"
#import "generated/flora.wgsl"
#import "generated/rest.wgsl"

// Eine Pflanze, ortsfest für die ganze Welt (32 Byte).
struct Plant {
    pos: vec3<f32>,   // Fuß auf dem Gelände
    scale: f32,       // Welteinheiten je Mesh-Einheit
    bits: u32,        // 0–7 Mesh, 8–15 Drehung, 16–23 Breite ×(0,5…1,5), 24–31 Phase
    rank: u32,        // 0–15 `plant_rank`, 16–31 `with_foot`
    tint: u32,        // rgb Faktor auf die Albedo (unorm, ×2), a Windschutz des Bestands
    extra: u32,       // 0–7, 8–15 Hangneigung x, z (snorm, ×2); 16–23 PLANT_*, 24–31 `settle_role`
}

// Rang 0…1: wer mit wachsendem Kartensymbol zuerst weicht (hoch = zuerst).
fn plant_rank(p: Plant) -> f32 {
    return f32(p.rank & 0xffffu) / 65535.0;
}

const NO_FOOT: u32 = 0x80000000u;

fn pack_rank(rank: f32) -> u32 {
    return u32(round(clamp(rank, 0.0, 1.0) * 65535.0)) | NO_FOOT;
}

// Dazu, was der Fuß im vorigen Stand höher über der Sim-Höhe stand als in diesem (Welt-Y).
fn with_foot(rank: u32, foot: f32) -> u32 {
    return (rank & 0xffffu) | (pack2x16snorm(vec2<f32>(0.0, foot / REST_MOST)) & 0xffff0000u);
}

fn has_foot(p: Plant) -> bool {
    return (p.rank & 0xffff0000u) != NO_FOOT;
}

// Höhe ihres Fußes im vorigen Stand über dem in diesem, jeweils ohne die Sim-Höhe.
fn foot_of(p: Plant) -> f32 {
    return select(0.0, unpack2x16snorm(p.rank).y * REST_MOST, has_foot(p));
}

// Verschiebung einer Pflanze wie `lift_at`. Sie steht auf der obersten Fläche samt Fels, und der
// hat in jedem Stand eine andere Form, feiner als der Rest in `lift_at`: Wer einen Vorgänger hat,
// bringt seinen eigenen mit (match.wgsl).
// `g` = `glide_at` an ihrem Fuß.
fn plant_lift(p: Plant, g: Glide) -> vec4<f32> {
    if (!gliding()) {
        return lift_at(p.pos.xz);
    }
    var v = lift_in(p.pos.xz, g);
    if (has_foot(p)) {
        v = vec4<f32>(v.xy + (1.0 - rock_clock(g)) * (foot_of(p) - rest_of(p.pos.xz).x), v.zw);
    }
    return v;
}

// Wird in der Ferne von einem Bestands-Körper vertreten.
const PLANT_COVERED: u32 = 1u << 16u;
// Gebüsch und sein Körper: niedriger als Wald, der Körper übernimmt deshalb schon näher.
const PLANT_SCRUB: u32 = 1u << 22u;
// Ist ein Bestands-Körper (nur Ferne).
const PLANT_CLUMP: u32 = 1u << 17u;
// Bodenpflanze: verschmilzt am Fuß mit der Geländefarbe (`tint`).
const PLANT_GROUND: u32 = 1u << 18u;
// Bodenpflanze mit eigener Farbe: bei Totholz ist `tint` ein Faktor, bei Schilf der Ton.
const PLANT_OWN_COLOR: u32 = 1u << 19u;
// Nur in `Instance.extra`: Baum mit geteiltem Laub bzw. dessen Kopie ohne Holz.
const PLANT_SPLIT: u32 = 1u << 20u;
const PLANT_LEAF_COPY: u32 = 1u << 21u;
// Nur in `Plant.extra`: PLANT_COVERED des vorigen Stands (match.wgsl).
const PLANT_WAS_COVERED: u32 = 1u << 23u;

// `Plant.extra` 24–31: Rolle beim Ausgleiten nach einem neuen Stand (match.wgsl). 0 bleibt, wie
// sie ist; ab 3 bleibt sie, war aber anders groß (log2 des Verhältnisses −2 … +2).
const SETTLE_STAYS: u32 = 0u;
const SETTLE_NEW: u32 = 1u;
const SETTLE_GONE: u32 = 2u;

fn settle_role(extra: u32) -> u32 {
    return extra >> 24u;
}

// Rolle einer bleibenden Pflanze, die `ratio`-mal so groß war.
fn settle_resized(ratio: f32) -> u32 {
    let e = clamp(log2(max(ratio, 1e-3)), -2.0, 2.0);
    return select(3u + u32(round((e + 2.0) * 63.0)), SETTLE_STAYS, abs(e) < 0.01);
}

// Faktor auf die Größe, `s` = Stand der Uhr (0 alter Stand … 1 neuer). Wurzel: Die Kronenfläche
// folgt der Uhr linear. Im Zeitraffer ändert sich so in jedem Bild gleich viel Wald, über den
// Tausch hinweg, und Neue und Wegfallende decken zusammen immer gleich viel Boden.
fn settle_scale(extra: u32, s: f32) -> f32 {
    let role = settle_role(extra);
    switch (role) {
        case SETTLE_STAYS: { return 1.0; }
        case SETTLE_NEW: { return sqrt(s); }
        case SETTLE_GONE: { return sqrt(1.0 - s); }
        default: { return mix(exp2(f32(role - 3u) / 63.0 - 2.0), 1.0, s); }
    }
}

// Höchste Pflanze so weit (Welt) neben einem großen Fluss: steigt vom Ufer mit ~23° an. Unter diesem Winkel
// schaut man von einem Hang auf die Aue; höhere Bäume deckten das Wasser zu. Zugleich
// das Bild der Natur: Weiden am Ufer, dahinter Weichholz, dann Hochwald.
fn river_room(shore: f32) -> f32 {
    return 0.13 + 0.42 * max(shore, 0.0);
}

// Weg des vorderen Ufers bis zu einer Pflanze, die bleibt, `shore` hinter dem neuen Ufer. An einer weichenden Wand
// nennt `g.front` deren Kante. Das Ufer endet davor: Danach gemessen schrumpfte sie und stünde nach dem Übergang mit
// einem Mal wieder groß da.
fn bank_front(g: Glide, shore: f32) -> f32 {
    return max(g.front, g.far + shore);
}

// Kommt das Ufer im Übergang einer Pflanze der Größe `size` näher, gilt `river_room` weiter: 0…1 beim
// Fortschritt `s`, `front` sein Weg bis zu ihr. Sonst stünde sie groß an der Kante, bis die unter ihr abbricht. Null
// Weg, null Wirkung: Beide Stände halten die Regel schon ein.
fn river_nears(g: Glide, front: f32, size: f32, s: f32) -> f32 {
    let room = river_room(front - s * g.far) / min(max(size, 1e-3), river_room(front));
    return mix(1.0, min(room, 1.0), smoothstep(0.1, 0.5, g.far));
}

// Was Strich und Sim an einem Platz noch stehen lassen, 0…1: nichts, wo der Aushub unter den
// Wasserspiegel `level` reicht oder eine Wand entstand. `foot` gezeigte Höhe des Fußes, `v` aus
// `without_glide`.
fn dug_scale(foot: f32, v: vec4<f32>, level: f32) -> f32 {
    let wall = 1.0 - smoothstep(1.2, 2.0, length(v.zw));
    return wall * select(1.0, smoothstep(0.0, 0.05, foot - max(level, frame.grid.w)), v.x < -0.03);
}

// `dug_scale` einer Pflanze, `sim` das ganze V, `dug` das ohne Übergang. Wiese und Neue kennen den
// alten Fels nicht: Vor einer werdenden Wand hingen sie in der Luft.
fn standing(p: Plant, foot: f32, sim: vec4<f32>, dug: vec4<f32>, level: f32) -> f32 {
    return dug_scale(foot, vec4<f32>(dug.xy, select(sim.zw, dug.zw, has_foot(p))), level);
}

fn sim_step(now: texture_2d<f32>, then: texture_2d<f32>, xz: vec2<f32>) -> f32 {
    let uv = sim_uv(xz);
    return (textureSampleLevel(now, samp_linear, uv, 0.0).r - textureSampleLevel(then, samp_linear, uv, 0.0).r) * frame.world.x;
}

// V ohne den Anteil, der nur vom vorigen Stand in diesen führt: Er ist kein Strich, der Bestand
// beider Stände kennt ihn. `now` und `then` ihre Sim-Höhen, `left` 1 im Tausch-Bild … 0.
// Das setzt voraus, dass V mit derselben Uhr gleitet wie `left`. Im Spiel gleitet V nach Jahren, die
// Uhr nach einem Strich in der Pause aber weich (`Clock::settle`): Dann können unterwegs bis zu rund
// 10 % des Schritts als Strich zählen. Dasselbe gilt für `crown_left` (common/light.wgsl).
fn without_glide(v: vec4<f32>, now: texture_2d<f32>, then: texture_2d<f32>, xz: vec2<f32>, left: f32) -> vec4<f32> {
    if (left <= 0.0) {
        return v;
    }
    let e = frame.world.z;
    let slope = vec2<f32>(sim_step(now, then, xz + vec2<f32>(e, 0.0)) - sim_step(now, then, xz - vec2<f32>(e, 0.0)),
        sim_step(now, then, xz + vec2<f32>(0.0, e)) - sim_step(now, then, xz - vec2<f32>(0.0, e))) / (2.0 * e);
    return v + left * vec4<f32>(sim_step(now, then, xz), 0.0, slope);
}

// Uhr des Ausgleitens am Fuß `xz`: x jetzt, y im vorigen Bild; ohne Schalter `veg_settle` gleich am Ziel.
fn veg_settle(xz: vec2<f32>) -> vec2<f32> {
    return select(vec2<f32>(1.0), settle_at(xz).xy, sw_on(SW_VEG_SETTLE));
}

// Kronen-Hülle eines Meshes (Drehkörper), Einheiten des Meshes.
struct Hull {
    base: f32,
    top: f32,
    radius: f32,
    extinction: f32,
    profile: array<vec4<f32>, 2>,   // Radius je Höhenachtel, base → top
    albedo: vec4<f32>,              // mittlere Laubfarbe, w 1 = Halme (blades.rs)
    wind: vec4<f32>,                // Stamm: Ausschlag, Hz; Laub ebenso; 0 = starr
    center: vec4<f32>,              // Hülle aller Stufen: Mitte (w Silber der Blattunterseite), halbe Kanten
    extent: vec4<f32>,
    triangles: vec4<f32>,           // je Stufe, 0 = fehlt
}

struct Template {
    index_count: u32,
    first_index: u32,
    base_vertex: i32,
    pad: u32,
}

struct DrawArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

const TAU: f32 = 6.2831853;

fn plant_mesh(p: Plant) -> u32 { return p.bits & 255u; }
fn plant_yaw(p: Plant) -> f32 { return f32((p.bits >> 8u) & 255u) / 256.0 * TAU; }
fn plant_width(p: Plant) -> f32 { return 0.5 + f32((p.bits >> 16u) & 255u) / 255.0; }

fn pack_lean(n: vec3<f32>) -> u32 {
    let g = clamp(-n.xz / max(n.y, 0.2) * 0.5, vec2<f32>(-1.0), vec2<f32>(1.0));
    return pack4x8snorm(vec4<f32>(g, 0.0, 0.0)) & 0xffffu;
}
// Geländehöhe je Weltschritt in x und z.
fn unpack_lean(extra: u32) -> vec2<f32> { return unpack4x8snorm(extra).xy * 2.0; }

// --- Hash und Rauschen: ganzzahlig, damit derselbe Ort immer dasselbe ergibt ---

// pcg3d (Jarzynski & Olano 2020), vier Werte 0…1.
fn hash4(c: vec2<i32>, salt: u32) -> vec4<f32> {
    var v = vec3<u32>(vec2<u32>(c + vec2<i32>(65536)), salt);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    let w = v.x ^ v.y ^ v.z;
    return vec4<f32>(vec3<f32>(v), f32(w)) / 4294967296.0;
}

fn veg_noise(q: vec2<f32>, salt: u32) -> f32 {
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = hash4(i, salt).x;
    let b = hash4(i + vec2<i32>(1, 0), salt).x;
    let c = hash4(i + vec2<i32>(0, 1), salt).x;
    let d = hash4(i + vec2<i32>(1, 1), salt).x;
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Eigene Namen: common/noise.wgsl hat `vnoise` und `fbm` mit anderer Signatur.
// Drei gedrehte Oktaven, 0…1, Mittel 0,5.
fn veg_fbm(q: vec2<f32>, salt: u32) -> f32 {
    let r = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    var p = q;
    var s = veg_noise(p, salt) * 0.55;
    p = r * p * 2.03 + 17.3;
    s += veg_noise(p, salt + 1u) * 0.29;
    p = r * p * 2.01 + 9.1;
    s += veg_noise(p, salt + 2u) * 0.16;
    return s;
}

// --- Kartensymbol: ferne Bäume wachsen maßvoll, dafür stehen weniger ---

fn symbol_scale(dist: f32) -> f32 {
    return clamp(pow(dist / 40.0, 0.5), 1.0, max(sw(SW_VEG_SYMBOL), 1.0));
}

// Größe 1…k, sinkt für überzählige Bäume stetig auf 0 (kein Aufspringen).
// Der Durchmesser schrumpft vor dem Verschwinden, statt zu blinken.
fn symbol_size(rank: f32, dist: f32, thin: f32) -> f32 {
    let k = symbol_scale(dist);
    let r = rank * pow(k, thin);
    return k * (1.0 - smoothstep(1.0, 1.18, r));
}

// Hüllradius in Höhe t (0 Basis … 1 Dach), linear zwischen den Achteln.
fn hull_radius(h: Hull, t: f32) -> f32 {
    let x = clamp(t * 8.0 - 0.5, 0.0, 7.0);
    let i = u32(x);
    let j = min(i + 1u, 7u);
    return mix(h.profile[i / 4u][i % 4u], h.profile[j / 4u][j % 4u], x - f32(i));
}
