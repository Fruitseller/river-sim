// Material des Geländes: Makro (Sim-Felder) → Meso (Form, Gesteinsschicht,
// Abfluss) → Mikro (Scans, je Ebene durch ihr Mittel geteilt). Schichten liegen
// nach Höhe übereinander, nicht linear gemischt.
#import "passes/terrain/fields.wgsl"
#import "passes/terrain/shore.wgsl"

const SCAN_ROCK_BEDDED: i32 = 0;
const SCAN_ROCK_JOINTED: i32 = 1;
const SCAN_SCREE: i32 = 2;
const SCAN_GRAVEL: i32 = 3;
const SCAN_SAND: i32 = 4;
const SCAN_MOSSY_ROCK: i32 = 5;
const SCAN_HILLSIDE: i32 = 6;
const SCAN_MEADOW: i32 = 7;
const SCAN_CLIFF: i32 = 8;
const SCAN_SNOW_FIELD: i32 = 9;

// Unterarten in den 4 Flag-Bits des G-Buffers (für Licht und Bewuchs).
const GROUND_WET: u32 = 1u;
const GROUND_SNOW: u32 = 2u;
const GROUND_ICE: u32 = 4u;
const GROUND_LOOSE: u32 = 8u;   // Schutt, Kies, Sand

struct GroundPoint {
    world: vec3<f32>,
    base: vec3<f32>,        // unverschobener Punkt: Ort der Felder und der Grobform
    at: vec3<f32>,          // Treffpunkt in der Schale: Ort der Texturen
    px: f32,                // Bildpunkt in Welt
    dx: vec3<f32>,
    dy: vec3<f32>,
    slope: f32,             // geglättetes Gefälle
    n: vec3<f32>,           // Normale samt Fels
    rock: f32,
    form: RockForm,
    fine: f32,              // Tiefe in der Schale 0…1
    site: RockSite,
}

struct Material {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    rock: f32,
    flags: u32,
}

// Eine Bodenschicht: Farbe, Neigung der Normalen (Welt), Rauheit, Höhe 0…1.
struct Layer {
    albedo: vec3<f32>,
    bump: vec3<f32>,
    rough: f32,
    height: f32,
}

// --- Scans ohne Kachelmuster ----------------------------------------------
// Hex-Tiling nach Mikkelsen, „Practical Real-Time Hex-Tiling" (JCGT 2022):
// drei überlappende Sechsecke, jedes mit eigenem Versatz und eigener Drehung.
struct Tap {
    albedo: vec4<f32>,
    normal: vec4<f32>,
}

fn hex_tap(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, vertex: vec2<i32>, spin: f32) -> Tap {
    let h = hash23(vertex, 911 + layer);
    let a = (h.z - 0.5) * spin;
    let c = cos(a);
    let s = sin(a);
    let r = mat2x2<f32>(c, s, -s, c);
    let q = r * uv + h.xy;
    var t: Tap;
    t.albedo = textureSampleGrad(scan_albedo, samp_repeat, q, layer, r * dx, r * dy);
    t.normal = textureSampleGrad(scan_normal, samp_repeat, q, layer, r * dx, r * dy);
    // Tangentiale Neigung zurückdrehen (transponiert = invers).
    t.normal = vec4<f32>((t.normal.xy * 2.0 - 1.0) * r, t.normal.z, 0.0);
    return t;
}

// Ergebnis: rgb Struktur um 1, a Höhe; normal xy Neigung (v bildabwärts), z Rauheit.
fn scan_hex(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, spin: f32) -> Tap {
    // Dreiecksgitter, Zellen etwas größer als eine Kachel.
    let st = mat2x2<f32>(1.0, 0.0, -0.57735027, 1.15470054) * uv * 0.85;
    let base = floor(st);
    let f = fract(st);
    let z = 1.0 - f.x - f.y;
    let flip = select(0.0, 1.0, z < 0.0);
    let v = vec2<i32>(base);
    let fl = i32(flip);
    var w = vec3<f32>(abs(z), select(f.y, 1.0 - f.y, z < 0.0), select(f.x, 1.0 - f.x, z < 0.0));
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(5.0));
    w /= w.x + w.y + w.z;
    // Höhe entscheidet mit: Steine bleiben ganz. Unter 4 % lohnt kein Abgriff.
    var o = Tap(vec4<f32>(0.0), vec4<f32>(0.0));
    var sum = 0.0;
    for (var k = 0; k < 3; k++) {
        if (w[k] < 0.04) {
            continue;
        }
        let corner = select(vec2<i32>(fl, fl), select(vec2<i32>(fl, 1 - fl), vec2<i32>(1 - fl, fl), k == 2), k > 0);
        let t = hex_tap(layer, uv, dx, dy, v + corner, spin);
        let wk = w[k] * (0.15 + t.albedo.a);
        o.albedo += wk * t.albedo;
        o.normal += wk * t.normal;
        sum += wk;
    }
    o.albedo /= sum;
    o.normal /= sum;
    o.albedo = vec4<f32>(o.albedo.rgb / scan_mean[layer].rgb, o.albedo.a);
    return o;
}

// Nur Draufsicht (ebene Böden: Kies, Sand). Kachel `tile` Welteinheiten.
fn scan_top(layer: i32, g: GroundPoint, tile: f32, spin: f32) -> Layer {
    let s = 1.0 / tile;
    let t = scan_hex(layer, g.at.xz * s, g.dx.xz * s, g.dy.xz * s, spin);
    // OpenGL-Normale: Grün zeigt bildaufwärts, also nach −z.
    return Layer(t.albedo.rgb, vec3<f32>(t.normal.x, 0.0, -t.normal.y), t.normal.z, t.albedo.a);
}

// Hänge und Wände: zwei Projektionen (Quilez, „Biplanar Mapping"), aufrecht.
fn scan_wall(layer: i32, g: GroundPoint, tile: f32, spin: f32) -> Layer {
    let s = 1.0 / tile;
    let w3 = pow(abs(g.n), vec3<f32>(5.0));
    var w = w3 / (w3.x + w3.y + w3.z);
    // Die schwächste Projektion entfällt.
    let least = min(w.x, min(w.y, w.z));
    w = max(w - least, vec3<f32>(0.0));
    w /= w.x + w.y + w.z;
    var o = Layer(vec3<f32>(0.0), vec3<f32>(0.0), 0.0, 0.0);
    let f = vec2<f32>(s, -s);
    if (w.x > 0.02) {
        let t = scan_hex(layer, g.at.zy * f, g.dx.zy * f, g.dy.zy * f, spin);
        o.albedo += w.x * t.albedo.rgb;
        o.bump += w.x * vec3<f32>(0.0, t.normal.y, t.normal.x);
        o.rough += w.x * t.normal.z;
        o.height += w.x * t.albedo.a;
    }
    if (w.y > 0.02) {
        let t = scan_hex(layer, g.at.xz * s, g.dx.xz * s, g.dy.xz * s, spin);
        o.albedo += w.y * t.albedo.rgb;
        o.bump += w.y * vec3<f32>(t.normal.x, 0.0, -t.normal.y);
        o.rough += w.y * t.normal.z;
        o.height += w.y * t.albedo.a;
    }
    if (w.z > 0.02) {
        let t = scan_hex(layer, g.at.xy * f, g.dx.xy * f, g.dy.xy * f, spin);
        o.albedo += w.z * t.albedo.rgb;
        o.bump += w.z * vec3<f32>(t.normal.x, t.normal.y, 0.0);
        o.rough += w.z * t.normal.z;
        o.height += w.z * t.albedo.a;
    }
    return o;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Farbabweichung des Scans dämpfen: `keep` 0 nur Helligkeit … 1 volle Farbe.
fn tame(c: vec3<f32>, keep: f32, contrast: f32) -> vec3<f32> {
    return max(mix(vec3<f32>(1.0), mix(vec3<f32>(luma(c)), c, keep), contrast), vec3<f32>(0.0));
}

// Schicht `b` mit Gewicht `w` über `a`; die Höhen verschieben die Grenze.
fn over(a: Layer, b: Layer, w: f32, sharp: f32) -> Layer {
    let t = clamp((w - 0.5 + (b.height - a.height) * 1.6 * w * (1.0 - w)) * sharp + 0.5, 0.0, 1.0)
          * step(1e-4, w);
    return Layer(mix(a.albedo, b.albedo, t), mix(a.bump, b.bump, t), mix(a.rough, b.rough, t), mix(a.height, b.height, t));
}

// --- Schichten --------------------------------------------------------------

// Wiese und Matte: Farbe aus Feuchte (Regen, Abfluss, Mulde), Wärme und
// Bewuchsdichte der Sim, dazu Flecken in drei Größen.
fn meadow(g: GroundPoint, maps: vec4<f32>, surf: vec4<f32>, cov: vec4<f32>) -> Layer {
    let xz = g.base.xz;
    let uv = sim_uv(xz);
    let rain = field(f_rain, uv).r;
    let veg = field(f_veg, uv).r;
    let broad = cloud(xz * 0.35 + 2.0, 0.35);
    let patchy = cloud(xz * 1.9 + 9.0, 1.9);
    // Mulden und Rinnen feucht, Rücken trocken.
    let hollow = clamp((0.5 - maps.b) * 1.2, -0.5, 0.5);
    let wet = clamp(0.30 * smoothstep(0.2, 1.1, rain) + 0.45 * maps.r + hollow + 0.25 * cov.a + 0.8 * (broad - 0.5) + 0.45 * (patchy - 0.5), 0.0, 1.0);
    let alpine = smoothstep(0.32, 0.55, g.base.y / frame.world.x);
    let dry = vec3<f32>(0.152, 0.142, 0.062);
    let mid = vec3<f32>(0.090, 0.118, 0.037);
    let lush = vec3<f32>(0.046, 0.084, 0.024);
    var c = mix(mix(dry, mid, smoothstep(0.05, 0.45, wet)), lush, smoothstep(0.45, 0.95, wet));
    c = mix(c, vec3<f32>(0.135, 0.122, 0.055), 0.55 * alpine);
    // Kahle Stellen, wo der Bewuchs der Sim dünn ist und das Gelände steil.
    let bare = smoothstep(0.62, 0.80, patchy + 0.30 * smoothstep(0.4, 1.3, g.slope) + 0.12 * (1.0 - veg));
    c = mix(c, vec3<f32>(0.190, 0.150, 0.095), 0.7 * bare);
    var l = Layer(c, vec3<f32>(0.0), 0.92, 0.45 + 0.2 * (patchy - 0.5));
    if (sw_on(SW_SURFACE_MICRO)) {
        let a = scan_wall(SCAN_MEADOW, g, 0.40, 6.28);
        let b = scan_wall(SCAN_HILLSIDE, g, 1.3, 6.28);
        l.albedo *= tame(a.albedo, 0.25, 0.70) * tame(b.albedo, 0.25, 0.50 * smoothstep(0.15, 0.8, g.slope) + 0.12);
        l.bump = a.bump * 0.45 + b.bump * 0.5 * smoothstep(0.1, 0.7, g.slope);
        l.height = clamp(0.55 * a.height + 0.45 * b.height, 0.0, 1.0);
        // Büschel und Stauden in zwei Größen (≈ 7 und 2,5 m): jedes mit
        // eigenem Ton, dazwischen dunkler Grund.
        for (var k = 0; k < 2; k++) {
            let size = select(0.072, 0.026, k == 1);
            let fade = 1.0 - smoothstep(0.12, 0.45, g.px / size);
            if (fade <= 0.0) {
                break;
            }
            let q = xz + (vec2<f32>(cloud(xz / size * 0.9, 0.0), cloud(xz / size * 0.9 + 9.1, 0.0)) - 0.5) * size * 0.9;
            let t = tussocks(ROT2 * q / size + f32(k) * 5.3, 400 + k);
            let cover_ = fade * smoothstep(1.3, 0.8, g.slope) * smoothstep(0.25, 0.65, patchy + 0.25 * (veg - 0.5));
            let tone = mix(vec3<f32>(0.78, 0.86, 0.70), vec3<f32>(1.32, 1.20, 1.02), t.w);
            l.albedo *= mix(vec3<f32>(1.0), tone * mix(0.60, 1.15, sqrt(t.z)), cover_ * 0.7);
            l.bump += vec3<f32>(t.x, 0.0, t.y) * -0.10 * cover_;
            l.height = clamp(l.height + 0.2 * (t.z - 0.5) * cover_, 0.0, 1.0);
        }
        // Viehgangeln: schmale Tritte quer zum Hang, wo er steil und grün ist.
        let steps_ = smoothstep(0.35, 0.7, g.slope) * smoothstep(1.5, 1.0, g.slope) * (1.0 - smoothstep(0.006, 0.02, g.px));
        if (steps_ > 0.0) {
            let w = (g.world.y + 0.22 * cloud(xz * 2.3, 2.3) + 0.05 * cloud(xz * 9.0, 9.0)) / 0.045;
            let broken = smoothstep(0.45, 0.75, cloud(xz * 2.7 + 40.0, 2.7));
            l.bump += vec3<f32>(0.0, 0.22 * cos(w * 6.2831853), 0.0) * steps_ * broken;
        }
    }
    return l;
}

fn forest_floor(g: GroundPoint, meadow_: Layer) -> Layer {
    let n = cloud(g.base.xz * 7.0, 7.0);
    var l = meadow_;
    l.albedo = mix(vec3<f32>(0.040, 0.054, 0.018), vec3<f32>(0.072, 0.060, 0.030), n) * mix(1.0, luma(meadow_.albedo) / 0.11, 0.6);
    l.height *= 0.6;
    return l;
}

// Gesteinston am Ort: Provinz (warmes Sediment ↔ graues Massiv), Bank, dazu
// Eisen und Verwitterung in großen Flecken. Auch der Schutt stammt daraus.
fn rock_tone(p: vec3<f32>, site: RockSite, bed_id: f32) -> vec3<f32> {
    let massive = smoothstep(-0.1, 0.9, site.province);
    let sediment = mix(vec3<f32>(0.190, 0.160, 0.128), vec3<f32>(0.300, 0.262, 0.212), bed_id);
    let granite = mix(vec3<f32>(0.178, 0.172, 0.168), vec3<f32>(0.262, 0.248, 0.232), bed_id);
    let stain = cloud(vec2<f32>(p.x + p.z * 0.4, p.y * 1.3 + p.z * 0.7) * 0.75, 0.75);
    return mix(sediment, granite, massive)
         * mix(vec3<f32>(0.90, 0.98, 1.06), vec3<f32>(1.12, 0.99, 0.82), smoothstep(0.38, 0.66, stain));
}

// Anstehender Fels: Ton je Bank, Provinz, Block und Bruchfläche; Fugen dunkel,
// Wasserstreifen unter Absätzen, Flechten auf Schultern.
fn rock(g: GroundPoint, maps: vec4<f32>) -> Layer {
    let p = g.at;
    var c = rock_tone(p, g.site, g.form.bed_id);
    c *= mix(0.82, 1.14, g.form.hard) * mix(0.92, 1.08, g.form.block_id) * mix(0.80, 1.18, g.form.facet_id);
    // Wasserstreifen: schmal quer, lang in der Falllinie.
    let across = dot(p.xz, normalize(vec2<f32>(-g.n.z, g.n.x) + 1e-4));
    let streak = cloud(vec2<f32>(across * 4.0, p.y * 0.55) + 31.0, 4.0);
    let steep = smoothstep(1.0, 2.2, g.slope);
    c *= mix(1.0, 0.58, steep * smoothstep(0.50, 0.70, streak));
    // Flechten auf Schultern.
    let lichen = smoothstep(0.35, 0.8, g.n.y) * smoothstep(0.42, 0.66, cloud(p.xz * 6.0 + p.y * 3.0, 6.0));
    c = mix(c, vec3<f32>(0.150, 0.148, 0.098), 0.6 * lichen);
    c *= mix(1.0, 0.50, g.form.crack * 0.8) * mix(1.10, 0.62, g.fine);
    var l = Layer(c, vec3<f32>(0.0), 0.82, 0.6);
    if (sw_on(SW_SURFACE_MICRO)) {
        let a = scan_wall(SCAN_CLIFF, g, 1.15, 0.6);
        let b = scan_wall(SCAN_ROCK_JOINTED, g, 0.31, 6.28);
        l.albedo *= tame(a.albedo, 0.5, 0.95) * tame(b.albedo, 0.2, 0.6);
        l.bump = a.bump * 0.9 + b.bump * 0.55;
        l.rough = clamp(0.35 + 0.6 * a.rough, 0.45, 0.95);
        l.height = 0.35 + 0.5 * a.height;
    }
    return l;
}

// Schutt: oben am Wandfuß fein, unten grob (große Blöcke rollen am weitesten).
fn scree(g: GroundPoint, coarse: f32) -> Layer {
    // Halde: der Ton der Wand darüber, gedämpft (Schatten zwischen den Steinen).
    var c = rock_tone(g.at, g.site, 0.45) * 0.86;
    c *= mix(0.85, 1.12, cloud(g.base.xz * 2.6, 2.6));
    var l = Layer(c, vec3<f32>(0.0), 0.9, 0.5);
    if (sw_on(SW_SURFACE_MICRO)) {
        let fine = scan_wall(SCAN_SCREE, g, 0.42, 6.28);
        let big = scan_wall(SCAN_SCREE, g, 1.25, 6.28);
        let t = smoothstep(0.2, 0.8, coarse);
        l.albedo *= tame(mix(fine.albedo, big.albedo, t), 0.25, 1.0);
        l.bump = mix(fine.bump, big.bump * 1.3, t);
        l.height = mix(fine.height, big.height, t);
        // Blöcke: eckig, je Block eigener Ton; die Größe wächst zum Fuß.
        for (var k = 0; k < 2; k++) {
            let size = select(0.034, 0.085, k == 1);
            let share = select(1.0, smoothstep(0.35, 0.9, coarse) * smoothstep(0.35, 0.6, cloud(g.at.xz * 3.7, 3.7)), k == 1);
            let fade = share * (1.0 - smoothstep(0.15, 0.5, g.px / size));
            if (fade <= 0.0) {
                continue;
            }
            let b = plates3(g.at / size, 61 + k, 0.9, 0.08 + 0.5 * g.px / size);
            l.albedo *= mix(1.0, mix(0.62, 1.30, b.id) * mix(0.45, 1.05, smoothstep(0.0, 0.25, b.edge)), fade);
            l.bump += b.v.xyz * 0.45 * fade;
            l.height = clamp(l.height + 0.3 * b.v.w * fade, 0.0, 1.0);
        }
    }
    return l;
}

// Kies und Sand am Fluss und am Strand. `grain` 0 Sand … 1 Geröll.
fn gravel(g: GroundPoint, grain: f32) -> Layer {
    let xz = g.base.xz;
    let lens = cloud(xz * 3.1 + 1.7, 3.1);
    let k = clamp(grain + 1.1 * (lens - 0.5), 0.0, 1.0);
    let sand_c = vec3<f32>(0.390, 0.330, 0.236);
    let stone_c = vec3<f32>(0.300, 0.280, 0.245);
    var sand = Layer(sand_c, vec3<f32>(0.0), 0.9, 0.35);
    var stone = Layer(stone_c, vec3<f32>(0.0), 0.8, 0.6);
    if (sw_on(SW_SURFACE_MICRO)) {
        let s = scan_top(SCAN_SAND, g, 0.9, 6.28);
        sand.albedo *= tame(s.albedo, 0.3, 0.8);
        sand.bump = s.bump * 0.5;
        let a = scan_top(SCAN_GRAVEL, g, 0.26, 6.28);
        let b = scan_top(SCAN_GRAVEL, g, 0.85, 6.28);
        let t = smoothstep(0.55, 0.95, k);
        stone.albedo *= tame(mix(a.albedo, b.albedo, t), 0.7, 1.1);
        stone.bump = mix(a.bump, b.bump * 1.2, t);
        stone.height = mix(a.height, b.height, t);
        sand.height = 0.32 + 0.1 * s.height;
    }
    return over(sand, stone, smoothstep(0.05, 0.60, k), 1.8);
}

fn snow(g: GroundPoint, ice: f32) -> Layer {
    var l = Layer(vec3<f32>(0.80, 0.84, 0.90), vec3<f32>(0.0), 0.62, 0.7);
    let drift = vnoise_d(g.base.xz * vec2<f32>(5.0, 2.2));
    l.bump = -vec3<f32>(drift.y * 5.0, 0.0, drift.z * 2.2) * 0.012;
    if (sw_on(SW_SURFACE_MICRO)) {
        let s = scan_wall(SCAN_SNOW_FIELD, g, 2.3, 6.28);
        l.albedo *= mix(vec3<f32>(1.0), min(s.albedo, vec3<f32>(1.25)), 0.10);
        l.bump += s.bump * 0.18;
    }
    let blue = vec3<f32>(0.42, 0.60, 0.72);
    l.albedo = mix(l.albedo, blue, 0.8 * ice);
    l.rough = mix(l.rough, 0.28, ice);
    return l;
}

fn ground_material(g_in: GroundPoint) -> Material {
    var g = g_in;
    let xz = g.base.xz;
    let uv = sim_uv(xz);
    let col = field(f_color, uv);
    var m: Material;
    m.rock = g.rock;
    m.normal = g.n;
    m.flags = 0u;
    if (!sw_on(SW_SURFACE_MATERIAL)) {
        m.albedo = col.rgb;
        m.roughness = 0.9;
        return m;
    }
    let surf = field(f_surface, uv);
    let cov = field(f_cover, uv);
    let maps = textureSampleLevel(f_maps, samp_linear, uv, 0.0);
    let shore = shore_at(g.world, xz, col.a);

    // Erst alle Gewichte, dann nur die Schichten, die am Ende zu sehen sind.
    let loose_at = max(maps.g, smoothstep(0.35, 0.9, cov.r) * smoothstep(2.4, 1.2, g.slope));
    // Der Fuß der Halde wächst zu.
    let grown = cloud(xz * 2.1 + 21.0, 2.1) + 0.45 * maps.a + 0.25 * surf.r;
    let loose = loose_at * (1.0 - smoothstep(0.62, 0.95, grown));
    var bare_rock = g.rock;
    if (g.rock > 0.01) {
        // Absätze tragen Rasen: flache Stellen der verschobenen Fläche.
        let warm = 1.0 - smoothstep(0.42, 0.62, g.base.y / frame.world.x);
        let ledge = smoothstep(0.66, 0.86, g.n.y) * warm * smoothstep(0.35, 0.6, cloud(xz * 5.0 + g.base.y, 5.0) + 0.25);
        bare_rock *= 1.0 - 0.85 * ledge;
    }
    // Schnee: liegt, wo die Sim ihn hat, rutscht von steilen Flächen, hält in Rinnen.
    var white = 0.0;
    if (surf.b > 0.005) {
        let hold = surf.b * 1.5 + (0.5 - maps.b) * 1.1 + 0.6 * (cloud(xz * 3.0, 3.0) - 0.5) - 1.15 * (1.0 - smoothstep(0.35, 0.80, g.n.y));
        white = smoothstep(0.28, 0.55, hold) * smoothstep(0.005, 0.10, surf.b);
    }

    const HIDDEN: f32 = 0.97;
    let over_rock = max(shore.gravel, white);
    let over_scree = max(over_rock, bare_rock);
    let over_soil = max(over_scree, loose);
    var l = Layer(vec3<f32>(0.1), vec3<f32>(0.0), 0.9, 0.5);
    if (over_soil < HIDDEN) {
        l = meadow(g, maps, surf, cov);
        let wood = field(f_forest, uv).r;
        if (wood > 0.02) {
            l = over(l, forest_floor(g, l), 0.85 * smoothstep(0.0, 1.0, wood + 0.7 * (cloud(xz * 3.0, 3.0) - 0.5)), 1.0);
        }
        // Rohboden, auch am Anbruch des Prallhangs.
        let raw_soil = max(cov.b, shore.cut);
        if (raw_soil > 0.02) {
            l = over(l, Layer(vec3<f32>(0.165, 0.118, 0.075), l.bump, 0.95, 0.4), raw_soil, 2.0);
        }
    }
    if (loose > 0.01 && over_scree < HIDDEN) {
        l = over(l, scree(g, maps.a), loose, 3.0);
    }
    if (bare_rock > 0.01 && over_rock < HIDDEN) {
        l = over(l, rock(g, maps), bare_rock, 3.5);
    }
    if (shore.gravel > 0.01 && white < HIDDEN) {
        l = over(l, gravel(g, shore.grain), shore.gravel, 2.5);
        m.flags |= select(0u, GROUND_LOOSE, shore.gravel > 0.5);
    }
    if (white > 0.0) {
        l = over(l, snow(g, cov.g), white, 3.0);
        m.flags |= select(0u, GROUND_SNOW, white > 0.5) | select(0u, GROUND_ICE, white > 0.5 && cov.g > 0.5);
    }
    m.rock *= 1.0 - white;

    // Nässe (Lagarde): poröses dunkelt stark, wird glatt.
    let porous = clamp((l.rough - 0.4) * 1.6, 0.0, 1.0);
    l.albedo *= mix(1.0, mix(0.75, 0.42, porous), shore.wet);
    l.rough = mix(l.rough, mix(0.35, 0.20, l.height), shore.wet * 0.85);
    m.flags |= select(0u, GROUND_WET, shore.wet > 0.5);

    m.albedo = clamp(l.albedo, vec3<f32>(0.004), vec3<f32>(0.92));
    m.roughness = clamp(l.rough, 0.05, 1.0);
    let bump = l.bump - g.n * dot(l.bump, g.n);
    m.normal = normalize(g.n + bump * sw(SW_SURFACE_MICRO));

    switch (u32(sw(SW_SURFACE_DEBUG))) {
        case 1u: { m.albedo = vec3<f32>(g.rock, g.form.crack, g.fine); }
        case 2u: { m.albedo = vec3<f32>(loose, maps.r, maps.b); }
        case 3u: { m.albedo = vec3<f32>(g.form.hard, g.form.bed_id, g.form.block_id); }
        case 4u: { m.albedo = vec3<f32>(white, shore.gravel, shore.wet); }
        default: {}
    }
    return m;
}
