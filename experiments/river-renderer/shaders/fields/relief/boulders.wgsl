// Blöcke setzen: einmal je neuem Stand, ortsfest, für die ganze Welt. Wo sie
// liegen, folgt aus Vorgängen, die die Sim kennt:
//   Halde    Schuttfeld der Synthese; unten grob, weil große Blöcke am weitesten rollen
//   Sturz    Haufen am Wandfuß unter Rinnen (`rockfall`, dasselbe Feld wie der Schutt)
//   Bach     Riffel und Weißwasser im Bett, Blockwerk in steilen Läufen, gerundet
//   Küste    Brandungssaum unter Felsküste
//   Haufen   fertige Gruppen, nach Wasser und Hang ausgerichtet: Blockstufe in der
//            Schnelle, Anbruch am Prallhang, Kies am Bankkopf, Blöcke und Geröll am
//            Strand, Geröllzunge auf dem Schwemmkegel
// Das Gestein (Form und Ton) ist das der Wand darüber (`sim_lithProvince`).
#import "fields/relief/material.wgsl"
#import "common/octa.wgsl"
#import "generated/lithos.wgsl"

struct Boulder {
    pos: vec3<f32>,
    scale: f32,
    normal: u32,    // Achse nach oben, oktaedrisch 2×snorm16
    mesh: u32,      // Mesh 0–15, Drehung 16–31
    tone: u32,      // √Albedo rgb8
    level: f32,     // Wasserspiegel, der den Stein nässt (Welt-Y)
}

@group(3) @binding(33) var i_disp: texture_2d<f32>;
@group(3) @binding(40) var<storage, read_write> boulders: array<Boulder>;
// 0 Zahl, 4–6 Arbeitsgruppen der Auswahl.
@group(3) @binding(41) var<storage, read_write> boulder_count: array<atomic<u32>, 8>;
// Je Kandidat sein Block + 1, 0 = keiner. So findet der nächste Stand, was schon lag.
@group(3) @binding(42) var<storage, read_write> slots: array<u32>;
// Dasselbe vom Vorgänger, dazu seine Höhe; ohne ihn Platzhalter.
@group(3) @binding(43) var<storage, read> old_slots: array<u32>;
@group(3) @binding(44) var<storage, read> old_boulders: array<Boulder>;
@group(3) @binding(45) var old_height: texture_2d<f32>;
// Zu jedem Block, wie er im vorigen Stand lag: Gezeichnet wird ein Übergang von hier nach dort.
@group(3) @binding(46) var<storage, read_write> boulders_was: array<Boulder>;

// Raster der Kandidaten je Größenklasse (Welteinheiten), zuletzt die Haufen, und Größe der Blöcke.
// Die Zahl fällt etwa mit dem Quadrat der Größe: wenige große, viele kleine.
const CELLS: array<f32, 5> = array<f32, 5>(0.70, 0.30, 0.13, 0.060, 0.42);
const PILES: i32 = 4;
const SIZE_LO: array<f32, 4> = array<f32, 4>(0.22, 0.10, 0.050, 0.022);
const SIZE_HI: array<f32, 4> = array<f32, 4>(0.55, 0.22, 0.100, 0.050);

@compute @workgroup_size(1)
fn cs_clear() {
    for (var k = 0; k < 8; k++) {
        atomicStore(&boulder_count[k], 0u);
    }
}

// Kein Wasser in der Nähe.
const DRY: f32 = -100.0;

fn pack_tone(c: vec3<f32>) -> u32 {
    return pack4x8unorm(vec4<f32>(sqrt(c), 0.0));
}

fn cells_in(class_: i32) -> u32 {
    return u32(ceil(frame.field_rect.w / CELLS[class_]));
}

// Laufende Nummer eines Kandidaten, in jedem Stand dieselbe.
fn candidate(cell: vec2<u32>, class_: i32) -> u32 {
    var first = 0u;
    for (var k = 0; k < class_; k++) {
        first += cells_in(k) * cells_in(k);
    }
    return first + cell.y * cells_in(class_) + cell.x;
}

fn has_old() -> bool {
    return arrayLength(&old_slots) == arrayLength(&slots);
}

fn append(was: Boulder, b: Boulder) -> u32 {
    let k = atomicAdd(&boulder_count[0], 1u);
    if (k >= arrayLength(&boulders)) {
        return 0u;
    }
    boulders[k] = b;
    boulders_was[k] = was;
    return k + 1u;
}

// Der Block im Boden: Größe null, die Mitte so tief, wie er steckt.
fn buried(b: Boulder) -> Boulder {
    var none = b;
    none.pos.y -= 0.35 * b.scale;
    none.scale = 0.0;
    return none;
}

// Wie der Block des Vorgängers an diesem Platz lag. Seine Höhe rechnet ab jetzt gegen das neue
// Gelände, wie `lift_at` es verschiebt.
fn before(at: u32) -> Boulder {
    var b = old_boulders[old_slots[at] - 1u];
    b.pos.y += surface_height(b.pos.xz) - textureSampleLevel(old_height, samp_linear, sim_uv(b.pos.xz), 0.0).r;
    return b;
}

fn put(at: u32, b: Boulder) {
    if (!has_old()) {
        slots[at] = append(b, b);
        return;
    }
    var was = buried(b);
    if (old_slots[at] != 0u) {
        let old = before(at);
        if (((old.mesh ^ b.mesh) & 0xffffu) == 0u) {
            was = old;
        } else {
            append(old, buried(old));
        }
    }
    slots[at] = append(was, b);
}

// Hier lag beim Vorgänger ein Block, jetzt keiner mehr: er sinkt ein.
fn leave(at: u32) {
    if (has_old() && old_slots[at] != 0u) {
        let old = before(at);
        append(old, buried(old));
    }
}

fn place(cell: vec2<u32>, class_: i32) -> bool {
    let h = hash23(vec2<i32>(cell), 4711 + class_);
    let u = hash23(vec2<i32>(cell), 9973 + class_);
    let xz = frame.field_rect.xy + (vec2<f32>(cell) + 0.1 + 0.8 * h.xy) * CELLS[class_];
    let uv = sim_uv(xz);
    if (any(uv < vec2<f32>(0.002)) || any(uv > vec2<f32>(0.998))) {
        return false;
    }
    let y = surface_height(xz);
    let over_sea = y - frame.grid.w;
    if (over_sea < -0.25) {
        return false;
    }
    let maps = textureSampleLevel(f_maps, samp_linear, uv, 0.0);
    let grad = smooth_grad(xz);
    let slope = length(grad);
    let disp = textureSampleLevel(i_disp, samp_linear, uv, 0.0);
    // In der Wand liegt nichts.
    if (slope > 1.25 || disp.w > 0.6) {
        return false;
    }
    let site = rock_site(xz);
    let massive = smoothstep(0.1, 0.4, site.province);
    let c = channel_at(xz);
    let flow = flow_at(xz);
    let in_bed = flow.w > 1e-3 && c.shore < 0.05;

    // Halde.
    let coarse = select(smoothstep(0.35, 0.9, maps.a), smoothstep(0.9, 0.2, maps.a), class_ >= 3);
    var share = array<f32, 4>(0.35, 0.60, 0.80, 0.95);
    var chance = maps.g * mix(0.04, 0.35, coarse) * share[class_];
    // Sturzhaufen: große nur in der Mitte, kleine streuen darüber hinaus.
    let fallen = rockfall(xz, grad, maps.g);
    chance = max(chance, share[class_] * pow(fallen, select(1.0, 2.0, class_ < 2)));
    // Steilwand ein Stück hangauf.
    let up = xz + grad / max(slope, 0.05) * 0.45;
    let above = textureSampleLevel(i_disp, samp_linear, sim_uv(up), 2.0).w * smoothstep(0.9, 2.0, length(smooth_grad(up)));
    // Die größten nur unter einer Wand, nie auf einer Kuppe.
    if (class_ == 0) {
        chance *= smoothstep(0.2, 0.5, above);
    }
    // Hochlage: verstreuter Frostschutt am Rand des Schnees, nicht auf ihm.
    let white = field(f_surface, uv).b;
    chance *= 1.0 - 0.85 * smoothstep(0.25, 0.55, white);
    chance = max(chance, select(0.10, 0.0, class_ == 0) * smoothstep(0.02, 0.12, white) * smoothstep(0.45, 0.20, white) * smoothstep(0.55, 0.75, cloud(xz * 0.9 + 3.0, 0.9)));
    var round_ = 0.0;
    if (in_bed) {
        // Im Bett nur, was die Strömung nicht wegträgt: Riffel, Schnellen, steile Bäche.
        let rapid = max(smoothstep(0.15, 0.6, flow.z), 0.5 * smoothstep(0.6, 0.95, c.riffle));
        chance = rapid * select(0.45, 0.20, class_ < 2) * step(SIZE_LO[class_], 1.4 * flow.w + 0.02);
        round_ = 1.0;
    } else if (flow.w > 1e-3 && c.shore < 0.05 + 0.9 * flow.w * smoothstep(0.1, -0.5, c.side)) {
        // Ufer: Steine in Nestern, am Prallhang als Saum aus dem Anriss, auf der
        // Kiesbank am dichtesten am Bankkopf (Riffel) und zum Wasser hin.
        let nest = smoothstep(0.42, 0.60, cloud(xz * 1.6 + 29.0, 1.6));
        let outer = smoothstep(0.1, 0.5, c.side);
        let head = 0.35 + 0.65 * c.riffle;
        chance = nest * mix(0.30 * head * exp(-c.shore / max(0.5 * flow.w, 0.02)), 0.50, outer);
        chance *= select(1.0, 0.25, class_ < 2) * step(SIZE_LO[class_], 0.9 * flow.w + 0.02);
        round_ = mix(1.0, 0.6, outer);
    } else if (over_sea < 0.14) {
        // Felsküste: Fels in Reichweite, kein Sandstrand.
        let rocky = max(above, field(f_surface, uv).g) * (1.0 - smoothstep(0.02, 0.15, beach_supply(xz))) * (1.0 - delta_sand(xz));
        chance = rocky * min(1.6 * share[class_], 0.75);
        round_ = 0.6;
    }
    if (h.z >= chance) {
        return false;
    }

    let rank = u.x * u.x * u.x;
    let size = mix(SIZE_LO[class_], SIZE_HI[class_], rank);
    // Gesteinsart → Form; Rundung aus dem Weg, den der Block genommen hat.
    let variant = u32(u.y * (f32(LITHOS_VARIANTS) - 0.001));
    var mesh = LITHOS_TALUS + variant;
    if (round_ > 0.8) {
        mesh = LITHOS_RIVER + variant;
    } else if (round_ > 0.3) {
        mesh = LITHOS_WORN + variant;
    } else if (u.z < 0.30 && massive < 0.5) {
        // Nur wenige Stücke zeigen noch die Bank, aus der sie kommen.
        mesh = select(LITHOS_SLATE, LITHOS_BEDDED, site.province > -0.45) + variant;
    }
    // Lage: Sturzblöcke bleiben liegen, wie sie fallen, gekippt um die eigene
    // Mitte und bis zur Hälfte im Boden; Gerundetes liegt flach.
    let lie_n = normalize(vec3<f32>(-grad.x, 1.0, -grad.y));
    let tumble = select(1.5, 0.35, round_ > 0.3 || u.z < 0.30);
    var n = normalize(mix(lie_n, vec3<f32>(0.0, 1.0, 0.0), 0.35) + (hash23(vec2<i32>(cell), 77).xyz - 0.5) * tumble);
    n = normalize(vec3<f32>(n.x, max(n.y, 0.15), n.z));
    const HALF_HEIGHT: f32 = 0.28;
    let sink = select(mix(0.08, 0.30, h.x), 0.10 + 0.12 * u.z, round_ > 0.3);
    let pos = vec3<f32>(xz.x, y, xz.y) + disp.xyz + (lie_n * (HALF_HEIGHT - sink) - n * HALF_HEIGHT) * size;
    var tone = rock_tone(pos, site, 0.35 + 0.5 * h.y) * mix(0.66, 0.92, u.z);
    let level = select(DRY, max(c.level, frame.grid.w), c.shore < 0.08 || over_sea < 0.14);
    put(candidate(cell, class_), Boulder(pos, size, pack2x16snorm(octa_encode(n)), mesh | (u32(h.x * 7919.0 * 65535.0) << 16u), pack_tone(tone), level));
    return true;
}

// Ein Kandidat: setzen oder den des Vorgängers wegräumen.
fn settle_cell(cell: vec2<u32>, class_: i32) {
    if (any(cell >= vec2<u32>(cells_in(class_)))) {
        return;
    }
    var lies = false;
    if (class_ == PILES) {
        lies = pile(cell);
    } else {
        lies = place(cell, class_);
    }
    if (!lies) {
        leave(candidate(cell, class_));
    }
}

@compute @workgroup_size(8, 8)
fn cs_place_huge(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_cell(id.xy, 0);
}

@compute @workgroup_size(8, 8)
fn cs_place_large(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_cell(id.xy, 1);
}

@compute @workgroup_size(8, 8)
fn cs_place_medium(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_cell(id.xy, 2);
}

@compute @workgroup_size(8, 8)
fn cs_place_small(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_cell(id.xy, 3);
}

// Drehung (obere 16 Bit von `mesh`), die +X des Meshes nach `d` legt.
fn heading(d: vec2<f32>) -> u32 {
    return u32(fract(atan2(-d.y, d.x) / 6.2831853 + 1.0) * 65535.0) << 16u;
}

// Richtung vom Wasser weg.
fn landward(xz: vec2<f32>) -> vec2<f32> {
    let e = 0.06;
    let g = vec2<f32>(channel_at(xz + vec2<f32>(e, 0.0)).shore - channel_at(xz - vec2<f32>(e, 0.0)).shore,
                      channel_at(xz + vec2<f32>(0.0, e)).shore - channel_at(xz - vec2<f32>(0.0, e)).shore);
    return g / max(length(g), 1e-4);
}

fn pile(cell: vec2<u32>) -> bool {
    let h = hash23(vec2<i32>(cell), 4801);
    let u = hash23(vec2<i32>(cell), 9907);
    var xz = frame.field_rect.xy + (vec2<f32>(cell) + 0.1 + 0.8 * h.xy) * CELLS[PILES];
    let uv = sim_uv(xz);
    if (any(uv < vec2<f32>(0.005)) || any(uv > vec2<f32>(0.995))) {
        return false;
    }
    let over_sea = surface_height(xz) - frame.grid.w;
    let grad = smooth_grad(xz);
    let slope = length(grad);
    if (over_sea < -0.12 || slope > 0.9) {
        return false;
    }
    let down = -grad / max(slope, 1e-3);
    let up = xz - down * 0.45;
    let wall = textureSampleLevel(i_disp, samp_linear, sim_uv(up), 2.0).w * smoothstep(0.9, 2.0, length(smooth_grad(up)));
    let nest = smoothstep(0.42, 0.58, cloud(xz * 1.1 + 47.0, 1.1));
    let c = channel_at(xz);
    let flow = flow_at(xz);
    let along = flow.xy / max(length(flow.xy), 1e-4);
    let supply = beach_supply(xz);

    var mesh = LITHOS_FAN;
    var size = mix(0.35, 0.80, u.x);
    var dir = down;
    var level = DRY;
    var round_ = 0.0;
    var chance = 0.0;
    if (flow.w > 0.06 && c.shore < 0.9 * flow.w) {
        level = c.level;
        let land = landward(xz);
        if (c.shore < 0.0) {
            // Blockstufe quer in der Schnelle, auf der Mittellinie.
            xz -= land * (c.shore + flow.w);
            mesh = LITHOS_STEP;
            size = 2.2 * flow.w;
            dir = along;
            chance = 0.6 * smoothstep(0.15, 0.6, flow.z) * smoothstep(0.32, 0.22, flow.w);
        } else if (c.side > 0.3) {
            // Anbruch am Prallhang, Fuß im Wasser.
            mesh = LITHOS_SLUMP;
            size = mix(0.7, 1.4, u.x) * flow.w;
            xz -= land * (c.shore - 0.18 * size);
            dir = -land;
            chance = 0.6 * nest * smoothstep(0.3, 0.6, c.side);
        } else {
            // Kies auf der Bank, am dichtesten am Bankkopf.
            mesh = LITHOS_BAR;
            // Steine in der Größe des Kieses ringsum, nicht als Fremdkörper darauf.
            size = mix(0.28, 0.60, u.x) * flow.w;
            dir = along;
            round_ = 1.0;
            chance = mix(0.35, 0.85, c.riffle) * (1.0 - smoothstep(0.5, 0.9, bar_position(c, flow.w))) * smoothstep(0.0, -0.3, c.side);
        }
    } else if (over_sea < 0.14) {
        level = frame.grid.w;
        round_ = 1.0;
        let rocky = max(wall, field(f_surface, uv).g) * (1.0 - smoothstep(0.03, 0.15, supply)) * (1.0 - delta_sand(xz));
        if (u.y < rocky) {
            mesh = LITHOS_SURF;
            round_ = 0.0;
            chance = 0.6 * rocky;
        } else {
            // Geröllstrand: wo die Sim wenig Sand bringt.
            mesh = LITHOS_SHINGLE;
            size *= 0.6;
            chance = 0.6 * nest * smoothstep(0.02, 0.08, supply) * smoothstep(0.35, 0.15, supply) * step(0.0, over_sea);
        }
    } else {
        // Geröllzunge, wo eine Rinne aus der Wand auf flacheren Hang kommt.
        let maps = textureSampleLevel(f_maps, samp_linear, uv, 0.0);
        chance = 0.7 * smoothstep(0.32, 0.55, maps.r) * smoothstep(0.12, 0.25, slope) * smoothstep(0.2, 0.7, wall);
    }
    if (h.z >= chance || size < 0.06) {
        return false;
    }
    let site = rock_site(xz);
    let n = normalize(vec3<f32>(-grad.x, 1.1, -grad.y));
    let pos = vec3<f32>(xz.x, surface_height(xz), xz.y) + textureSampleLevel(i_disp, samp_linear, sim_uv(xz), 0.0).xyz;
    let tone = mix(rock_tone(pos, site, 0.35 + 0.4 * h.y) * 0.85, vec3<f32>(0.255, 0.240, 0.212), 0.7 * round_);
    put(candidate(cell, PILES), Boulder(pos, size, pack2x16snorm(octa_encode(n)), (mesh + u32(u.z * 2.999)) | heading(dir), pack_tone(tone), level));
    return true;
}

@compute @workgroup_size(8, 8)
fn cs_place_piles(@builtin(global_invocation_id) id: vec3<u32>) {
    settle_cell(id.xy, PILES);
}

@compute @workgroup_size(1)
fn cs_finish() {
    let n = min(atomicLoad(&boulder_count[0]), arrayLength(&boulders));
    atomicStore(&boulder_count[0], n);
    atomicStore(&boulder_count[4], (n + 255u) / 256u);
    atomicStore(&boulder_count[5], 1u);
    atomicStore(&boulder_count[6], 1u);
}
