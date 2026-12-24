// Pinselanzeige: Linien als Bänder in Bildschirm-Pixeln, heller Kern, dunkler Halo. Dazu der
// Ausblick: Seine Farbe entsteht je Bildpunkt aus der Höhenänderung. Zwischen den Ecken gemischt
// stünden an einer Wand Zacken, wo Abtrag in Auftrag übergeht. `CUT`, `FILL`, `TINT` und `LEAST`
// setzt brush.rs davor.

struct Out {
    @builtin(position) pos: vec4f,
    // Abstand zur Linienmitte (Pixel), im Ausblick die Höhenänderung (Welteinheiten).
    @location(0) across: f32,
    // Halbe Breite des Kerns, Breite des Halos (Pixel). Negativ = Ausblick: So viel Höhe färbt mit
    // halber Kraft.
    @location(1) @interpolate(flat) width: vec2f,
    @location(2) color: vec4f,
}

@vertex
fn vs_main(
    @location(0) ndc: vec2f,
    @location(1) across: f32,
    @location(2) width: vec2f,
    @location(3) color: vec4f,
) -> Out {
    return Out(vec4f(ndc, 0.0, 1.0), across, width, color);
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4f {
    let d = abs(in.across);
    if in.width.x < 0.0 {
        let much = max(d - LEAST, 0.0);
        return vec4f(select(FILL, CUT, in.across < 0.0), TINT * much / (much - in.width.x));
    }
    let core = 1.0 - smoothstep(in.width.x - 0.5, in.width.x + 0.5, d);
    let edge = in.width.x + in.width.y;
    let cover = 1.0 - smoothstep(edge - 0.5, edge + 0.5, d);
    let halo = vec4f(0.0, 0.02, 0.05, 0.45 * in.color.a);
    return mix(halo, in.color, core) * vec4f(1.0, 1.0, 1.0, cover);
}
