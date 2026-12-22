// Schattenhöhen-Klammer im Sonnenraum: Zeilen laufen von der Sonne weg.
// Entlang einer Zeile gilt H(i) = max(S(i−1), H(i−1)) − Texel·tan θ, für vier
// Höhen auf der Sonnenscheibe zugleich. x ↦ max(a, x − c) ist unter
// Verkettung abgeschlossen, die ganze Zeile also ein paralleler Präfix-Scan.
#import "common/light_fields.wgsl"
#import "fields/light/hull.wgsl"

@group(3) @binding(0) var sun_out: texture_storage_2d<rgba16unorm, write>;
@group(3) @binding(1) var sun_src: texture_2d<f32>;

const THREADS: u32 = 256u;
const FLOOR: f32 = SUN_H_LOW;    // außerhalb des Felds: kein Werfer

struct Op {
    a: vec4<f32>,
    c: vec4<f32>,
}

fn then_op(inner: Op, outer: Op) -> Op {
    return Op(max(outer.a, inner.a - outer.c), inner.c + outer.c);
}

var<workgroup> wg: array<Op, 256>;

// Höhe des Werfers am Texel des Sonnenraums.
fn caster(texel: vec2<u32>, size: f32) -> f32 {
    let p = ((vec2<f32>(texel) + 0.5) / size - 0.5) * light_info.sun_map.w;
    let xz = light_info.sun_map.xy + light_info.sun_axes.xy * p.x + light_info.sun_axes.zw * p.y;
    let uv = sim_uv(xz);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return FLOOR;
    }
    return hull_height(xz, 0.5);
}

@compute @workgroup_size(256)
fn cs_scan(@builtin(workgroup_id) row: vec3<u32>, @builtin(local_invocation_index) t: u32) {
    let n = textureDimensions(sun_out).x;
    let chunk = n / THREADS;
    let size = f32(n);
    let drop = light_info.sun_tan * (light_info.sun_map.w / size);
    let base = t * chunk;
    var acc = Op(vec4<f32>(-1e30), vec4<f32>(0.0));
    for (var i = 0u; i < chunk; i++) {
        let s = caster(vec2<u32>(base + i, row.y), size);
        acc = then_op(acc, Op(vec4<f32>(s) - drop, drop));
    }
    wg[t] = acc;
    workgroupBarrier();
    for (var off = 1u; off < THREADS; off = off * 2u) {
        var before = Op(vec4<f32>(-1e30), vec4<f32>(0.0));
        if (t >= off) {
            before = wg[t - off];
        }
        let mine = wg[t];
        workgroupBarrier();
        if (t >= off) {
            wg[t] = then_op(before, mine);
        }
        workgroupBarrier();
    }
    var h = vec4<f32>(FLOOR);
    if (t > 0u) {
        h = wg[t - 1u].a;
    }
    for (var i = 0u; i < chunk; i++) {
        let texel = vec2<u32>(base + i, row.y);
        textureStore(sun_out, texel, (max(h, vec4<f32>(FLOOR)) - SUN_H_LOW) / SUN_H_SPAN);
        h = max(vec4<f32>(caster(texel, size)), h) - drop;
    }
}

@compute @workgroup_size(8, 8)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(sun_out))) {
        return;
    }
    let c = vec2<i32>(id.xy) * 2;
    let s = textureLoad(sun_src, c, 0) + textureLoad(sun_src, c + vec2<i32>(1, 0), 0)
        + textureLoad(sun_src, c + vec2<i32>(0, 1), 0) + textureLoad(sun_src, c + vec2<i32>(1, 1), 0);
    textureStore(sun_out, id.xy, 0.25 * s);
}
