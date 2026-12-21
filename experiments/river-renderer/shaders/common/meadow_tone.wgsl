// Ton der Wiese nach Feuchte: 0 Trockenrasen, um 0,5 Mähwiese, 1 nasse Senke. EINE
// Quelle für den Boden (fields/relief/material.wgsl) und die Büschel darauf
// (passes/vegetation/meadow.wgsl): weichen sie ab, steht das Gras als dunkle Punkte.
// Besonnt sind Rot und Grün im Bild etwa gleich, wie in den Zielbildern d/e/f.
fn meadow_tone(wet: f32) -> vec3<f32> {
    let c = mix(vec3<f32>(0.142, 0.130, 0.055), vec3<f32>(0.134, 0.134, 0.041), smoothstep(0.05, 0.40, wet));
    return mix(c, vec3<f32>(0.062, 0.088, 0.024), smoothstep(0.50, 0.95, wet));
}
