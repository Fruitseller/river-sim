// Aufteilung der Richtungen des Lichtfelds: 16 Azimute (cos φ, sin φ) in xz,
// je Azimut Horizonthöhen von −0,35 rad bis zum Zenit.
const SKY_AZIMUTHS: i32 = 16;
const SKY_BINS: i32 = 64;
const SKY_DPHI: f32 = 0.39269908;
const SKY_EL0: f32 = -0.35;
const SKY_EL_RANGE: f32 = 1.92079633;   // π/2 + 0,35

fn table_index(azimuth: i32, bin: i32) -> i32 {
    return (azimuth * (SKY_BINS + 1) + bin) * 3;
}

// Dicht am Horizont, grob zum Zenit.
fn table_elevation(bin: f32) -> f32 {
    return SKY_EL0 + SKY_EL_RANGE * bin / f32(SKY_BINS);
}

fn table_bin(elevation: f32) -> f32 {
    return clamp((elevation - SKY_EL0) / SKY_EL_RANGE, 0.0, 1.0) * f32(SKY_BINS);
}

// SH L1 (0,282; 0,489·x, y, z) einer Strahldichte 1 im Azimutkeil um φ
// zwischen den Höhen t0 und t1, geschlossen integriert (Raumwinkel cosθ dθ dφ).
fn sh_wedge(phi: f32, t0: f32, t1: f32, dphi: f32) -> vec4<f32> {
    let s = sin(t1) - sin(t0);
    let c2 = 0.5 * (t1 - t0) + 0.25 * (sin(2.0 * t1) - sin(2.0 * t0));
    let sc = 0.5 * (sin(t1) * sin(t1) - sin(t0) * sin(t0));
    return dphi * vec4<f32>(0.282095 * s, 0.488603 * cos(phi) * c2, 0.488603 * sc, 0.488603 * sin(phi) * c2);
}
