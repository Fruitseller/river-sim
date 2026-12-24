// Material des Geländes: Makro (Sim-Felder) → Meso (Form, Gesteinsschicht,
// Abfluss) → Mikro (Scans, je Ebene durch ihr Mittel geteilt). Schichten liegen
// nach Höhe übereinander, nicht linear gemischt.
#import "fields/relief/fields.wgsl"
#import "fields/relief/shore.wgsl"
#import "fields/relief/floodplain.wgsl"
#import "common/meadow_tone.wgsl"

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

struct GroundPoint {
    world: vec3<f32>,
    base: vec3<f32>,        // unverschobener Punkt: Ort der Felder und der Grobform
    at: vec3<f32>,          // Punkt der verschobenen Fläche: Ort der Texturen
    px: f32,                // Texel in Welt
    dx: vec3<f32>,
    dy: vec3<f32>,
    slope: f32,             // geglättetes Gefälle
    n: vec3<f32>,           // Normale samt Fels
    rock: f32,
    tone: f32,              // Zufall je Bank 0…1
    hard: f32,              // Härte der Bank 0…1
    facet: f32,             // Zufall je Bruchfläche 0…1
    crack: f32,             // 0 … 1 in Fugen und Klüften
    site: RockSite,
}

struct Material {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    rock: f32,
    stones: f32,
    wet: f32,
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

// Wiese und Matte. Feucht oder trocken entscheiden Regen, Abfluss, Mulde und
// Besonnung der Sim-Fläche: Feuchtwiese in Rinnen und Aue, Trockenrasen auf
// Sonnenhängen und Rücken, darüber alpine Matte. Dazu Formen des Hangs:
// Lawinenstriche in den Runsen, Fließerde-Loben in der Höhe.
// In der Aue legen Senken und Kämme (`aue`) die Feuchte fest.
fn meadow(g: GroundPoint, maps: vec4<f32>, surf: vec4<f32>, cov: vec4<f32>, aue: AueGround) -> Layer {
    let xz = g.base.xz;
    let uv = sim_uv(xz);
    let rain = field(f_rain, uv).r;
    let veg = field(f_veg, uv).r;
    let broad = cloud(xz * 0.35 + 2.0, 0.35);
    let patchy = cloud(xz * 1.9 + 9.0, 1.9);
    let high = g.base.y / frame.world.x;
    // Besonnung des Hangs (Azimut der Sonne steht für Süden), Mulden und Rinnen.
    let grad = smooth_grad(xz);
    let sunny = -dot(grad, normalize(frame.sun_dir.xz)) / (0.45 + length(grad));
    let hollow = clamp((0.5 - maps.b) * 1.2, -0.5, 0.5);
    let wet = clamp(0.16 + 0.30 * smoothstep(0.2, 1.1, rain) + 0.55 * maps.r + hollow - 0.42 * sunny
                    + 0.7 * (broad - 0.5) + 0.45 * (patchy - 0.5)
                    + 0.55 * aue.wet - 0.45 * aue.dry, 0.0, 1.0);
    let alpine = smoothstep(0.32, 0.55, high);
    var c = meadow_tone(wet) * meadow_weave(meadow_dryness(xz, g.px));
    // Junger Boden: dünner Rasen, heller Lehm scheint durch. Alter: tief und dunkel.
    c = mix(c, vec3<f32>(0.184, 0.164, 0.092), 0.50 * aue.young);
    c *= mix(vec3<f32>(1.0), vec3<f32>(0.76, 0.82, 0.78), aue.old);
    c = mix(c, vec3<f32>(0.118, 0.120, 0.056), 0.6 * alpine);
    // Lawinenstriche: helle Grasbahnen in steilen Runsen unter Fels.
    let chute = smoothstep(0.38, 0.60, maps.r) * smoothstep(0.55, 1.0, g.slope) * smoothstep(0.16, 0.30, high);
    c = mix(c, vec3<f32>(0.120, 0.150, 0.052), 0.55 * chute);
    // Kahle Stellen, wo der Bewuchs der Sim dünn ist und das Gelände steil.
    let bare = smoothstep(0.62, 0.80, patchy + 0.30 * smoothstep(0.4, 1.3, g.slope) + 0.12 * (1.0 - veg));
    c = mix(c, vec3<f32>(0.160, 0.134, 0.086), 0.55 * bare);
    // Fließerde: zungenförmige Stufen quer zum Hang, nur in der Höhe.
    let creeping = alpine * smoothstep(0.12, 0.3, g.slope) * smoothstep(1.1, 0.7, g.slope) * (1.0 - smoothstep(0.03, 0.10, g.px));
    var lobe = 0.0;
    if (creeping > 0.01) {
        let w = g.base.y * 3.4 + 2.6 * cloud(xz * 1.1 + 71.0, 1.1);
        lobe = creeping * smoothstep(0.72, 0.95, fract(w)) * smoothstep(1.0, 0.95, fract(w));
        c *= 1.0 - 0.45 * lobe;
    }
    var l = Layer(c, vec3<f32>(0.0), 0.92, 0.45 + 0.2 * (patchy - 0.5));
    if (sw_on(SW_SURFACE_MICRO)) {
        let a = scan_wall(SCAN_MEADOW, g, 0.40, 6.28);
        let b = scan_wall(SCAN_HILLSIDE, g, 1.3, 6.28);
        l.albedo *= tame(a.albedo, 0.25, 0.95) * tame(b.albedo, 0.25, 0.50 * smoothstep(0.15, 0.8, g.slope) + 0.12);
        l.bump = a.bump * 0.45 + b.bump * 0.5 * smoothstep(0.1, 0.7, g.slope);
        l.height = clamp(0.55 * a.height + 0.45 * b.height, 0.0, 1.0);
        // Büschel und Stauden in zwei Größen (≈ 7 und 2,5 m): jedes mit
        // eigenem Ton, dazwischen dunkler Grund. Ganz ohne steht keine Wiese, sonst wirkt sie
        // aus der Nähe verwischt.
        for (var k = 0; k < 2; k++) {
            let size = select(0.072, 0.026, k == 1);
            let fade = 1.0 - smoothstep(0.12, 0.45, g.px / size);
            if (fade <= 0.0) {
                break;
            }
            let q = xz + (vec2<f32>(cloud(xz / size * 0.9, 0.0), cloud(xz / size * 0.9 + 9.1, 0.0)) - 0.5) * size * 0.9;
            let t = tussocks(ROT2 * q / size + f32(k) * 5.3, 400 + k);
            let cover_ = fade * smoothstep(1.3, 0.8, g.slope) * mix(0.40, 1.0, smoothstep(0.25, 0.65, patchy + 0.25 * (veg - 0.5)));
            let tone = mix(vec3<f32>(0.78, 0.86, 0.70), vec3<f32>(1.32, 1.20, 1.02), t.w);
            l.albedo *= mix(vec3<f32>(1.0), tone * mix(0.72, 1.12, sqrt(t.z)), cover_ * 0.7);
            l.bump += vec3<f32>(t.x, 0.0, t.y) * -0.10 * cover_;
            l.height = clamp(l.height + 0.2 * (t.z - 0.5) * cover_, 0.0, 1.0);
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

// Gesteinston am Ort. Die Härte-Provinz der Sim ordnet die Insel: dunkler Mergel
// und Schiefer im Becken, heller Kalk dazwischen, graues Massiv im Batholith.
// Die Grenzen folgen verbogenen Kontakten, nicht dem weichen Verlauf des Felds;
// innerhalb der Schichtgesteine wechseln Pakete hell und dunkel.
// Eisen im Schichtpaket `up` Pakete über dem Punkt, 0…1. Etwa jedes dritte Paket führt es,
// an den Rändern reißt ein Fleck das Band auf.
fn packet_iron(p: vec3<f32>, site: RockSite, up: i32) -> f32 {
    let stain = cloud(vec2<f32>(p.x + p.z * 0.4, p.y * 1.3 + p.z * 0.7) * 0.75, 0.75);
    return smoothstep(0.62, 0.80, 0.70 * hash11(i32(floor(packet_at(p, site) + 0.5)) + up, 307) + 0.60 * stain);
}

// Schichtkoordinate der Formationen: verbogen, damit die Grenzen nicht wie gezogen liegen.
fn packet_at(p: vec3<f32>, site: RockSite) -> f32 {
    return strata_layer(p.y + 0.6 * (cloud(p.xz * 0.5 + 61.0, 0.5) - 0.5) + 0.10 * (cloud(p.xz * 3.0 + p.y, 3.0) - 0.5), site.bed);
}

fn rock_tone(p: vec3<f32>, site: RockSite, bed_id: f32) -> vec3<f32> {
    let bend = cloud(p.xz * 0.45 + p.y * 0.35, 0.45) - 0.5;
    let prov = site.province + 0.9 * bend;
    let marl = mix(vec3<f32>(0.084, 0.079, 0.074), vec3<f32>(0.142, 0.130, 0.117), bed_id);
    let lime = mix(vec3<f32>(0.155, 0.144, 0.130), vec3<f32>(0.270, 0.250, 0.225), bed_id);
    let granite = mix(vec3<f32>(0.118, 0.116, 0.116), vec3<f32>(0.182, 0.176, 0.171), bed_id);
    var c = mix(marl, lime, smoothstep(-0.52, -0.34, prov));
    c = mix(c, granite, smoothstep(0.16, 0.34, prov));
    // Formationen: jedes Schichtpaket der Sim ist ein Gestein für sich, harte Bänke etwas heller.
    // Der Grundton ist grau, einzelne Pakete führen Eisen und stehen warm: ein Akzent, kein
    // Anstrich. Rot zu Blau linear: grau um 1,1, Eisen um 1,6, im Mittel 1,3. Sonne und Farbkurve
    // machen daraus im Bild knapp das Doppelte.
    let s = packet_at(p, site);
    let warm = packet_iron(p, site, 0);
    let bank = smoothstep(0.40, 0.56, abs(2.0 * fract(s) - 1.0));
    let layered = 1.0 - 0.5 * smoothstep(0.16, 0.34, prov);
    c *= mix(1.0, mix(0.86, 1.12, bank) * mix(0.88, 1.12, hash11(i32(floor(s + 0.5)), 311)), layered);
    return c * mix(vec3<f32>(1.00, 1.02, 1.06), vec3<f32>(1.28, 1.10, 0.96), warm);
}

// Anstehender Fels: Ton je Bank, Provinz, Block und Bruchfläche; Fugen dunkel,
// Wasserstreifen unter Absätzen, Flechten auf Schultern.
fn rock(g: GroundPoint, maps: vec4<f32>) -> Layer {
    let p = g.at;
    var c = rock_tone(p, g.site, g.tone);
    c *= mix(0.82, 1.14, g.hard) * mix(0.78, 1.20, g.facet);
    // Mittlere Skala: jeder Pfeiler hat seinen Ton, und Rinnen sind im Grund feucht, dunkler
    // und kühler. Das gliedert die Wand noch, wo Fugen und Bruch unter den Bildpunkt fallen.
    if (sw_on(SW_SURFACE_LEDGES)) {
        let pillar = rock_frame(g.base, g.site).pillar;
        c *= 1.0 + 0.26 * (pillar.y - 0.5) * smoothstep(0.0, 0.12, pillar.x);
        let rill = smoothstep(0.47, 0.32, maps.b) * smoothstep(0.25, 0.45, maps.r) * smoothstep(0.6, 1.0, g.slope);
        c *= mix(vec3<f32>(1.0), vec3<f32>(0.58, 0.64, 0.74), 0.85 * rill);
        c *= mix(vec3<f32>(1.0), vec3<f32>(0.70, 0.74, 0.82), gully_cut(maps));
    }
    // Wasserstreifen: schmal quer, lang in der Falllinie.
    let across = dot(p.xz, normalize(vec2<f32>(-g.n.z, g.n.x) + 1e-4));
    let streak = cloud(vec2<f32>(across * 4.0, p.y * 0.55) + 31.0, 4.0);
    let steep = smoothstep(1.0, 2.2, g.slope);
    c *= mix(1.0, 0.58, steep * smoothstep(0.50, 0.70, streak));
    // Rostfahnen: unter einem eisenführenden Paket läuft es die Wand hinab.
    let trail = cloud(vec2<f32>(across * 3.1 + 9.0, p.y * 0.35), 3.1);
    let rust = steep * smoothstep(0.50, 0.68, trail) * packet_iron(p, g.site, 1);
    c *= mix(vec3<f32>(1.0), vec3<f32>(1.14, 0.98, 0.80), 0.9 * rust);
    // Flechten auf Schultern.
    let lichen = smoothstep(0.35, 0.8, g.n.y) * smoothstep(0.42, 0.66, cloud(p.xz * 6.0 + p.y * 3.0, 6.0));
    c = mix(c, vec3<f32>(0.140, 0.144, 0.108), 0.6 * lichen);
    c *= mix(1.0, 0.62, g.crack);
    var l = Layer(c, vec3<f32>(0.0), 0.82, 0.6);
    // Struktur bringt das Bild (terrain.wgsl, `rock_scan`, `rock_fracture`).
    return l;
}

// Schutt: oben am Wandfuß fein, unten grob (große Blöcke rollen am weitesten).
// `lift`: so hoch darüber (Welt-Y) steht das Gestein an, aus dem der Schutt kommt.
fn scree(g: GroundPoint, coarse: f32, lift: f32) -> Layer {
    // Halde: der Ton der Wand darüber, gedämpft (Schatten zwischen den Steinen).
    var c = rock_tone(g.at + vec3<f32>(0.0, lift, 0.0), g.site, 0.45) * 0.86;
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
    // Reiner Sand (Strand, Meeresgrund) trägt keine Geröllnester.
    let k = clamp(grain + 1.1 * (lens - 0.5) * smoothstep(0.08, 0.30, grain), 0.0, 1.0);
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

// Schnee und Eis. `ice` blankes Eis 0…1, `depth` Eisdicke (Welt), `thin` 0…1:
// dünne Decke, Schutt und Firn scheinen durch.
fn snow(g: GroundPoint, ice: f32, depth: f32, thin: f32) -> Layer {
    let xz = g.base.xz;
    // Altschnee: grauer in Mulden mit Staub, weiß, wo der Wind frischen anlegt.
    let dust = cloud(xz * 1.3 + 13.0, 1.3);
    var c = mix(vec3<f32>(0.80, 0.83, 0.88), vec3<f32>(0.60, 0.61, 0.62), smoothstep(0.45, 0.72, dust) * 0.6);
    c = mix(c, vec3<f32>(0.42, 0.40, 0.37), 0.5 * thin * smoothstep(0.4, 0.7, cloud(xz * 5.0, 5.0)));
    var l = Layer(c, vec3<f32>(0.0), 0.62, 0.7);
    // Windgangeln quer zum Westwind, in Bahnen gebrochen.
    let fade = 1.0 - smoothstep(0.02, 0.07, g.px);
    let ripple = vnoise_d(vec2<f32>(xz.x * 7.0 + 2.0 * cloud(xz * 0.9, 0.9), xz.y * 2.4));
    l.bump = -vec3<f32>(ripple.y * 7.0, 0.0, ripple.z * 2.4) * 0.022 * fade;
    if (sw_on(SW_SURFACE_MICRO)) {
        let s = scan_wall(SCAN_SNOW_FIELD, g, 1.7, 6.28);
        l.albedo *= mix(vec3<f32>(1.0), min(s.albedo, vec3<f32>(1.2)), 0.25);
        l.bump += s.bump * 0.35;
    }
    // Gletscher: bläuliches Eis, Spalten quer zum Fließen, wo es steiler wird.
    let glacier = max(ice, smoothstep(0.25, 1.2, depth) * smoothstep(0.12, 0.45, g.slope));
    let blue = mix(vec3<f32>(0.52, 0.66, 0.74), vec3<f32>(0.34, 0.52, 0.62), cloud(xz * 2.2 + 5.0, 2.2));
    l.albedo = mix(l.albedo, blue, 0.75 * ice);
    l.rough = mix(l.rough, 0.30, ice);
    let broken = glacier * smoothstep(0.15, 0.45, g.slope) * smoothstep(0.40, 0.58, cloud(xz * 0.9 + 33.0, 0.9));
    if (broken > 0.01) {
        // Höhenlinien stehen quer zur Fließrichtung.
        let w = (g.base.y / max(g.slope, 0.25) + 0.30 * cloud(xz * 1.6 + 3.0, 1.6)) / 0.13;
        let gap = abs(fract(w) - 0.5) * 2.0;
        let width = 0.16 + 0.8 * g.px / 0.13;
        let crack = broken * (1.0 - smoothstep(0.0, width, gap)) * min(1.0, 0.16 / width);
        l.albedo = mix(l.albedo, vec3<f32>(0.10, 0.20, 0.28), crack);
        l.height -= 0.4 * crack;
    }
    return l;
}

// Schuttfächer: unter der Kerbe, die eine Rinne in eine Schichtstufe schneidet (Spitze in
// der Kerbe, nach unten breiter, bis zur Oberkante der nächsten Bank), und am Wandfuß unter
// ihrer Mündung. Zusammen mit den Kerben ergibt das einen Weg vom Grat bis ins Tal.
struct Fan {
    amount: f32,
    thick: f32,    // 0 an der Spitze … 1 am Fuß
    lift: f32,     // Höhe hinauf in die durchbrochene Bank (Welt-Y)
}

fn breach_fan(base: vec3<f32>, site: RockSite) -> Fan {
    var r = Fan(0.0, 0.0, 0.0);
    let grad = smooth_grad(base.xz);
    let steep = length(grad);
    if (steep < 0.25 || !sw_on(SW_SURFACE_BREACH) || !sw_on(SW_SURFACE_LEDGES)) {
        return r;
    }
    if (steep < 1.25) {
        return mouth_fan(base, grad / steep, steep);
    }
    let f = rock_frame(base, site);
    let l = ledge_at(f, base.xz);
    // Abstand hinauf zur Unterkante der Bank darüber, in Paketen.
    let u = fract(l.s + 0.5);
    let below = select(l.foot - u, 1.0 + l.foot - u, u > l.foot);
    let span = smoothstep(0.0, 0.05, below) * (1.0 - smoothstep(0.58, 0.72, below));
    let bank = ledge_run(i32(floor(l.s + 0.5)) + select(0, 1, u > l.foot), base.xz, f.massive);
    if (span * bank < 0.02) {
        return r;
    }
    let drop = below * strata_period();
    let up = grad / steep;
    let side = vec2<f32>(-up.y, up.x);
    let apex = base.xz + up * (drop + 0.12) / max(steep, 1.0);
    let half_width = 0.05 + 0.40 * drop;
    var m = 0.0;
    for (var i = -3; i <= 3; i++) {
        let t = f32(i) / 3.0;
        let at = sim_uv(apex + side * (t * half_width));
        m = max(m, gully_cut(textureSampleLevel(f_maps, samp_linear, at, 0.0)) * (1.0 - 0.7 * t * t));
    }
    let ragged = cloud(base.xz * 7.0 + base.y * 2.0, 7.0) - 0.5;
    r.amount = span * smoothstep(0.02, 0.15, bank) * smoothstep(0.28, 0.55, m + 0.35 * ragged);
    r.thick = smoothstep(0.0, 0.50, below);
    r.lift = drop + 0.35 * strata_period();
    return r;
}

// Fächer am Wandfuß: bis 1,8 Welt unter der Mündung einer Rinne, mit 20° auffächernd.
fn mouth_fan(base: vec3<f32>, up: vec2<f32>, steep: f32) -> Fan {
    let side = vec2<f32>(-up.y, up.x);
    var m = 0.0;
    var far = 0.0;
    for (var k = 0; k < 5; k++) {
        let run = 0.22 + 0.36 * f32(k);
        for (var i = -1; i <= 1; i++) {
            let at = base.xz + up * run + side * (f32(i) * 0.34 * run);
            // Nur Rinnen, die dort noch in der Wand laufen.
            let wall = smoothstep(0.9, 1.5, length(state_grad(at)));
            let cut = gully_cut(textureSampleLevel(f_maps, samp_linear, sim_uv(at), 0.0)) * wall
                * (1.0 - 0.45 * f32(abs(i))) * (1.0 - 0.13 * f32(k));
            if (cut > m) {
                m = cut;
                far = run;
            }
        }
    }
    let ragged = cloud(base.xz * 5.0, 5.0) - 0.5;
    var r: Fan;
    r.amount = smoothstep(0.22, 0.48, m + 0.45 * ragged) * smoothstep(0.25, 0.45, steep);
    r.thick = 0.3 + 0.35 * far;
    r.lift = 0.6 + steep * far;
    return r;
}

// Schuttsaum am Fuß eines Felsens, 0…1: steigt das Gelände im Umkreis von einer halben Welt
// steil an, liegt hier, was heruntergefallen ist, zum Rand hin lückiger. Ohne ihn stünde ein
// Rücken wie hingestellt in der Wiese.
fn rock_apron(xz: vec2<f32>, slope: f32) -> f32 {
    if (slope > 1.1 || !sw_on(SW_SURFACE_BREACH)) {
        return 0.0;
    }
    let h = ground_lod(xz, 1.0);
    var rise = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.7853982;
        let r = select(0.55, 0.26, (k & 1) == 1);
        rise = max(rise, (ground_lod(xz + vec2<f32>(cos(a), sin(a)) * r, 1.0) - h) / r);
    }
    let near = smoothstep(0.75, 1.7, rise);
    return smoothstep(0.52, 0.74, 0.62 * near + 0.75 * (cloud(xz * 3.6 + 41.0, 3.6) - 0.5) + 0.35 * (cloud(xz * 13.0, 13.0) - 0.5) + 0.12);
}

fn ground_material(g_in: GroundPoint) -> Material {
    var g = g_in;
    let xz = g.base.xz;
    let uv = sim_uv(xz);
    let col = field(f_color, uv);
    var m: Material;
    m.rock = g.rock;
    m.normal = g.n;
    m.stones = 0.0;
    m.wet = 0.0;
    if (!sw_on(SW_SURFACE_MATERIAL)) {
        m.albedo = col.rgb;
        m.roughness = 0.9;
        return m;
    }
    let surf = field(f_surface, uv);
    let cov = field(f_cover, uv);
    let maps = textureSampleLevel(f_maps, samp_linear, uv, 0.0);
    // Wo das Auenfeld gilt, ersetzt es den Sand aus der Makrofarbe (Zellmaß).
    let aue = aue_ground(xz, g.px, g.world.y);
    var shore = shore_at(g.world, xz, col.a * (1.0 - aue.on));
    shore.gravel = max(shore.gravel * (1.0 - aue.grown), aue.gravel) * (1.0 - aue.mud);
    shore.grain = mix(shore.grain, aue.grain, aue.gravel);
    let broken = broken_ground(xz);
    shore.gravel *= 1.0 - broken * smoothstep(-0.02, 0.10, g.world.y - frame.grid.w);
    // In der Aue und am oberen Strand läuft er in die Wiese aus, statt an einer Kante zu enden.
    let over_sea = g.world.y - frame.grid.w;
    let soft_edge = max(aue.on, smoothstep(0.03, 0.10, over_sea) * (1.0 - smoothstep(0.5, 0.9, over_sea)));
    let fray = 0.6 * cloud(xz * 8.0 + 11.0, 8.0) + 0.4 * cloud(xz * 23.0 + 3.0, 23.0) - 0.5;
    shore.gravel = clamp(shore.gravel + 3.0 * soft_edge * fray * shore.gravel * (1.0 - shore.gravel), 0.0, 1.0);
    // Auf einem Steilhang bleibt kein Kies liegen: Bäche laufen dort über Fels. Der Meeresgrund
    // bleibt sandig, sonst läge dort Wiese.
    shore.gravel *= 1.0 - smoothstep(0.55, 1.1, g.slope) * smoothstep(-0.02, 0.03, g.world.y - frame.grid.w);

    // Erst alle Gewichte, dann nur die Schichten, die am Ende zu sehen sind.
    let loose_at = max(maps.g, smoothstep(0.35, 0.9, cov.r) * smoothstep(2.4, 1.2, g.slope));
    // Unten wächst die Halde zu, oben und unter Rinnen kommt laufend Neues nach.
    let grown = cloud(xz * 2.1 + 21.0, 2.1) + 0.50 * maps.a + 0.10 * surf.r - 0.45 * smoothstep(0.30, 0.55, maps.r);
    let fallen = rockfall(xz, smooth_grad(xz), maps.g);
    let talus = max(loose_at * (1.0 - smoothstep(0.66, 0.92, grown)),
                    smoothstep(0.15, 0.55, fallen + 0.5 * (cloud(xz * 5.0 + 3.0, 5.0) - 0.5)));
    // Rasen hält, solange die FEINE Form flach genug ist; weiche Lagen tragen ihn
    // steiler als harte, Rippen verlieren ihn zuerst. So reißt er an Bankkanten ab und
    // läuft als Band weiter, und auf steilen Texeln, die die Aufsicht gestreckt
    // abbildet, liegt keiner.
    var bare_rock = g.rock;
    let rill = smoothstep(0.42, 0.62, maps.r) * smoothstep(0.45, 0.80, g.slope) * smoothstep(1.9, 1.3, g.slope)
        * smoothstep(0.30, 0.55, cloud(xz * 2.4 + 37.0, 2.4));
    if (g.slope > 0.4) {
        let warm = 1.0 - smoothstep(0.42, 0.62, g.base.y / frame.world.x);
        let fray = cloud(xz * 9.0 + g.base.y * 2.0, 9.0) - 0.5;
        let band = bank_hardness(xz, g.base.y, g.site);
        let strip = 0.8 * (g.slope - 0.98) + 0.32 * band * smoothstep(0.50, 0.85, g.slope) + 1.4 * (0.70 - g.n.y)
            + 0.5 * (maps.b - 0.5) + 0.22 * fray + 0.09 * (g.facet - 0.5);
        let ledge = smoothstep(0.0, -0.08, strip) * warm;
        let face = smoothstep(0.0, 0.06, strip) * smoothstep(0.45, 0.65, g.slope) * (1.0 - shore.cut) * step(frame.grid.w, g.world.y);
        bare_rock = max(bare_rock * (1.0 - 0.95 * ledge), face) * (1.0 - 0.85 * rill);
    }
    let apron = rock_apron(xz, g.slope) * (1.0 - shore.gravel);
    let fan = breach_fan(g.base, g.site);
    bare_rock *= 1.0 - fan.amount;
    // Schnee. Die Sim sagt, WO Schnee fällt und bleibt (Zellmaß); wie er liegt,
    // folgt aus Form und Exposition: Wind räumt Grate und Kuppen, er sammelt sich in
    // Rinnen und Karen, hält auf Schattenhängen und rutscht von Wänden. In
    // steilen Runsen unter der Schneegrenze zieht er als Couloir hinab.
    var white = 0.0;
    let fall = smooth_grad(xz);
    let lean = length(fall);
    var above = 0.0;
    var around = 0.0;
    for (var k = 1; k <= 3; k++) {
        // Hangauf bis 1,2 Einheiten; quer dazu gemittelt, einzelne Zellen zählen nicht.
        let up = xz + fall / max(lean, 0.05) * 0.4 * f32(k);
        let side = vec2<f32>(-fall.y, fall.x) / max(lean, 0.05) * 0.35;
        above = max(above, field(f_surface, sim_uv(up)).b);
        around += (field(f_surface, sim_uv(xz + side * f32(k))).b + field(f_surface, sim_uv(xz - side * f32(k))).b) / 6.0;
    }
    let cover_ = max(0.55 * surf.b + 0.45 * around, 0.0);
    let gully = smoothstep(0.30, 0.58, maps.r) * smoothstep(0.02, -0.10, maps.b - 0.5);
    // Absatz in der Wand: im Großen steil, hier flach. Dort bleibt liegen, was von oben kommt.
    let loose_snow = sw(SW_SURFACE_LOOSE);
    let shelf = loose_snow * smoothstep(0.70, 0.90, g.n.y) * smoothstep(0.75, 1.4, max(lean, lie_at(xz).rocky));
    let supply = max(cover_, above * max(0.85 * gully * smoothstep(0.7, 1.3, lean) * smoothstep(2.6, 1.7, lean), 0.75 * shelf));
    if (supply > 0.01) {
        let shady = -(-dot(fall, normalize(frame.sun_dir.xz)) / (0.45 + lean));
        let crest = max(maps.b - 0.5, 0.0) * 2.2 + smoothstep(0.35, 1.0, lie_at(xz).rocky - lean) * 0.55;
        // Wo die Form schon eine Decke trägt (`snow_depth`), ist ihre eigene Wulst keine Steilwand.
        // Die Farbe beginnt ein Stück vor der Dicke, sonst schaut am Fuß der Wulst Fels heraus.
        let packed = min(loose_snow, 1.0) * smoothstep(-0.16, -0.03, snow_hold(xz, surf.b, g.slope));
        let steep = (1.0 - smoothstep(0.42, 0.80, g.n.y)) * (1.0 - packed);
        // An der Kante zur Wand reißt die Decke ab: darunter hält nur der Couloir. Ohne das
        // hinge ein zweiter Saum in der Wand, in der Aufsicht zu Zähnen gezogen.
        let wall = smoothstep(1.00, 1.45, g.slope) * (1.0 - 0.7 * smoothstep(0.62, 0.78, maps.r));
        let hold = 1.35 * supply + 1.6 * max(0.5 - maps.b, 0.0) + 0.55 * gully + 0.30 * shady - crest - 1.6 * steep - 1.5 * wall
            + snow_patches(xz) - 0.30 * g.rock * (g.facet - 0.2)
            // Schattenhang, Absatz und Rinne halten mehr, Sonnenhang und Wand weniger: im Mittel gleich viel.
            + loose_snow * (0.60 * shelf + 0.35 * shady + 0.30 * gully - 0.16);
        white = max(smoothstep(0.30, mix(0.44, 0.52, loose_snow), hold) * smoothstep(0.02, 0.16, supply), packed);
    }
    // Frostschutt: um den Schnee herum hält sich kein Rasen.
    let frost = smoothstep(0.02, 0.16, cover_) * smoothstep(0.25, 0.55, cloud(xz * 2.6 + 90.0, 2.6) + 0.6 * cover_);
    let loose = max(max(max(talus, frost), rill), max(fan.amount, apron));

    const HIDDEN: f32 = 0.97;
    let over_rock = max(shore.gravel, white);
    let over_scree = max(over_rock, bare_rock);
    let over_soil = max(over_scree, loose);
    var l = Layer(vec3<f32>(0.1), vec3<f32>(0.0), 0.9, 0.5);
    if (over_soil < HIDDEN) {
        l = meadow(g, maps, surf, cov, aue);
        let wood = field(f_forest, uv).r;
        if (wood > 0.02) {
            l = over(l, forest_floor(g, l), 0.85 * smoothstep(0.0, 1.0, wood + 0.7 * (cloud(xz * 3.0, 3.0) - 0.5)), 1.0);
        }
        if (aue.on > 0.01) {
            // Sand und Schluff, noch lückig; fahler Rasen auf dem Uferwall des Altarms, Torf in
            // seinem Bett; Schlick am Stillwasser.
            l = over(l, Layer(vec3<f32>(0.235, 0.205, 0.120), l.bump * 0.8, 0.90, 0.45), 0.60 * aue.levee, 1.5);
            l = over(l, Layer(vec3<f32>(0.235, 0.198, 0.140), l.bump * 0.4, 0.88, 0.42), 0.85 * aue.loam, 2.0);
            l = over(l, Layer(vec3<f32>(0.062, 0.054, 0.034), l.bump * 0.6, 0.70, 0.40), 0.95 * aue.peat, 2.0);
            l = over(l, Layer(vec3<f32>(0.080, 0.070, 0.050), l.bump * 0.3, 0.35, 0.35), aue.mud, 2.0);
            l.albedo *= 1.0 - 0.35 * aue.dark;
        }
        // Rohboden, auch am Anbruch des Prallhangs.
        let raw_soil = max(max(cov.b * (1.0 - aue.on), shore.cut), broken);
        if (raw_soil > 0.02) {
            l = over(l, Layer(vec3<f32>(0.165, 0.118, 0.075), l.bump, 0.95, 0.4), raw_soil, 2.0);
        }
    }
    if (loose > 0.01 && over_scree < HIDDEN) {
        // Haldenschutt stammt aus der Wand darüber, der Fächer aus der durchbrochenen Bank.
        let lift = mix(0.8 * sw(SW_SURFACE_BREACH), fan.lift, fan.amount);
        var s = scree(g, mix(maps.a, 0.30 + 0.5 * fan.thick, fan.amount), lift);
        // Frischer Bruch ist heller als alte Halde.
        s.albedo *= mix(1.0, 1.32, fan.amount);
        l = over(l, s, loose, 3.0);
    }
    if (bare_rock > 0.01 && over_rock < HIDDEN) {
        l = over(l, rock(g, maps), bare_rock, 3.5);
    }
    if (shore.gravel > 0.01 && white < HIDDEN) {
        l = over(l, gravel(g, shore.grain), shore.gravel, mix(2.5, 1.2, soft_edge));
    }
    if (white > 0.0) {
        l = over(l, snow(g, cov.g, field(f_ice, uv).r * frame.world.x, 1.0 - smoothstep(0.55, 0.95, white)), white, 3.0);
    }
    m.rock = bare_rock * (1.0 - over_rock);
    m.stones = max(loose * (1.0 - over_scree), shore.gravel * (1.0 - white));

    // Nässe (Lagarde): poröses dunkelt stark, wird glatt.
    let porous = clamp((l.rough - 0.4) * 1.6, 0.0, 1.0);
    let wet = max(shore.wet, 0.70 * aue.wet * (1.0 - over_rock));
    l.albedo *= mix(1.0, mix(0.75, 0.42, porous), wet);
    l.rough = mix(l.rough, mix(0.35, 0.20, l.height), wet * 0.85);
    m.wet = wet;

    m.albedo = clamp(l.albedo, vec3<f32>(0.004), vec3<f32>(0.92));
    m.roughness = clamp(l.rough, 0.05, 1.0);
    let bump = l.bump - g.n * dot(l.bump, g.n);
    m.normal = normalize(g.n + bump * sw(SW_SURFACE_MICRO));

    switch (u32(sw(SW_SURFACE_DEBUG))) {
        case 1u: { m.albedo = vec3<f32>(g.rock, g.crack, 0.0); }
        case 2u: { m.albedo = vec3<f32>(loose, maps.r, maps.b); }
        case 3u: { m.albedo = vec3<f32>(g.hard, g.tone, g.facet); }
        case 4u: { m.albedo = vec3<f32>(white, shore.gravel, shore.wet); }
        default: {}
    }
    return m;
}
