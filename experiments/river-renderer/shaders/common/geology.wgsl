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
// Kluftabstand in der Aufsicht: Pfeiler (durch alle Bänke) und Blöcke je Bank;
// Größe der Bruchflächen (Welteinheiten).
const PILLAR_CELL: f32 = 1.75;
const JOINT_CELL: f32 = 0.66;
const FACET_CELL: f32 = 0.55;
// Größter Vorsprung nach außen.
const ROCK_REACH: f32 = 0.42;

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
    facet_id: f32,   // Zufall je Bruchfläche 0…1
}

// Rampe 0…1 mit Ableitung, nie schärfer als `soft`.
fn ramp_d(x: f32, center: f32, half_width: f32) -> vec2<f32> {
    let t = clamp((x - center) / (2.0 * half_width) + 0.5, 0.0, 1.0);
    return vec2<f32>(t * t * (3.0 - 2.0 * t), 6.0 * t * (1.0 - t) / (2.0 * half_width));
}

// Bruchflächen: Zellen mit Kasten-Metrik (je Zelle ein gedrehter Quader), jede
// Zelle trägt EINE ebene Fläche mit eigener Lage und Neigung. An der Grenze zweier
// Zellen springt die Fläche über eine schmale Kante. Das ist das Bild gebrochenen
// Gesteins; Rauschen gäbe Buckel. Ergebnis: xyz Ableitung, w Wert (Mittel 0, ±0,5).
struct Plates {
    v: vec4<f32>,
    id: f32,
    edge: f32,   // 0 an der Kante … wächst nach innen (Zellmaß)
}

fn plates3(p: vec3<f32>, seed: i32, tilt: f32, soft: f32) -> Plates {
    let base = floor(p - 0.5);
    let f = p - base;
    var d1 = 9.0;
    var d2 = 9.0;
    var g1 = vec3<f32>(0.0);
    var g2 = vec3<f32>(0.0);
    var v1 = vec4<f32>(0.0);
    var v2 = vec4<f32>(0.0);
    var id = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<f32>(f32(k & 1), f32((k >> 1u) & 1), f32(k >> 2u));
        let cell = vec3<i32>(base + o);
        let h = hash33(cell + vec3<i32>(seed, 0, 0));
        let u = hash33(cell + vec3<i32>(0, seed, 5));
        let c = o + 0.5 + (h - 0.5) * 0.7 - f;
        // Drehung um y, dazu Kippung: Klüfte stehen steil, Bänke liegen flach.
        let a = u.x * 6.2831853;
        let x = vec3<f32>(cos(a), 0.0, sin(a));
        let z0 = vec3<f32>(-x.z, 0.0, x.x);
        let y = normalize(vec3<f32>(0.0, 1.0, 0.0) + z0 * (u.y - 0.5) * 1.1);
        let z = cross(x, y);
        let stretch = mix(0.85, 1.5, h.y);
        let q = vec3<f32>(dot(c, x), dot(c, y) * stretch, dot(c, z));
        let m = abs(q);
        var d = m.x;
        var g = -sign(q.x) * x;
        if (m.y > d) {
            d = m.y;
            g = -sign(q.y) * y * stretch;
        }
        if (m.z > d) {
            d = m.z;
            g = -sign(q.z) * z;
        }
        if (d < d2) {
            // Neigung der Fläche: beliebige Richtung, c zeigt von p zur Mitte.
            let t = (vec3<f32>(h.z, u.z, h.x) - 0.5) * 2.0 * tilt;
            let v = vec4<f32>(t, (u.z + h.y) * 0.5 - 0.5 - dot(t, c));
            if (d < d1) {
                d2 = d1;
                g2 = g1;
                v2 = v1;
                d1 = d;
                g1 = g;
                v1 = v;
                id = u.y;
            } else {
                d2 = d;
                g2 = g;
                v2 = v;
            }
        }
    }
    let e = d2 - d1;
    let w = ramp_d(e, soft, soft);
    let mid = 0.5 * (v1 + v2);
    var r: Plates;
    r.v = mix(mid, v1, w.x);
    r.v += vec4<f32>((g2 - g1) * w.y * (v1.w - mid.w), 0.0);
    r.id = id;
    r.edge = e;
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

// Bank, zu der k gehört: knapp die Hälfte der Fugen ist geschlossen, zwei Lagen
// bilden dann EINE mächtige Bank. Gleichmäßige Lagen läsen sich als Mauer.
fn bed_group(k: f32) -> f32 {
    return select(k, k - 1.0, hash11(i32(k), 131) < 0.45);
}

fn bed_hardness(k: f32, site: RockSite) -> f32 {
    let group = bed_group(k);
    let sim = strata_hardness((group + 0.5) / BEDS_PER_LAYER, site.province) * 0.5 + 0.5;
    return clamp(sim * 0.72 + hash11(i32(group), 5) * 0.56 - 0.14, 0.0, 1.0);
}

// Vorsprung einer Bank samt ihrem Kluftblock.
fn bed_ledge(k: f32, site: RockSite, contrast: f32, block: f32) -> f32 {
    return 0.150 * contrast * (bed_hardness(k, site) - 0.5) + block;
}

// Grobform am Punkt p. `soft`: kleinste auflösbare Länge (Vertexabstand bzw.
// ~1,5 Pixel); feinere Formen laufen in ihr Mittel.
fn rock_form(p: vec3<f32>, site: RockSite, soft: f32) -> RockForm {
    var r: RockForm;
    let massive = smoothstep(-0.1, 0.9, site.province);

    // Unruhe der Bankflächen, sonst läuft jede Fuge wie mit dem Lineal.
    let wf = vec3<f32>(0.9, 0.35, 0.9);
    let wob = vnoise3_d(p * wf + 4.0);
    let wob_amp = 0.22 / strata_period();
    let layer = strata_layer(p.y, site.bed) + (wob.x - 0.5) * wob_amp;
    let layer_g = vec3<f32>(-site.bed_grad.x / STRATA_THICKNESS, 1.0 / strata_period(), -site.bed_grad.y / STRATA_THICKNESS)
                + wob.yzw * wf * wob_amp;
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

    // Pfeiler: große Klüfte durch die ganze Wand, an ihnen wittern Kamine aus.
    let pillar_soft = soft / PILLAR_CELL;
    let pillar_fade = 1.0 - smoothstep(0.12, 0.45, pillar_soft);
    let pj = joints(p.xz + (wob.x - 0.5) * 0.5, PILLAR_CELL, 7);
    let pn = ramp_d(pj.x, 0.11 + pillar_soft, 0.11 + pillar_soft);
    let pillar_depth = 0.13 * pillar_fade * mix(0.75, 1.25, massive);
    var d = 0.13 * (pj.y - 0.5) * pn.x * pillar_fade - pillar_depth * (1.0 - pn.x);
    let pg = (0.13 * (pj.y - 0.5) * pillar_fade + pillar_depth) * pn.y * pj.zw;
    var g = vec3<f32>(pg.x, 0.0, pg.y);

    // Kluftblöcke je Bank, versetzt (Mauerwerk); in massigen Provinzen je Paket.
    let joint_soft = soft / JOINT_CELL;
    let joint_fade = 1.0 - smoothstep(0.12, 0.45, joint_soft);
    let member = i32(floor(bed_group(k) / select(2.0, 7.0, massive > 0.5)));
    let jn = joints(p.xz, JOINT_CELL, member);
    let notch = ramp_d(jn.x, 0.10 + joint_soft, 0.10 + joint_soft);
    let block = 0.075 * (jn.y - 0.5) * joint_fade * notch.x;

    r.hard = bed_hardness(k, site);
    r.bed_id = hash11(i32(bed_group(k)), 23);
    r.block_id = jn.y;

    // Vorsprung der Bank; Übergang zur Nachbarbank an der Fuge.
    // Entlang der Bank mal scharfe Leiste, mal gerundet und niedrig.
    let strike = 0.6 * vnoise(p.xz * 0.85 + round(b) * 2.3) + 0.4 * vnoise(p.xz * 3.1 + round(b) * 4.1);
    let contrast = mix(1.0, 0.30, massive) * mix(0.55, 1.75, smoothstep(0.25, 0.75, strike));
    let near_up = upper - b < b - lower;
    let k2 = select(k - 1.0, k + 1.0, near_up);
    let border = select(lower, upper, near_up);
    let own = bed_ledge(k, site, contrast, block);
    let other = bed_ledge(k2, site, contrast, block);
    let hw = max(mix(0.26, 0.09, smoothstep(0.35, 0.60, strike)), 2.2 * soft / thick);
    let t = ramp_d(b, border, hw);   // 0 unter der Fuge, 1 darüber
    let above = select(own, other, near_up);
    let below = select(other, own, near_up);
    d += mix(below, above, t.x);
    g += (above - below) * t.y * b_g;
    // Fuge: Kehle, stückweise offen, zwischen verwachsenen Lagen keine.
    let bed_fade = 1.0 - smoothstep(0.08, 0.40, soft / thick);
    let upper_k = max(k, k2);
    let sealed = bed_group(upper_k) != upper_k;
    let gap = smoothstep(0.40, 0.80, vnoise(p.xz * 1.9 + upper_k * 5.7)) * select(1.0, 0.0, sealed);
    let seam = max(1.0 - abs(b - border) / (hw * 1.3), 0.0);
    let seam_depth = 0.022 * gap * bed_fade * mix(1.0, 0.5, massive);
    d -= seam_depth * seam;
    g += seam_depth * select(0.0, 1.0, seam > 0.0) * sign(b - border) / (hw * 1.3) * b_g;

    // Kluft: Kerbe bis unter die Blockfläche.
    let joint_gap = smoothstep(0.25, 0.6, vnoise(p.xz * 0.8 + f32(member) * 3.1 + 11.0));
    let joint_depth = 0.065 * joint_gap * joint_fade * mix(0.8, 1.2, massive);
    d -= joint_depth * (1.0 - notch.x);
    let ng = joint_depth * notch.y * jn.zw;
    g += vec3<f32>(ng.x, 0.0, ng.y);

    // Bruchflächen zweier Größen, die große hochkant (Scherben und Rippen).
    let e1 = vec3<f32>(1.0, 0.60, 1.0) / FACET_CELL;
    let s1 = soft / FACET_CELL;
    let f1 = plates3(p * e1, 17, 0.55, 0.10 + 0.5 * s1);
    let a1 = 0.20 * (1.0 - smoothstep(0.15, 0.5, s1));
    d += a1 * f1.v.w;
    g += a1 * f1.v.xyz * e1;
    r.facet_id = f1.id;
    let c2 = FACET_CELL * 0.34;
    let s2 = soft / c2;
    let a2 = 0.075 * (1.0 - smoothstep(0.15, 0.5, s2));
    if (a2 > 0.0) {
        let e2 = vec3<f32>(1.0, 0.8, 1.0) / c2;
        let f2 = plates3(p * e2 + 7.3, 31, 0.6, 0.10 + 0.5 * s2);
        d += a2 * f2.v.w;
        g += a2 * f2.v.xyz * e2;
        r.facet_id = mix(f1.id, f2.id, 0.45);
    }

    r.crack = clamp((1.0 - notch.x) * joint_fade * joint_gap * 0.8 + seam * bed_fade * gap * 0.35 + (1.0 - pn.x) * pillar_fade * 0.6, 0.0, 1.0);
    // Der Boden bei 0 ist das Höhenfeld.
    let shifted = d + 0.16;
    r.d = clamp(shifted, 0.0, ROCK_REACH);
    r.g = select(g, vec3<f32>(0.0), shifted < 0.0 || shifted > ROCK_REACH);
    return r;
}

// Feinform unterhalb des Vertexabstands, nach INNEN (0 … ROCK_SHELL): kleine
// Bruchflächen und Haarrisse. xyz Ableitung, w Tiefe.
const ROCK_SHELL: f32 = 0.045;

// Große Hälfte der Feinform, für den Strahl durch die Schale: nur die Tiefe.
fn rock_fine_depth(p: vec3<f32>, soft: f32) -> f32 {
    let s1 = soft / 0.075;
    let w1 = 1.0 - smoothstep(0.2, 0.6, s1);
    return clamp(0.018 + w1 * 0.030 * plates3(p * vec3<f32>(1.0, 1.2, 1.0) / 0.075, 53, 0.8, 0.09 + 0.5 * s1).v.w, 0.0, ROCK_SHELL);
}

fn rock_fine(p: vec3<f32>, soft: f32) -> vec4<f32> {
    var d = 0.018;
    var g = vec3<f32>(0.0);
    let c1 = 0.075;
    let s1 = soft / c1;
    let w1 = 1.0 - smoothstep(0.2, 0.6, s1);
    if (w1 > 0.0) {
        let e = vec3<f32>(1.0, 1.2, 1.0) / c1;
        let b = plates3(p * e, 53, 0.8, 0.09 + 0.5 * s1);
        d += w1 * 0.030 * b.v.w;
        g += w1 * 0.030 * b.v.xyz * e;
    }
    let c2 = 0.026;
    let s2 = soft / c2;
    let w2 = 1.0 - smoothstep(0.2, 0.6, s2);
    if (w2 > 0.0) {
        let b = plates3(p / c2 + 3.1, 77, 0.8, 0.10 + 0.5 * s2);
        d += w2 * 0.010 * b.v.w;
        g += w2 * 0.010 * b.v.xyz / c2;
    }
    return vec4<f32>(g, clamp(d, 0.0, ROCK_SHELL));
}
