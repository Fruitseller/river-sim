// TAAU: gejitterte Bilder interner Auflösung → Verlauf in Ausgabegröße.
// Bausteine: Varianz-Klemmung in YCoCg (Salvi 2016, Karis 2014), Verlauf mit
// Catmull-Rom (5 Abfragen, Jimenez 2016), Proben-Gewichte in Ausgabepixeln
// (Karis 2014 § Upsampling). Eigene Umsetzung.
//
// Je Ausgabepixel:
// 1. Proben im 3×3 der nächsten internen Pixel: schmaler Kern (Ausgabepixel)
//    fürs Sammeln, breiter Kern (interne Pixel) als Ersatz ohne Verlauf.
// 2. Bewegung des vordersten unter den nahen Nachbarn (Kanten wandern mit dem Vordergrund).
// 3. Verlauf holen; verwerfen nur, wenn der Punkt im Vorbild NACHWEISLICH
//    verdeckt war (Tiefe + Parallaxe), sonst auf die Farbstreuung klemmen.
// 4. Gewichtetes Mittel; A trägt das gesammelte Gewicht.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var history: texture_2d<f32>;
@group(3) @binding(1) var prev_depth: texture_depth_2d;
@group(3) @binding(2) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(3) var resolved: texture_storage_2d<rgba16float, write>;
@group(3) @binding(4) var water_surface: texture_2d<f32>;

// Weite der Klemmung in Standardabweichungen.
const CLIP_LOOSE: f32 = 8.0;   // opake Fläche mit belegter Reprojektion
// Was sich selbst bewegt (Halme, Laub im Wind), gibt ständig frei, was dahinter liegt, und die
// Tiefen liegen zu dicht beieinander, um das zu merken: Weit geklemmt zöge jede Ähre eine Spur.
const CLIP_MOVING: f32 = 1.2;
const OWN_MEMORY: f32 = 8.0;       // dort Gedächtnis in Bildern
const CLIP_TIGHT: f32 = 1.0;   // Zweifel am Verlauf, Wasser, reaktive Pixel
// Schon die Hälfte fremder Tiefen am alten Ort genügt für die enge Klemmung.
const DOUBT: f32 = 2.0;
// Gedächtnis reaktiver Pixel als Anteil von `taa_frames`.
const REACTIVE_MEMORY: f32 = 0.1;
// Mittleres Gewicht des schmalen Kerns bei nativer Auflösung (π / KERNEL).
const EVEN: f32 = 1.05;
// Gedächtnis in Bildern bei schneller Bewegung (ab 8 Ausgabepixeln je Bild).
const MOVING_MEMORY: f32 = 10.0;
// Verdeckung zählt erst ab dieser Parallaxe (interne Pixel): darunter ist es
// nur der Jitter auf dünner Geometrie.
const PARALLAX_MIN: f32 = 0.75;
// Das Gedächtnis zählt Bilder. Dauert eines länger als so viele Sekunden, ist der
// Verlauf veraltet (Licht, Wolken, Welt sind weiter) und verfällt mit dem Quadrat:
// nach 0,2 s zählt noch ein Viertel, nach 1 s nichts mehr.
const LONG_FRAME: f32 = 0.1;
// Umkreis (Radius² in internen Pixeln), aus dem der vorderste Nachbar die Bewegung
// vorgibt. Das ganze 3×3 zog in dichtem Laub zu viel Hintergrund mit; so flimmert die
// Vegetation gegen die Referenz 21–23 % weniger (`fluss` bei 2, 6 und 12 s).
const DILATE: f32 = 1.0;
// Schärfe des Proben-Kerns in Ausgabepixeln: exp(−KERNEL·r²).
const KERNEL: f32 = 3.0;
// Dasselbe für den Ersatz ohne Verlauf, in INTERNEN Pixeln.
const WIDE: f32 = 3.5;
// Stauchung der Glanzlichter, 0 = linear mitteln. 1 (Karis) macht helle dünne
// Kanten gegen die Referenz sichtbar zu dunkel.
const SQUASH: f32 = 0.25;
// Ein einziges Inf im HDR bliebe sonst für immer im Verlauf.
const LIMIT: f32 = 2000.0;

fn view_distance(depth: f32) -> f32 {
    let n = frame.camera_pos.w;
    let f = frame.camera.x;
    return n * f / (depth * (f - n) + n);
}

// Umkehrbare Stauchung: Glanzlichter bekommen im Mittel weniger Gewicht, wie
// später im Tonemapping (Karis 2014).
fn squash(c: vec3<f32>) -> vec3<f32> {
    return c / (1.0 + SQUASH * max(c.r, max(c.g, c.b)));
}

fn unsquash(c: vec3<f32>) -> vec3<f32> {
    return c / max(1.0 - SQUASH * max(c.r, max(c.g, c.b)), 1.0 / 1024.0);
}

fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(c, vec3<f32>(0.25, 0.5, 0.25)), 0.5 * (c.r - c.b), dot(c, vec3<f32>(-0.25, 0.5, -0.25)));
}

fn from_ycocg(c: vec3<f32>) -> vec3<f32> {
    let t = c.x - c.z;
    return vec3<f32>(t + c.y, c.x + c.z, t - c.y);
}

// Catmull-Rom über 5 bilineare Abfragen (Ecken weggelassen).
fn history_at(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(history));
    let p = uv * size;
    let c = floor(p - 0.5) + 0.5;
    let f = p - c;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = (c - 1.0) / size;
    let t12 = (c + w2 / w12) / size;
    let t3 = (c + 2.0) / size;
    let a = textureSampleLevel(history, samp_linear, vec2<f32>(t12.x, t0.y), 0.0) * w12.x * w0.y;
    let b = textureSampleLevel(history, samp_linear, vec2<f32>(t0.x, t12.y), 0.0) * w0.x * w12.y;
    let m = textureSampleLevel(history, samp_linear, t12, 0.0);
    let d = textureSampleLevel(history, samp_linear, vec2<f32>(t3.x, t12.y), 0.0) * w3.x * w12.y;
    let e = textureSampleLevel(history, samp_linear, vec2<f32>(t12.x, t3.y), 0.0) * w12.x * w3.y;
    let w = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    // Gewicht A bilinear: Überschwinger dort wären sinnlos.
    return vec4<f32>(max((a + b + m * w12.x * w12.y + d + e).rgb / w, vec3<f32>(0.0)), m.a);
}

// Hat sich die Welt an dieser Stelle geändert? Nur im ersten Bild eines neuen Weltstands
// gefragt: Tiefe und Bewegung verraten eine Wiese, die zu Kies wird, nicht. Verglichen wird das
// Mittel der 3×3 rohen Proben mit dem des Verlaufs auf derselben Fläche; bei gleicher Welt
// weicht es nur um das Rauschen eines Mittels ab (Streuung / 3).
fn world_changed(mean: vec3<f32>, sigma: vec3<f32>, prev_uv: vec2<f32>) -> f32 {
    let e = frame.viewport.zw;
    var before = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = prev_uv + vec2<f32>(f32(x), f32(y)) * e;
            before += to_ycocg(squash(textureSampleLevel(history, samp_linear, at, 0.0).rgb)) / 9.0;
        }
    }
    let off = abs(before - mean) / (sigma + 0.02 + 0.05 * mean.x);
    return smoothstep(0.9, 1.6, max(off.x, max(off.y, off.z)));
}

struct Past {
    hidden: bool,   // im Vorbild sicher verdeckt: Verlauf verwerfen
    doubt: f32,     // Anteil der alten Tiefen, die zu etwas anderem gehören
}

// Vergleicht die vier alten Tiefen um die frühere Stelle mit dem Abstand, den
// `world` dort hatte. Eine andere Tiefe zählt nur, wenn sich die beiden Flächen
// gegeneinander verschoben haben (Parallaxe); sonst ist es der Jitter auf
// dünner Geometrie, und deren Mittel ist ja gerade gesucht.
fn look_back(world: vec3<f32>, prev_uv: vec2<f32>, motion: vec2<f32>) -> Past {
    let expected = (frame.prev_view_proj * vec4<f32>(world, 1.0)).w;
    let d = textureGather(prev_depth, samp_nearest, prev_uv);
    let eye = frame.camera_pos.xyz;
    var nearer = 0.0;
    var doubt = 0.0;
    for (var k = 0; k < 4; k++) {
        let z = view_distance(d[k]);
        if (abs(z - expected) < 0.02 * expected + 0.02) {
            continue;
        }
        let other = eye + (world - eye) * (min(z, frame.camera.x) / expected);
        let shift = length((motion_between(other, other) - motion) * frame.viewport.xy);
        let w = smoothstep(PARALLAX_MIN, 2.0 * PARALLAX_MIN, shift);
        doubt += 0.25 * w;
        nearer += select(0.0, w, z < expected);
    }
    return Past(nearer > 3.9, doubt);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let out_size = vec2<f32>(textureDimensions(resolved));
    if (any(vec2<f32>(id.xy) >= out_size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / out_size;
    let pos = uv * frame.viewport.xy + frame.jitter.xy;   // Stelle im gerasterten Bild
    let ratio = out_size.x * frame.viewport.z;
    let last = vec2<i32>(frame.viewport.xy) - 1;
    let base = vec2<i32>(floor(pos));

    var narrow = vec4<f32>(0.0);
    var wide = vec4<f32>(0.0);
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var trust = 1.0;
    var near_pix = clamp(base, vec2<i32>(0), last);
    var near_depth = -1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(base + vec2<i32>(x, y), vec2<i32>(0), last);
            let raw = textureLoad(image_color, q, 0);
            let c = to_ycocg(squash(clamp(raw.rgb, vec3<f32>(0.0), vec3<f32>(LIMIT))));
            let d = vec2<f32>(base + vec2<i32>(x, y)) + 0.5 - pos;
            let r2 = dot(d, d);
            narrow += vec4<f32>(c, 1.0) * exp(-KERNEL * r2 * ratio * ratio);
            wide += vec4<f32>(c, 1.0) * exp(-WIDE * r2);
            m1 += c;
            m2 += c * c;
            trust = min(trust, raw.a);
            let z = depth_at(q);
            if (z > near_depth && r2 < DILATE) {
                near_depth = z;
                near_pix = q;
            }
        }
    }
    let mean = m1 / 9.0;
    let sigma = sqrt(max(m2 / 9.0 - mean * mean, vec3<f32>(0.0)));
    let fallback = wide.rgb / wide.a;
    var fresh = min(narrow.a, 1.0);

    let world = world_from_depth(pixel_uv(near_pix), max(near_depth, 1e-7));
    let moving = visible_motion(near_pix, textureLoad(opaque_depth, near_pix, 0), textureLoad(water_surface, near_pix, 0));
    let motion = moving.motion;
    if (trust < 1.0) {
        // Durchscheinende Luft vor dem Grund (nur Wolken senken HDR.a): zieht sie in
        // der Kamerafahrt anders als er, passt kein Verlauf zu beiden. Ihr Weg ist
        // unbekannt, auf halber Strecke geschätzt.
        let eye = frame.camera_pos.xyz;
        let air = mix(eye, world, 0.5);
        let slip = length((motion_between(air, air) - motion_between(world, world)) * frame.viewport.xy);
        trust *= 1.0 - min(16.0 * (1.0 - trust), 1.0) * smoothstep(0.5, 2.0, slip);
    }
    trust *= 1.0 - moving.reactive;
    let prev_uv = uv - motion;
    let inside = all(prev_uv > vec2<f32>(0.0)) && all(prev_uv < vec2<f32>(1.0));
    // Eine Wolke hat keine Tiefe im Puffer: gegen die des Grunds geprüft, flöge ihr
    // Verlauf bei jeder Kamerafahrt weg, und ihr Rand zeigte das halbe Raster.
    var past = Past(false, 0.0);
    if (moving.solid) {
        past = look_back(world, prev_uv, motion);
    }
    if (frame.jitter.w == 0.0 || !inside || past.hidden) {
        textureStore(resolved, id.xy, vec4<f32>(unsquash(max(from_ycocg(fallback), vec3<f32>(0.0))), max(fresh, 0.25)));
        return;
    }

    // Wo am alten Ort fremde Flächen lagen (nahes Laub mit viel Parallaxe),
    // zählt der Verlauf so wenig wie bei reaktiven Pixeln.
    trust *= 1.0 - min(DOUBT * past.doubt, 1.0);
    var changed = 0.0;
    if (frame.jitter.w > 1.0) {
        changed = world_changed(mean, sigma, prev_uv);
        trust *= 1.0 - changed;
    }
    let old = history_at(prev_uv);
    var h = to_ycocg(squash(old.rgb));
    let own = smoothstep(0.3, 1.4, length((motion - motion_between(world, world)) * out_size));
    if (sw(SW_TAA_CLIP) > 0.0) {
        let loose = mix(CLIP_LOOSE, CLIP_MOVING, own);
        let extent = sigma * mix(CLIP_TIGHT, loose, trust) * sw(SW_TAA_CLIP) + 1e-4;
        let off = h - mean;
        let over = abs(off) / extent;
        h = mean + off / max(max(over.x, max(over.y, over.z)), 1.0);
    }
    // Ohne nahe Probe trägt der breite Kern, solange der Verlauf kurz ist.
    // In Bewegung kostet jedes Umtasten des Verlaufs Schärfe: kürzeres Gedächtnis.
    let speed = length(motion * out_size);
    let frames = min(sw(SW_TAA_FRAMES), mix(sw(SW_TAA_FRAMES), MOVING_MEMORY, smoothstep(0.0, 8.0, speed)));
    let memory = mix(frames, min(frames, OWN_MEMORY), own) * mix(REACTIVE_MEMORY, 1.0, trust * trust) / (ratio * ratio);
    let recent = min(LONG_FRAME / max(frame.time.y, 1e-4), 1.0);
    let kept = min(old.a, memory) * recent * recent * (1.0 - changed);
    let young = 1.0 - smoothstep(0.5, 3.0, kept);
    // Reaktive Pixel vergessen schnell: mit ortsabhängigem Gewicht bliebe das
    // Raster der Proben stehen. Dort zählt der breite Kern, überall gleich viel.
    let steady = smoothstep(0.4, 0.95, trust);
    let current = mix(narrow.rgb / max(narrow.a, 1e-5), fallback, max(young, 1.0 - steady));
    fresh = mix(EVEN / (ratio * ratio), fresh, steady);
    let alpha = fresh / (kept + fresh);
    let c = max(from_ycocg(mix(h, current, alpha)), vec3<f32>(0.0));
    textureStore(resolved, id.xy, vec4<f32>(unsquash(c), kept + fresh));
}
