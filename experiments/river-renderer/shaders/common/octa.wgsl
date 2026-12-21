// Einheitsvektor ↔ Oktaeder-Abbildung in [−1, 1]².
fn octa_wrap(v: vec2<f32>) -> vec2<f32> {
    return (1.0 - abs(v.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn octa_encode(n: vec3<f32>) -> vec2<f32> {
    // y ist die Hauptachse: Geländenormalen liegen damit in der glatten Mitte.
    let p = n.xz / (abs(n.x) + abs(n.y) + abs(n.z));
    return select(octa_wrap(p), p, n.y >= 0.0);
}

fn octa_decode(e: vec2<f32>) -> vec3<f32> {
    let y = 1.0 - abs(e.x) - abs(e.y);
    let p = select(octa_wrap(e), e, y >= 0.0);
    return normalize(vec3<f32>(p.x, y, p.y));
}
