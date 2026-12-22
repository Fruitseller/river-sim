// DAS Windfeld: eine Richtung und eine Folge von Böen für Bewuchs, Wasser, Nebel,
// Wolken und Schauer. Gruppe 1 (Bindungen 8, 9), also in jeder Stufe lesbar, auch im
// Vertex-Shader. Erzeuger: renderer/src/fields/wind.rs, dort stehen auch die Zahlen.
//
//   wind_at(xz, höhe, t) -> Wind    Wind an einem Punkt, `höhe` über Boden bzw. Wasser
//   wind_edge(wind) -> f32          Vorderkante der Böe 0…1, für alles, was kurz aufblitzt
//   wind_drift(xz, t, carry)        Weg der Luft bis t: verschiebt Nebel- und Dampfrauschen
//
// Zustandslos: dasselbe t gibt dasselbe Bild, das Vorbild ist `t − frame.time.y`.
// Kosten je Aufruf: zwei Texturzugriffe und rund 150 Rechenschritte. Bewuchs ruft ihn
// deshalb je PFLANZE auf (cull), nicht je Vertex.
//
// Böen sind FRONTEN, kein Rauschen: gekrümmte Bänder quer zum Wind. Vorn eine unruhige,
// scharfe Kante, dahinter ein Feld von 2 bis 5 Einheiten Tiefe, das nach hinten in
// längliche Flecken zerfasert (Katzenpfoten) und seitlich Lücken hat. Sie ziehen mit
// WIND_FRONT_SPEED (Einheiten/s) in Richtung WIND_DIR, im Mittel eine alle
// WIND_FRONT_GAP Einheiten, unregelmäßig in Abstand und Stärke. Das Gelände lenkt sie
// (`wind_flow`): im Tal und über Kuppen eilen sie voraus, hinter Engen fächern sie auf,
// vor Wänden bleiben sie zurück.
#import "common/surface_coords.wgsl"
#import "generated/weather.wgsl"

@group(1) @binding(8) var wind_flow: texture_2d<f32>;      // r Tempo, g Vorsprung (Einheiten), b Ablenkung (rad)
@group(1) @binding(9) var wind_shelter: texture_2d<f32>;   // Windschatten 0…1: r am Boden, g am Kronendach

// Höhe über Grund, ab der wind_shelter.g gilt (im Bestand das Dach selbst).
const WIND_CROWN: f32 = 0.25;
const WIND_RISE: f32 = 0.8;      // Breite der Vorderkante (Einheiten)
const WIND_TAIL: f32 = 4.0;      // Auslauf der Böe dahinter: nach 2 Einheiten 0,61, nach 5 noch 0,29
const WIND_END: f32 = 12.0;      // dahinter weht nur noch der Grundwind
const WIND_FLASH: f32 = 1.6;     // Auslauf der Vorderkante (`wind_edge`)

struct Wind {
    dir: vec2<f32>,     // Richtung, in die er weht (xz, Länge 1), vom Gelände abgelenkt
    mean: f32,          // Grundwind relativ zum freien Meer, 0…1,7 (1 ≙ 7 m/s), Lee schon drin
    gust: f32,          // momentane Böe 0…1, Lee schon drin; Spitze an der Vorderkante
    front: f32,         // Abstand zur nächsten Front (Einheiten): < 0 sie kommt noch, > 0 sie ist durch
    shelter: f32,       // Windschatten 0 frei … 1 windstill
}

fn wind_hash(cell: i32, salt: i32) -> f32 {
    var v = u32(cell + 65536) * 1664525u + u32(salt) * 2654435761u + 1013904223u;
    v = (v ^ (v >> 15u)) * 2246822519u;
    v = (v ^ (v >> 13u)) * 3266489917u;
    return f32(v >> 8u) / 16777215.0;
}

// Glattes Rauschen −1…1 entlang einer Achse, je Front ein anderes.
fn wind_wobble(x: f32, front: i32, salt: i32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let a = wind_hash(i32(i), front * 7 + salt);
    let b = wind_hash(i32(i) + 1, front * 7 + salt);
    return mix(a, b, f * f * (3.0 - 2.0 * f)) * 2.0 - 1.0;
}

struct WindFront {
    at: f32,            // Lage im mitziehenden System
    strength: f32,
}

// Front `k` an der Querlage `across`: gekrümmt, und quer in Finger und Lücken zerfallen.
fn wind_front(k: i32, across: f32) -> WindFront {
    let jitter = 0.55 * (wind_hash(k, 1) - 0.5);
    let bend = 3.2 * wind_wobble(across / 17.0, k, 2) + 1.0 * wind_wobble(across / 5.3, k, 3)
        + 0.35 * wind_wobble(across / 1.9, k, 6);
    let patch_ = smoothstep(-0.65, 0.25, wind_wobble(across / 12.0, k, 4));
    return WindFront((f32(k) + 0.5 + jitter) * WIND_FRONT_GAP + bend, mix(0.7, 1.0, wind_hash(k, 5)) * mix(0.3, 1.0, patch_));
}

// Flecken im Feld hinter der Front, 0…1: längs zum Wind doppelt so lang wie breit, fest im
// mitziehenden System. An der Vorderkante geschlossen, nach hinten immer lückiger.
fn wind_paws(behind: f32, across: f32, front: i32) -> f32 {
    let p = vec2<f32>(behind / 1.7, across / 0.85);
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let salt = front * 131 + i32(i.x) * 17;
    let a = mix(wind_hash(i32(i.y), salt), wind_hash(i32(i.y) + 1, salt), u.y);
    let b = mix(wind_hash(i32(i.y), salt + 17), wind_hash(i32(i.y) + 1, salt + 17), u.y);
    return mix(1.0, smoothstep(0.35, 0.65, mix(a, b, u.x)), smoothstep(0.3, 2.5, behind));
}

// Längs- und Querlage im System des Winds; ein Vorsprung lässt die Front früher ankommen,
// als läge der Punkt weiter im Wind.
fn wind_axes(xz: vec2<f32>, lead: f32) -> vec2<f32> {
    return vec2<f32>(dot(xz, WIND_DIR) - lead, dot(xz, vec2<f32>(-WIND_DIR.y, WIND_DIR.x)));
}

fn wind_at(xz: vec2<f32>, height: f32, t: f32) -> Wind {
    let uv = sim_uv(xz);
    let flow = textureSampleLevel(wind_flow, samp_linear, uv, 0.0);
    let lee = textureSampleLevel(wind_shelter, samp_linear, uv, 0.0).rg;
    let up = height / WIND_CROWN;
    let shelter = mix(lee.r, lee.g, clamp(up, 0.0, 1.0)) * exp(-0.35 * max(up - 1.0, 0.0));
    let axes = wind_axes(xz, flow.g);
    let q = axes.x - WIND_FRONT_SPEED * t;
    let cell = i32(floor(q / WIND_FRONT_GAP));
    var gust = 0.0;
    var front = 1e3;
    for (var k = cell - 1; k <= cell + 2; k++) {
        let f = wind_front(k, axes.y);
        let behind = f.at - q;
        if (behind > -WIND_RISE && behind < WIND_END) {
            // Jede Front bringt ihre eigenen Flecken mit: gemeinsam gemalt stünde auf halbem
            // Weg zwischen zweien eine gerade Naht.
            let body = smoothstep(-WIND_RISE, 0.0, behind) * exp(-max(behind, 0.0) / WIND_TAIL)
                * smoothstep(WIND_END, 0.6 * WIND_END, behind);
            gust = max(gust, f.strength * body * wind_paws(behind, axes.y, k));
        }
        front = select(front, behind, abs(behind) < abs(front));
    }
    let turn = vec2<f32>(cos(flow.b), sin(flow.b));
    var w: Wind;
    w.dir = vec2<f32>(WIND_DIR.x * turn.x - WIND_DIR.y * turn.y, WIND_DIR.x * turn.y + WIND_DIR.y * turn.x);
    w.mean = flow.r * (1.0 - 0.8 * shelter);
    w.gust = clamp(gust * sqrt(flow.r) * (1.0 - 0.85 * shelter), 0.0, 1.0) * sw(SW_WIND_GUST);
    w.front = front;
    w.shelter = shelter;
    return w;
}

// Vorderkante einer Böe, 0…1: was beim Durchgang kurz aufblitzt (Blattunterseiten, Gras,
// Kräuselung). DIE eine Definition für alle: vor der Front 0, Anstieg über WIND_RISE bis
// zu ihr, dahinter klingt sie über WIND_FLASH ab. `gust` steckt drin, also auch Stärke,
// Lücken und Windschatten.
fn wind_edge(w: Wind) -> f32 {
    return w.gust * smoothstep(-WIND_RISE, 0.0, w.front) * exp(-max(w.front, 0.0) / WIND_FLASH);
}

// Weg der Luft (Einheiten) bis t: ein ruhiger Zug, dazu trägt jede Böe sie beim
// Durchgang um `carry` weiter. Läuft nur vorwärts; relativ zu einem beliebigen Nullpunkt.
fn wind_drift(xz: vec2<f32>, t: f32, carry: f32) -> vec2<f32> {
    let axes = wind_axes(xz, textureSampleLevel(wind_flow, samp_linear, sim_uv(xz), 0.0).g);
    let q = axes.x - WIND_FRONT_SPEED * t;
    let cell = i32(floor(q / WIND_FRONT_GAP));
    // Fronten jenseits von cell + 2 sind ganz durch und zählen voll.
    var passed = -f32(cell);
    for (var k = cell; k <= cell + 2; k++) {
        passed += 1.0 - exp(-max(wind_front(k, axes.y).at - q, 0.0) / WIND_TAIL);
    }
    return WIND_DIR * (0.05 * t + carry * passed * sw(SW_WIND_GUST));
}

// Falschfarben über dem fertigen Bild (`wind_debug`): Böe orange, Vorderkante weiß,
// Windschatten blau, feine Linien entlang der Windrichtung.
fn wind_debug(color: vec3<f32>, xz: vec2<f32>, height: f32) -> vec3<f32> {
    let w = wind_at(xz, height, frame.time.x);
    var c = vec3<f32>(dot(color, vec3<f32>(0.2126, 0.7152, 0.0722))) * 0.55 + 0.05;
    c = mix(c, vec3<f32>(0.05, 0.22, 0.85), 0.65 * w.shelter);
    c = mix(c, vec3<f32>(1.0, 0.42, 0.04), 0.85 * w.gust);
    let line = abs(fract(dot(xz, vec2<f32>(-w.dir.y, w.dir.x)) * 0.7) - 0.5);
    c *= 1.0 - 0.35 * smoothstep(0.06, 0.02, line);
    return mix(c, vec3<f32>(1.0), 0.9 * smoothstep(0.35, 0.12, abs(w.front)));
}
