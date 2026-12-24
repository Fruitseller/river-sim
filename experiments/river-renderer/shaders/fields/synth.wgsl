// Höhen-Synthese: aus der groben Sim-Fläche eine Meso-Fläche mit Rinnen,
// Graten und Schuttkegeln (Rust-Seite: renderer/src/fields/synth.rs).
//
// Kern ist eine Nach-Erosion über mehrere Auflösungen (1024² → 4096²):
// Abfluss sammeln, Stream-Power-Abtrag, Hangrutschen über dem Grenzgefälle.
// Vorbild: Schott, Paris, Fournier, Guérin, Galin, „Terrain Amplification
// using Multi-scale Erosion" (2024, MIT, s. NOTICE). Der Abfluss verteilt sich nach den
// Höhen einen Schritt davor, deren Norm jedes Texel mitführt: Mit den neuen Höhen summierten
// die Anteile nicht zu eins, und er wüchse auf Flächen unbegrenzt (gemessen). Eigen daran:
//  - Der Abfluss beginnt mit dem Einzugsgebiet der SIM (`sim_area`), nicht bei
//    null: Rinnen setzen dort an, wo die Sim Wasser führt.
//  - Alle paar Schritte wird das geglättete Mittel wieder auf die Sim gesetzt
//    (entspricht einer Hebung, die dem mittleren Abtrag die Waage hält). Die
//    Großform bleibt, Grate und Rinnen dürfen sich voll ausbilden.
//  - Die Erodierbarkeit folgt der SCHICHT, die auf dieser Höhe ansteht (dieselbe
//    Formel wie Terrain.updateLithology): harte Bänke bleiben als Stufen stehen.
//
// Höhe (RG32F): r Welt-Y, g Höhe einen Schritt davor.
// Fluss (RGBA16F): r Abfluss durch das Texel (Welteinheit², gedeckelt),
//   g Kehrwert der Verteil-Norm zu den Höhen in g, b Sediment, a Leitpotenzial (`route`).
// Fest je Stufe (RGBA16F): r Abtrag erlaubt 0…1, g Gefälle der Sim-Fläche,
//   b Rauschen der Erodierbarkeit, a Bodenkriechen 0…1. Dazu `base`: Sim-Fläche (R32F).
#import "common/surface_coords.wgsl"
#import "common/geology.wgsl"
#import "common/channel.wgsl"

struct Params {
    a: vec4<f32>,
    b: vec4<f32>,
}

@group(3) @binding(0) var t0: texture_2d<f32>;
@group(3) @binding(1) var t1: texture_2d<f32>;
@group(3) @binding(2) var t2: texture_2d<f32>;
@group(3) @binding(3) var t3: texture_2d<f32>;
@group(3) @binding(4) var t4: texture_2d<f32>;
@group(3) @binding(5) var t5: texture_2d<f32>;
@group(3) @binding(6) var t6: texture_2d<f32>;
@group(3) @binding(8) var o_r32: texture_storage_2d<r32float, write>;
@group(3) @binding(9) var o_rg32: texture_storage_2d<rg32float, write>;
@group(3) @binding(10) var o_rgba16: texture_storage_2d<rgba16float, write>;
@group(3) @binding(12) var o_rgba32: texture_storage_2d<rgba32float, write>;
@group(3) @binding(13) var o_rgba8: texture_storage_2d<rgba8unorm, write>;
@group(3) @binding(14) var<uniform> par: Params;
// Blöcke zu 8×8 Texeln, in denen eine Stufe rechnet (`…_some`, synth.rs `Blocks`): x | y << 16.
@group(3) @binding(15) var<storage, read> blocks: array<u32>;

const BLOCK_TEXELS: u32 = 8u;
const BLOCKS_WIDE: u32 = 256u;

// Texel dieses Aufrufs, x < 0: Der Block liegt hinter dem Ende der Liste.
fn listed(group: vec3<u32>, local: vec3<u32>) -> vec2<i32> {
    let k = group.y * BLOCKS_WIDE + group.x;
    if (k >= arrayLength(&blocks)) {
        return vec2<i32>(-1);
    }
    return vec2<i32>(vec2<u32>(blocks[k] & 0xffffu, blocks[k] >> 16u) * BLOCK_TEXELS + local.xy);
}

// Große Durchgänge laufen in Streifen, damit keiner allein eine Scheibe füllt (synth.rs `BANDED`): par.b.w = erste Zeile.
fn banded(id: vec3<u32>) -> vec3<u32> {
    return id + vec3<u32>(0u, u32(par.b.w), 0u);
}

const NB: array<vec2<i32>, 8> = array<vec2<i32>, 8>(
    vec2<i32>(0, 1), vec2<i32>(1, 1), vec2<i32>(1, 0), vec2<i32>(1, -1),
    vec2<i32>(0, -1), vec2<i32>(-1, -1), vec2<i32>(-1, 0), vec2<i32>(-1, 1));

fn bspline(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3) / 6.0;
}

fn catmull(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * vec4<f32>(-t3 + 2.0 * t2 - t, 3.0 * t3 - 5.0 * t2 + 2.0, -3.0 * t3 + 4.0 * t2 + t, t3 - t2);
}

// Sim-Fläche auf die Zielstufe. t0 = vorgefiltert (Welt-Y), t1 = `heights`
// (Sim-Höhe), t2 = Masken (G: der Sim exakt folgen).
// B-Spline: C2-glatt und überschwingfrei (alle Gewichte ≥ 0), die Zellstruktur
// verschwindet, statt als Welle in der Normalen zu stehen. Um Küste und
// Seeufer dagegen Catmull-Rom auf den Rohwerten, begrenzt auf die vier
// umgebenden Zellen: läuft durch jeden Sim-Wert und schwingt an Stufen nicht über.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_base(@builtin(global_invocation_id) in_band: vec3<u32>) {
    let id = banded(in_band);
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(o_r32));
    let size = vec2<i32>(textureDimensions(t0));
    let p = uv * vec2<f32>(size) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let bx = bspline(f.x);
    let by = bspline(f.y);
    let cx = catmull(f.x);
    let cy = catmull(f.y);
    var smooth_ = 0.0;
    var exact = 0.0;
    var lo = 1e9;
    var hi = -1e9;
    for (var b = 0; b < 4; b++) {
        for (var a = 0; a < 4; a++) {
            let c = clamp(i + vec2<i32>(a - 1, b - 1), vec2<i32>(0), size - 1);
            smooth_ += bx[a] * by[b] * textureLoad(t0, c, 0).r;
            let v = textureLoad(t1, c, 0).r * frame.world.x;
            exact += cx[a] * cy[b] * v;
            if (a == 1 || a == 2) && (b == 1 || b == 2) {
                lo = min(lo, v);
                hi = max(hi, v);
            }
        }
    }
    let keep = textureSampleLevel(t2, samp_linear, uv, 0.0).g;
    textureStore(o_r32, id.xy, vec4<f32>(mix(smooth_, clamp(exact, lo, hi), keep), 0.0, 0.0, 0.0));
}

// Feste Größen der Stufe. t0 = base, t1 = Maske (R: Abtrag erlaubt), t2 = `surface`.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_static(@builtin(global_invocation_id) in_band: vec3<u32>) {
    let id = banded(in_band);
    let size = vec2<i32>(textureDimensions(t0));
    let c = vec2<i32>(id.xy);
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let texel = frame.field_rect.w / f32(size.x);
    let e = max(i32(0.08 / texel), 1);
    let hx = textureLoad(t0, clamp(c + vec2<i32>(e, 0), vec2<i32>(0), size - 1), 0).r - textureLoad(t0, clamp(c - vec2<i32>(e, 0), vec2<i32>(0), size - 1), 0).r;
    let hy = textureLoad(t0, clamp(c + vec2<i32>(0, e), vec2<i32>(0), size - 1), 0).r - textureLoad(t0, clamp(c - vec2<i32>(0, e), vec2<i32>(0), size - 1), 0).r;
    let slope = length(vec2<f32>(hx, hy)) / (2.0 * f32(e) * texel);
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let free = textureSampleLevel(t1, samp_linear, uv, 0.0).r * smoothstep(0.3, 0.9, slope);
    // Ungleichmäßige Festigkeit: setzt Rinnen in unregelmäßigen Abstand.
    let n = fbm(xz * 0.42 + 3.7, 2) * 0.55 + fbm(xz * 1.7 + 11.3, 4) * 0.45;
    // Bewuchs hält Boden, der kriecht: runde Rücken. Fels kriecht nicht.
    let m = textureSampleLevel(t2, samp_linear, uv, 0.0);
    let soil = clamp(1.0 - 1.4 * m.g - m.b, 0.0, 1.0) * (1.0 - smoothstep(1.2, 2.2, slope));
    // Abschnitte ohne Rinnen: Hänge derselben Neigung sind nicht überall zerfurcht.
    let cut = mix(0.12, 1.0, smoothstep(0.40, 0.58, fbm(xz * 0.62 + 27.0, 2)));
    textureStore(o_rgba16, id.xy, vec4<f32>(free * cut, slope, n, soil));
}

// Leitpotenzial, nach dem sich das Wasser zusätzlich zur Höhe verteilt. Auf
// gleichmäßigen Hängen liefe es sonst parallel, und die Rinnen stünden wie ein Kamm.
// Das Netz bleibt das der SIM (`guide`: synth.rs, `route_guide`): am stärksten zieht
// ihr D8-Weg (y), dazwischen mürbes Gestein. Auf ihren Wasserscheiden (x = 0) ist
// das Potenzial null und überall sonst negativ: es drückt von beiden Seiten weg,
// kein Tropfen wechselt seinetwegen das Einzugsgebiet.
const ROUTE_ROCK: f32 = 1.6;
const ROUTE_NET: f32 = 1.0;

fn route(st: vec4<f32>, guide: vec2<f32>) -> f32 {
    return -sw(SW_SURFACE_ROUTE) * (ROUTE_ROCK * st.b * guide.x + ROUTE_NET * guide.y) * min(st.g, 1.3) * st.r;
}

// Anfang der gröbsten Stufe: t0 = base, t1 = sim_area, t2 = fest, t3 = guide.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_ingest(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(t0));
    let uv = (vec2<f32>(id.xy) + 0.5) / size;
    let h = textureLoad(t0, id.xy, 0).r;
    let texel = frame.field_rect.w / size.x;
    // Auf glatten Hängen fließt alles parallel, und die Rinnen stehen wie ein
    // Kamm. Flache Buckel lenken das Wasser zusammen: ungleiche Abstände, Äste.
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let st = textureLoad(t2, id.xy, 0);
    let guide = textureSampleLevel(t3, samp_linear, uv, 0.0).rg;
    let bumps = (fbm(xz * 0.8 + 51.0, 3) - 0.5) * 0.85 * min(st.g, 1.2) * st.r * mix(1.0, guide.x, min(sw(SW_SURFACE_ROUTE), 1.0));
    // Einzugsgebiet je Zelle → Durchfluss je Texel (Breite des Texels statt der Zelle).
    let a = textureSampleLevel(t1, samp_linear, uv, 0.0).r * texel / frame.world.z;
    textureStore(o_rg32, id.xy, vec4<f32>(h + bumps, h + bumps, 0.0, 0.0));
    textureStore(o_rgba16, id.xy, vec4<f32>(clamp(a, texel * texel, par.a.w), 0.0, 0.0, route(st, guide)));
}

// Nächste Stufe: t0 = Höhe, t1 = Fluss der gröberen, t2/t3 = base grob/fein,
// t4 = fest (fein), t5 = guide.
// Verfeinert wird die ABWEICHUNG von der Sim-Fläche, die Sim-Fläche kommt frisch.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_refine(@builtin(global_invocation_id) in_band: vec3<u32>) {
    let id = banded(in_band);
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(t3));
    let size = vec2<i32>(textureDimensions(t0));
    let p = uv * vec2<f32>(size) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let wx = catmull(f.x);
    let wy = catmull(f.y);
    var d = 0.0;
    for (var b = 0; b < 4; b++) {
        for (var a = 0; a < 4; a++) {
            let c = clamp(i + vec2<i32>(a - 1, b - 1), vec2<i32>(0), size - 1);
            d += wx[a] * wy[b] * (textureLoad(t0, c, 0).r - textureLoad(t2, c, 0).r);
        }
    }
    let h = textureLoad(t3, id.xy, 0).r + d;
    let s = textureSampleLevel(t1, samp_linear, uv, 0.0);
    textureStore(o_rg32, id.xy, vec4<f32>(h, h, 0.0, 0.0));
    // Durchfluss, keine Fläche: halber Querschnitt je feinem Texel.
    let lead = route(textureLoad(t4, id.xy, 0), textureSampleLevel(t5, samp_linear, uv, 0.0).rg);
    textureStore(o_rgba16, id.xy, vec4<f32>(s.r * 0.5, 0.0, s.b * 0.5, lead));
}

// Mindest-Einzugsgebiet je Breite, ab dem eine Rinne beginnt (Welteinheiten).
const CHANNEL_ONSET: f32 = 0.55;

// Ein Schritt. t0 = Höhe, t1 = Fluss, t2 = fest, t3 = sim_lithBed, t4 = sim_lithProvince.
// par.a: x Abtrag, y Abfluss-Exponent, z Verteil-Exponent, w Deckel des Abflusses
// par.b: x Hangkriechen (Bewuchs), y Grenzgefälle (weich), z Zuschlag hart, w Härte-Hub
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_step(@builtin(global_invocation_id) id: vec3<u32>) {
    step_at(vec2<i32>(id.xy));
}

@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_step_some(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let c = listed(group, local);
    if (c.x >= 0) { step_at(c); }
}

fn step_at(c: vec2<i32>) {
    let size = vec2<i32>(textureDimensions(t0));
    let texel = frame.field_rect.w / f32(size.x);
    let hc = textureLoad(t0, c, 0).rg;
    let fc = textureLoad(t1, c, 0);
    let st = textureLoad(t2, c, 0);
    let h = hc.x;
    let uv = (vec2<f32>(c) + 0.5) / vec2<f32>(size);
    let bed = textureSampleLevel(t3, samp_linear, uv, 0.0).r;
    let prov = textureSampleLevel(t4, samp_linear, uv, 0.0).r;
    let hard = strata_hardness(strata_layer(h, bed), prov);

    var stream = texel * texel;
    var sed = 0.0;
    var out_sum = 0.0;
    var steepest = 0.0;
    var lowest = h;
    var slide = 0.0;
    var around = 0.0;
    var count = 0.0;
    // Grenzgefälle: Gestein hält steiler als weiche Lagen, und nie flacher
    // als die Sim-Fläche selbst (sonst zerflössen ihre Wände).
    let limit = max(par.b.y + par.b.z * max(hard, 0.0), st.g * 1.25);
    for (var k = 0; k < 8; k++) {
        let q = c + NB[k];
        if (any(q < vec2<i32>(0)) || any(q >= size)) {
            continue;
        }
        let d = texel * select(1.0, 1.41421356, (k & 1) == 1);
        let hq = textureLoad(t0, q, 0).rg;
        let fq = textureLoad(t1, q, 0);
        let sq = textureLoad(t2, q, 0);
        let pull = fq.a - fc.a;
        around += hq.x;
        count += 1.0;
        // Zufluss nach den Höhen des Vorschritts, zu denen die Norm des
        // Nachbarn gehört: die Anteile summieren zu eins.
        let before = (hq.y - hc.y + pull) / d;
        if (before > 0.0) {
            let w = pow(before, par.a.z) * fq.g;
            stream += w * fq.r;
            sed += w * fq.b;
        }
        let s = (hq.x - h) / d;
        // Rutschen, je Paar dasselbe Grenzgefälle (erhaltend).
        let pair_limit = max(limit, max(par.b.y, sq.g * 1.25));
        if (s > 0.0) {
            slide += max(s - pair_limit, 0.0) * d;
        } else if (s < 0.0) {
            steepest = max(steepest, -s);
            lowest = min(lowest, hq.x);
            slide -= max(-s - pair_limit, 0.0) * d;
        }
        out_sum += pow(max(-s - pull / d, 0.0), par.a.z);
    }
    if (fc.g == 0.0) {
        stream = max(stream, fc.r);  // erster Schritt der Stufe, Mulde
    }
    stream = min(stream, par.a.w);
    let inv = select(1.0 / max(out_sum, 1e-4), 0.0, out_sum <= 1e-4);

    let k = par.a.x * sw(SW_SURFACE_SYNTH) * st.r * exp2(-par.b.w * hard + 5.0 * (st.b - 0.5));
    let drop = max(h - lowest, 1e-7);
    // Gerinne-Beginn: erst ab einem Mindest-Einzugsgebiet je Breite schneidet Wasser
    // ein (Montgomery & Dietrich 1988). Ohne Schwelle gräbt jedes Rinnsal, und die
    // Hänge werden zu Kämmen gleicher Zähne; mit ihr bleiben Flächen stehen.
    let onset = pow(CHANNEL_ONSET * texel * mix(0.5, 1.8, st.b), par.a.y);
    let want = k * max(pow(stream, par.a.y) - onset, 0.0) * min(steepest, 1.6);
    // Weich gesättigt bei der halben Stufe zum tiefsten Nachbarn.
    let cut = 0.5 * drop * (1.0 - exp(-2.0 * want / drop));
    // Was die Transportkraft übersteigt, bleibt liegen (Hangfuß, Mulde).
    sed += cut;
    let capacity = 0.35 * pow(stream, 0.6) * min(steepest, 1.5);
    let drop_sed = min(max(sed - capacity, 0.0) * 0.2, 0.01 * texel) * st.r;
    let creep = par.b.x * st.w * smoothstep(0.0, 0.3, st.r) * (around / max(count, 1.0) - h);
    let hn = h - cut + drop_sed + creep + 0.08 * slide * smoothstep(0.0, 0.05, st.r);
    textureStore(o_rg32, c, vec4<f32>(hn, h, 0.0, 0.0));
    textureStore(o_rgba16, c, vec4<f32>(stream, inv, min(sed - drop_sed, 100.0), fc.a));
}

// Mittel der Abweichung von der Sim-Fläche je grobem Texel. t0 = Höhe, t1 = base.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_offset(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = i32(textureDimensions(t0).x / textureDimensions(o_rgba16).x);
    let c = vec2<i32>(id.xy) * k;
    var s = 0.0;
    for (var j = 0; j < k; j++) {
        for (var i = 0; i < k; i++) {
            let q = c + vec2<i32>(i, j);
            s += textureLoad(t0, q, 0).r - textureLoad(t1, q, 0).r;
        }
    }
    textureStore(o_rgba16, id.xy, vec4<f32>(s / f32(k * k), 0.0, 0.0, 0.0));
}

// Gauß, eine Achse (par.a.xy = Richtung, z = σ in Texeln).
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_blur(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(t0));
    let r = i32(ceil(par.a.z * 2.6));
    var s = vec4<f32>(0.0);
    var n = 0.0;
    for (var k = -r; k <= r; k++) {
        let w = exp(-0.5 * f32(k * k) / (par.a.z * par.a.z));
        s += w * textureLoad(t0, clamp(vec2<i32>(id.xy) + vec2<i32>(par.a.xy) * k, vec2<i32>(0), size - 1), 0);
        n += w;
    }
    textureStore(o_rgba16, id.xy, s / n);
}

// Mittel zurücksetzen. t0 = Höhe, t1 = geglättete Abweichung, t2 = base,
// t3 = fest: Wasser, Ufer und Aue bleiben auf der Sim-Fläche stehen. Nach oben
// hält eine weiche Schranke: ohne sie wüchsen Gratpunkte zu Nadeln.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_bind(@builtin(global_invocation_id) id: vec3<u32>) {
    bind_at(vec2<i32>(id.xy));
}

@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_bind_some(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let c = listed(group, local);
    if (c.x >= 0) { bind_at(c); }
}

fn bind_at(id: vec2<i32>) {
    let uv = (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(t0));
    let h = textureLoad(t0, id, 0).rg;
    let d = textureSampleLevel(t1, samp_linear, uv, 0.0).r * smoothstep(0.0, 0.03, textureLoad(t3, id, 0).r);
    let base = textureLoad(t2, id, 0).r;
    let up = max(h.x - d - base, 0.0);
    let trim = d + up - par.a.x * tanh(up / par.a.x);
    textureStore(o_rg32, id, vec4<f32>(h.x - trim, h.y - trim, 0.0, 0.0));
}

// --- Schuttkegel -----------------------------------------------------------
// Ein Kegel mit Schüttwinkel k über jeder Quelle y: E(x) = max S(y) − k·|x − y|.
// Quellen sind Wandfüße: steil hier, flach ein Stück bergab. Aus Couloirs (viel
// Abfluss) kommt mehr Schutt, dort steht die Spitze des Kegels höher. Die
// Hülle rechnet Jump-Flooding; aus der Vereinigung der Kegel entsteht die Halde.

// t0 = Höhe (fein), t1 = base, t2 = Fluss, t3 = cover (R Schutt der Sim),
// t4 = fest, t5 = Masken. Ziel: rgba32 = (S, Quelle xy in Texeln, Höhe über dem Fuß; 0 = keine).
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_talus_seed(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(o_rgba32));
    let uv = (vec2<f32>(id.xy) + 0.5) / size;
    let e = 0.14 * frame.field_rect.z;
    let gx = textureSampleLevel(t1, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).r - textureSampleLevel(t1, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).r;
    let gy = textureSampleLevel(t1, samp_linear, uv + vec2<f32>(0.0, e), 0.0).r - textureSampleLevel(t1, samp_linear, uv - vec2<f32>(0.0, e), 0.0).r;
    let grad = vec2<f32>(gx, gy) / 0.28;
    let slope = length(grad);
    let down = -grad / max(slope, 1e-4);
    let foot_uv = uv + down * 0.42 * frame.field_rect.z;
    let foot_slope = textureSampleLevel(t4, samp_linear, foot_uv, 0.0).g;
    let h = textureSampleLevel(t0, samp_linear, uv, 0.0).r;
    let foot = textureSampleLevel(t0, samp_linear, foot_uv, 0.0).r;
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    let sea = frame.grid.w;
    let flow = textureSampleLevel(t2, samp_linear, uv, 0.0).r;
    let scree = textureSampleLevel(t3, samp_linear, uv, 0.0).r;
    let couloir = smoothstep(0.01, 0.35, flow);
    let supply = (0.18 + 1.10 * couloir) * (0.35 + 0.65 * smoothstep(0.1, 0.6, scree)) * mix(0.1, 1.3, vnoise(xz * 0.7));
    let ground = textureSampleLevel(t5, samp_linear, foot_uv, 0.0).r;
    let ok = slope > par.a.x && foot_slope < par.a.y && foot > sea + 0.05 && ground > 0.4;
    if (ok) {
        let s = min(h, foot + par.a.z * sw(SW_SURFACE_TALUS) * supply);
        textureStore(o_rgba32, id.xy, vec4<f32>(s, vec2<f32>(id.xy), max(s - foot, 0.02)));
    } else {
        textureStore(o_rgba32, id.xy, vec4<f32>(-1e6, 0.0, 0.0, 0.0));
    }
}

// Kegelhöhe an einem Ort im Abstand d der Quelle s, Gelände dort `ground`. Liegt der
// Kegel höher über Grund, als er selbst hoch ist (er hinge von einem Absatz über
// die Klippe darunter hinaus), sinkt er STETIG auf den Grund: eine harte
// Abweisung hinterließ Stufen im Flutraster. Die Spitze ist rund: Halden lehnen
// sich breit an die Wand, ein Zuckerhut entsteht nur im Modell.
const CONE_ROUND: f32 = 0.30;

fn cone_at(s: vec4<f32>, d: f32, slope: f32, ground: f32) -> f32 {
    let e = s.x - slope * (sqrt(d * d + CONE_ROUND * CONE_ROUND) - CONE_ROUND);
    return e - 1.6 * max(e - ground - 0.7 * s.w, 0.0);
}

// Ein Flutschritt (par.a.x = Weite in Texeln, y = Schüttwinkel). t0 = Zustand,
// t1 = Höhe.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_talus_flood(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(t0));
    let c = vec2<i32>(id.xy);
    let texel = frame.field_rect.w / f32(size.x);
    var best = vec4<f32>(-1e6, 0.0, 0.0, 0.0);
    var top = -1e6;
    let jump = i32(par.a.x);
    let ground = textureSampleLevel(t1, samp_linear, (vec2<f32>(c) + 0.5) / vec2<f32>(size), 0.0).r;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let s = textureLoad(t0, clamp(c + vec2<i32>(i, j) * jump, vec2<i32>(0), size - 1), 0);
            if (s.w == 0.0) {
                continue;
            }
            let e = cone_at(s, texel * distance(vec2<f32>(c), s.yz), par.a.y, ground);
            if (e > top) {
                top = e;
                best = s;
            }
        }
    }
    textureStore(o_rgba32, c, best);
}

// --- Kantiger Fels ----------------------------------------------------------
// Erosion rundet: Rippen, Bauch und Kehle gehen weich ineinander über, die Wand sieht aus wie
// geschmolzen. Echter Fels bricht an Klüften. Je Kluftblock wird die Fläche deshalb durch die EBENE
// ersetzt, die ihr dort am nächsten liegt; an der Kante springt sie auf die des
// Nachbarn. Im Mittel hebt das nichts, und Rinnen, die Wasser führen, bleiben, wie sie sind.

// Ebene um die Blockmitte c (uv), an p ausgewertet; `r` Radius des Ausgleichs (uv).
fn block_plane(c: vec2<f32>, p: vec2<f32>, r: f32) -> f32 {
    let e = textureSampleLevel(t0, samp_linear, c + vec2<f32>(r, 0.0), 0.0).r;
    let w = textureSampleLevel(t0, samp_linear, c - vec2<f32>(r, 0.0), 0.0).r;
    let s = textureSampleLevel(t0, samp_linear, c + vec2<f32>(0.0, r), 0.0).r;
    let n = textureSampleLevel(t0, samp_linear, c - vec2<f32>(0.0, r), 0.0).r;
    let o = textureSampleLevel(t0, samp_linear, c, 0.0).r;
    return (e + w + s + n + o) / 5.0 + dot(p - c, vec2<f32>(e - w, s - n) / (2.0 * r));
}

// Fläche aus Blöcken der Weite `cell` im Kluftsystem `body`.
fn blocks_at(xz: vec2<f32>, body: RockBody, cell: f32, seed: i32) -> f32 {
    let q = body_turn(body, xz) / cell;
    let base = floor(q);
    var d1 = 9.0;
    var d2 = 9.0;
    var c1 = vec2<f32>(0.0);
    var c2 = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let g = base + vec2<f32>(f32(i), f32(j));
            let h = hash23(vec2<i32>(g), seed);
            let c = g + 0.5 + (h.xy - 0.5) * 0.8;
            let wide = mix(0.70, 1.40, h.z);
            // Eckige Blöcke mit abgeschlagenen Ecken: Kasten-Metrik, dazu etwas Kreis.
            let m = abs(q - c) * vec2<f32>(wide, 1.0 / wide);
            let d = 0.75 * max(m.x, m.y) + 0.35 * (m.x + m.y) * 0.7;
            if (d < d1) {
                d2 = d1;
                c2 = c1;
                d1 = d;
                c1 = c;
            } else if (d < d2) {
                d2 = d;
                c2 = c;
            }
        }
    }
    let at = sim_uv(xz);
    let back = RockBody(vec2<f32>(body.turn.x, -body.turn.y), body.cell, body.bench);
    let r = 0.30 * cell * frame.field_rect.z;
    let a = block_plane(sim_uv(body_turn(back, c1 * cell)), at, r);
    let b = block_plane(sim_uv(body_turn(back, c2 * cell)), at, r);
    let w = smoothstep(0.0, 1.0, (d2 - d1) * cell / (3.0 * surface_step()));
    return mix(0.5 * (a + b), a, w);
}

fn surface_step() -> f32 {
    return frame.field_rect.w / f32(textureDimensions(t0).x);
}

// Schichtterrassen: die Höhe im Paket verzerrt, streng monoton: über der harten Bank ein
// fast ebener Absatz, darunter die steile Stufe. `run` 0…1 Ausbildung, `wide` Anteil des Absatzes
// am Hang. Die Bänke von `rock_form` (LEDGE_FOOT) sitzen an denselben Stufen.
fn terrace(h: f32, layer: f32, run: f32, wide: f32) -> f32 {
    let v = fract(layer + 0.5 - LEDGE_FOOT);
    const FLAT: f32 = 0.82;     // so viel vom Gefälle verliert der Absatz
    let lo = 0.52 - 0.5 * wide;
    let hi = 0.52 + 0.5 * wide;
    let up = FLAT * wide / (1.0 - wide);
    let d = select(select(up * (v - 1.0), up * lo - FLAT * (v - lo), v < hi), up * v, v < lo);
    return h + run * d * strata_period();
}

fn crag(h: f32, uv: vec2<f32>, xz: vec2<f32>, flow: f32) -> f32 {
    let e = 0.22 * frame.field_rect.z;
    let gx = textureSampleLevel(t3, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).r - textureSampleLevel(t3, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).r;
    let gy = textureSampleLevel(t3, samp_linear, uv + vec2<f32>(0.0, e), 0.0).r - textureSampleLevel(t3, samp_linear, uv - vec2<f32>(0.0, e), 0.0).r;
    let slope = length(vec2<f32>(gx, gy)) / 0.44;
    // Nicht, wo die Sim-Fläche gilt (Aue, Ufer), und nicht im Wiesenhang.
    let steep = smoothstep(0.75, 1.5, slope) * textureSampleLevel(t4, samp_linear, uv, 0.0).r
        * smoothstep(0.02, 0.35, h - frame.grid.w) * sw(SW_SURFACE_CRAG);
    if (steep <= 0.0) {
        return h;
    }
    let body = rock_body(xz);
    let dry = 1.0 - smoothstep(0.05, 0.40, flow);
    let big = blocks_at(xz, body, 0.85 * body.cell, 301) - h;
    let small = blocks_at(xz, body, 0.36 * body.cell, 302) - h;
    let limit = 0.55 * slope + 0.1;
    let shape = 0.62 * limit * tanh(big / limit) + 0.38 * limit * tanh(small / limit);
    var r = h + steep * dry * shape;
    // Jeder Block ist an seiner Kluft ein Stück verworfen: die Stufen springen dort.
    // Terrassen, wo das Gestein geschichtet ist. Sie setzen aus und leben wieder auf.
    let province = textureSampleLevel(t6, samp_linear, uv, 0.0).r;
    let layered = 1.0 - 0.55 * smoothstep(-0.2, 0.8, province);
    let layer = strata_layer(r + 0.30 * (vnoise(xz * 0.55 + 9.0) - 0.5), textureSampleLevel(t5, samp_linear, uv, 0.0).r);
    let k = i32(floor(layer + 0.5 - LEDGE_FOOT));
    let run = smoothstep(0.20, 0.42, vnoise(xz * 0.38 + f32(k & 63) * 5.9 + 3.0));
    let wide = mix(0.36, 0.62, hash11(k, 419));
    r = terrace(r, layer, steep * mix(0.35, 1.0, dry) * layered * body.bench * run, wide);
    return r;
}

// Ergebnis. t0 = Höhe, t1 = Fluss, t2 = Schuttquellen, t3 = base, t4 = Masken, t5 = sim_lithBed,
// t6 = sim_lithProvince.
// Ziele: Höhe (rg32, r) und Karten (rgba8, register `terrain_maps`):
//   R Abfluss (log), G Schutt, B Abtrag/Rinne 0,5 ± , A Korn des Schutts (0 oben … 1 unten)
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_final(@builtin(global_invocation_id) id: vec3<u32>) {
    final_at(vec2<i32>(id.xy));
}

@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_final_some(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let c = listed(group, local);
    if (c.x >= 0) { final_at(c); }
}

fn final_at(id: vec2<i32>) {
    let size = vec2<f32>(textureDimensions(t0));
    let uv = (vec2<f32>(id) + 0.5) / size;
    let xz = frame.field_rect.xy + uv * frame.field_rect.w;
    var h = textureLoad(t0, id, 0).r;
    let base = textureLoad(t3, id, 0).r;
    let flow = textureLoad(t1, id, 0).r;

    h = crag(h, uv, xz, flow);

    // Hülle der Kegel: die vier Nachbar-Quellen, sonst stehen Facetten im Kegel.
    let ts = vec2<f32>(textureDimensions(t2));
    let p = uv * ts - 0.5;
    var cone = -1e6;
    var run = 0.0;
    for (var k = 0; k < 4; k++) {
        let q = clamp(vec2<i32>(floor(p)) + vec2<i32>(k & 1, k >> 1u), vec2<i32>(0), vec2<i32>(ts) - 1);
        let s = textureLoad(t2, q, 0);
        if (s.w == 0.0) {
            continue;
        }
        let d = distance(p, s.yz) * frame.field_rect.w / ts.x;
        let e = cone_at(s, d, par.a.y, h);
        if (e > cone) {
            cone = e;
            run = d;
        }
    }
    cone += (fbm(xz * 1.6, 4) - 0.5) * 0.16;
    // Weiches Maximum: der Kegel läuft tangential in Wand und Aue aus.
    let w = 0.12;
    let t = clamp(0.5 + 0.5 * (cone - h) / w, 0.0, 1.0);
    let filled = mix(h, cone, t) + w * t * (1.0 - t);
    // Nicht in Wasser und Aue schütten.
    let keep = select(0.0, smoothstep(0.1, 0.7, textureSampleLevel(t4, samp_linear, uv, 0.0).r), sw_on(SW_SURFACE_TALUS));
    let scree = clamp((filled - h) / 0.05, 0.0, 1.0) * keep;
    h = mix(h, max(filled, h), keep);

    // Zackengrat: die Sim kennt nur eine Zelle breite, runde Kuppen. Wo die Fläche
    // zu beiden Seiten steil abfällt, bricht der Fels in Türme und Scharten.
    let r = 0.45 * frame.field_rect.z;
    let e1 = textureSampleLevel(t3, samp_linear, uv + vec2<f32>(r, 0.0), 0.0).r;
    let w1 = textureSampleLevel(t3, samp_linear, uv - vec2<f32>(r, 0.0), 0.0).r;
    let s1 = textureSampleLevel(t3, samp_linear, uv + vec2<f32>(0.0, r), 0.0).r;
    let n1 = textureSampleLevel(t3, samp_linear, uv - vec2<f32>(0.0, r), 0.0).r;
    let drop = max(2.0 * base - e1 - w1, 2.0 * base - s1 - n1) / 0.9;
    let crest = smoothstep(0.45, 1.4, drop) * textureSampleLevel(t4, samp_linear, uv, 0.0).r;
    if (crest > 0.0) {
        let p = vec3<f32>(xz.x, 0.0, xz.y);
        let big = plates3(p / 1.05 + 2.7, 201, 0.9, 0.16);
        let small = plates3(p / 0.38 + 5.1, 202, 0.9, 0.16);
        h += crest * sw(SW_SURFACE_SYNTH) * (0.62 * big.v.w + 0.24 * small.v.w);
    }

    textureStore(o_rg32, id, vec4<f32>(h, 0.0, 0.0, 0.0));
    textureStore(o_rgba8, id, vec4<f32>(
        clamp((log2(max(flow, 1e-4)) + 11.0) / 13.0, 0.0, 1.0),
        scree,
        clamp(0.5 + (h - base) * 1.6, 0.0, 1.0),
        clamp(run / 0.9, 0.0, 1.0)));
}

// --- Massenbilanz -----------------------------------------------------------
// Halden und Zackengrate fügen Masse hinzu, die `cs_bind` nicht mehr sieht. Sie kommt
// von den Hängen ringsum: deren Fläche gibt so viel her, bis das örtliche Mittel
// wieder auf der Sim liegt. Pinsel, Wasser und Bewuchs rechnen mit den Sim-Höhen.

// Wie viel ein Texel hergeben darf: Hang ja, Aue, Ufer und Wasser nein. st = `fest`.
fn yields(st: vec4<f32>) -> f32 {
    return smoothstep(0.0, 0.25, st.r);
}

// Überschuss (r) und Nachgiebigkeit (g) je grobem Texel. t0 = Höhe, t1 = base, t2 = fest.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_excess(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = i32(textureDimensions(t0).x / textureDimensions(o_rgba16).x);
    let c = vec2<i32>(id.xy) * k;
    var s = vec2<f32>(0.0);
    for (var j = 0; j < k; j++) {
        for (var i = 0; i < k; i++) {
            let q = c + vec2<i32>(i, j);
            s += vec2<f32>(textureLoad(t0, q, 0).r - textureLoad(t1, q, 0).r, yields(textureLoad(t2, q, 0)));
        }
    }
    textureStore(o_rgba16, id.xy, vec4<f32>(s / f32(k * k), 0.0, 0.0));
}

// Wo die Sim Land über einem See oder dem Meer zeigt, bleibt Land: eine Rinne unter dem
// Spiegel stünde als nasser Graben im Ufer.
fn above_water(h: f32, base: f32, uv: vec2<f32>) -> f32 {
    let level = water_level_at(frame.field_rect.xy + uv * frame.field_rect.w);
    return select(h, max(h, level + min(base - level, 0.015)), base > level);
}

// t0 = Höhe, t1 = geglätteter Überschuss, t2 = fest, t3 = base. par.a.x = kleinste Nachgiebigkeit.
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_settle(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_at(vec2<i32>(id.xy));
}

@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_settle_some(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let c = listed(group, local);
    if (c.x >= 0) { settle_at(c); }
}

fn settle_at(id: vec2<i32>) {
    let uv = (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(t0));
    let e = textureSampleLevel(t1, samp_linear, uv, 0.0).rg;
    let h = textureLoad(t0, id, 0).r - yields(textureLoad(t2, id, 0)) * e.r / max(e.g, par.a.x);
    textureStore(o_rg32, id, vec4<f32>(above_water(h, textureLoad(t3, id, 0).r, uv), 0.0, 0.0, 0.0));
}

// --- Beharrung ----------------------------------------------------------------
// Wo die Sim seit dem vorigen Stand stillstand, bleibt dessen Form stehen (synth.rs, `renew`).
// t0 = Höhe, t1 = base, t2 = Detail des vorigen Stands, t3 = Karten, t4 = dessen Karten,
// t5 = Anteil neu; par.a.x = 0: kein Vorgänger. Ziele: Höhe, Karten, Detail (Höhe über base).
@compute @workgroup_size(BLOCK_TEXELS, BLOCK_TEXELS)
fn cs_keep(@builtin(global_invocation_id) in_band: vec3<u32>) {
    let id = banded(in_band);
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(t0));
    let base = textureLoad(t1, id.xy, 0).r;
    var detail = textureLoad(t0, id.xy, 0).r - base;
    var maps = textureLoad(t3, id.xy, 0);
    let fresh = textureSampleLevel(t5, samp_linear, uv, 0.0).r;
    if (par.a.x > 0.0 && fresh < 1.0) {
        detail = mix(textureLoad(t2, id.xy, 0).r, detail, fresh);
        maps = mix(textureLoad(t4, id.xy, 0), maps, fresh);
    }
    textureStore(o_r32, id.xy, vec4<f32>(detail, 0.0, 0.0, 0.0));
    textureStore(o_rgba8, id.xy, maps);
    textureStore(o_rg32, id.xy, vec4<f32>(above_water(base + detail, base, uv), 0.0, 0.0, 0.0));
}
