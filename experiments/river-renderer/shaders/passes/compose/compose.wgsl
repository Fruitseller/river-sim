// Schärfen → Tiefenschärfe → Bloom, in Ausgabegröße. Eingebunden vom Tonemapping: das Bild
// entsteht in EINEM Vollbild-Pass, ohne HDR-Zwischenbild in voller Größe.
#import "common/gbuffer_read.wgsl"
#import "passes/dof/lens.wgsl"
#import "passes/bloom/spread.wgsl"

@group(3) @binding(1) var source: texture_2d<f32>;        // Verlauf des TAAU bzw. HDR intern
@group(3) @binding(2) var blur_far: texture_2d<f32>;      // vormultipliziert, A Deckung; 1×1 = keine Ebenen
@group(3) @binding(3) var blur_near: texture_2d<f32>;
@group(3) @binding(4) var bloom_fine: texture_2d<f32>;    // halbe Größe
@group(3) @binding(5) var bloom_coarse: texture_2d<f32>;  // viertel, alle gröberen Stufen schon darin

// Größter Radius der leichten Tiefenschärfe in Ausgabepixeln.
const LIGHT_RADIUS: f32 = 2.5;

// Woher die Quelle kommt: HDR in interner Größe, TAAU in Ausgabegröße, TAAU kleiner als das Ziel.
const PLAIN: u32 = 0u;
const RESOLVED: u32 = 1u;
const SCALED: u32 = 2u;

fn squashed(pix: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    return squash(textureLoad(source, clamp(pix, vec2<i32>(0), last), 0).rgb);
}

fn squash(color: vec3<f32>) -> vec3<f32> {
    let c = max(color, vec3<f32>(0.0));
    return c / (1.0 + max(c.r, max(c.g, c.b)));
}

// Schärfung mit begrenztem Ausschlag nach dem Prinzip von AMD FSR 1 RCAS
// (MIT, GPUOpen): das Kreuz der Nachbarn bestimmt, wie weit geschärft werden
// darf, ohne den Wertebereich der Umgebung zu verlassen.
fn sharpened(pix: vec2<i32>, amount: f32) -> vec3<f32> {
    return sharpen(squashed(pix), squashed(pix + vec2<i32>(0, -1)), squashed(pix + vec2<i32>(-1, 0)),
        squashed(pix + vec2<i32>(1, 0)), squashed(pix + vec2<i32>(0, 1)), amount);
}

// Dasselbe zwischen den Texeln: Das Kreuz liegt einen Texel der Quelle weit draußen, die Schärfung
// nimmt dem bilinearen Hochziehen die Weichheit wieder, ohne zu klingeln.
fn sharpened_at(uv: vec2<f32>, amount: f32) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(source));
    return sharpen(squash(textureSampleLevel(source, samp_linear, uv, 0.0).rgb),
        squash(textureSampleLevel(source, samp_linear, uv - vec2<f32>(0.0, t.y), 0.0).rgb),
        squash(textureSampleLevel(source, samp_linear, uv - vec2<f32>(t.x, 0.0), 0.0).rgb),
        squash(textureSampleLevel(source, samp_linear, uv + vec2<f32>(t.x, 0.0), 0.0).rgb),
        squash(textureSampleLevel(source, samp_linear, uv + vec2<f32>(0.0, t.y), 0.0).rgb), amount);
}

fn sharpen(e: vec3<f32>, b: vec3<f32>, d: vec3<f32>, f: vec3<f32>, h: vec3<f32>, amount: f32) -> vec3<f32> {
    let lo = min(min(b, d), min(f, h));
    let hi = max(max(b, d), max(f, h));
    let room_lo = lo / max(4.0 * hi, vec3<f32>(1e-5));
    let room_hi = (1.0 - hi) / min(4.0 * lo - 4.0, vec3<f32>(-1e-5));
    let lobes = max(-room_lo, room_hi);
    let lobe = clamp(max(lobes.r, max(lobes.g, lobes.b)), -0.1875, 0.0) * amount;
    let c = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), vec3<f32>(0.0), vec3<f32>(0.9995));
    return c / (1.0 - max(c.r, max(c.g, c.b)));
}

fn blur_layers(c: vec3<f32>, uv: vec2<f32>, height: f32) -> vec3<f32> {
    // Voll scharf bis 0,5 px Zerstreuungsradius, ab 1,5 px ganz die Ebene.
    let far = textureSampleLevel(blur_far, samp_linear, uv, 0.0);
    let near = textureSampleLevel(blur_near, samp_linear, uv, 0.0);
    let t = smoothstep(0.5, 1.5, lens_coc(uv, lens_depth(uv)) * height) * step(1e-3, far.a);
    return mix(c, far.rgb / max(far.a, 1e-3), t) * (1.0 - near.a) + near.rgb;
}

// Radien bis zwei Pixel brauchen keine eigenen Ebenen: acht Proben direkt aus dem Bild.
// Der Vordergrund läuft dabei nicht über seine Kante, bei dieser Weite sieht man das nicht.
fn blur_light(c: vec3<f32>, uv: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    let own = lens_coc(uv, lens_depth(uv)) * size.y;
    let radius = min(abs(own), LIGHT_RADIUS);
    if (radius < 0.5) {
        return c;
    }
    var sum = vec4<f32>(c, 1.0);
    for (var k = 0; k < 8; k++) {
        let a = 0.785398 * f32(k) + 0.39;
        let d = radius * select(1.0, 0.55, (k & 1) == 1);
        let q = uv + d * vec2<f32>(cos(a), sin(a)) / size;
        let there = lens_coc(q, depth_at(vec2<i32>(clamp(q, vec2<f32>(0.0), vec2<f32>(0.9999)) * frame.viewport.xy))) * size.y;
        // Scharfes davor oder dahinter blutet nicht hinein.
        let w = clamp(there * sign(own) - d + 1.0, 0.0, 1.0);
        sum += vec4<f32>(textureSampleLevel(source, samp_linear, q, 0.0).rgb, 1.0) * w;
    }
    return mix(c, sum.rgb / sum.a, smoothstep(0.5, 1.5, radius));
}

// Letzter Schritt der Aufwärtskette: vier Proben glätten das Vergrößern der groben Stufe.
fn bloom_at(uv: vec2<f32>) -> vec3<f32> {
    let t = 0.5 / vec2<f32>(textureDimensions(bloom_coarse));
    var wide = vec3<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1), f32(k >> 1)) * 2.0 - 1.0;
        wide += 0.25 * textureSampleLevel(bloom_coarse, samp_linear, uv + o * t, 0.0).rgb;
    }
    return mix(textureSampleLevel(bloom_fine, samp_linear, uv, 0.0).rgb, wide, BLOOM_SPREAD);
}

// `kind`: PLAIN, RESOLVED oder SCALED; was vom TAAU kommt, wird geschärft.
fn composed(pix: vec2<i32>, uv: vec2<f32>, size: vec2<f32>, kind: u32) -> vec3<f32> {
    var c: vec3<f32>;
    if (kind == RESOLVED) {
        c = sharpened(pix, sw(SW_SHARPEN));
    } else if (kind == SCALED) {
        c = sharpened_at(uv, min(2.0 * sw(SW_SHARPEN), 1.0));
    } else {
        // Bei gleicher Größe trifft die Abfrage genau die Texelmitte.
        c = textureSampleLevel(source, samp_linear, uv, 0.0).rgb;
    }
    if (sw_on(SW_DEBUG_VIEW)) {
        return c;
    }
    if (sw_on(SW_DOF)) {
        if (textureDimensions(blur_far).x > 1u) {
            c = blur_layers(c, uv, size.y);
        } else {
            c = blur_light(c, uv, size);
        }
    }
    if (sw_on(SW_BLOOM)) {
        // Mischung statt Aufschlag: die Gesamtenergie bleibt gleich.
        c = mix(c, bloom_at(uv), sw(SW_BLOOM));
    }
    return c;
}
