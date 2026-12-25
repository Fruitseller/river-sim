// Ton der Wiese. EINE Quelle für den Boden (fields/relief/material.wgsl) und die Halme darauf
// (passes/vegetation/meadow.wgsl): weichen sie ab, steht das Gras als dunkle Punkte.
#import "common/noise.wgsl"

// Nach Feuchte: 0 Trockenrasen, um 0,5 Mähwiese, 1 nasse Senke.
// Besonnt sind Rot und Grün im Bild etwa gleich, wie in den Zielbildern d/e/f.
fn meadow_tone(wet: f32) -> vec3<f32> {
    let c = mix(vec3<f32>(0.158, 0.140, 0.062), vec3<f32>(0.134, 0.134, 0.041), smoothstep(0.05, 0.40, wet));
    return mix(c, vec3<f32>(0.062, 0.088, 0.024), smoothstep(0.50, 0.95, wet));
}

// Wie trocken der Rasen an einem Ort ist, 0 sattgrün … 1 strohig, Mittel um 0,44: vier Maßstäbe
// von Schlägen (~7 Einheiten) bis zu Horsten (~0,1). So liest sich eine Wiese auch aus der
// Ferne als Gewebe statt als eine Farbe (Vorbild: `dry` in storm-meadow/meadow.js, Herkunft: NOTICE).
// `px` Bildpunkt bzw. Texel in Welt: was feiner ist, fällt weg.
fn meadow_dryness(xz: vec2<f32>, px: f32) -> f32 {
    let warp = vec2<f32>(vnoise(xz * 0.31 + 3.7), vnoise(xz * 0.31 + 41.3)) - 0.5;
    let p = ROT2 * (xz + 2.2 * warp);
    let field_ = vnoise(p * 0.15 + 11.0);
    let patch_ = vnoise(p * vec2<f32>(0.62, 0.44) + 5.0);
    let spot = mix(vnoise(p * vec2<f32>(2.3, 1.7) + 23.0), 0.5, smoothstep(0.10, 0.30, px));
    let tuft = mix(vnoise(xz * 8.5 + 71.0), 0.5, smoothstep(0.03, 0.09, px));
    return clamp(0.44 + 0.80 * (field_ - 0.5) + 1.00 * (patch_ - 0.5) + 0.85 * (spot - 0.5) + 0.45 * (tuft - 0.5), 0.0, 1.0);
}

// Faktor auf `meadow_tone`: satt, oliv, Stroh.
fn meadow_weave(dry: f32) -> vec3<f32> {
    let c = mix(vec3<f32>(0.40, 0.70, 0.48), vec3<f32>(0.76, 0.98, 0.76), smoothstep(0.18, 0.68, dry));
    return mix(c, vec3<f32>(1.03, 1.08, 1.02), smoothstep(0.62, 0.98, dry));
}

// Wie sehr die Halme einzeln zu sehen sind, 0 fern … 1 nah; `pixels` Bildpunkte je Welteinheit.
// Darunter hat der Halm die Farbe des Bodens, darüber der Boden den Schatten der Halme.
fn meadow_near(pixels: f32) -> f32 {
    return smoothstep(3.0, 14.0, 0.0165 * pixels);
}
