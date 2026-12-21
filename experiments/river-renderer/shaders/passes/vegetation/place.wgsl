// Pflanzen setzen, einmal je neuem Stand, für die ganze Welt.
//
// 1. cs_candidates: je Zelle des Baum-Gitters ein verwackelter Kandidat; Art,
//    Alter und Größe aus den Standort-Feldern.
// 2. cs_compete: Konkurrenz um den Kronenraum. Wer größer ist, verdrängt, wer
//    ihm zu nahe steht (gieriges Blue-Noise mit veränderlichem Radius). Der
//    Fixpunkt ist eindeutig, hängt also nicht an der Reihenfolge der GPU.
// 3. cs_emit: Überlebende in den Pflanzen-Puffer.
// 4. cs_under: Gebüsch, Jungwuchs und Schilf auf einem feineren Gitter in die Lücken.
// 5. cs_finish: Zähler → indirekte Argumente.
#import "passes/vegetation/veg.wgsl"

struct Candidate {
    xz: vec2<f32>,
    radius: f32,    // Kronenraum in Welteinheiten
    prio: f32,
    scale: f32,
    bits: u32,
    tint: u32,
    pad: u32,
}

@group(3) @binding(0) var site_tex: texture_2d<f32>;
@group(3) @binding(1) var ground_tex: texture_2d<f32>;
@group(3) @binding(2) var shore: texture_2d<f32>;
@group(3) @binding(3) var<storage, read> hulls: array<Hull>;
@group(3) @binding(4) var<storage, read_write> candidates: array<Candidate>;
@group(3) @binding(5) var<storage, read_write> state: array<atomic<u32>>;
@group(3) @binding(6) var<storage, read_write> plants: array<Plant>;
// [0] Zahl der Pflanzen; [4..7] Dispatch der Auswahl; [8..12] Zeichnen des Kronenfelds.
@group(3) @binding(7) var<storage, read_write> counter: array<atomic<u32>>;

const TREE_CELL: f32 = 0.065;
const UNDER_CELL: f32 = 0.055;
// Reifer Baum (Mesh-Höhe 1) in Welteinheiten, also ~36 m.
const TREE_SIZE: f32 = 0.36;

const NONE: u32 = 0u;
const OPEN: u32 = 1u;
const ALIVE: u32 = 2u;
const DEAD: u32 = 3u;

fn grid_n(cell: f32) -> i32 {
    return i32(ceil(frame.field_rect.w / cell));
}

fn flora_mesh(species: u32, stage: u32, variant: u32) -> u32 {
    return (species * FLORA_STAGES + stage) * FLORA_VARIANTS + variant;
}

fn pack_bits(mesh: u32, yaw: f32, width: f32, phase: f32) -> u32 {
    return mesh | (u32(yaw * 255.99) << 8u) | (u32(clamp(width - 0.5, 0.0, 1.0) * 255.0) << 16u)
        | (u32(phase * 255.99) << 24u);
}

// Artwahl: `u` ist räumlich zusammenhängend (Horste), `v` je Baum.
fn pick_tree(conifer: f32, moist: f32, wet: f32, age: f32, stature: f32, u: f32, v: f32) -> u32 {
    if (wet > 0.0 && v < wet) {
        // Auwald: Weide jung, Erle nass, Pappel im alten Bestand, Birke am Rand.
        if (age < 0.22) { return select(SP_WILLOW, SP_ALDER, u > 0.70); }
        if (u < 0.40) { return SP_ALDER; }
        if (u < 0.56) { return SP_WILLOW; }
        if (u < 0.88) { return SP_POPLAR; }
        return SP_BIRCH;
    }
    // Nadelholz- und Laubholz-Horste mit schmaler Mischzone.
    let is_conifer = u * 0.72 + v * 0.28 < conifer;
    let w = fract(u * 7.31 + v * 0.35);
    if (is_conifer) {
        if (stature < 0.62) {
            // Kampfzone.
            if (w < 0.38) { return SP_LARCH; }
            if (w < 0.70) { return SP_SPRUCE; }
            return SP_MOUNTAINPINE;
        }
        if (moist < 0.32) {
            if (w < 0.34) { return SP_PINE; }
            return select(SP_SPRUCE, SP_LARCH, w > 0.84);
        }
        if (w < 0.56) { return SP_SPRUCE; }
        if (w < 0.80) { return SP_FIR; }
        if (w < 0.92) { return SP_LARCH; }
        return SP_PINE;
    }
    if (age < 0.2) { return select(SP_BIRCH, SP_MAPLE, w > 0.7); }
    if (moist < 0.38) {
        if (w < 0.44) { return SP_BIRCH; }
        if (w < 0.70) { return SP_MAPLE; }
        return select(SP_PINE, SP_BEECH, w > 0.80);
    }
    if (w < 0.52) { return SP_BEECH; }
    if (w < 0.78) { return SP_MAPLE; }
    return SP_BIRCH;
}

fn stage_of(age: f32) -> u32 {
    if (age < 0.16) { return 0u; }
    if (age < 0.46) { return 1u; }
    if (age < 0.88) { return 2u; }
    return 3u;
}

// Farbton je Bestand und je Baum; Faktor auf die Albedo, 0,5 = unverändert.
fn tint_of(xz: vec2<f32>, r: vec4<f32>, moist: f32, species: u32) -> u32 {
    let stand = fbm(xz * 0.8, 103u) - 0.5;
    let value = 0.74 + (r.x - 0.5) * 0.36 + stand * 0.30;
    let warm = (r.y - 0.5) * 0.22 + stand * 0.24 + (0.5 - moist) * 0.22;
    var c = vec3<f32>(0.86 + warm, 1.0 + warm * 0.25, 1.12 - warm * 0.7) * value;
    // Vereinzelt früher Herbst bei Laubholz, gehäuft auf trockenem Grund.
    let broad = species == SP_BIRCH || species == SP_MAPLE || species == SP_BEECH;
    if (broad && r.z < 0.012 + 0.10 * smoothstep(0.6, 0.75, fbm(xz * 1.1, 139u))) {
        c *= vec3<f32>(1.75, 1.0, 0.55);
    }
    // Laub der Bibliothek ist sehr gelb: tiefer und grüner, je Art verschieden stark.
    switch (species) {
        case SP_SPRUCE, SP_FIR: { c *= vec3<f32>(1.05, 1.10, 1.10); }
        case SP_PINE, SP_MOUNTAINPINE, SP_ALDER: { c *= vec3<f32>(1.20, 1.25, 1.05); }
        case SP_WILLOW: { c *= vec3<f32>(0.62, 0.74, 0.62); }
        case SP_LARCH: { c *= vec3<f32>(0.70, 0.90, 0.80); }
        case SP_MAPLE: { c *= vec3<f32>(0.56, 0.84, 0.95); }
        case SP_SHRUB: { c *= vec3<f32>(0.66, 0.84, 0.90); }
        case SP_BIRCH: { c *= vec3<f32>(0.66, 0.86, 0.90); }
        case SP_BEECH: { c *= vec3<f32>(0.80, 1.00, 0.95); }
        default: {}
    }
    return pack4x8unorm(vec4<f32>(c * 0.5, r.w));
}

@compute @workgroup_size(8, 8)
fn cs_candidates(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = grid_n(TREE_CELL);
    let c = vec2<i32>(id.xy);
    if (any(c >= vec2<i32>(n))) {
        return;
    }
    let k = u32(c.y * n + c.x);
    atomicStore(&state[k], NONE);
    let r = hash4(c, 236u);
    let xz = frame.field_rect.xy + (vec2<f32>(c) + r.xy) * TREE_CELL;
    let uv = sim_uv(xz);
    if (any(uv >= vec2<f32>(1.0))) {
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    if (r.z >= s.r) {
        return;
    }
    let g = textureSampleLevel(ground_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let q = hash4(c, 237u);
    let t = hash4(c, 238u);
    // Artenhorste ~60–100 m; das Rauschen auf Gleichverteilung gestreckt.
    let u = smoothstep(0.22, 0.78, fbm(xz * 1.35, 113u)) * 0.8 + q.x * 0.2;
    // Auwald: Saum am fließenden und stehenden Wasser, franst aus.
    let wet = (1.0 - smoothstep(0.18, 0.55, min(w.r, w.g) + (fbm(xz * 1.8, 127u) - 0.5) * 0.35)) * 0.85
        * smoothstep(0.15, 0.35, w.a) * smoothstep(0.55, 0.8, s.a);

    // Alter streut im Bestand: Überhälter und Nachwuchs.
    var age = clamp(s.b + (q.y - 0.5) * 0.45, 0.02, 1.0);
    if (q.z > 0.93) { age = min(age * 1.5 + 0.1, 1.0); }
    var species = pick_tree(s.g, g.a, wet, age, s.a, u, q.w);
    if (age > 0.62 && t.x < 0.012 + 0.03 * smoothstep(0.85, 0.6, s.a)) {
        species = SP_SNAG;
    }
    let stage = stage_of(age);
    let mesh = flora_mesh(species, stage, min(u32(t.y * f32(FLORA_VARIANTS)), FLORA_VARIANTS - 1u));
    let hull = hulls[mesh];
    let scale = TREE_SIZE * sw(SW_VEG_SIZE) * s.a * mix(0.88, 1.10, g.a) * (0.80 + 0.42 * t.z);
    // Im geschlossenen Bestand schmaler als frei stehend.
    let broad = species >= SP_BEECH && species <= SP_MAPLE;
    let width = mix(1.0, select(0.95, 0.74, broad), smoothstep(0.5, 0.95, s.r)) * (0.90 + 0.2 * t.w);
    candidates[k] = Candidate(xz, hull.radius * scale * width, hull.radius * scale * (0.75 + 0.5 * r.w) + r.w * 1e-3,
        scale, pack_bits(mesh, q.x * 7.0 % 1.0, width, r.w), tint_of(xz, hash4(c, 239u), g.a, species), 0u);
    atomicStore(&state[k], OPEN);
}

// Abstand, ab dem sich zwei Kronen vertragen: leichte Überlappung schließt das Dach.
const PACK: f32 = 0.55;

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
    append(Plant(vec3<f32>(c.xz.x, surface_height(c.xz), c.xz.y), c.scale, c.bits, rank, c.tint, 0.0));
}

// Steht ein Baum so nah, dass hier sein Stamm oder dichter Schatten ist? 0 frei … 1.
fn canopy_at(xz: vec2<f32>) -> f32 {
    let n = grid_n(TREE_CELL);
    let c = vec2<i32>(floor((xz - frame.field_rect.xy) / TREE_CELL));
    var shade = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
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
        let mesh = MESH_REED + min(u32(q.y * f32(REED_VARIANTS)), REED_VARIANTS - 1u);
        let v = 0.8 + 0.4 * q.w;
        append(Plant(vec3<f32>(xz.x, surface_height(xz), xz.y), 0.078 * (0.7 + 0.6 * q.z), pack_bits(mesh, r.w, 1.0, q.z),
            0.25 + 0.75 * r.z, pack4x8unorm(vec4<f32>(v * 0.52, v * 0.5, v * 0.45, 1.0)), 0.0));
        return;
    }
    if (r.z >= g.r) {
        return;
    }
    if (canopy_at(xz) > q.x * 0.8) {
        return;
    }
    let s = textureSampleLevel(site_tex, samp_linear, uv, 0.0);
    let w = textureSampleLevel(shore, samp_linear, uv, 0.0);
    let t = hash4(c, 349u);
    let u = smoothstep(0.22, 0.78, fbm(xz * 2.3, 131u));
    var species = SP_SHRUB;
    var stage = min(1u + u32(q.y * 3.0), 3u);
    var scale = 0.34;
    let near_water = min(w.r, w.g) < 0.32 && w.a > 0.3;
    if ((near_water || g.r > 0.45) && s.a > 0.75) {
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
    let size = scale * sw(SW_VEG_SIZE) * mix(0.6, 1.0, s.a) * (0.65 + 0.7 * t.z);
    append(Plant(vec3<f32>(xz.x, surface_height(xz), xz.y), size, pack_bits(mesh, r.w, 1.05, t.x),
        0.55 + 0.45 * q.w, tint_of(xz, hash4(c, 350u), g.a, species), 0.0));
}

@compute @workgroup_size(1)
fn cs_finish() {
    let n = min(atomicLoad(&counter[0]), arrayLength(&plants));
    atomicStore(&counter[0], n);
    atomicStore(&counter[4], (n + 255u) / 256u);
    atomicStore(&counter[5], 1u);
    atomicStore(&counter[6], 1u);
    atomicStore(&counter[8], 6u);   // Vertices je Quad
    atomicStore(&counter[9], n);
    atomicStore(&counter[10], 0u);
    atomicStore(&counter[11], 0u);
}
