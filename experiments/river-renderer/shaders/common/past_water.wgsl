// Texel von `past_water`: vier Spiegel und die Form eines Gerinnes in 128 Bit. Einer der Spiegel
// steht ganz da, die übrigen als Abstand dazu mit halber Genauigkeit.

const PAST_DRY: f32 = -100.0;  // kein Wasser, wie in `water_level_field`
const NO_STEP: f32 = -1000.0;  // Abstand eines trockenen Texels

fn pack_water(levels: vec4<f32>, shape: vec3<f32>) -> vec4<u32> {
    let wet = levels > vec4<f32>(0.5 * PAST_DRY);
    // Von hinten, damit der erste gewinnt: Ist er nass, steht er selbst da.
    var known = 0.0;
    for (var k = 3; k >= 0; k--) {
        known = select(known, levels[k], wet[k]);
    }
    // Das letzte Bit sagt, ob der erste Texel nass ist.
    let head = (bitcast<u32>(known) & 0xfffffffeu) | select(0u, 1u, wet.x);
    let steps = select(vec4<f32>(NO_STEP), levels - known, wet);
    return vec4<u32>(head, pack2x16float(steps.yz), pack2x16float(vec2<f32>(steps.w, shape.x)), pack2x16float(shape.yz));
}

fn past_levels(t: vec4<u32>) -> vec4<f32> {
    let steps = vec4<f32>(select(NO_STEP, 0.0, (t.x & 1u) == 1u), unpack2x16float(t.y), unpack2x16float(t.z).x);
    return select(bitcast<f32>(t.x & 0xfffffffeu) + steps, vec4<f32>(PAST_DRY), steps < vec4<f32>(0.5 * NO_STEP));
}

// Wie gba in `channel_field`.
fn past_shape(t: vec4<u32>) -> vec3<f32> {
    return vec3<f32>(unpack2x16float(t.z).y, unpack2x16float(t.w));
}
