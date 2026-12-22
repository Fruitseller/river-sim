// Verschiebung V des gezeigten Stands (renderer/src/fields/lift.rs). Wer Geometrie des
// Geländes ausgibt, addiert V; wer mit einem Punkt des Bilds ein gebackenes Feld liest,
// zieht V vorher ab. Rechenpässe der Felder rufen `lift_at` NIE: V stünde sonst nach dem
// nächsten Stand doppelt im Gelände.
#import "common/surface_coords.wgsl"

@group(1) @binding(11) var lift_field: texture_2d<f32>;

// x V jetzt, y V im vorigen Bild (Welt-Y), zw Gefälle dV/dx, dV/dz. Alles null, solange
// nichts verschoben ist (`frame.sun_dir.w` = größtes |V|).
fn lift_at(xz: vec2<f32>) -> vec4<f32> {
    if (frame.sun_dir.w == 0.0) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(lift_field, samp_linear, sim_uv(xz), 0.0);
}

// Normale einer Fläche, die zusätzlich mit `slope` ansteigt.
fn lift_normal(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(n.x - slope.x * max(n.y, 0.0), n.y, n.z - slope.y * max(n.y, 0.0)));
}
