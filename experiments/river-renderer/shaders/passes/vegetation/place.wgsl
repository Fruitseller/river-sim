// Pflanzen setzen, einmal je neuem Stand, für die ganze Welt.
//
// 1. cs_candidates: je Zelle des Baum-Gitters ein verwackelter Kandidat; Art,
//    Alter und Größe aus den Standort-Feldern.
// 2. cs_compete: Konkurrenz um den Kronenraum. Wer größer ist, verdrängt, wer
//    ihm zu nahe steht (gieriges Blue-Noise mit veränderlichem Radius). Der
//    Fixpunkt ist eindeutig, hängt also nicht an der Reihenfolge der GPU.
// 3. cs_emit: Überlebende in den Pflanzen-Puffer.
// 4. cs_under: Gebüsch, Jungwuchs, Schilf und Totholz auf einem feineren Gitter in die Lücken.
// 5. cs_clumps, cs_thickets: Bestands-Körper für die Ferne, wo der Bestand geschlossen ist.
// 6. cs_finish: Zähler → indirekte Argumente.
#import "passes/vegetation/veg.wgsl"
#import "passes/vegetation/species.wgsl"
#import "passes/vegetation/succession.wgsl"
#import "passes/vegetation/memory.wgsl"
#import "common/channel.wgsl"

struct Candidate {
    xz: vec2<f32>,
    radius: f32,    // Kronenraum in Welteinheiten
    prio: f32,
    scale: f32,
    bits: u32,
    tint: u32,
    extra: u32,
}

@group(3) @binding(0) var site_tex: texture_2d<f32>;
@group(3) @binding(1) var ground_tex: texture_2d<f32>;
@group(3) @binding(2) var shore: texture_2d<f32>;
@group(3) @binding(3) var<storage, read> hulls: array<Hull>;
@group(3) @binding(4) var<storage, read_write> candidates: array<Candidate>;
@group(3) @binding(5) var<storage, read_write> state: array<atomic<u32>>;
@group(3) @binding(6) var<storage, read_write> plants: array<Plant>;
// [0] Pflanzen der Welt, [1] samt Bodenbewuchs dieses Bilds; [4..7] Dispatch der Auswahl; [8..12] Zeichnen des Kronenfelds.
@group(3) @binding(7) var<storage, read_write> counter: array<atomic<u32>>;

@group(3) @binding(8) var surface_top: texture_2d<f32>;

// Kronen im Bestand sind so viel breiter gezeichnet, als sie Platz beanspruchen: das Dach
// schließt, ohne dass ein Baum dazukommt.
const CLOSED: f32 = 1.10;

const TREE_CELL: f32 = 0.075;
const UNDER_CELL: f32 = 0.042;
const CLUMP_CELL: f32 = 0.30;
const THICKET_CELL: f32 = 0.18;
// Gebüsch-Dichte, ab der Dickichte die Einzelbüsche vertreten.
const THICKET_MIN: f32 = 0.12;
// Reifer Baum (Mesh-Höhe 1) in Welteinheiten, mal `veg_size`: ~36 m. Größer verdeckt
// er im Schrägblick die Wiesen dahinter: Mit 52 m und Kartensymbol 1,7 (`veg_symbol`) nahm die
// Vegetation im Tiefland von `1337-tal` 61 % der Bildpunkte ein, mit 36 m und 1,4 sind es 52 %.
const TREE_SIZE: f32 = 0.52;

// Vorrang übernommener Bäume, über jeder Größe.
const STANDING: f32 = 100.0;

const NONE: u32 = 0u;
const OPEN: u32 = 1u;
const ALIVE: u32 = 2u;
const DEAD: u32 = 3u;

// Höchste Pflanze an diesem Ort, solange er in keinem Übergang steckt.
fn river_cap(xz: vec2<f32>) -> f32 {
    let big = smoothstep(0.10, 0.26, flow_at(xz).w);
    return mix(9.0, river_room(channel_at(xz).shore), big);
}

fn grid_n(cell: f32) -> i32 {
    return i32(ceil(frame.field_rect.w / cell));
}

@compute @workgroup_size(8, 8)
fn cs_candidates(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = grid_n(TREE_CELL);
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(n))) {
        return;
    }
    let k = u32(c.y * n + c.x);
    let before = atomicLoad(&state[k]);
    atomicStore(&state[k], NONE);
    let r = hash4(c, 236u);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * TREE_CELL;
    let uv = sim_uv(xz);
    if (any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    // Der Bestand des Vorgängers liegt noch in `state` und `candidates`: Baum bleibt Baum,
    // Lücke bleibt Lücke, bis der Platz an der Reihe ist.
    if (hash4(c, 277u ^ memory.salt).x >= renewal(xz)) {
        if (before == ALIVE && s.r > 0.0) {
            // Wer steht, hat den Platz: kein Neuer verdrängt ihn.
            candidates[k].prio = max(candidates[k].prio, r.w * 1e-3 + STANDING);
            candidates[k].extra = select(0u, PLANT_COVERED, interior(xz));
            atomicStore(&state[k], ALIVE);
        }
        return;
    }
    if (r.z >= s.r) {
        return;
    }
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let q = hash4(c, 237u);
    let t = hash4(c, 238u);
    let u = horst(xz, q.x);
    // Auwald: Saum am fließenden und stehenden Wasser, franst aus.
    let wet = (1.0 - smoothstep(0.18, 0.55, min(w.r, w.g) + (veg_fbm(xz * 1.8, 127u) - 0.5) * 0.35)) * 0.85
        * smoothstep(0.15, 0.35, w.a) * smoothstep(0.55, 0.8, s.a);

    // Alter streut im Bestand: Überhälter und Nachwuchs.
    // Je Baum versetzt gelesen: am Zonenrand mischen sich die Nachbarn.
    var aue = floodplain_at(xz + 0.45 * (vec2<f32>(q.x * 13.0 % 1.0, q.w * 17.0 % 1.0) - 0.5), AUE_CROWN_SPACING);
    let plain = aue.on > 0.5;
    // Überhälter im jungen Dickicht: hohe Pappeln und Weiden aus dem Weichholz.
    let above = plain && aue.stage < 1.45 && aue.rim < 0.5;
    if (above) { aue.stage = 2.0; }
    // In der Aue zeigt die Höhe das Alter der Bank: dort streut es kaum.
    var age = clamp(s.b + (q.y - 0.5) * select(0.24, 0.08, plain), 0.02, 1.0);
    if (above) { age = 0.50 + 0.20 * q.y; }
    if (q.z > 0.93 && !plain) { age = min(age * 1.5 + 0.1, 1.0); }
    var species = pick_tree(s.g, g.a, wet, age, s.a, u, q.w);
    if (plain) { species = pick_floodplain(aue, u, q.w); }
    if (!plain && coast_pine(w, u, q.w)) { species = SP_PINE; }
    if (age > 0.62 && t.x < 0.006 + 0.025 * smoothstep(0.85, 0.6, s.a)) {
        species = SP_SNAG;
    }
    // Überständige mit blanken Ästen sind im Altholz die Ausnahme.
    let stage = clamp(stage_of(age), select(0u, 1u, plain), select(2u, 3u, t.x > 0.93));
    let mesh = flora_mesh(species, stage, min(u32(t.y * f32(FLORA_VARIANTS)), FLORA_VARIANTS - 1u));
    let hull = hulls[mesh];
    // Am Wasser niedriger: der Auwald säumt den Fluss, er verstellt ihn nicht.
    let low_bank = mix(0.42, 1.0, smoothstep(0.12, 0.62, min(min(w.r, w.g), w.b)));
    // Höhenstufen der Bestände: Dickung, Stangenholz, Altholz (s.b), nicht je Baum.
    let tier = mix(mix(0.76, 1.10, smoothstep(0.36, 0.90, s.b)), floodplain_height(aue) / max(hull.top, 0.2), aue.on);
    let spread = select(0.74 + 0.52 * t.z, 0.62 + 0.70 * t.z, species <= SP_PINE || plain);
    let grown = TREE_SIZE * sw(SW_VEG_SIZE) * s.a * tier * low_bank * mix(0.88, 1.10, g.a) * spread;
    let scale = min(grown, min(river_cap(xz), arm_cap(aue, t.z)) / max(hull.top, 0.3));
    // Breite Kronen: aus der Ferne zählt das Dach, nicht der Stamm.
    let broad = species == SP_BEECH || species == SP_MAPLE || species == SP_OAK;
    var width = select(1.06, 1.12, broad) * (0.80 + 0.4 * t.w);
    let needles = species <= SP_PINE;
    if (needles) {
        // Nadelholz: schlanke Überhälter neben breiten, niedrigen Nachbarn.
        width = mix(1.32, 0.74, clamp(t.z * 0.7 + t.w * 0.3, 0.0, 1.0));
    }
    // In der Aue ziehen sich Kronen zu Gruppen zusammen und lassen dazwischen Lücken:
    // gleicher Abstand überall läse sich als Pflanzung.
    let crowd = select(1.0, mix(0.55, 1.45, smoothstep(0.35, 0.65, veg_fbm(xz * 2.4, 211u))), plain);
    candidates[k] = Candidate(xz, hull.radius * scale * width * crowd, hull.radius * scale * (0.75 + 0.5 * r.w) + r.w * 1e-3,
        scale, pack_bits(mesh, q.x * 7.0 % 1.0, width * CLOSED, r.w), toned(tint_of(xz, hash4(c, 239u), g.a, species, s.r), floodplain_tone(aue)),
        select(0u, PLANT_COVERED, interior(xz)));
    atomicStore(&state[k], OPEN);
}

// Abstand, ab dem sich zwei Kronen vertragen: leichte Überlappung schließt das Dach.
const PACK: f32 = 0.42;

@compute @workgroup_size(8, 8)
fn cs_compete(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = grid_n(TREE_CELL);
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(n))) {
        return;
    }
    let k = u32(c.y * n + c.x);
    if (atomicLoad(&state[k]) != OPEN) {
        return;
    }
    let me = candidates[k];
    var wait = false;
    for (var y = -4; y <= 4; y++) {
        for (var x = -4; x <= 4; x++) {
            let o = c + vec2<i32>(x, y);
            if ((x == 0 && y == 0) || any(o < vec2<i32>(0)) || any(o >= vec2<i32>(n))) {
                continue;
            }
            let j = u32(o.y * n + o.x);
            let st = atomicLoad(&state[j]);
            if (st == NONE || st == DEAD) {
                continue;
            }
            let other = candidates[j];
            if (other.prio < me.prio || (other.prio == me.prio && j < k)
                || distance(other.xz, me.xz) > (other.radius + me.radius) * PACK) {
                continue;
            }
            if (st == ALIVE) {
                atomicStore(&state[k], DEAD);
                return;
            }
            wait = true;
        }
    }
    if (!wait) {
        atomicStore(&state[k], ALIVE);
    }
}

// Geschlossener Bestand: hier vertreten Körper die Einzelbäume; der Rand bleibt einzeln.
fn interior(xz: vec2<f32>) -> bool {
    let e = 0.13;
    let a = textureSampleLevel(site_tex, samp_linear, sim_uv(xz + vec2<f32>(e, 0.0)), 0.0).r;
    let b = textureSampleLevel(site_tex, samp_linear, sim_uv(xz - vec2<f32>(e, 0.0)), 0.0).r;
    let c = textureSampleLevel(site_tex, samp_linear, sim_uv(xz + vec2<f32>(0.0, e)), 0.0).r;
    let d = textureSampleLevel(site_tex, samp_linear, sim_uv(xz - vec2<f32>(0.0, e)), 0.0).r;
    return min(min(a, b), min(c, d)) > 0.5;
}

fn on_ground(xz: vec2<f32>) -> vec3<f32> {
    // Der Fuß steht auf der sichtbaren Fläche, nicht im Fels.
    return vec3<f32>(xz.x, textureSampleLevel(surface_top, samp_linear, sim_uv(xz), 0.0).r, xz.y);
}

fn append(p: Plant) {
    // Die Standort-Felder sind bilinear; an steiler Küste entscheidet der Fuß.
    if (p.pos.y < frame.grid.w) {
        return;
    }
    let i = atomicAdd(&counter[0], 1u);
    if (i < arrayLength(&plants)) {
        plants[i] = p;
    }
}

@compute @workgroup_size(8, 8)
fn cs_emit(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = grid_n(TREE_CELL);
    if (any(vec2<i32>(id.xy) >= vec2<i32>(n))) {
        return;
    }
    let k = id.y * u32(n) + id.x;
    if (atomicLoad(&state[k]) != ALIVE) {
        return;
    }
    let c = candidates[k];
    // Kleine und junge Bäume weichen dem wachsenden Kartensymbol zuerst.
    let small = 1.0 - smoothstep(0.05, 0.20, c.radius);
    let rank = clamp(hash4(vec2<i32>(id.xy), 241u).x * 0.75 + small * 0.25, 0.0, 1.0);
    append(Plant(on_ground(c.xz), c.scale, c.bits, pack_rank(rank), c.tint, c.extra));
}

// Steht ein Baum so nah, dass hier sein Stamm oder dichter Schatten ist? 0 frei … 1.
fn canopy_at(xz: vec2<f32>) -> f32 {
    let n = grid_n(TREE_CELL);
    let c = vec2<i32>(floor((xz - frame.field_rect.xy) / TREE_CELL));
    var shade = 0.0;
    for (var y = -4; y <= 4; y++) {
        for (var x = -4; x <= 4; x++) {
            let o = c + vec2<i32>(x, y);
            if (any(o < vec2<i32>(0)) || any(o >= vec2<i32>(n))) {
                continue;
            }
            let j = u32(o.y * n + o.x);
            if (atomicLoad(&state[j]) == ALIVE) {
                let t = candidates[j];
                shade = max(shade, 1.0 - smoothstep(0.55, 1.15, distance(t.xz, xz) / max(t.radius, 1e-3)));
            }
        }
    }
    return shade;
}

@compute @workgroup_size(8, 8)
fn cs_under(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = grid_n(UNDER_CELL);
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(n))) {
        return;
    }
    let r = hash4(c, 347u);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * UNDER_CELL;
    let uv = sim_uv(xz);
    if (any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    let q = hash4(c, 348u);
    if (q.x < g.g) {
        // Schilfgürtel; Maßstab über dem der Bäume, sonst verschwände er am Ufer. `tint` ist der
        // Ton der Spitzen, Wurzel-kodiert (tree.wgsl): helles, graues Oliv.
        let aue = floodplain_at(xz, AUE_CROWN_SPACING);
        let arm = max(aue.bed, aue.rim);
        let tone = vec3<f32>(0.142, 0.158, 0.078) * (0.80 + 0.40 * q.w);
        append(Plant(on_ground(xz), mix(0.58, 0.95, arm) * (0.65 + 0.7 * q.z), pack_bits(ground_mesh(GK_REED, q.y), r.w, 1.1 + 0.3 * arm, q.z), pack_rank(0.0),
            pack4x8unorm(vec4<f32>(sqrt(tone), 0.0)), PLANT_GROUND | PLANT_OWN_COLOR));
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let d = hash4(c, 351u);
    let old = s.r * smoothstep(0.45, 0.8, s.b);
    let wash = smoothstep(0.02, 0.05, w.r) * smoothstep(0.24, 0.12, w.r) * smoothstep(0.35, 0.05, g.b) * smoothstep(0.1, 0.3, w.a);
    if (d.x < old * 0.035 + wash * 0.03) {
        // Totholz im alten Bestand, Treibholz auf den Bänken.
        var kind = select(GK_LOG, GK_STUMP, d.y > 0.72);
        if (wash * 0.03 > old * 0.035) { kind = GK_DRIFTWOOD; }
        let n = surface_normal_lod(xz, surface_level(0.05));
        if (n.y > 0.75) {
            append(Plant(on_ground(xz), 0.42 * (0.7 + 0.6 * d.z), pack_bits(ground_mesh(kind, d.w), q.w, 1.0, 0.0), pack_rank(0.0),
                0x00808080u, PLANT_GROUND | PLANT_OWN_COLOR | pack_lean(n)));
            return;
        }
    }
    // Lücken im Bestand füllt die zweite Schicht: Jungbäume, bis das Dach schließt.
    let fill = s.r > 0.6 && r.z < 0.85;
    if (!fill && r.z >= g.r) {
        return;
    }
    let shade = canopy_at(xz);
    if (shade > select(q.x * 0.8, 0.60, fill)) {
        return;
    }
    let t = hash4(c, 349u);
    let u = smoothstep(0.22, 0.78, veg_fbm(xz * 2.3, 131u));
    var species = SP_SHRUB;
    var stage = min(1u + u32(q.y * 3.0), 3u);
    var scale = 0.34;
    let near_water = min(w.r, w.g) < 0.32 && w.a > 0.3;
    let aue = floodplain_at(xz, AUE_CROWN_SPACING);
    if (aue.on > 0.5) {
        // Gebüsch der Aue: Weiden, solange die Bank jung oder nass ist, sonst Weißdorn und Co.
        let young = aue.stage < 1.5 || aue.rim > 0.5 || aue.bed > 0.5;
        species = select(select(SP_SHRUB, SP_ALDER, q.w > 0.85), pick_scrub(xz, q.w), young);
        stage = 1u;
        if (fill) {
            species = pick_floodplain(aue, horst(xz, q.w), q.w);
            stage = select(1u, 2u, q.y > 0.6);
        }
        // Dieselbe Rechnung wie bei den Bäumen: Zielhöhe durch Höhe des Meshes.
        let top = max(hulls[flora_mesh(species, stage, 0u)].top, 0.2);
        scale = TREE_SIZE * select(scrub_height(aue) * (0.65 + 0.7 * veg_fbm(xz * 4.5, 213u)), 0.72 * floodplain_height(aue), fill) / top;
    } else if (fill) {
        species = pick_tree(s.g, g.a, select(0.0, 0.85, near_water), 0.4, s.a, horst(xz, q.w), q.w);
        stage = select(1u, 2u, q.y > 0.6);
        scale = TREE_SIZE * 0.72;
    } else if ((near_water || g.r > 0.45) && s.a > 0.75) {
        // Pioniere auf Kies und am Ufer: Weide, dazwischen Erle, Birke, Pappel.
        let v = u * 0.6 + q.w * 0.4;
        species = SP_WILLOW;
        if (v > 0.52) { species = SP_ALDER; }
        if (v > 0.68) { species = SP_BIRCH; }
        if (v > 0.80) { species = SP_POPLAR; }
        stage = select(1u, 0u, q.y < 0.55);
        scale = 0.33;
    } else if (s.a < 0.68 && u < 0.62) {
        species = SP_MOUNTAINPINE;
        scale = 0.36;
    } else if (s.r > 0.08 && q.z < 0.45) {
        // Jungwuchs der Nachbarbestände.
        species = pick_tree(s.g, g.a, 0.0, 0.1, s.a, u, q.w);
        stage = select(0u, 1u, q.y > 0.65);
        scale = 0.30;
    }
    let mesh = flora_mesh(species, stage, min(u32(t.y * f32(FLORA_VARIANTS)), FLORA_VARIANTS - 1u));
    let size = min(scale * sw(SW_VEG_SIZE) * mix(0.6, 1.0, s.a) * (0.65 + 0.7 * t.z), min(river_cap(xz), arm_cap(aue, t.w)) / max(hulls[mesh].top, 0.2));
    // Dickicht der Aue: ausladend, damit es schließt statt Punkte zu setzen.
    append(Plant(on_ground(xz), size, pack_bits(mesh, r.w, select(select(1.05, 1.40, aue.on > 0.5), 1.15, fill), t.x),
        pack_rank(0.55 + 0.45 * q.w), toned(tint_of(xz, hash4(c, 350u), g.a, species, s.r), select(vec3<f32>(1.0), floodplain_tone(aue), species != SP_SHRUB)),
        select(select(0u, PLANT_COVERED | PLANT_SCRUB, g.r > THICKET_MIN), select(0u, PLANT_COVERED, interior(xz)), fill)));
}

// Farbe eines Körpers: Laub der Art × Ton des Bestands, Wurzel-kodiert.
fn clump_tint(species: u32, xz: vec2<f32>, r: vec4<f32>, moist: f32, tone: vec3<f32>) -> u32 {
    // Ohne Herbst (r.z = 1): sonst stünden zehn Bäume auf einmal braun da.
    let t = unpack4x8unorm(tint_of(xz, vec4<f32>(r.xy, 1.0, r.w), moist, species, 1.0));
    let leaf = hulls[flora_mesh(species, 2u, 0u)].albedo.rgb;
    return pack4x8unorm(vec4<f32>(sqrt(clamp(leaf * t.rgb * tone * 2.0, vec3<f32>(0.0), vec3<f32>(1.0))), t.a));
}

@compute @workgroup_size(8, 8)
fn cs_clumps(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(grid_n(CLUMP_CELL)))) {
        return;
    }
    let r = hash4(c, 401u);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + 0.1 + 0.8 * r.xy) * CLUMP_CELL;
    let uv = sim_uv(xz);
    if (any(uv >= vec2<f32>(1.0)) || !interior(xz)) {
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let q = hash4(c, 402u);
    // Dieselben Horste wie die Einzelbäume darunter (cs_candidates).
    let u = horst(xz, q.x);
    let wet = (1.0 - smoothstep(0.18, 0.55, min(w.r, w.g))) * 0.85 * smoothstep(0.55, 0.8, s.a);
    let aue = floodplain_at(xz, AUE_CROWN_SPACING);
    var species = pick_tree(s.g, g.a, wet, s.b, s.a, u, q.y);
    if (aue.on > 0.5) { species = pick_floodplain(aue, u, q.y); } else if (coast_pine(w, u, q.y)) { species = SP_PINE; }
    var family = CLUMP_CLOUD;
    switch (species) {
        case SP_SPRUCE, SP_FIR, SP_LARCH: { family = CLUMP_SPIRE; }
        case SP_PINE: { family = CLUMP_UMBRELLA; }
        case SP_MOUNTAINPINE: { family = CLUMP_THICKET; }
        default: {}
    }
    let mesh = MESH_CLUMP + family * CLUMP_VARIANTS + min(u32(q.z * f32(CLUMP_VARIANTS)), CLUMP_VARIANTS - 1u);
    let scale = min(TREE_SIZE * sw(SW_VEG_SIZE) * s.a * mix(mix(0.62, 1.05, smoothstep(0.1, 0.8, s.b)), floodplain_height(aue), aue.on) * (0.9 + 0.2 * q.w), river_cap(xz));
    append(Plant(on_ground(xz), scale, pack_bits(mesh, r.w, 1.0 / max(s.a, 0.7) * 0.95, q.w), pack_rank(r.z),
        clump_tint(species, xz, hash4(c, 403u), g.a, floodplain_tone(aue)), PLANT_CLUMP | pack_lean(surface_normal_lod(xz, surface_level(0.3)))));
}

@compute @workgroup_size(8, 8)
fn cs_thickets(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(grid_n(THICKET_CELL)))) {
        return;
    }
    let r = hash4(c, 411u);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * THICKET_CELL;
    let uv = sim_uv(xz);
    if (any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    if (r.z >= smoothstep(THICKET_MIN, 0.55, g.r) || canopy_at(xz) > 0.5) {
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let q = hash4(c, 412u);
    var species = SP_SHRUB;
    if ((min(w.r, w.g) < 0.32 && w.a > 0.3 || g.r > 0.45) && s.a > 0.75) {
        species = select(SP_ALDER, SP_WILLOW, q.x < 0.6);
    } else if (s.a < 0.68) {
        species = SP_MOUNTAINPINE;
    }
    let aue = floodplain_at(xz, AUE_CROWN_SPACING);
    if (aue.on > 0.5) {
        species = select(SP_SHRUB, pick_scrub(xz, q.x), aue.stage < 1.5 || aue.rim > 0.5);
    }
    let mesh = MESH_CLUMP + CLUMP_THICKET * CLUMP_VARIANTS + min(u32(q.z * f32(CLUMP_VARIANTS)), CLUMP_VARIANTS - 1u);
    var scale = 0.34 * sw(SW_VEG_SIZE) * mix(0.7, 1.0, s.a) * (0.8 + 0.4 * q.w);
    var width = 0.9 + 0.3 * q.y;
    if (aue.on > 0.5) {
        // So hoch wie die Büsche, die der Körper vertritt (cs_under), bei gleicher Breite.
        let tall = min(TREE_SIZE * sw(SW_VEG_SIZE) * scrub_height(aue) * (0.75 + 0.5 * q.w), arm_cap(aue, q.w)) / hulls[mesh].top;
        width = clamp(width * scale / tall, 0.5, 1.5);
        scale = tall;
    }
    append(Plant(on_ground(xz), scale, pack_bits(mesh, r.w, width, q.w), pack_rank(q.w),
        clump_tint(species, xz, hash4(c, 413u), g.a, select(vec3<f32>(1.0), floodplain_tone(aue), species != SP_SHRUB)), PLANT_CLUMP | PLANT_SCRUB | pack_lean(surface_normal_lod(xz, surface_level(0.15)))));
}

@compute @workgroup_size(1)
fn cs_finish() {
    let n = min(atomicLoad(&counter[0]), arrayLength(&plants));
    atomicStore(&counter[0], n);
    atomicStore(&counter[1], n);
    atomicStore(&counter[4], (n + 255u) / 256u);
    atomicStore(&counter[5], 1u);
    atomicStore(&counter[6], 1u);
    atomicStore(&counter[8], 6u);   // Vertices je Quad
    atomicStore(&counter[9], n);
    atomicStore(&counter[10], 0u);
    atomicStore(&counter[11], 0u);
}
