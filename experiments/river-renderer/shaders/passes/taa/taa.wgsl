// TAAU: gejitterte Bilder interner Auflösung → Verlauf in Ausgabegröße.
// Bausteine: Varianz-Klemmung in YCoCg (Salvi 2016, Karis 2014), Verlauf mit
// Catmull-Rom (5 Abfragen, Jimenez 2016), Proben-Gewichte in Ausgabepixeln
// (Karis 2014 § Upsampling). Eigene Umsetzung.
//
// Je Ausgabepixel:
// 1. Proben im 3×3 der nächsten internen Pixel: schmaler Kern (Ausgabepixel)
//    fürs Sammeln, breiter Kern (interne Pixel) als Ersatz ohne Verlauf.
// 2. Bewegung des nächstgelegenen Nachbarn (Kanten wandern mit dem Vordergrund).
// 3. Verlauf holen; verwerfen nur, wenn der Punkt im Vorbild NACHWEISLICH
//    verdeckt war (Tiefe + Parallaxe), sonst auf die Farbstreuung klemmen.
// 4. Gewichtetes Mittel; A trägt das gesammelte Gewicht.
#import "passes/taa/motion.wgsl"

@group(3) @binding(0) var history: texture_2d<f32>;
@group(3) @binding(1) var prev_depth: texture_depth_2d;
@group(3) @binding(2) var opaque_depth: texture_depth_2d;   // vor `forward`
@group(3) @binding(3) var resolved: texture_storage_2d<rgba16float, write>;

// Weite der Klemmung in Standardabweichungen.
const CLIP_STATIC: f32 = 3.0;     // opake Fläche mit belegter Reprojektion
const CLIP_REACTIVE: f32 = 1.0;   // Wasser, Himmel, reaktive Pixel
// Forward-Flächen (Wasser) sind ohne eigene Angabe halb verlässlich.
const FORWARD_TRUST: f32 = 0.5;
// Gedächtnis reaktiver Pixel als Anteil von `taa_frames`.
const REACTIVE_MEMORY: f32 = 0.35;
// Verdeckung zählt erst ab dieser Parallaxe (interne Pixel): darunter ist es
// nur der Jitter auf dünner Geometrie.
const PARALLAX_MIN: f32 = 0.75;
const SQUASH: f32 = 0.25;

fn view_distance(depth: f32) -> f32 {
    let n = frame.camera_pos.w;
    let f = frame.camera.x;
    return n * f / (depth * (f - n) + n);
}

// Umkehrbare Stauchung: Glanzlichter bekommen im Mittel nicht mehr Gewicht als
// nach dem Tonemapping (Karis 2014).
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

fn is_forward(pix: vec2<i32>) -> bool {
    return depth_at(pix) > textureLoad(opaque_depth, pix, 0);
}

// War `world` im Vorbild hinter etwas anderem? Alle vier Tiefen um die alte
// Stelle müssen deutlich näher liegen, und der Verdecker muss sich gegen den
// Punkt wirklich verschoben haben.
fn was_hidden(world: vec3<f32>, prev_uv: vec2<f32>, motion: vec2<f32>) -> bool {
    let expected = (frame.prev_view_proj * vec4<f32>(world, 1.0)).w;
    let d = textureGather(prev_depth, samp_nearest, prev_uv);
    let farthest = view_distance(min(min(d.x, d.y), min(d.z, d.w)));
    if (farthest > expected * 0.98 - 0.02) {
        return false;
    }
    let eye = frame.camera_pos.xyz;
    let occluder = eye + (world - eye) * (farthest / expected);
    let parallax = (motion_between(occluder, occluder) - motion) * frame.viewport.xy;
    return length(parallax) > PARALLAX_MIN;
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
            let c = to_ycocg(squash(max(raw.rgb, vec3<f32>(0.0))));
            let d = vec2<f32>(base + vec2<i32>(x, y)) + 0.5 - pos;
            let r2 = dot(d, d);
            narrow += vec4<f32>(c, 1.0) * exp(-2.29 * r2 * ratio * ratio);
            wide += vec4<f32>(c, 1.0) * exp(-2.29 * r2);
            m1 += c;
            m2 += c * c;
            trust = min(trust, raw.a);
            let z = depth_at(q);
            if (z > near_depth) {
                near_depth = z;
                near_pix = q;
            }
        }
    }
    let mean = m1 / 9.0;
    let sigma = sqrt(max(m2 / 9.0 - mean * mean, vec3<f32>(0.0)));
    let fallback = wide.rgb / wide.a;
    let fresh = min(narrow.a, 1.0);

    let world = world_from_depth(pixel_uv(near_pix), max(near_depth, 1e-7));
    let forward = is_forward(near_pix);
    let motion = visible_motion(near_pix, forward);
    if (forward) {
        trust *= FORWARD_TRUST;
    }
    let prev_uv = uv - motion;
    let inside = all(prev_uv > vec2<f32>(0.0)) && all(prev_uv < vec2<f32>(1.0));
    if (frame.jitter.w == 0.0 || !inside || was_hidden(world, prev_uv, motion)) {
        textureStore(resolved, id.xy, vec4<f32>(unsquash(max(from_ycocg(fallback), vec3<f32>(0.0))), max(fresh, 0.25)));
        return;
    }

    let old = history_at(prev_uv);
    var h = to_ycocg(squash(old.rgb));
    if (sw(SW_TAA_CLIP) > 0.0) {
        let extent = sigma * mix(CLIP_REACTIVE, CLIP_STATIC, trust) * sw(SW_TAA_CLIP) + 1e-4;
        let off = h - mean;
        let over = abs(off) / extent;
        h = mean + off / max(max(over.x, max(over.y, over.z)), 1.0);
    }
    // Ohne nahe Probe trägt der breite Kern, solange der Verlauf kurz ist.
    let memory = sw(SW_TAA_FRAMES) * mix(REACTIVE_MEMORY, 1.0, trust) / (ratio * ratio);
    let kept = min(old.a, memory);
    let young = 1.0 - smoothstep(0.5, 3.0, kept);
    let current = mix(narrow.rgb / max(narrow.a, 1e-5), fallback, young);
    let alpha = fresh / (kept + fresh);
    let c = max(from_ycocg(mix(h, current, alpha)), vec3<f32>(0.0));
    textureStore(resolved, id.xy, vec4<f32>(unsquash(c), kept + fresh));
}
