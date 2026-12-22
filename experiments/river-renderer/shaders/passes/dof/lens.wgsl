// Dünne Linse mit gekippter Schärfeebene. Alles in 1/Abstand: dort sind Tiefenpuffer, Schärfeebene und
// Zerstreuungskreis linear, also auch bilinear richtig zu mitteln.
//
// Ein Punkt im Abstand z erscheint als Scheibe mit dem Radius
//   r = ½ · D · F · (1/z_f − 1/z)   (D Linsendurchmesser in Welt, F Brennweite in Bildhöhen),
// positiv hinter, negativ vor der Schärfeebene. Die Ebene geht durch den
// Fokuspunkt (Orbit-Ziel) und enthält die Bildwaagerechte; `dof_tilt` kippt sie
// von der Bildebene (0) zur Senkrechten der Welt (1): was am Fokuspunkt steht,
// ist dann vom Fuß bis zum Gipfel scharf, der Boden davor und dahinter nicht.

#import "common/gbuffer_read.wgsl"

const COC_MAX: f32 = 0.018;      // größter Radius in Bildhöhen
const LENS_NEAR: f32 = 0.006;    // Linse als Anteil des Fokusabstands: Nahsicht …
const LENS_FAR: f32 = 0.03;      // … Totale (Modell auf dem Tisch), mal `dof_far`. Größer = unschärfer.

// Tiefe (Reverse-Z) an einer Ausgabestelle, Jitter herausgerechnet.
fn lens_depth(uv: vec2<f32>) -> f32 {
    let p = uv * frame.viewport.xy + frame.jitter.xy - 0.5;
    let base = vec2<i32>(floor(p));
    let f = fract(p);
    let last = vec2<i32>(frame.viewport.xy) - 1;
    let a = depth_at(clamp(base, vec2<i32>(0), last));
    let b = depth_at(clamp(base + vec2<i32>(1, 0), vec2<i32>(0), last));
    let c = depth_at(clamp(base + vec2<i32>(0, 1), vec2<i32>(0), last));
    let d = depth_at(clamp(base + vec2<i32>(1, 1), vec2<i32>(0), last));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Radius des Zerstreuungskreises in Bildhöhen, mit Vorzeichen.
fn lens_coc(uv: vec2<f32>, depth: f32) -> f32 {
    let near = frame.camera_pos.w;
    let far = frame.camera.x;
    let focus = frame.camera.w;
    let half_fov = tan(frame.camera.y * 0.5);
    let inv_z = (depth * (far - near) + near) / (near * far);
    let pitch = asin(clamp(frame.inv_view[2].y, -0.95, 0.95));
    let inv_focus = max(1.0 + tan(pitch * sw(SW_DOF_TILT)) * (1.0 - 2.0 * uv.y) * half_fov, 0.0) / focus;
    let lens = sw(SW_DOF) * focus * mix(LENS_NEAR, LENS_FAR * sw(SW_DOF_FAR), smoothstep(10.0, 80.0, focus));
    return clamp(0.25 * lens / half_fov * (inv_focus - inv_z), -COC_MAX, COC_MAX);
}
