// Gesteinsform im Raum: Bänke, Klüfte, Bruchflächen. Reine Funktionen eines
// Raumpunkts, in Vertex (grobe Verschiebung) und Fragment (Normale, Feinform)
// mit denselben Zahlen.
//
// Schichtung: die Schichtkoordinate der Sim (`common/strata.wgsl`), je Paket in
// sechs Bänke ungleicher Mächtigkeit geteilt (≈ 24 m). Härte der Bank = Härte
// der Sim an dieser Stelle der Schichtfolge plus Zufall je Bank: harte Bänke
// stehen vor, weiche wittern zurück. In massigen Provinzen (`sim_lithProvince`
// hoch, Batholith) treten die Bänke zurück und die Klüfte vor.
//
// Verschoben wird nur NACH AUSSEN (≥ 0): das Höhenfeld bleibt der feste Kern,
// Schattenstrahlen über `height` beginnen damit nie im Berg.
//
// Alle Funktionen geben die Ableitung im Raum mit; die Normale kommt daraus,
// nicht aus Dreiecken oder Bildnachbarn.
#import "common/noise.wgsl"
#import "common/strata.wgsl"

const BEDS_PER_LAYER: f32 = 6.0;
// Kluftabstand in der Aufsicht und Größe der Bruchflächen (Welteinheiten).
const JOINT_CELL: f32 = 0.62;
const FACET_CELL: f32 = 0.42;
// Größter Vorsprung nach außen.
const ROCK_REACH: f32 = 0.24;

// Örtliche Eingänge, je Vertex bzw. Pixel einmal gelesen.
struct RockSite {
    bed: f32,              // sim_lithBed (Sim-Höhe)
    bed_grad: vec2<f32>,   // Ableitung nach Welt-xz
    province: f32,         // sim_lithProvince
}

struct RockForm {
    d: f32,          // Vorsprung nach außen (Welt)
    g: vec3<f32>,    // Ableitung von d im Raum
    hard: f32,       // Härte der Bank 0…1
    bed_id: f32,     // Zufall je Bank 0…1
    block_id: f32,   // Zufall je Kluftblock 0…1
    crack: f32,      // 0 … 1 in Fugen und Klüften
}

// Rampe 0…1 mit Ableitung, nie schärfer als `soft`.
fn ramp_d(x: f32, center: f32, half_width: f32) -> vec2<f32> {
    let t = clamp((x - center) / (2.0 * half_width) + 0.5, 0.0, 1.0);
    return vec2<f32>(t * t * (3.0 - 2.0 * t), 6.0 * t * (1.0 - t) / (2.0 * half_width));
}

// Zellen mit Kasten-Metrik: je Zelle ein gedrehter Quader, Abstand = größte
// Achse. Ebene Flächen mit scharfen Kanten, das Bild gebrochenen Gesteins.
struct Boxes {
    f1: f32,
    f2: f32,
    g1: vec3<f32>,
    id: f32,
}

fn boxes3(p: vec3<f32>, seed: i32) -> Boxes {
    let base = floor(p - 0.5);
    let f = p - base;
    var r: Boxes;
    r.f1 = 9.0;
    r.f2 = 9.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<f32>(f32(k & 1), f32((k >> 1u) & 1), f32(k >> 2u));
        let cell = vec3<i32>(base + o);
        let h = hash33(cell + vec3<i32>(seed, 0, 0));
        let c = o + 0.5 + (h - 0.5) * 0.7 - f;
        // Drehung um y, dazu Kippung: Klüfte stehen steil, Bänke liegen flach.
        let a = h.z * 6.2831853;
        let ca = cos(a);
        let sa = sin(a);
        let tilt = (h.x - 0.5) * 1.1;
        let x = vec3<f32>(ca, 0.0, sa);
        let z0 = vec3<f32>(-sa, 0.0, ca);
        let y = normalize(vec3<f32>(0.0, 1.0, 0.0) + z0 * tilt);
        let z = cross(x, y);
        let q = vec3<f32>(dot(c, x), dot(c, y) * mix(0.9, 1.5, h.y), dot(c, z));
        let m = abs(q);
        var d = m.x;
        var g = -sign(q.x) * x;
        if (m.y > d) {
            d = m.y;
            g = -sign(q.y) * y * mix(0.9, 1.5, h.y);
        }
        if (m.z > d) {
            d = m.z;
            g = -sign(q.z) * z;
        }
        if (d < r.f1) {
            r.f2 = r.f1;
            r.f1 = d;
            r.g1 = g;
            r.id = h.y;
        } else if (d < r.f2) {
            r.f2 = d;
        }
    }
    return r;
}

// Klüfte in der Aufsicht, zwei Scharen senkrecht zueinander: Kasten-Metrik in
// fester Streichrichtung. x Abstand zur Kluft, y Zufall des Blocks, zw Ableitung von x.
fn joints(xz: vec2<f32>, cell: f32, seed: i32) -> vec4<f32> {
    let q = vec2<f32>(0.848 * xz.x + 0.530 * xz.y, -0.530 * xz.x + 0.848 * xz.y) / cell;
    let base = floor(q);
    let f = q - base;
    var f1 = 9.0;
    var f2 = 9.0;
    var g1 = vec2<f32>(0.0);
    var g2 = vec2<f32>(0.0);
    var id = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let h = hash23(vec2<i32>(base) + vec2<i32>(i, j), seed);
            let c = vec2<f32>(f32(i), f32(j)) + 0.5 + (h.xy - 0.5) * 0.75 - f;
            let w = mix(0.75, 1.3, h.z);
            let m = abs(c) * vec2<f32>(w, 1.0 / w);
            let gx = m.x > m.y;
            let d = max(m.x, m.y);
            let g = select(vec2<f32>(0.0, -sign(c.y) / w), vec2<f32>(-sign(c.x) * w, 0.0), gx);
            if (d < f1) {
                f2 = f1;
                g2 = g1;
                f1 = d;
                g1 = g;
                id = h.z;
            } else if (d < f2) {
                f2 = d;
                g2 = g;
            }
        }
    }
    let g = g2 - g1;
    return vec4<f32>(f2 - f1, id, vec2<f32>(0.848 * g.x - 0.530 * g.y, 0.530 * g.x + 0.848 * g.y) / cell);
}

fn bed_border(k: f32) -> f32 {
    return k + 0.62 * (hash11(i32(k), 71) - 0.5);
}

fn bed_hardness(k: f32, site: RockSite) -> f32 {
    let sim = strata_hardness((k + 0.5) / BEDS_PER_LAYER, site.province) * 0.5 + 0.5;
    return clamp(sim * 0.72 + hash11(i32(k), 5) * 0.56 - 0.14, 0.0, 1.0);
}

// Grobform am Punkt p. `soft`: kleinste auflösbare Länge (Vertexabstand bzw.
// ~1,5 Pixel); feinere Formen laufen in ihr Mittel.
fn rock_form(p: vec3<f32>, site: RockSite, soft: f32) -> RockForm {
    var r: RockForm;
    let massive = smoothstep(-0.1, 0.9, site.province);

    // Unruhe der Bankflächen, sonst läuft jede Fuge wie mit dem Lineal.
    let wob = vnoise3_d(p * vec3<f32>(1.3, 0.5, 1.3) + 4.0);
    let wob_amp = 0.10 / strata_period();
    let layer = strata_layer(p.y, site.bed) + (wob.x - 0.5) * wob_amp;
    let layer_g = vec3<f32>(-site.bed_grad.x / STRATA_THICKNESS, 1.0 / strata_period(), -site.bed_grad.y / STRATA_THICKNESS)
                + wob.yzw * vec3<f32>(1.3, 0.5, 1.3) * wob_amp;
    let b = layer * BEDS_PER_LAYER;
    let b_g = layer_g * BEDS_PER_LAYER;
    var k = floor(b);
    if (b < bed_border(k)) {
        k -= 1.0;
    } else if (b >= bed_border(k + 1.0)) {
        k += 1.0;
    }
    let lower = bed_border(k);
    let upper = bed_border(k + 1.0);
    let thick = strata_period() / BEDS_PER_LAYER;

    // Kluftblöcke, je zwei Bänke versetzt (Mauerwerk). In massigen Provinzen
    // laufen sie durch viele Bänke: Pfeiler.
    let joint_soft = soft / JOINT_CELL;
    let joint_fade = 1.0 - smoothstep(0.12, 0.45, joint_soft);
    let member = i32(floor(k / select(2.0, 9.0, massive > 0.5)));
    let jn = joints(p.xz, JOINT_CELL, member);
    let notch = ramp_d(jn.x, 0.10 + joint_soft, 0.10 + joint_soft);

    let hard = bed_hardness(k, site);
    r.hard = hard;
    r.bed_id = hash11(i32(k), 23);
    r.block_id = jn.y;

    // Vorsprung der Bank und des Blocks; Übergang zur Nachbarbank an der Fuge.
    let contrast = mix(1.0, 0.35, massive);
    let own = 0.115 * contrast * (hard - 0.5) + 0.05 * (jn.y - 0.5) * joint_fade;
    let near_up = upper - b < b - lower;
    let k2 = select(k - 1.0, k + 1.0, near_up);
    let border = select(lower, upper, near_up);
    let other = 0.115 * contrast * (bed_hardness(k2, site) - 0.5) + 0.05 * (jn.y - 0.5) * joint_fade;
    let hw = max(0.10, 0.9 * soft / thick);
    let t = ramp_d(b, border, hw);   // 0 unter der Fuge, 1 darüber
    let above = select(own, other, near_up);
    let below = select(other, own, near_up);
    var d = mix(below, above, t.x);
    var g = (above - below) * t.y * b_g;
    // Fuge: flache Kehle.
    let bed_fade = 1.0 - smoothstep(0.25, 0.9, soft / thick);
    let seam = max(1.0 - abs(b - border) / (hw * 1.2), 0.0);
    d -= 0.030 * seam * bed_fade;
    g += 0.030 * bed_fade * select(0.0, 1.0, seam > 0.0) * sign(b - border) / (hw * 1.2) * b_g;

    // Kluft: Kerbe bis unter die Blockfläche.
    let joint_depth = 0.075 * joint_fade * mix(0.7, 1.3, massive);
    d -= joint_depth * (1.0 - notch.x);
    let ng = joint_depth * notch.y * jn.zw;
    g += vec3<f32>(ng.x, 0.0, ng.y);

    // Bruchflächen zweier Größen.
    let f1 = boxes3(p / FACET_CELL, 17);
    let a1 = 0.105 * (1.0 - smoothstep(0.12, 0.4, soft / FACET_CELL));
    d += a1 * (0.55 - f1.f1);
    g -= a1 * f1.g1 / FACET_CELL;
    let c2 = FACET_CELL * 0.37;
    let a2 = 0.042 * (1.0 - smoothstep(0.12, 0.4, soft / c2));
    if (a2 > 0.0) {
        let f2 = boxes3(p / c2 + 7.3, 31);
        d += a2 * (0.55 - f2.f1);
        g -= a2 * f2.g1 / c2;
    }

    r.crack = clamp((1.0 - notch.x) * joint_fade + seam * bed_fade * 0.6, 0.0, 1.0);
    // Mittel 0,10 nach außen; der Boden bei 0 ist das Höhenfeld.
    let shifted = d + 0.115;
    r.d = clamp(shifted, 0.0, ROCK_REACH);
    r.g = select(g, vec3<f32>(0.0), shifted < 0.0 || shifted > ROCK_REACH);
    return r;
}

// Feinform unterhalb des Vertexabstands, nach INNEN (0 … ROCK_SHELL): kleine
// Bruchflächen und Haarrisse. xyz Ableitung, w Tiefe.
const ROCK_SHELL: f32 = 0.045;

fn rock_fine(p: vec3<f32>, soft: f32) -> vec4<f32> {
    var d = 0.0;
    var g = vec3<f32>(0.0);
    let c1 = 0.085;
    let w1 = 1.0 - smoothstep(0.15, 0.5, soft / c1);
    if (w1 > 0.0) {
        let q = p * vec3<f32>(1.0, 1.25, 1.0) / c1;
        let b = boxes3(q, 53);
        // Block höher oder tiefer, dazwischen eine Rinne.
        d += w1 * 0.024 * b.f1;
        g += w1 * 0.024 * b.g1 * vec3<f32>(1.0, 1.25, 1.0) / c1;
        let e = b.f2 - b.f1;
        d += w1 * 0.010 * (1.0 - smoothstep(0.0, 0.16, e));
    }
    let c2 = 0.03;
    let w2 = 1.0 - smoothstep(0.15, 0.5, soft / c2);
    if (w2 > 0.0) {
        let b = boxes3(p / c2 + 3.1, 77);
        d += w2 * 0.008 * b.f1;
        g += w2 * 0.008 * b.g1 / c2;
    }
    return vec4<f32>(g, clamp(d, 0.0, ROCK_SHELL));
}
