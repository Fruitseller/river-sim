// Alter gegen neuer Bestand, einmal nach dem Setzen, wenn ein Stand auf einen anderen folgt.
// Jede Pflanze hat ihren festen Platz: xz ist in zwei Ständen bitgleich. Eine Hash-Tabelle
// über den Platz sagt deshalb für Bäume, Büsche, Schilf und Körper gleichermaßen, was bleibt,
// dazukommt und wegfällt. Beim Ausgleiten (`frame.settle`) stehen die einen still, die anderen
// wachsen oder schrumpfen (`settle_scale`, veg.wgsl).
//
// 1. cs_old: alte Pflanzen in die Tabelle.
// 2. cs_new: neue suchen sich darin; wer sich nicht findet, ist neu.
// 3. cs_gone: alte, die niemand fand, hinten an den neuen Bestand anhängen.
// Danach noch einmal cs_finish (place.wgsl): die Zähler sind gewachsen.
#import "passes/vegetation/veg.wgsl"
#import "passes/vegetation/memory.wgsl"

@group(3) @binding(0) var<storage, read_write> plants: array<Plant>;
@group(3) @binding(1) var<storage, read_write> counter: array<atomic<u32>>;
@group(3) @binding(2) var<storage, read> old_plants: array<Plant>;
@group(3) @binding(3) var<storage, read> old_counter: array<u32>;
// Nummer der alten Pflanze + 1, 0 = frei; FOUND, sobald eine neue sie gefunden hat.
@group(3) @binding(4) var<storage, read_write> table: array<atomic<u32>>;
@group(3) @binding(5) var<storage, read> counted: array<u32>;   // derselbe Puffer wie `counter`, nur lesend
@group(3) @binding(6) var surface_top: texture_2d<f32>;
@group(3) @binding(7) var lift_then: texture_2d<f32>;    // V und Wasserspiegel des Vorgängers
@group(3) @binding(8) var level_then: texture_2d<f32>;
@group(3) @binding(9) var heights_before: texture_2d<f32>;   // Sim-Höhe des Stands vor ihm

const FOUND: u32 = 0x80000000u;
const PROBES: u32 = 64u;

fn first_slot(xz: vec2<f32>) -> u32 {
    let b = bitcast<vec2<u32>>(xz);
    var h = b.x * 1664525u ^ (b.y * 2654435761u + 1013904223u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    return h ^ (h >> 13u);
}

// Die alte Pflanze an diesem Platz: ihr Fach in der Tabelle, sonst ~0.
fn find(xz: vec2<f32>) -> u32 {
    let size = arrayLength(&table);
    let start = first_slot(xz);
    for (var k = 0u; k < PROBES; k++) {
        let slot = (start + k) % size;
        let v = atomicLoad(&table[slot]) & ~FOUND;
        if (v == 0u) {
            break;
        }
        if (all(old_plants[v - 1u].pos.xz == xz)) {
            return slot;
        }
    }
    return ~0u;
}

// So groß stand die alte Pflanze zuletzt da, wie `placed` (cull.wgsl): Was ein Strich schon geräumt
// hat, taucht beim Tausch nicht wieder auf.
fn shown_scale(p: Plant) -> f32 {
    if (!sw_on(SW_LIFT)) {
        return p.scale;
    }
    let uv = sim_uv(p.pos.xz);
    // Der alte Stand kann selbst noch gleiten; beim Tausch ist er damit fertig.
    let lift = textureSampleLevel(lift_then, samp_linear, uv, 0.0);
    let dug = without_glide(lift, heights_then, heights_before, p.pos.xz, memory.left);
    let foot = p.pos.y + lift.x + memory.left * foot_of(p);
    return p.scale * standing(p, foot, lift, dug, textureSampleLevel(level_then, samp_linear, uv, 0.0).r);
}

// Fuß `old` im vorigen Stand gegen `now` in diesem, jeweils über der Sim-Höhe.
fn foot_rest(xz: vec2<f32>, old: f32, now: f32) -> f32 {
    let uv = sim_uv(xz);
    let sim = textureSampleLevel(heights_then, samp_linear, uv, 0.0).r - textureSampleLevel(heights_now, samp_linear, uv, 0.0).r;
    return old - now - sim * frame.world.x;
}

fn old_stands(i: u32) -> bool {
    return i < min(old_counter[0], arrayLength(&old_plants)) && settle_role(old_plants[i].extra) != SETTLE_GONE;
}

@compute @workgroup_size(256)
fn cs_old(@builtin(global_invocation_id) id: vec3<u32>) {
    if (!old_stands(id.x)) {
        return;
    }
    let size = arrayLength(&table);
    let start = first_slot(old_plants[id.x].pos.xz);
    for (var k = 0u; k < PROBES; k++) {
        let slot = (start + k) % size;
        loop {
            let r = atomicCompareExchangeWeak(&table[slot], 0u, id.x + 1u);
            if (r.exchanged) {
                return;
            }
            // Darf auch bei freiem Fach fehlschlagen: dann noch einmal.
            if (r.old_value != 0u) {
                break;
            }
        }
    }
}

// Farbe, zum Anteil `fresh` erneuert; gewürfelt gerundet, sonst ginge ein kleiner Schritt in
// 8 Bit verloren.
fn slow_tint(old: u32, now: u32, fresh: f32, index: u32) -> u32 {
    if (fresh >= 1.0) {
        return now;
    }
    let dice = 0.99 * (hash4(vec2<i32>(i32(index), 0), 311u ^ memory.salt) - 0.5) / 255.0;
    return pack4x8unorm(mix(unpack4x8unorm(old), unpack4x8unorm(now), fresh) + dice);
}

@compute @workgroup_size(256)
fn cs_new(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= counted[0]) {
        return;
    }
    var p = plants[id.x];
    let slot = find(p.pos.xz);
    var role = SETTLE_NEW;
    var was_covered = false;
    if (slot != ~0u) {
        let old = old_plants[(atomicLoad(&table[slot]) & ~FOUND) - 1u];
        // Anderes Mesh (Art, Alter): das alte schrumpft, das neue wächst.
        if (plant_mesh(old) == plant_mesh(p)) {
            atomicOr(&table[slot], FOUND);
            // Auch die Größe ändert sich nur so schnell, wie der Bestand sich erneuert: Alter der
            // Bank, Wälle und Uferabstand schwanken von Stand zu Stand, ein Busch nicht.
            let fresh = renewal(p.pos.xz);
            p.scale = mix(old.scale, p.scale, fresh);
            p.tint = slow_tint(old.tint, p.tint, fresh, id.x);
            p.rank = with_foot(p.rank, foot_rest(p.pos.xz, old.pos.y, p.pos.y));
            was_covered = (old.extra & PLANT_COVERED) != 0u;
            let ratio = shown_scale(old) / max(p.scale, 1e-6);
            role = select(settle_resized(ratio), SETTLE_NEW, ratio < 0.05);
        }
    }
    // Wer keinen Vorgänger hat, war auch nicht anders vertreten.
    var flags = p.extra & 0x7fffffu;
    if (role != SETTLE_NEW) {
        flags |= select(0u, PLANT_WAS_COVERED, was_covered);
    } else {
        flags |= select(0u, PLANT_WAS_COVERED, (p.extra & PLANT_COVERED) != 0u);
    }
    plants[id.x].scale = p.scale;
    plants[id.x].rank = p.rank;
    plants[id.x].tint = p.tint;
    plants[id.x].extra = flags | (role << 24u);
}

@compute @workgroup_size(256)
fn cs_gone(@builtin(global_invocation_id) id: vec3<u32>) {
    if (!old_stands(id.x)) {
        return;
    }
    var p = old_plants[id.x];
    let slot = find(p.pos.xz);
    // Ohne Fach (Tabelle voll) verschwindet sie sofort.
    if (slot == ~0u || (atomicLoad(&table[slot]) & FOUND) != 0u) {
        return;
    }
    p.scale = shown_scale(p);
    if (p.scale <= 0.0) {
        return;
    }
    let foot = p.pos.y;
    p.pos.y = textureSampleLevel(surface_top, samp_linear, sim_uv(p.pos.xz), 0.0).r;
    p.rank = with_foot(p.rank, foot_rest(p.pos.xz, foot, p.pos.y));
    p.extra = (p.extra & 0x7fffffu) | select(0u, PLANT_WAS_COVERED, (p.extra & PLANT_COVERED) != 0u) | (SETTLE_GONE << 24u);
    let i = atomicAdd(&counter[0], 1u);
    if (i < arrayLength(&plants)) {
        plants[i] = p;
    }
}
