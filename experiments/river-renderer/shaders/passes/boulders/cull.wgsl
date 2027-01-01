// Je Bild: Frustum und LOD aller Blöcke, dicht gepackte Listen je Mesh × Stufe
// (zählen → Präfixsumme → schreiben), wie passes/vegetation/cull.wgsl.
#import "passes/boulders/common.wgsl"
#import "common/lift.wgsl"

struct DrawArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

@group(3) @binding(0) var<storage, read> boulders: array<Boulder>;
@group(3) @binding(1) var<storage, read> boulder_count: array<u32>;
@group(3) @binding(2) var<storage, read> meshes: array<Mesh>;
@group(3) @binding(3) var<storage, read> boulders_was: array<Boulder>;
@group(3) @binding(4) var<storage, read_write> counts: array<atomic<u32>>;
@group(3) @binding(5) var<storage, read_write> visible: array<u32>;
@group(3) @binding(6) var<storage, read_write> args: array<DrawArgs>;
// Je Platz in `visible`: V jetzt und im Vorbild. Einmal je Block, er steht starr.
@group(3) @binding(7) var<storage, read_write> lifts: array<vec2<f32>>;

// Größe in Pixeln, ab der eine Stufe gilt; darunter die nächste. Unter LAST weg.
const LOD_PX: vec3<f32> = vec3<f32>(70.0, 24.0, 9.0);
// Haufen: 20 bis 40 Körper in einem Mesh.
const PILE_PX: vec3<f32> = vec3<f32>(220.0, 110.0, 40.0);
const LAST_PX: f32 = 1.6;

fn placed(k: u32) -> vec4<f32> {
    if (gliding()) {
        return boulder_place(boulders[k], boulders_was[k], settle_at(boulders[k].pos.xz).x);
    }
    return vec4<f32>(boulders[k].pos, boulders[k].scale);
}

// Liegt der Block sicher außerhalb des Bilds oder ist zu klein? Mit allem, was der Übergang an ihm noch verschieben kann:
// Die Uhr und den Boden unter ihm liest `bucket` erst danach.
fn hopeless(k: u32) -> bool {
    let b = boulders[k];
    var mid = b.pos;
    var scale = b.scale;
    var slack = frame.sun_dir.w;
    if (gliding()) {
        let was = boulders_was[k];
        mid = 0.5 * (b.pos + was.pos);
        scale = max(scale, was.scale);
        slack += 0.5 * distance(b.pos, was.pos);
    }
    let reach = 1.3 * scale + slack;
    return pixels(scale, max(distance(frame.camera_pos.xyz, mid) - 0.3 * scale - slack, 1e-2)) < LAST_PX || outside(mid, reach);
}

fn pixels(scale: f32, dist: f32) -> f32 {
    return scale / lod_texel() / (2.0 * tan(frame.camera.y * 0.5) * dist);
}

fn outside(center: vec3<f32>, radius: f32) -> bool {
    let m = transpose(frame.view_proj);
    let planes = array<vec4<f32>, 5>(m[3] + m[0], m[3] - m[0], m[3] + m[1], m[3] - m[1], m[3]);
    for (var i = 0; i < 5; i++) {
        if (dot(planes[i], vec4<f32>(center, 1.0)) < -radius * length(planes[i].xyz)) {
            return true;
        }
    }
    return false;
}

fn bucket(k: u32) -> u32 {
    if (hopeless(k)) {
        return LITHOS_BUCKETS;
    }
    let at = placed(k);
    let scale = at.w;
    if (scale <= 0.0) {
        return LITHOS_BUCKETS;
    }
    let center = at.xyz + vec3<f32>(0.0, 0.3 * scale + lift_now(at.xz), 0.0);
    let px = pixels(scale, distance(frame.camera_pos.xyz, center));
    if (px < LAST_PX || outside(center, scale)) {
        return LITHOS_BUCKETS;
    }
    let mesh = boulders[k].mesh & 0xffffu;
    let limit = select(LOD_PX, PILE_PX, mesh >= LITHOS_PILES);
    let lod = select(select(select(3u, 2u, px >= limit.z), 1u, px >= limit.y), 0u, px >= limit.x);
    return mesh * LITHOS_LODS + lod;
}

@compute @workgroup_size(64)
fn cs_clear(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < arrayLength(&counts)) {
        atomicStore(&counts[id.x], 0u);
    }
}

@compute @workgroup_size(256)
fn cs_count(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < boulder_count[0]) {
        let b = bucket(id.x);
        if (b < LITHOS_BUCKETS) {
            atomicAdd(&counts[b], 1u);
        }
    }
}

@compute @workgroup_size(1)
fn cs_offsets() {
    var first = 0u;
    for (var b = 0u; b < LITHOS_BUCKETS; b++) {
        let n = atomicLoad(&counts[b]);
        let m = meshes[b];
        args[b] = DrawArgs(m.index_count, n, m.first_index, m.base_vertex, first);
        atomicStore(&counts[b], first);
        first += n;
    }
}

@compute @workgroup_size(256)
fn cs_write(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < boulder_count[0]) {
        let b = bucket(id.x);
        if (b < LITHOS_BUCKETS) {
            let i = atomicAdd(&counts[b], 1u);
            if (i < arrayLength(&visible)) {
                // Stufe mitgeben: das Entpacken hängt am Mesh der Stufe.
                visible[i] = id.x | ((b % LITHOS_LODS) << 28u);
                lifts[i] = lift_at(placed(id.x).xz).xy;
            }
        }
    }
}
