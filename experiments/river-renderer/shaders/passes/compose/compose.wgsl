// Schärfen → Tiefenschärfe-Ebenen → Bloom, in Ausgabegröße.
#import "common/gbuffer_read.wgsl"
#import "passes/dof/lens.wgsl"

@group(3) @binding(0) var source: texture_2d<f32>;
@group(3) @binding(1) var blur_far: texture_2d<f32>;    // vormultipliziert, A Deckung
@group(3) @binding(2) var blur_near: texture_2d<f32>;
@group(3) @binding(3) var bloom: texture_2d<f32>;
@group(3) @binding(4) var target_hdr: texture_storage_2d<rgba16float, write>;

const MOVING_SHARPEN: f32 = 0.0;

fn squashed(pix: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    let c = max(textureLoad(source, clamp(pix, vec2<i32>(0), last), 0).rgb, vec3<f32>(0.0));
    return c / (1.0 + max(c.r, max(c.g, c.b)));
}

// Schärfung mit begrenztem Ausschlag nach dem Prinzip von AMD FSR 1 RCAS
// (MIT, GPUOpen): das Kreuz der Nachbarn bestimmt, wie weit geschärft werden
// darf, ohne den Wertebereich der Umgebung zu verlassen.
fn sharpened(pix: vec2<i32>, amount: f32) -> vec3<f32> {
    let e = squashed(pix);
    let b = squashed(pix + vec2<i32>(0, -1));
    let d = squashed(pix + vec2<i32>(-1, 0));
    let f = squashed(pix + vec2<i32>(1, 0));
    let h = squashed(pix + vec2<i32>(0, 1));
    let lo = min(min(b, d), min(f, h));
    let hi = max(max(b, d), max(f, h));
    let room_lo = lo / max(4.0 * hi, vec3<f32>(1e-5));
    let room_hi = (1.0 - hi) / min(4.0 * lo - 4.0, vec3<f32>(-1e-5));
    let lobes = max(-room_lo, room_hi);
    let lobe = clamp(max(lobes.r, max(lobes.g, lobes.b)), -0.1875, 0.0) * amount;
    let c = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), vec3<f32>(0.0), vec3<f32>(0.9995));
    return c / (1.0 - max(c.r, max(c.g, c.b)));
}

fn finish(pix: vec2<i32>, uv: vec2<f32>, sharp: vec3<f32>, height: f32) {
    var c = sharp;
    if (!sw_on(SW_DEBUG_VIEW)) {
        if (sw_on(SW_DOF)) {
            // Voll scharf bis 0,5 px Zerstreuungsradius, ab 1,5 px ganz die Ebene.
            let far = textureSampleLevel(blur_far, samp_linear, uv, 0.0);
            let near = textureSampleLevel(blur_near, samp_linear, uv, 0.0);
            let t = smoothstep(0.5, 1.5, lens_coc(uv, lens_depth(uv)) * height) * step(1e-3, far.a);
            c = mix(c, far.rgb / max(far.a, 1e-3), t);
            c = c * (1.0 - near.a) + near.rgb;
        }
        if (sw_on(SW_BLOOM)) {
            // Mischung statt Aufschlag: die Gesamtenergie bleibt gleich.
            c = mix(c, textureSampleLevel(bloom, samp_linear, uv, 0.0).rgb, sw(SW_BLOOM));
        }
    }
    textureStore(target_hdr, pix, vec4<f32>(c, 1.0));
}

// In Bewegung verliert der Verlauf durch das Umtasten Schärfe: stärker nachziehen.
fn sharpness(uv: vec2<f32>) -> f32 {
    let motion = textureLoad(gb_motion, vec2<i32>(uv * frame.viewport.xy), 0).rg;
    let speed = length(motion * vec2<f32>(textureDimensions(target_hdr)));
    return min(sw(SW_SHARPEN) * (1.0 + MOVING_SHARPEN * smoothstep(0.5, 8.0, speed)), 1.0);
}

@compute @workgroup_size(8, 8)
fn cs_resolved(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(target_hdr);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    finish(vec2<i32>(id.xy), uv, sharpened(vec2<i32>(id.xy), sharpness(uv)), f32(size.y));
}

@compute @workgroup_size(8, 8)
fn cs_plain(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(target_hdr);
    if (any(id.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    // Bei gleicher Größe trifft die Abfrage genau die Texelmitte.
    finish(vec2<i32>(id.xy), uv, textureSampleLevel(source, samp_linear, uv, 0.0).rgb, f32(size.y));
}
