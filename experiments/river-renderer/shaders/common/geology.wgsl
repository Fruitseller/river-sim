// Gesteinsform im Raum: Wandstufen, Bänke, Klüfte, Bruchflächen. Reine Funktionen
// eines Raumpunkts. `rock_form` backt die Formen, die ein Relief-Texel auflöst
// (fields/relief/bake.wgsl); die feineren Bruch-Oktaven ergänzt das Bild
// (passes/terrain/terrain.wgsl): aus dem Würfel (common/fracture.wgsl) oder im Raum mit `rock_fracture`.
//
// Geologie statt Mauerwerk:
//  - Wandstufen folgen der Härtewelle der SIM (`common/strata.wgsl`): harte
//    Pakete stehen als Kliff vor, weiche wittern zu Absätzen zurück.
//  - Bankmächtigkeit folgt der Härte: im harten Paket wenige dicke Bänke, im
//    weichen viele dünne. Fugen sind teils verheilt (mehrere Lagen bilden eine
//    Bank), wandern seitlich und kreuzen sich: Bänke keilen aus.
//  - Große Klüfte zerlegen die Wand in Pfeiler; jeder ist gegen den nächsten
//    versetzt, die Bänke springen dort.
//  - Kluftabstand ∝ Bankmächtigkeit (Regel aus der Feldgeologie), massige
//    Provinzen (`sim_lithProvince` hoch) haben fast keine Bänke, dafür
//    große, hochkant stehende Bruchflächen.
#import "common/noise.wgsl"
#import "common/strata.wgsl"

// Örtliche Eingänge.
struct RockSite {
    bed: f32,              // sim_lithBed (Sim-Höhe)
    province: f32,         // sim_lithProvince
}

struct RockForm {
    d: f32,          // Versatz nach außen, 0 … ROCK_REACH (Welt)
    hard: f32,       // Härte des Pakets 0…1
    tone: f32,       // Zufall je Bank 0…1
    facet: f32,      // Zufall je Bruchfläche 0…1
    crack: f32,      // 0 … 1 in Fugen und Klüften
}

// Felskörper: Gebiete von rund acht Welteinheiten mit EINEM Kluftsystem. Richtung und Abstand
// der Klüfte sind je Körper fest (ein stetig wanderndes Maß zöge das Muster durch); wo
// zwei aneinander stoßen, liegt eine Störung. So gleicht kein Berg dem nächsten.
struct RockBody {
    turn: vec2<f32>,    // cos, sin der Streichrichtung
    cell: f32,          // Abstand der großen Klüfte (Welt)
    bench: f32,         // wie stark die Schichten als Terrassen stehen, 0…1
}

fn rock_body(xz: vec2<f32>) -> RockBody {
    let q = xz / 8.5 + 0.5 * (vec2<f32>(vnoise(xz * 0.31 + 5.0), vnoise(xz * 0.31 + 47.0)) - 0.5);
    let base = floor(q - 0.5);
    var near = 9.0;
    var id = vec3<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let c = base + vec2<f32>(f32(k & 1), f32(k >> 1u));
        let h = hash23(vec2<i32>(c), 1201);
        let d = distance(q, c + 0.5 + (h.xy - 0.5) * 0.7);
        if (d < near) {
            near = d;
            id = h;
        }
    }
    let a = 1.5707963 * fract(id.z * 5.31);
    return RockBody(vec2<f32>(cos(a), sin(a)), mix(1.25, 2.7, fract(id.x * 9.17)), mix(0.60, 1.0, fract(id.y * 7.73)));
}

fn body_turn(b: RockBody, xz: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(b.turn.x * xz.x + b.turn.y * xz.y, b.turn.x * xz.y - b.turn.y * xz.x);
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

// Drehung der Zellen um y, Spanne in rad. Voll verdreht gibt Trümmer (Schutt, Grat); anstehender
// Fels bricht an ZWEI Kluftscharen, seine Zellen liegen fast gleich, sonst sieht er aus wie rissiger Lehm.
var<private> plate_spin: f32 = 6.2831853;
const JOINTED: f32 = 0.55;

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
        let a = u.x * plate_spin;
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

// Anteil einer Form der Größe `size`, den eine Abtastung mit `soft` auflöst.
// Backen und Bild teilen sich die Oktaven über dieselbe Rampe.
fn resolves(size: f32, soft: f32) -> f32 {
    return 1.0 - smoothstep(0.16, 0.5, soft / size);
}

// Größter Versatz nach außen (Welteinheiten).
const ROCK_REACH: f32 = 0.46;

// --- Bankung ----------------------------------------------------------------
// Bänke je Schichtpaket (Periode der Härtewelle) und Dichte im harten bzw. weichen Teil.
const BEDS: f32 = 7.0;
const BEDS_HARD: f32 = 3.0;

// Schichtkoordinate → Bankkoordinate, streng monoton: `BEDS` je Paket, dicht im
// weichen Teil (s = k + ½), weit im harten (s = k).
fn bed_coord(s: f32) -> f32 {
    let u = fract(s);
    return BEDS * floor(s) + BEDS_HARD * u + 2.0 * (BEDS - BEDS_HARD) * (0.5 * u - sin(6.2831853 * u) / 12.5663706);
}

// Mächtigkeit einer Bank dort (Welt-Y).
fn bed_thickness(s: f32) -> f32 {
    return strata_period() / (BEDS_HARD + (BEDS - BEDS_HARD) * (1.0 - cos(6.2831853 * s)));
}

// Bankung an zwei Stellen zugleich, je Komponente eine.
struct Beds {
    id: vec2<i32>,       // Fuge unter dem Punkt
    ledge: vec2<f32>,    // Vorsprung, etwa −0,6 … 0,6
    tone: vec2<f32>,     // Ton 0…1
    gap: vec2<f32>,      // Abstand zur nächsten offenen Fuge (Bankmaß)
    seam: vec2<i32>,     // diese Fuge
    live: vec2<f32>,     // wie weit sie hier ausgebildet ist 0…1
}

// Bankung an zwei Koordinaten b derselben Stelle: jede offene Fuge trägt EIN
// stetiges Profil bei, die Bank springt über ihr vor (oder zurück) und weicht nach oben
// hin zurück. Eine Summe hängt nicht an der Reihenfolge der Fugen und springt
// nirgends, auch nicht, wo zwei sich kreuzen: Kanten zacken sonst im Raster des
// Reliefs. `sealed`: Anteil verheilter Fugen, `soft`: halbe Breite des Übergangs
// (Bankmaß). Zwei auf einmal, weil fast alles nur an der Fuge hängt, und als Vektoren: mit
// einem Feld aus zwei Bänken und laufendem Index war das Bild 0,1 bis 0,25 ms je Bild langsamer.
fn bed_pair(b: vec2<f32>, xz: vec2<f32>, sealed: f32, soft: vec2<f32>) -> Beds {
    const REACH: f32 = 3.4;
    var r = Beds(vec2<i32>(0), vec2<f32>(0.0), vec2<f32>(0.5), vec2<f32>(9.0), vec2<i32>(0), vec2<f32>(0.0));
    var below = vec2<f32>(-1e5);
    // Jede Fuge wandert seitlich für sich, zwei Rauschwerte genügen allen.
    let wander = 1.5 * (vec2<f32>(vnoise(xz * 0.42), vnoise(xz * 0.42 + 23.7)) - 0.5);
    // Ebenso ihre Ausbildung: keine Fuge läuft durch die ganze Wand, jede setzt
    // aus und lebt woanders wieder auf. Der Vorsprung klingt mit ihr aus.
    let fade = vec2<f32>(vnoise(xz * 0.95 + 51.0), vnoise(xz * 0.95 + 87.3)) - 0.5;
    let last = i32(floor(max(b.x, b.y))) + 3;
    for (var k = i32(floor(min(b.x, b.y))) - 6; k <= last; k++) {
        if (hash11(k, 131) < sealed) {
            continue;
        }
        let y = f32(k) + 0.7 * (hash11(k, 71) - 0.5) + dot(wander, vec2<f32>(cos(f32(k) * 2.4), sin(f32(k) * 2.4)));
        let live = smoothstep(-0.06, 0.20, dot(fade, vec2<f32>(cos(f32(k) * 4.1), sin(f32(k) * 4.1))));
        let step_ = 1.25 * hash11(k, 5) - 0.45;
        let tone = hash11(k, 23) - 0.5;
        let t = b - y;
        let fall = max(1.0 - max(t, vec2<f32>(0.0)) / REACH, vec2<f32>(0.0));
        let w = smoothstep(-soft, soft, t) * fall * fall * live;
        r.ledge += w * step_;
        r.tone += w * tone;
        let near = abs(t) < r.gap;
        r.gap = select(r.gap, abs(t), near);
        r.seam = select(r.seam, vec2<i32>(k), near);
        r.live = select(r.live, vec2<f32>(live), near);
        let under = (t >= vec2<f32>(0.0)) & (vec2<f32>(y) > below);
        below = select(below, vec2<f32>(y), under);
        r.id = select(r.id, vec2<i32>(k), under);
    }
    r.ledge = clamp(r.ledge, vec2<f32>(-0.6), vec2<f32>(0.8));
    r.tone = clamp(r.tone, vec2<f32>(0.0), vec2<f32>(1.0));
    return r;
}

// Abstand der großen Klüfte. Zellmaße müssen je Körper FEST sein: ein Maß, das
// stetig mit Ort oder Höhe wandert, zieht fern vom Ursprung das ganze Muster durch.
// Ohne `surface_crag` ein Maß für alle, sonst je Felskörper eines (`rock_body`).
const PILLAR_CELL: f32 = 1.9;

// Kluftabstand einer Bank, ∝ ihrer Mächtigkeit: dicke Bänke liegen im harten Teil
// des Pakets (Rand der Periode), dünne in der weichen Mitte.
fn bed_joint_spacing(id: i32) -> f32 {
    let hard = abs(2.0 * fract((f32(id) + 0.5) / BEDS) - 1.0);
    return mix(0.36, 0.90, hard * hard) * mix(0.8, 1.25, hash11(id, 211));
}

// Lage eines Raumpunkts im Gebirge: Pfeiler und Schichtkoordinate.
struct RockFrame {
    massive: f32,       // 0 geschichtet … 1 massig
    sway: vec2<f32>,
    pillar: vec4<f32>,  // `joints` der großen Klüfte
    s: f32,             // Schichtkoordinate, verbogen und je Pfeiler verworfen
}

fn rock_frame(p: vec3<f32>, site: RockSite) -> RockFrame {
    var r: RockFrame;
    r.massive = smoothstep(-0.2, 0.8, site.province);
    r.sway = (vec2<f32>(vnoise(p.xz * 0.6 + 3.0), vnoise(p.xz * 0.6 + 17.0)) - 0.5) * 1.3;
    if (sw_on(SW_SURFACE_CRAG)) {
        // Kluftscharen laufen fast gerade: krumm sähen die Pfeiler wie geschmolzen aus.
        let body = rock_body(p.xz);
        r.pillar = joints(body_turn(body, p.xz + 0.35 * r.sway), body.cell, 7);
    } else {
        r.pillar = joints(p.xz + r.sway, PILLAR_CELL, 7);
    }
    let bend = (vnoise(p.xz * 0.9 + p.y * 0.2) - 0.5) * 0.26;
    r.s = strata_layer(p.y + bend, site.bed) + (r.pillar.y - 0.5) * 0.22;
    return r;
}

// Zwei Stellen zugleich wie `Beds`.
struct BedForms {
    d: vec2<f32>,       // Vorsprung, ungewichtet
    tone: vec2<f32>,
    throat: vec2<f32>,  // offene Fuge 0…1
    inside: vec2<f32>,  // 0 an der Fuge … 1 im Innern: Bankeigenes läuft zur Grenze aus
    id: vec2<i32>,
    thick: vec2<f32>,   // Mächtigkeit (Welt-Y)
}

// Bankung an zwei Schichtkoordinaten s, in der Höhe über `soft_y` gemittelt.
fn bed_forms(s: vec2<f32>, xz: vec2<f32>, massive: f32, soft_y: f32) -> BedForms {
    let thick = vec2<f32>(bed_thickness(s.x), bed_thickness(s.y));
    let beds = bed_pair(vec2<f32>(bed_coord(s.x), bed_coord(s.y)), xz, mix(0.52, 0.90, massive),
                        max(vec2<f32>(0.10), 1.1 * soft_y / thick));
    var r: BedForms;
    r.thick = thick;
    r.id = beds.id;
    r.tone = beds.tone;
    r.inside = smoothstep(vec2<f32>(0.0), max(vec2<f32>(0.12), 1.6 * soft_y / thick), beds.gap);
    // Fuge: schmale Kehle, nur stückweise offen.
    let at = vec2<f32>(vnoise(xz * 1.5 + f32(beds.seam.x) * 5.7), vnoise(xz * 1.5 + f32(beds.seam.y) * 5.7));
    let open = smoothstep(vec2<f32>(0.52), vec2<f32>(0.80), at) * resolves(0.075, soft_y);
    r.throat = open * beds.live * exp(-pow(beds.gap * thick / max(0.022, 0.6 * soft_y), vec2<f32>(2.0)));
    r.d = 2.0 * clamp(0.42 * thick, vec2<f32>(0.02), vec2<f32>(0.13)) * mix(1.0, 0.45, massive) * beds.ledge
        - 0.030 * r.throat;
    return r;
}

// Anteil der Bankung, den das Backen mit der Höhen-Abtastung `soft_y` trägt; den
// Rest zeichnet das Bild (terrain.wgsl).
fn beds_baked(thick: f32, soft_y: f32) -> f32 {
    return resolves(0.8 * thick, soft_y);
}

// --- Schichtstufen ----------------------------------------------------------
// Was die Wand aus der Ferne gliedert: das harte Paket steht als Kliff vor, sein Fuß ist
// unterschnitten, nach oben weicht es zum nächsten Absatz zurück. Eine Stufe je Periode
// der Härtewelle (1,44 Welt), also auch dort noch zu sehen, wo Bänke unter den Bildpunkt fallen.
const LEDGE: f32 = 0.17;            // Vorsprung (Welt)
const LEDGE_FOOT: f32 = 0.27;       // Unterkante im Paket, 0 … 1 von weicher zu weicher Mitte

// Eine Stufe am Ort.
struct Ledge {
    s: f32,       // ihre Schichtkoordinate: je Pfeiler verworfen und leicht gekippt
    foot: f32,    // Unterkante im Paket
    live: f32,    // wie weit sie hier steht, 0…1, ohne Rinnen
}

// Profil 0…1 an der Schichtkoordinate s. `soft`: Höhen-Abtastung (Welt-Y).
fn ledge_profile(s: f32, foot: f32, soft: f32) -> f32 {
    let u = fract(s + 0.5);
    let e = clamp(soft / strata_period(), 0.02, 0.15);
    return smoothstep(foot - e, foot + e, u) * (1.0 - smoothstep(0.62, 1.0, u));
}

// Wie weit die Bank des Pakets k hier ausgebildet ist, 0…1. Sie keilt seitlich aus, im
// massigen Gestein fehlt sie fast.
fn ledge_run(k: i32, xz: vec2<f32>, massive: f32) -> f32 {
    let b = sw(SW_SURFACE_BREACH);
    let run = smoothstep(mix(0.32, 0.42, b), mix(0.58, 0.64, b), vnoise(xz * mix(0.50, 0.62, b) + f32(k & 63) * 7.3));
    return run * mix(0.55, 1.0, hash11(k, 409)) * mix(1.0, 0.35, massive) * sw(SW_SURFACE_LEDGES);
}

// Schichten liegen nicht wie Mauerlagen: an jeder großen Kluft setzt die Bank versetzt fort
// und endet vor ihr, sie fällt leicht ein, und ihre Unterkante wandert.
fn ledge_at(f: RockFrame, xz: vec2<f32>) -> Ledge {
    let b = sw(SW_SURFACE_BREACH);
    let own = fract(f.pillar.y * vec2<f32>(7.31, 41.7));
    var r: Ledge;
    r.s = f.s + b * (0.34 * (own.x - 0.5) + 0.50 * (vnoise(xz * 0.35 + 60.0 * own.y) - 0.5));
    let k = i32(floor(r.s + 0.5));
    r.foot = LEDGE_FOOT + b * 0.24 * (vnoise(xz * 0.9 + f32(k & 63) * 7.3 + 17.0) - 0.5);
    r.live = ledge_run(k, xz, f.massive) * mix(1.0, smoothstep(0.0, 0.10, f.pillar.x), b);
    return r;
}

// Rinne der Sim am Ort, 0…1: eingeschnitten UND wasserführend (`terrain_maps`; das Netz
// folgt ihrem D8-Weg, `surface_route`). Wo sie eine Bank quert, ist die Bank durchbrochen.
fn gully_cut(maps: vec4<f32>) -> f32 {
    return sw(SW_SURFACE_BREACH) * smoothstep(0.47, 0.36, maps.b) * smoothstep(0.28, 0.44, maps.r);
}

// Grobform am Punkt p des unverschobenen Geländes. Kleinste auflösbare Länge quer
// (`soft`) und in der Höhe (`soft_y`): das Relief liegt in der Aufsicht, an einer
// Wand deckt ein Texel viel Höhe. Was an der Höhe hängt, braucht das eigene Maß,
// sonst zacken die Bankkanten im Raster.
// `cut` (`gully_cut`): in der Rinne steht der Fels nicht vor, sie kerbt Bank und Pfeiler.
fn rock_form(p: vec3<f32>, site: RockSite, soft: f32, soft_y: f32, cut: f32) -> RockForm {
    var r: RockForm;
    let f = rock_frame(p, site);
    let massive = f.massive;
    let sway = f.sway;

    // Pfeiler: große Klüfte durch die ganze Wand, unruhig im Streichen.
    let pillar_open = resolves(0.55, soft) * smoothstep(0.30, 0.65, vnoise(p.xz * 0.5 + 41.0));
    let cleft = pillar_open * (1.0 - smoothstep(0.0, 0.16 + 0.8 * soft / PILLAR_CELL, f.pillar.x));

    let sim_hard = strata_hardness(f.s, site.province);
    let beds = bed_forms(vec2<f32>(f.s), p.xz, massive, soft_y);
    let thick = beds.thick.x;
    let baked = beds_baked(thick, soft_y);
    let id = beds.id.x;

    // Klüfte der Bank, Abstand ∝ Mächtigkeit, von Bank zu Bank versetzt.
    let block_cell = bed_joint_spacing(id);
    let bj = joints(p.xz + sway * 0.4, block_cell, id);
    let block_seen = resolves(block_cell * 0.6, soft);
    let joint_open = smoothstep(0.45, 0.75, vnoise(p.xz * 1.1 + f32(id) * 3.1 + 11.0));
    let slit = block_seen * joint_open * (1.0 - smoothstep(0.0, 0.10 + soft / block_cell, bj.x));

    // Bruchflächen, hochkant; im massigen Gestein tragen sie die Wand.
    let soft3 = sqrt(soft * max(soft, 0.55 * soft_y));
    plate_spin = JOINTED;
    let e1 = vec3<f32>(1.0, 0.45, 1.0) / 1.15;
    let f1 = plates3(p * e1 + vec3<f32>(sway.x, 0.0, sway.y) * 0.3, 17, 0.75, 0.05 + 0.5 * soft3 / 1.15);
    let e2 = vec3<f32>(1.0, 0.55, 1.0) / 0.5;
    let f2 = plates3(p * e2 + 7.3, 31, 0.8, 0.05 + 0.5 * soft3 / 0.5);
    plate_spin = 6.2831853;
    let facets = mix(0.95, 1.40, massive);

    var d = 0.085 * sim_hard * mix(1.0, 0.5, massive) + 0.03;
    let mid = sw(SW_SURFACE_LEDGES);
    d += mix(0.16, 0.26, mid) * (f.pillar.y - 0.5) * pillar_open - mix(0.15, 0.24, mid) * cleft;
    let ledge = ledge_at(f, p.xz);
    d += LEDGE * (ledge.live * ledge_profile(ledge.s, ledge.foot, soft_y) - 0.2 * mid);
    d += baked * (beds.d.x + beds.inside.x * (0.045 * (bj.y - 0.5) * block_seen - 0.045 * slit));
    d += facets * (0.17 * f1.v.w * resolves(1.15, soft3) + 0.10 * f2.v.w * resolves(0.5, soft3));

    // Nur nach außen: das Höhenfeld bleibt der feste Kern. Alles, was gegen `height`
    // rechnet (Kronenlicht, Horizonte, Pflanzen), hielte einen Punkt darunter
    // für verdeckt.
    r.d = clamp(d + 0.16, 0.0, ROCK_REACH) * (1.0 - 0.8 * cut);
    r.hard = sim_hard * 0.5 + 0.5;
    r.tone = beds.tone.x;
    r.facet = clamp(0.5 + 0.55 * (f1.id - 0.5) + 0.6 * (f2.id - 0.5), 0.0, 1.0);
    r.crack = clamp(0.9 * cleft + 0.7 * baked * beds.throat.x + 0.7 * baked * beds.inside.x * slit, 0.0, 1.0);
    return r;
}

// --- Bruch-Oktaven ----------------------------------------------------------
// Alles unter einem halben Meter mal hundert rechnet das Bild selbst: das Relief
// liegt in der Aufsicht und hat an Wänden zu wenig Höhenauflösung dafür.
const FRACTURE_SIZE: f32 = 0.24;
const FRACTURE_STEP: f32 = 0.40;
const FRACTURE_DEPTH: f32 = 0.28;

struct Fracture {
    slope: vec3<f32>,   // Ableitung des Versatzes im Raum
    tone: f32,          // Ton der Bruchfläche, Mittel 0
    edge: f32,          // 0 … 1 an Kanten
    depth: f32,         // Versatz im Verhältnis zur Tiefe, Mittel 0
}

// `soft`: Bildpunkt an der Wand. `massive` 0…1: hochkante Platten im massigen
// Gestein, liegende im geschichteten.
fn rock_fracture(p: vec3<f32>, soft: f32, massive: f32) -> Fracture {
    var r = Fracture(vec3<f32>(0.0), 0.0, 0.0, 0.0);
    var size = FRACTURE_SIZE;
    var offset = 3.1;
    var amount = 1.0;
    plate_spin = JOINTED;
    for (var k = 0; k < 4; k++) {
        let w = resolves(size, soft) * amount;
        if (w < 0.03) {
            break;
        }
        let e = vec3<f32>(1.0, mix(1.35, 0.6, massive), 1.0) / size;
        let f = plates3(p * e + offset, 53 + 24 * k, 0.8, 0.05 + 0.5 * soft / size);
        r.slope += w * FRACTURE_DEPTH * size * f.v.xyz * e;
        r.tone += w * (f.id - 0.5);
        r.edge = max(r.edge, 0.4 * w * (1.0 - smoothstep(0.0, 0.12, f.edge)));
        r.depth += w * f.v.w;
        size *= FRACTURE_STEP;
        offset += 4.7;
        amount *= 0.85;
    }
    return r;
}
