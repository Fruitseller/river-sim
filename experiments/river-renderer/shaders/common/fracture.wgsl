// Feiner Bruch des Gesteins aus dem vorgerechneten Würfel (fields/relief/fracture.rs),
// für Wände und Blöcke. Die Textur reicht der Aufrufer herein, `samp` muss umlaufen.
#import "common/noise.wgsl"

// Kante des Bruch-Würfels in Welt (Gegenstück `TILE` in fields/relief/fracture.rs).
const FRACTURE_TILE: f32 = 1.44;

// Bruchflächen bei der Bildpunktgröße `px`: xyz Ableitung des Versatzes, w
// Albedo-Faktor. Zwei Abgriffe tragen vier Oktaven; der Würfel liegt schräg zu den
// Weltachsen, damit er sich entlang einer Wand nicht wiederholt.
//
// `massive`: hochkante Platten im massigen Gestein, liegende im geschichteten. Zwei feste
// Streckungen, denn eine stetige zöge das Muster mit der Höhe durch. Nicht jede Fläche
// ist gleich zerbrochen: glatte Platten wechseln mit zerrütteten Zonen.
//
// `coarse` 0…1: dazu Platten von 0,8 und 0,3 Welt, wo das Relief sie nicht trägt.
// `fine` 0…1: Anteil der vier kleinen Oktaven; die Platten berührt er nicht.
fn fracture_at(tile: texture_3d<f32>, samp: sampler, p_in: vec3<f32>, px: f32, massive: f32, coarse: f32, fine: f32) -> vec4<f32> {
    const TURN: mat2x2<f32> = mat2x2<f32>(0.80, 0.60, -0.60, 0.80);
    let tall = select(1.15, 0.75, massive > 0.5);
    let p = vec3<f32>(p_in.x, p_in.y * tall, p_in.z);
    var broken = 0.0;
    if (fine > 0.02) {
        broken = mix(0.40, 1.15, smoothstep(0.34, 0.66, vnoise(vec2<f32>(p_in.x + p_in.z, p_in.y * 0.8 - p_in.z) * 0.9 + 13.0)));
    }
    let xz = TURN * p.xz;
    let texel = FRACTURE_TILE / f32(textureDimensions(tile).x);
    var slope = vec3<f32>(0.0);
    var tone = 1.0;
    var scale = 1.0;
    var amount = broken * fine;
    for (var k = 0; k < 2; k++) {
        let lod = log2(max(px * scale / texel, 1.0));
        if (lod > 4.5 || amount < 0.02) {
            break;
        }
        let q = vec3<f32>(xz.x, p.y, xz.y) * scale / FRACTURE_TILE + f32(k) * 0.37;
        let t = textureSampleLevel(tile, samp, q, lod);
        slope += amount * (t.xyz - 0.5) * 4.0;
        tone *= mix(1.0, 2.0 * t.w, min(amount, 1.0));
        scale *= 6.25;
        amount = 0.425 * (amount + 0.8 * fine);
    }
    if (coarse > 0.02) {
        const LARGE: f32 = 0.30;
        let t = textureSampleLevel(tile, samp, vec3<f32>(xz.x, p.y, xz.y) * LARGE / FRACTURE_TILE + 0.61, log2(max(px * LARGE / texel, 1.0)));
        slope += coarse * (t.xyz - 0.5) * 4.0;
        tone *= mix(1.0, 2.0 * t.w, 0.8 * coarse);
    }
    let back = slope.xz * TURN;
    return vec4<f32>(back.x, slope.y * tall, back.y, tone);
}
