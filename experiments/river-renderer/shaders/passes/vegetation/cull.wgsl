// Je Bild: Frustum, Verdeckung durch das Gelände, Kartensymbol und Detail für alle
// Pflanzen, dann dicht gepackte Instanzlisten je Mesh × Zeichen-Schritt
// (wählen + zählen → Präfixsumme → schreiben).
//
// Detail: Jede Pflanze bekommt ein Dreiecks-Budget nach ihrer FLÄCHE im Bild
// (`veg_budget` Dreiecke je Pixel). Innerhalb einer Stufe dünnt der Laub-Anteil f
// das Mesh stetig aus (library.rs), unter `fmin` wechselt die Stufe; in der schmalen
// Übergangszone steht die Pflanze in zwei Listen mit Gewicht w und 1 − w.
#import "passes/vegetation/veg_view.wgsl"
#import "passes/vegetation/wind.wgsl"
#import "common/channel.wgsl"
#import "common/lift.wgsl"

@group(3) @binding(0) var<storage, read> plants: array<Plant>;
@group(3) @binding(1) var<storage, read> hulls: array<Hull>;
@group(3) @binding(2) var<storage, read> templates: array<Template>;
@group(3) @binding(3) var<storage, read> plant_count: array<u32>;   // [1] Welt + Bodenbewuchs
@group(3) @binding(4) var<storage, read_write> counts: array<atomic<u32>>;
@group(3) @binding(5) var<storage, read_write> visible: array<Instance>;
@group(3) @binding(6) var<storage, read_write> args: array<DrawArgs>;
@group(3) @binding(8) var<storage, read_write> picks: array<Pick>;

// Strömung des vorigen Stands und Abstand zu seinen Ufern (`past_shore`), solange der neue ausgleitet.
@group(3) @binding(9) var flow_then: texture_2d<f32>;
@group(3) @binding(10) var shore_then: texture_2d<f32>;
// Sim-Höhen, aus denen dieser und der vorige Stand gerechnet sind.
@group(3) @binding(11) var heights_now: texture_2d<f32>;
@group(3) @binding(12) var heights_then: texture_2d<f32>;

// Weniger Laub-Anteil hieße Karten über 1,3-fach vergrößert: das las sich als Baum aus
// ein paar Ahornblättern.
const FMIN: f32 = 0.6;
// Die letzte Stufe mit Laub steht unter ~20 Pixeln: dort sieht man keine einzelne Karte mehr,
// und der Sprung auf die glatten Hüllen darunter (Faktor 6) wird kleiner.
const FMIN_FAR: f32 = 0.4;

fn fmin(lod: u32) -> f32 {
    return select(FMIN, FMIN_FAR, lod == LODS - 2u);
}
const FADE: f32 = 1.3;
const NO_STEP: u32 = 15u;

struct Pick {
    size: f32,
    bits: u32,      // 0–3, 4–7 Schritte, 8–15 f, 16–23 Gewicht des ersten, 24–31 Laub-Teilung × 32
}

fn outside(center: vec3<f32>, radius: f32) -> bool {
    let m = transpose(veg_view_proj());
    for (var i = 0u; i < 5u; i++) {
        var p = m[3];
        switch (i) {
            case 0u: { p += m[0]; }
            case 1u: { p -= m[0]; }
            case 2u: { p += m[1]; }
            case 3u: { p -= m[1]; }
            default: {}
        }
        if (dot(p, vec4<f32>(center, 1.0)) < -radius * length(p.xyz)) {
            return true;
        }
    }
    return false;
}

// Die Pflanze, wie sie jetzt dasteht: auf dem verschobenen Boden (common/lift.wgsl), grob, bis der neue Stand sie
// setzt: Sie geht mit dem Boden mit und neigt sich mit ihm, Kraut und Körper folgen dem Hang.
// Wo der Aushub unter den Wasserspiegel reicht oder eine Wand entstand, steht nichts. In der
// Schattenkarte steht sie genauso: Gefragt wird die von den gezeigten Flächen, sonst rückten
// beim Tausch und unter einem Strich die Schatten neben ihre Bäume.
fn placed(q: Plant) -> Plant {
    var p = q;
    p.extra &= ~PLANT_WAS_COVERED;
    // Ausgleiten nach einem neuen Stand: wachsen, schrumpfen, im Bild wie in der Schattenkarte.
    let g = glide_at(q.pos.xz);
    let s = select(vec2<f32>(1.0), g.clock, sw_on(SW_VEG_SETTLE));
    covered = mix(select(0.0, 1.0, (q.extra & PLANT_WAS_COVERED) != 0u), select(0.0, 1.0, (q.extra & PLANT_COVERED) != 0u), s.x);
    // Wer geht, ist fort, ehe der Boden unter ihm nachgibt: Vor einem wandernden Ufer kippt der erst spät.
    let goes = settle_role(q.extra) == SETTLE_GONE && sw_on(SW_VEG_SETTLE);
    let at = select(s, max(s, frame.settle.xy), goes);
    let grown = settle_scale(q.extra, at.x);
    p.scale *= grown;
    before = settle_scale(q.extra, at.y) / max(grown, 1e-4);
    // Nur wer geht: Wer bleibt, hat am Ende die Größe, die er danach behält, sonst spränge er beim nächsten Bild.
    if (goes && g.far > 0.1) {
        let room = river_nears(g, q.scale, frame.settle.x);
        p.scale *= room;
        before *= river_nears(g, q.scale, frame.settle.y) / max(room, 1e-4);
    }
    let spared = ashore(q.pos.xz, g.shift, s.x);
    p.scale *= spared;
    before *= ashore(q.pos.xz, g.shift, s.y) / max(spared, 1e-4);
    if (frame.sun_dir.w == 0.0) {
        return p;
    }
    let v = plant_lift(q, g);
    // Nur Strich und Sim räumen: Den Übergang selbst kennt der gesetzte Bestand schon.
    let sim = lift_sim(q.pos.xz);
    // Ohne V (auch mit `lift=0`) steckt in `sim` kein Übergang, den man abziehen könnte.
    let left = select(0.0, 1.0 - frame.settle.x, frame.settle.z > 0.0);
    if (left > 0.0 && frame.camera.w > 1.0 && frame.ambient.w == 0.0 && missing_of(q.pos.xz) == 0.0) {
        // Ohne Strich, auch keinen, der diesem Stand noch fehlt, bleibt vom Übergang nichts übrig. Auf einer langsamen GPU lohnt es nicht, das mit zehn Griffen je
        // Pflanze nachzurechnen.
        p.scale *= standing(q, 0.0, sim, vec4<f32>(0.0), 0.0);
    } else {
        let dug = without_glide(sim, heights_now, heights_then, q.pos.xz, left);
        p.scale *= standing(q, q.pos.y + v.x, sim, dug, water_level_at(q.pos.xz));
    }
    p.pos.y += v.x;
    rise = v.x - v.y;
    if ((q.extra & (PLANT_CLUMP | PLANT_GROUND)) != 0u) {
        let lean = clamp((unpack_lean(q.extra) + v.zw) * 0.5, vec2<f32>(-1.0), vec2<f32>(1.0));
        p.extra = (q.extra & 0xffff0000u) | (pack4x8snorm(vec4<f32>(lean, 0.0, 0.0)) & 0xffffu);
    }
    return p;
}

// Kommt sie sicher nicht ins Bild, wie immer sie im Übergang dasteht? `placed` liest für jede Pflanze rund zwanzig
// Felder, und die meisten stehen außerhalb, sind zu klein oder weichen dem Kartensymbol. Abgelehnt wird nur, was auch
// `pick` ablehnt: mit der größten Größe, und der Boden liegt irgendwo innerhalb der Schranke `frame.sun_dir.w`.
fn hopeless(p: Plant) -> bool {
    let slack = frame.sun_dir.w;
    let dist = distance(frame.camera_pos.xyz, p.pos);
    let near = max(dist - slack, 1e-2);
    let hull = hulls[plant_mesh(p)];
    let clump = (p.extra & PLANT_CLUMP) != 0u;
    let ground = (p.extra & PLANT_GROUND) != 0u;
    let role = settle_role(p.extra);
    var size = p.scale * max(select(1.0, settle_scale(p.extra, 0.0), role > SETTLE_GONE), 1.0);
    if (!ground) {
        let thin = select(sw(SW_VEG_THIN), 1.7, clump);
        size *= symbol_size(plant_rank(p), near, thin) * symbol_scale(dist + slack) / symbol_scale(near);
    }
    let both = PLANT_COVERED | PLANT_WAS_COVERED;
    if (clump) {
        if (aggregate(dist + slack, (p.extra & PLANT_SCRUB) != 0u) <= 0.02) {
            return true;
        }
    } else if ((p.extra & both) == both) {
        size *= uncovered(aggregate(near, (p.extra & PLANT_SCRUB) != 0u), plant_rank(p));
    }
    if (size <= 0.0) {
        return true;
    }
    let width = hull.radius * plant_width(p);
    let unit = size * veg_pixels(near);
    if (max(2.0 * width, hull.top - 0.5 * hull.base) * unit < 1.5) {
        return true;
    }
    let half = 0.5 * hull.top * size;
    return outside(p.pos + vec3<f32>(0.0, half, 0.0), max(half, width * size) * 1.3 + half + slack);
}

// Was von einem Baum bleibt, den ein Körper vertritt. Gestaffelt nach Rang; die ersten bleiben als Überhälter über dem
// Dach.
fn uncovered(agg: f32, rank: f32) -> f32 {
    return 1.0 - smoothstep(0.0, 0.3, agg - 0.12 - rank * 0.58) * smoothstep(0.05, 0.12, rank);
}

// Ein wandernder Lauf reißt mit, was an seinem Ufer steht, und gibt die Bank erst frei, wenn er
// weitergezogen ist: 0, wo er beim Fortschritt `s` über den Fuß läuft.
fn ashore(xz: vec2<f32>, d: vec2<f32>, s: f32) -> f32 {
    // Blendet mit dem Versatz ein, wie das Land unter ihr (common/lift.wgsl).
    let moves = smoothstep(0.1, 0.5, length(d));
    if (moves == 0.0) {
        return 1.0;
    }
    let was = textureSampleLevel(shore_then, samp_linear, channel_uv(xz - s * d), 0.0).r;
    let own = textureSampleLevel(channel_field, samp_linear, channel_uv(xz + (1.0 - s) * d), 0.0).g;
    return mix(1.0, smoothstep(-0.02, 0.08, mix(was, own, s)), moves);
}

// Hub des Bodens seit dem Vorbild, für die Bewegungsvektoren; setzt `placed`.
var<private> rise: f32 = 0.0;
// Größe im Vorbild durch Größe jetzt.
var<private> before: f32 = 1.0;
// Anteil, zu dem ein Bestands-Körper sie in der Ferne vertritt.
var<private> covered: f32 = 0.0;

// Liegt das Gelände vor `top`? Punktproben auf dem Sehstrahl, von der Pflanze weg
// mit wachsendem Schritt: jede Probe über dem Strahl beweist die Verdeckung, eine
// verpasste kostet nur Zeit.
fn behind_terrain(top: vec3<f32>, start: f32) -> bool {
    let to_eye = frame.camera_pos.xyz - top;
    let dist = length(to_eye);
    let dir = to_eye / dist;
    var t = start;
    for (var i = 0; i < 28 && t < dist; i++) {
        let q = top + dir * t;
        if (q.y > sky_floor) {
            return false;
        }
        // Die Verschiebung zählt nur gegen eine Verdeckung: abgesenkter Grund gibt den Blick frei,
        // angehobener kostet höchstens ein paar verdeckte Bäume.
        let ground = surface_height_lod(q.xz, surface_level(t * 0.03));
        if (ground > q.y && ground + lift_now(q.xz) > q.y) {
            return true;
        }
        t *= 1.22;
    }
    return false;
}

var<private> sky_floor: f32;

// Liegt hier ein breiter Lauf? Die Halbbreite steht auch weit neben ihm im Feld: erst der
// Uferabstand sagt, ob dort Wasser ist. Sonst schrumpfte der Wald der ganzen Aue.
fn river_now(uv: vec2<f32>) -> f32 {
    let wide = wide_at(flow_velocity_field, uv);
    if (wide <= 0.0) {
        return 0.0;
    }
    return wide * smoothstep(0.03, -0.03, textureSampleLevel(channel_field, samp_linear, uv, 0.0).g);
}

fn river_then(uv: vec2<f32>) -> f32 {
    let wide = wide_at(flow_then, uv);
    if (wide <= 0.0) {
        return 0.0;
    }
    return wide * smoothstep(0.03, -0.03, textureSampleLevel(shore_then, samp_linear, uv, 0.0).r);
}

fn wide_at(flow: texture_2d<f32>, uv: vec2<f32>) -> f32 {
    return smoothstep(0.14, 0.28, textureSampleLevel(flow, samp_linear, uv, 1.5).w);
}

// Freie Sicht auf Flüsse: Aus der Ferne blickt die Kamera flach, und die Bäume sind
// als Kartensymbol vergrößert; ein Uferwald verdeckte damit ganze Läufe. Liegt in
// Blickrichtung hinter der Pflanze ein breiter Lauf, bleibt ihr Wipfel unter der
// Sichtlinie dorthin. Liefert den Faktor auf die Größe (1 = nichts dahinter).
fn river_sight(p: vec3<f32>, height: f32, dist: f32) -> f32 {
    let strength = sw(SW_VEG_RIVER_SIGHT) * smoothstep(20.0, 34.0, dist);
    let eye = frame.camera_pos.xyz - p;
    let flat_len = max(length(eye.xz), 1e-3);
    let slope = max(eye.y / flat_len, 0.05);
    let reach = height / slope;
    if (strength <= 0.0 || reach < 0.15) {
        return 1.0;
    }
    var limit = vec2<f32>(1.0);     // jetziger Stand, voriger
    let s = early(veg_settle(p.xz).x);
    for (var i = 0; i < 7; i++) {
        let t = reach * (f32(i) + 0.5) / 7.0;
        let q = p.xz - eye.xz / flat_len * t;
        let uv = channel_uv(q);
        let cap = clamp(t / reach, 0.25, 1.0);
        limit.x = min(limit.x, mix(1.0, cap, river_now(uv)));
        if (s < 1.0) {
            limit.y = min(limit.y, mix(1.0, cap, river_then(uv)));
        }
    }
    return mix(1.0, mix(limit.y, limit.x, s), strength);
}

// Anteil, zu dem Bestands-Körper die Einzelbäume vertreten. Maß ist die Höhe eines
// Waldbaums im Bild, bezogen auf 1410 Zeilen: dieselbe Kamera sieht in jeder
// Auflösung dieselbe Mischung.
// Ein Dickicht ist ein Drittel so hoch wie Wald, seine Büsche wären bei gleicher Schwelle
// nur noch zwei Pixel groß: dort gilt sie früher (12 bis 24 Einheiten in den Exporten).
const SCRUB_SOONER: f32 = 5.5;

fn aggregate(dist: f32, scrub: bool) -> f32 {
    let limit = sw(SW_VEG_AGGREGATE) * select(1.0, SCRUB_SOONER, scrub);
    if (own_view()) {
        return view.params.z;
    }
    if (limit <= 0.0 || sw_on(SW_VEG_FULL)) {
        return 0.0;
    }
    let px = 0.36 * frame.proj[1][1] * 705.0 / dist;
    return 1.0 - smoothstep(limit * 0.75, limit * 1.45, px);
}

fn pick(p: Plant) -> Pick {
    let none = Pick(0.0, NO_STEP | (NO_STEP << 4u));
    let dist = distance(frame.camera_pos.xyz, p.pos);
    let mesh = plant_mesh(p);
    let hull = hulls[mesh];
    let clump = (p.extra & PLANT_CLUMP) != 0u;
    let agg = aggregate(dist, (p.extra & PLANT_SCRUB) != 0u);
    var size = p.scale;
    var grown = 1.0;     // Anteil der Kronen, die ein Körper schon zeigt
    if ((p.extra & PLANT_GROUND) == 0u) {
        size *= symbol_size(plant_rank(p), dist, select(sw(SW_VEG_THIN), 1.7, clump));
    }
    if (clump) {
        grown = agg;
    } else if (covered > 0.0) {
        size *= mix(1.0, uncovered(agg, plant_rank(p)), covered);
    }
    if (size <= 0.0 || grown <= 0.02) {
        return none;
    }
    let width = plant_width(p);
    let mid = p.pos + vec3<f32>(0.0, 0.5 * hull.top * size, 0.0);
    let reach = max(hull.top * 0.5, hull.radius * width) * 1.3 * size;
    if (outside(mid, reach)) {
        return none;
    }
    // Schrumpft nur: was hier schon aus dem Bild war, bleibt es, und erst jetzt lohnt die Rechnung.
    if ((p.extra & PLANT_GROUND) == 0u) {
        size *= river_sight(p.pos, hull.top * size, dist);
    }
    // Was kleiner als ein paar Pixel ist, verschwindet stetig, statt zu rauschen.
    let ground = (p.extra & PLANT_GROUND) != 0u;
    let small = select(hull.top - 0.5 * hull.base, hull.radius, ground) * size * veg_pixels(dist);
    if (!clump) {
        // Einzelne Büsche werden fern zu Punkten: sie weichen früher, Dickichte bleiben.
        // Ebenso Stämme und Stümpfe: auf der Wiese blieben davon dunkle Quadrate.
        let lone = (p.extra & (PLANT_COVERED | PLANT_GROUND)) == 0u && !own_view();
        let rigid = ground && hull.wind.x <= 0.0;
        let bush = select(select(0.0, 1.0, rigid), 1.0 - smoothstep(0.10, 0.20, hull.top * p.scale), lone);
        size *= smoothstep(mix(1.2, 4.5, bush), mix(4.0, 10.0, bush), small);
        if (ground && !rigid && (p.extra & PLANT_OWN_COLOR) != 0u) {
            // Schilf hat dort schon den Ton der Wiese (tree.wgsl), die Halme sieht niemand mehr.
            size *= 1.0 - smoothstep(22.0, 32.0, dist);
        }
    }
    let unit = size * veg_pixels(dist);
    let across = 2.0 * hull.radius * width * unit;
    let up = (hull.top - 0.5 * hull.base) * unit;
    if (max(across, up) < 1.5) {
        return none;
    }
    if (sw_on(SW_VEG_OCCLUDE) && !own_view()) {
        let top = p.pos + vec3<f32>(0.0, hull.top * size * 1.15 + 0.3 * hull.radius * size, 0.0);
        if (behind_terrain(top, max(0.12, hull.radius * size))) {
            return none;
        }
    }
    let area = across * up * 0.75 + across * across * 0.15;
    var budget = max(sw(SW_VEG_BUDGET) * select(1.0, 5.0, sw_on(SW_VEG_FULL)), 0.01) * area
        // Je größer die Krone im Bild, desto mehr liest das Auge Laub statt Masse. Der
        // Schattenkarte genügt der Umriss.
        * select(mix(1.0, 1.5, smoothstep(14.0, 32.0, up)) + 0.7 * smoothstep(70.0, 140.0, up), 1.0, own_view());
    // Halme dürfen dünner stehen: der Boden darunter hat ihre Farbe (`meadow_near`).
    budget *= select(1.0, 0.7, hull.albedo.w > 0.5);
    if (!own_view() && !clump && !ground) {
        // Die gröbste Stufe sind glatte Hüllen: ab ~15 Pixeln Breite sähe man Kugeln.
        budget = max(budget, 1.35 * FMIN_FAR * hull.triangles[LODS - 2u] * min(sw(SW_VEG_BUDGET) / 0.45, 1.0)
            * smoothstep(12.0, 17.0, across));
    }
    if ((p.extra & (PLANT_COVERED | PLANT_CLUMP | PLANT_GROUND)) == 0u) {
        // Frei stehend zählt der Umriss: ein Busch von 10 Pixeln darf kein Sechseck
        // sein, einer von 30 kein Haufen Karten.
        budget = max(budget, 90.0 * smoothstep(7.0, 14.0, across) + 400.0 * smoothstep(16.0, 34.0, across));
    }
    let prune = sw_on(SW_VEG_PRUNE) && !clump;

    // Feinste Stufe, die das Budget noch mit f ≥ `fmin` trägt.
    var l = 0u;
    var next = LODS;
    loop {
        while (l < LODS - 1u && hull.triangles[l] == 0.0) { l++; }
        next = LODS;
        for (var j = l + 1u; j < LODS; j++) {
            if (hull.triangles[j] > 0.0) { next = j; break; }
        }
        if (next == LODS || budget >= hull.triangles[l] * fmin(l)) { break; }
        l = next;
    }
    var f = 1.0;
    if (prune && l < LODS - 1u) {
        f = clamp(budget / hull.triangles[l], fmin(l), 1.0);
    }
    if (clump) {
        f = grown;
    }
    let edge = hull.triangles[l] * fmin(l);
    var w = 1.0;
    var second = NO_STEP;
    if (next < LODS && budget < edge * FADE) {
        if (sw_on(SW_VEG_FADE)) {
            w = clamp((budget - edge) / (edge * (FADE - 1.0)), 0.0, 1.0);
            second = next * PER_LOD;
        }
    }
    // Das Anfangsstück genügt, sobald alle Elemente dahinter auf 0 geschrumpft sind.
    var first = l * PER_LOD;
    if (l < LODS - 1u) {
        first += select(0u, 1u, f * 1.08 < PREFIXES[0]) + select(0u, 1u, f * 1.08 < PREFIXES[1]);
    }
    // Nahe Bäume: LOD0 hat zu wenige, zu große Blätter. N gedrehte Kopien des Laubs mit
    // 1/√N großen Blättern halten die Blattfläche und verfeinern sie stetig.
    var split = 1.0;
    if (!clump && !own_view() && (p.extra & PLANT_GROUND) == 0u && l == 0u && second == NO_STEP && f >= 1.0) {
        // Setzt erst ein, wenn das Budget LOD0 übersteigt, und wächst ab da stetig.
        let ready = smoothstep(1.0, 1.4, budget / hull.triangles[0]);
        split = clamp(1.0 + ready * (up - 120.0) / 80.0, 1.0, max(sw(SW_VEG_LEAF_SPLIT), 1.0));
    }
    return Pick(size, (u32(round(split * 32.0)) << 24u) | first | (second << 4u) | (u32(round(f * 255.0)) << 8u) | (u32(round(w * 255.0)) << 16u));
}

fn copies(c: Pick) -> u32 {
    return max(((c.bits >> 24u) + 31u) / 32u, 1u);
}

@compute @workgroup_size(64)
fn cs_clear(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < arrayLength(&counts)) {
        atomicStore(&counts[id.x], 0u);
    }
}

@compute @workgroup_size(256)
fn cs_count(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= plant_count[1]) {
        return;
    }
    sky_floor = textureLoad(height_minmax, vec2<i32>(0), i32(textureNumLevels(height_minmax)) - 1).y + frame.sun_dir.w;
    if (hopeless(plants[id.x])) {
        picks[id.x] = Pick(0.0, NO_STEP | (NO_STEP << 4u));
        return;
    }
    let p = placed(plants[id.x]);
    let c = pick(p);
    picks[id.x] = c;
    for (var k = 0u; k < 2u; k++) {
        let step = (c.bits >> (4u * k)) & 15u;
        if (step != NO_STEP) {
            atomicAdd(&counts[plant_mesh(p) * STEPS + step], copies(c));
        }
    }
}

@compute @workgroup_size(1)
fn cs_offsets() {
    var first = 0u;
    for (var b = 0u; b < BUCKETS; b++) {
        let n = atomicLoad(&counts[b]);
        let t = templates[b];
        args[b] = DrawArgs(t.index_count, n, t.first_index, t.base_vertex, first);
        atomicStore(&counts[b], first);
        first += n;
    }
}

@compute @workgroup_size(256)
fn cs_write(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= plant_count[1]) {
        return;
    }
    let c = picks[id.x];
    if ((c.bits & 15u) == NO_STEP) {
        return;
    }
    let p = placed(plants[id.x]);
    let shift = pack_moved(rise, before);
    let mesh = plant_mesh(p);
    let yaw = plant_yaw(p);
    let rot = pack2x16snorm(vec2<f32>(cos(yaw), sin(yaw)) * plant_width(p) * 0.5);
    let hull = hulls[mesh];
    var stir = Stir(vec2<u32>(0u), 0u);
    if (sw_on(SW_VEG_WIND) && !own_view() && hull.wind.x > 0.0) {
        // Was man im Bestand von außen sieht, gehört zum Dach: kleine Bäume dort nicht in
        // die Stille am Waldboden stellen.
        let top = hull.top * p.scale;
        let height = select(top, max(top, WIND_CROWN), (p.extra & PLANT_COVERED) != 0u);
        let pixels = veg_pixels(distance(frame.camera_pos.xyz, p.pos));
        stir = plant_stir(p.pos.xz, height, hull.wind.y, (p.extra & PLANT_GROUND) == 0u,
            hull.top * c.size * pixels, 1.0 / pixels);
    }
    let w = (c.bits >> 16u) & 255u;
    for (var k = 0u; k < 2u; k++) {
        let step = (c.bits >> (4u * k)) & 15u;
        if (step == NO_STEP) {
            continue;
        }
        let n = copies(c);
        if (n > 1u) {
            let split = f32(c.bits >> 24u) / 32.0;
            for (var j = 0u; j < n; j++) {
                let i = atomicAdd(&counts[mesh * STEPS + step], 1u);
                if (i >= arrayLength(&visible)) { break; }
                // Versetzt wird je Blatt im Vertex-Shader: drehte sich die ganze Kopie um den
                // Stamm, lägen die Blätter auf Ringen.
                let share = u32(round(clamp(split - f32(j), 0.0, 1.0) / split * 255.0));
                visible[i] = Instance(p.pos, c.size, rot, mesh | (255u << 8u) | (share << 16u) | (p.bits & 0xff000000u),
                    p.tint, (p.extra & 0xffffffu) | PLANT_SPLIT | select(PLANT_LEAF_COPY, 0u, j == 0u) | (id.x << 24u), stir.lean, stir.air, shift | j);
            }
            continue;
        }
        let i = atomicAdd(&counts[mesh * STEPS + step], 1u);
        if (i < arrayLength(&visible)) {
            // Die Zielstufe ist beim Wechsel immer vollständig.
            let f = select((c.bits >> 8u) & 255u, 255u, k == 1u);
            let weight = select(w, 255u - w, k == 1u);
            visible[i] = Instance(p.pos, c.size, rot, mesh | (f << 8u) | (weight << 16u) | (p.bits & 0xff000000u),
                p.tint, (p.extra & 0xffffffu) | (id.x << 24u), stir.lean, stir.air, shift);
        }
    }
}
