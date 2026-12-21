// Wind: EIN Böenfeld über der Landschaft, Ausschlag je Mesh (`Hull::albedo.w`).
#import "common/frame.wgsl"

struct Sway {
    now: vec3<f32>,
    before: vec3<f32>,   // im Vorbild, für gb_motion
}

// Böen ziehen als gekrümmte Fronten mit dem Westwind der Sim über die Insel, 0…1.
fn gust(xz: vec2<f32>, time: f32) -> f32 {
    let along = dot(xz, vec2<f32>(0.94, 0.34));
    let across = dot(xz, vec2<f32>(-0.34, 0.94));
    let a = sin(along * 0.85 - time * 1.0 + sin(across * 0.55 + time * 0.21) * 1.6);
    let b = sin(along * 2.3 + across * 0.9 - time * 1.9 + 1.7);
    return smoothstep(-0.5, 1.4, a + 0.35 * b);
}

fn sway_at(root: vec3<f32>, weight: f32, phase: f32, reach: f32, shelter: f32, time: f32) -> vec3<f32> {
    let g = gust(root.xz, time) * (1.0 - 0.65 * shelter);
    // Der ganze Baum neigt sich mit der Böe und schwingt nach, Äste zittern darin.
    let nod = g * (0.75 + 0.25 * sin(time * 1.6 + dot(root.xz, vec2<f32>(3.1, 2.3))));
    let flutter = sin(time * (2.9 + 1.6 * fract(phase)) + phase * 6.2831853) * (0.10 + 0.30 * g);
    let bend = weight * weight * reach * (0.12 + nod);
    let lift = weight * reach * flutter * 0.35;
    return vec3<f32>(bend * 0.94 - lift * 0.34, -bend * bend / max(reach * 6.0, 1e-5) + lift * 0.4, bend * 0.34 + lift * 0.94);
}

// Verschiebung jetzt und im Vorbild; Zeit nur aus dem Frame, Standbilder bleiben gleich.
fn wind_sway(root: vec3<f32>, weight: f32, phase: f32, reach: f32, shelter: f32) -> Sway {
    if (!sw_on(SW_VEG_WIND) || reach <= 0.0) {
        return Sway(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let w = max(weight, 0.0);
    return Sway(sway_at(root, w, phase, reach, shelter, frame.time.x),
        sway_at(root, w, phase, reach, shelter, frame.time.x - frame.time.y));
}
