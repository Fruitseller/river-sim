// Je Bild: Frustum, Kartensymbol und LOD-Wahl für alle Pflanzen, dann dicht
// gepackte Instanzlisten je Mesh × Stufe (zählen → Präfixsumme → schreiben).
// In Übergangszonen steht eine Pflanze in zwei Listen mit Gewicht w und 1 − w.
#import "passes/vegetation/veg_view.wgsl"

@group(3) @binding(0) var<storage, read> plants: array<Plant>;
@group(3) @binding(1) var<storage, read> hulls: array<Hull>;
@group(3) @binding(2) var<storage, read> templates: array<Template>;
@group(3) @binding(3) var<storage, read> plant_count: array<u32>;
@group(3) @binding(4) var<storage, read_write> counts: array<atomic<u32>>;
@group(3) @binding(5) var<storage, read_write> visible: array<u32>;
@group(3) @binding(6) var<storage, read_write> args: array<DrawArgs>;

// Untere Pixelhöhe der Stufen 0…2 (bezogen auf Mesh-Höhe 1 mal Skala).
const LOD_PX: vec3<f32> = vec3<f32>(100.0, 34.0, 8.0);
// Breite der Übergangszone als Verhältnis.
const FADE: f32 = 1.35;

struct Pick {
    lod: vec2<u32>,       // zweite Stufe = LODS, wenn keine
    weight: vec2<f32>,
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

fn pick(p: Plant) -> Pick {
    var none = Pick(vec2<u32>(LODS), vec2<f32>(0.0));
    let dist = distance(frame.camera_pos.xyz, p.pos);
    let size = p.scale * symbol_size(p.rank, dist);
    let hull = hulls[plant_mesh(p)];
    let reach = max(hull.top * 0.5, hull.radius) * 1.3 * size;
    if (size <= 0.0 || outside(p.pos + vec3<f32>(0.0, 0.5 * hull.top * size, 0.0), reach)) {
        return none;
    }
    // Höhe in Pixeln; niedrige Meshes (Sträucher) zählen nach ihrer Breite mit.
    let unit = size * veg_pixels(dist);
    let px = unit * max(hull.top, hull.radius * 1.6);
    if (px < 0.7) {
        return none;
    }
    let bias = max(sw(SW_VEG_LOD), 0.01);
    for (var l = 0u; l < 3u; l++) {
        let edge = LOD_PX[l] / bias;
        if (px >= edge * FADE) {
            return Pick(vec2<u32>(l, LODS), vec2<f32>(1.0, 0.0));
        }
        if (px > edge) {
            if (!sw_on(SW_VEG_FADE)) {
                return Pick(vec2<u32>(select(l + 1u, l, px > edge * sqrt(FADE)), LODS), vec2<f32>(1.0, 0.0));
            }
            let w = (px - edge) / (edge * (FADE - 1.0));
            return Pick(vec2<u32>(l, l + 1u), vec2<f32>(w, 1.0 - w));
        }
    }
    return Pick(vec2<u32>(3u, LODS), vec2<f32>(1.0, 0.0));
}

@compute @workgroup_size(64)
fn cs_clear(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < arrayLength(&counts)) {
        atomicStore(&counts[id.x], 0u);
    }
}

@compute @workgroup_size(256)
fn cs_count(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= plant_count[0]) {
        return;
    }
    let p = plants[id.x];
    let c = pick(p);
    for (var k = 0u; k < 2u; k++) {
        if (c.lod[k] < LODS) {
            atomicAdd(&counts[plant_mesh(p) * LODS + c.lod[k]], 1u);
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
    if (id.x >= plant_count[0]) {
        return;
    }
    let p = plants[id.x];
    let c = pick(p);
    for (var k = 0u; k < 2u; k++) {
        if (c.lod[k] < LODS) {
            let i = atomicAdd(&counts[plant_mesh(p) * LODS + c.lod[k]], 1u);
            if (i < arrayLength(&visible)) {
                visible[i] = id.x | (u32(round(c.weight[k] * 255.0)) << 24u);
            }
        }
    }
}
