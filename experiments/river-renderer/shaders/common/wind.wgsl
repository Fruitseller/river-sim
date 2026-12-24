// DAS Windfeld: eine Richtung und Böen für Bewuchs, Wasser, Nebel, Wolken und Schauer.
// Gruppe 1 (Bindungen 8, 9), also in jeder Stufe lesbar, auch im Vertex-Shader.
// Erzeuger: renderer/src/fields/wind.rs, dort stehen auch Richtung und Tempo.
//
//   wind_at(xz, höhe, t) -> Wind    Wind an einem Punkt, `höhe` über Boden bzw. Wasser
//   wind_edge(wind) -> f32          vordere Hälfte der Böe 0…1, für alles, was kurz aufblitzt
//   wind_free_gust(wind) -> f32     dieselbe Böe ohne Windschatten
//   wind_drift(xz, t, carry)        Weg der Luft bis t: verschiebt Nebel- und Dampfrauschen
//
// Zustandslos: dasselbe t gibt dasselbe Bild, das Vorbild ist `t − frame.time.y`.
// Kosten je Aufruf: zwei Texturzugriffe und rund 500 Rechenschritte. Bewuchs ruft ihn
// deshalb je PFLANZE auf (cull), nicht je Vertex.
//
// Böen sind ZELLEN: Flecken von einigen Einheiten, die entstehen, ein Stück wandern, sich
// verformen und nach wenigen Sekunden vergehen, die meisten schwach. Jede hat Größe, Stärke,
// Tempo (±25 %) und Richtung (±11°) für sich. Sie treten in losen Schwärmen auf, dazwischen
// weht nur der unruhige Grundwind. Nie eine Kante quer durchs Tal: durchgehende Fronten sahen
// im Clip aus wie ein Scanner (Urteil des Eigners). Das Gelände lenkt sie (`wind_flow`): im
// Tal und über Kuppen eilen sie voraus, vor Wänden bleiben sie zurück.
//
// `front` gehört immer zu DER Zelle, aus der `gust` hier stammt, und wächst an einem festen
// Ort genau mit WIND_FRONT_SPEED, gleich wie schnell sie zieht: `front / WIND_FRONT_SPEED`
// sind die Sekunden, seit sie ankam. Löst eine Zelle die andere ab, SPRINGT `front`: nie über
// die Zeit aufsummieren oder mitteln. Stetig sind `gust` und `wind_edge`, denn in diesem
// Moment sind beide 0 (`wind_cells`). Trägheit deshalb aus dem Verlauf von `gust` rechnen.
#import "common/surface_coords.wgsl"
#import "generated/weather.wgsl"

@group(1) @binding(8) var wind_flow: texture_2d<f32>;      // r Tempo, g Vorsprung (Einheiten), b Ablenkung (rad)
@group(1) @binding(9) var wind_shelter: texture_2d<f32>;   // Windschatten 0…1: r am Boden, g in Höhe b (Einheiten)

// Höhe b ohne Bestand; im Bestand ist es das Kronendach.
const WIND_CROWN: f32 = 0.25;
const WIND_LEE: f32 = 0.85;      // so viel nimmt voller Windschatten der Böe
const WIND_RISE: f32 = 2.8;      // Anstieg der Böe hinter ihrer Vorderkante (Einheiten)
const WIND_FLASH: f32 = 2.0;     // Auslauf der vorderen Hälfte danach (`wind_edge`)
const WIND_LIFE: f32 = 9.0;      // Lebensdauer einer Zelle (Sekunden), davon stark etwa die Hälfte
// Eine Zelle je Kachel des mitziehenden Systems. Gelesen werden zwei mal zwei Kacheln: größer
// als in `wind_cells` darf keine Zelle werden, sonst reißt sie an der Kachelgrenze ab.
const WIND_CELL = vec2<f32>(16.0, 14.0);

struct Wind {
    dir: vec2<f32>,     // Richtung, in die er weht (xz, Länge 1), vom Gelände abgelenkt
    mean: f32,          // Grundwind relativ zum freien Meer, 0…2,3 (1 ≙ 7 m/s), unruhig, Lee schon drin
    gust: f32,          // momentane Böe 0…1, Lee und Regler `wind_gust` schon drin
    front: f32,         // so weit ist ihre Vorderkante schon vorbei (Einheiten, ≥ 0); 99 = keine Böe
    shelter: f32,       // Windschatten 0 frei … 1 windstill
}

// Drei Zufallszahlen 0…1 je Gitterpunkt (pcg3d, Jarzynski und Olano 2020).
fn wind_hash(c: vec3<i32>) -> vec3<f32> {
    var v = bitcast<vec3<u32>>(c) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777215.0;
}

// Drei unabhängige glatte Rauschen 0…1.
fn wind_noise(p: vec2<f32>, salt: i32) -> vec3<f32> {
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(wind_hash(vec3<i32>(i, salt)), wind_hash(vec3<i32>(i + vec2<i32>(1, 0), salt)), u.x),
        mix(wind_hash(vec3<i32>(i + vec2<i32>(0, 1), salt)), wind_hash(vec3<i32>(i + vec2<i32>(1, 1), salt)), u.x), u.y);
}

struct WindCell {
    gust: f32,
    front: f32,
    side: f32,          // Ablenkung ihrer Zugrichtung (rad)
}

// Die Böe an einem Punkt des Windsystems (längs, quer).
fn wind_cells(axes: vec2<f32>, t: f32) -> WindCell {
    let q = vec2<f32>(axes.x - WIND_FRONT_SPEED * t, axes.y);
    // Fest am Boden: beim Ziehen verformt sich die Zelle, und `front` bleibt gleichmäßig.
    let warp = wind_noise(axes / vec2<f32>(5.2, 3.6), 5).xy - 0.5;
    let p = q + warp * vec2<f32>(5.0, 4.0);
    let base = vec2<i32>(floor(p / WIND_CELL - 0.5));
    var best = WindCell(0.0, 99.0, 0.0);
    var second = 0.0;
    for (var k = 0; k < 4; k++) {
        let c = base + vec2<i32>(k & 1, k >> 1u);
        // Jede Kachel ist in einem anderen Alter, nach jedem Leben kommt eine neue Zelle.
        let clock = t / WIND_LIFE + fract(f32(c.x) * 0.754878 + f32(c.y) * 0.569840);
        let life = i32(floor(clock));
        let age = clock - floor(clock);
        let r = wind_hash(vec3<i32>(c, 2 * life));
        let s = wind_hash(vec3<i32>(c, 2 * life + 1));
        let fast = 0.5 * (s.x - 0.5);
        let side = 0.4 * (s.y - 0.5);
        let home = (vec2<f32>(c) + 0.5 + 0.34 * (r.xy - 0.5)) * WIND_CELL;
        let at = home + vec2<f32>(fast, side) * ((age - 0.5) * WIND_LIFE * WIND_FRONT_SPEED);
        let y = (p.y - at.y) / ((3.2 + 5.0 * s.z) * (0.85 + 0.3 * age));
        if (abs(y) >= 1.0) {
            continue;
        }
        // Sichel: die Flanken hängen zurück. Gemessen an der Heimat der Zelle, nicht an ihrer
        // Mitte: zöge die Form seitlich mit, liefe `front` nicht mehr gleichmäßig.
        let bow = (p.y - home.y) / (3.2 + 5.0 * s.z);
        let behind = at.x + 4.6 - p.x - 2.2 * min(bow * bow, 1.0);
        let flank = (1.0 - y * y) * (1.0 - y * y);
        let body = smoothstep(0.0, WIND_RISE, behind)
            * (1.0 - smoothstep(0.8 * WIND_RISE, WIND_RISE + 3.6 + 6.6 * r.y, behind)) * flank;
        let gust = body * smoothstep(0.0, 0.25, age) * (1.0 - smoothstep(0.55, 1.0, age))
            * (0.25 + 0.75 * pow(r.z, 1.6));
        if (gust > best.gust) {
            second = best.gust;
            best = WindCell(gust, behind / (1.0 + fast), side);
        } else {
            second = max(second, gust);
        }
    }
    // Wo zwei Zellen gleich stark sind, ist es still: dort wechselt `front`.
    let crowd = mix(0.12, 1.0, smoothstep(0.28, 0.55, wind_noise(q / vec2<f32>(21.0, 27.0), 7).x));
    let streaks = 0.5 + wind_noise(vec2<f32>(q.x / 3.2 + 0.46 * q.y, q.y / 1.3), 6).x;
    best.gust = clamp((best.gust - second) * crowd * streaks, 0.0, 1.0);
    return best;
}

// Längs- und Querlage im System des Winds; ein Vorsprung lässt die Front früher ankommen,
// als läge der Punkt weiter im Wind.
fn wind_axes(xz: vec2<f32>, lead: f32) -> vec2<f32> {
    return vec2<f32>(dot(xz, WIND_DIR) - lead, dot(xz, vec2<f32>(-WIND_DIR.y, WIND_DIR.x)));
}

fn wind_at(xz: vec2<f32>, height: f32, t: f32) -> Wind {
    let uv = sim_uv(xz);
    let flow = textureSampleLevel(wind_flow, samp_linear, uv, 0.0);
    let lee = textureSampleLevel(wind_shelter, samp_linear, uv, 0.0).rgb;
    let up = height / max(lee.b, 0.03);
    let shelter = mix(lee.r, lee.g, clamp(up, 0.0, 1.0)) * exp(-0.35 * max(up - 1.0, 0.0));
    var cell = WindCell(0.0, 99.0, 0.0);
    if (sw_on(SW_WIND_GUST)) {
        cell = wind_cells(wind_axes(xz, flow.g), t);
    }
    // Grundunruhe: kleinräumig, mal hierhin, mal dorthin, zieht langsamer als die Böen.
    let stir = 2.0 * wind_noise((xz - WIND_DIR * (0.8 * t)) / 2.1, 9).xy - 1.0;
    let turn = flow.b + 0.35 * stir.y * (1.0 - cell.gust) + cell.side * cell.gust;
    let c = cos(turn);
    let s = sin(turn);
    var w: Wind;
    w.dir = vec2<f32>(WIND_DIR.x * c - WIND_DIR.y * s, WIND_DIR.x * s + WIND_DIR.y * c);
    w.mean = flow.r * (1.0 - 0.8 * shelter) * (1.0 + 0.35 * stir.x);
    w.gust = clamp(cell.gust * sqrt(flow.r) * (1.0 - WIND_LEE * shelter) * sw(SW_WIND_GUST), 0.0, 1.0);
    w.front = cell.front;
    w.shelter = shelter;
    return w;
}

// Vordere Hälfte einer Böe, 0…1: was beim Durchgang kurz aufblitzt (Blattunterseiten, Gras,
// Kräuselung). DIE eine Definition für alle: steigt mit der Böe über WIND_RISE an und klingt
// danach über WIND_FLASH ab. `gust` steckt drin, also auch Stärke und Windschatten, und
// deshalb bleibt sie stetig, wenn `front` beim Wechsel der Zelle springt.
fn wind_edge(w: Wind) -> f32 {
    return w.gust * exp(-max(w.front - WIND_RISE, 0.0) / WIND_FLASH);
}

// Dieselbe Böe ohne Windschatten: was darüber weht und in eine Schlucht hineingreift.
fn wind_free_gust(w: Wind) -> f32 {
    return clamp(w.gust / (1.0 - WIND_LEE * w.shelter), 0.0, 1.0);
}

// Weg der Luft (Einheiten) bis t: ein ruhiger Zug, dazu im Mittel alle WIND_FRONT_GAP
// Einheiten ein Schub um `carry`. Läuft nur vorwärts; relativ zu einem beliebigen Nullpunkt.
fn wind_drift(xz: vec2<f32>, t: f32, carry: f32) -> vec2<f32> {
    let axes = wind_axes(xz, textureSampleLevel(wind_flow, samp_linear, sim_uv(xz), 0.0).g);
    let phase = (WIND_FRONT_SPEED * t - axes.x + 3.0 * sin(axes.y / 7.0)) / WIND_FRONT_GAP;
    let passed = phase + 0.13 * sin(6.2831853 * phase);
    return WIND_DIR * (0.05 * t + carry * passed * select(0.0, 1.0, sw_on(SW_WIND_GUST)));
}

// Falschfarben über dem fertigen Bild (`wind_debug`): Böe orange, ihre vordere Hälfte weiß,
// Windschatten blau, feine Linien entlang der Windrichtung.
fn wind_debug(color: vec3<f32>, xz: vec2<f32>, height: f32) -> vec3<f32> {
    let w = wind_at(xz, height, frame.time.x);
    var c = vec3<f32>(dot(color, vec3<f32>(0.2126, 0.7152, 0.0722))) * 0.55 + 0.05;
    c = mix(c, vec3<f32>(0.05, 0.22, 0.85), 0.65 * w.shelter);
    c = mix(c, vec3<f32>(1.0, 0.42, 0.04), 0.85 * w.gust);
    let line = abs(fract(dot(xz, vec2<f32>(-w.dir.y, w.dir.x)) * 0.7) - 0.5);
    c *= 1.0 - 0.35 * smoothstep(0.06, 0.02, line);
    return mix(c, vec3<f32>(1.0), 0.6 * wind_edge(w));
}
