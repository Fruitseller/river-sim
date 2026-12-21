// VORSCHAU der Baumschatten aus dem Kronenfeld (Schalter `veg_shade`), damit
// Vegetation und Kronenfeld beurteilbar sind, bis `passes/light` das übernimmt.
// Multipliziert das beleuchtete Bild mit dem Verhältnis verschattet/frei.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/surface.wgsl"

@group(3) @binding(0) var crown: texture_2d<f32>;

const SIGMA_MAX: f32 = 40.0;
const STEPS: i32 = 28;

// Weg durch Laub entlang `dir`, als optische Dicke.
fn canopy_depth(origin: vec3<f32>, dir: vec3<f32>, reach: f32, lod: f32, jitter: f32) -> f32 {
    let dt = reach / f32(STEPS);
    var tau = 0.0;
    for (var i = 0; i < STEPS; i++) {
        let q = origin + dir * dt * (f32(i) + jitter);
        let c = textureSampleLevel(crown, samp_linear, sim_uv(q.xz), lod);
        if (c.a > 0.01) {
            let y = q.y - surface_height_lod(q.xz, 1.0);
            let soft = 0.02;
            let inside = smoothstep(c.r - soft, c.r + soft, y) * (1.0 - smoothstep(c.g - soft, c.g + soft, y));
            tau += inside * c.b * SIGMA_MAX * c.a * dt;
        }
        if (tau > 6.0) { break; }
    }
    return tau;
}

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    let s = gbuffer_load(pix);
    if (s.class_id == CLASS_NONE || sw_on(SW_DEBUG_VIEW)) {
        return vec4<f32>(1.0);
    }
    let dist = distance(frame.camera_pos.xyz, s.world);
    let pixel = dist * 2.0 / (frame.proj[1][1] * frame.viewport.y);
    let texel = frame.field_rect.w / f32(textureDimensions(crown).x);
    let lod = clamp(log2(max(pixel / texel, 1e-3)), 0.0, 3.0);
    let foliage = s.class_id == CLASS_VEGETATION && (s.flags & 1u) == 1u;

    // Sonne durch das Kronendach.
    let l = frame.sun_dir.xyz;
    let start = s.world + s.normal * select(0.004, 0.03, foliage) + l * 0.01;
    let noise = fract(52.9829189 * fract(dot(in.pos.xy, vec2<f32>(0.06711056, 0.00583715))));
    let tau = canopy_depth(start, l, 1.1 / max(l.y, 0.25), lod, 0.5 + (noise - 0.5) * 0.9);
    let sun = exp(-tau * select(0.55, 0.38, foliage));

    // Himmel: Lücke nach oben, weich über einen Kronendurchmesser.
    let c = textureSampleLevel(crown, samp_linear, sim_uv(s.world.xz), 2.5 + lod * 0.5);
    let up = s.world.y - surface_height_lod(s.world.xz, 1.0);
    let above = clamp((c.g - up) / max(c.g, 0.05), 0.0, 1.0);
    let sky = mix(1.0, select(0.20, 0.34, foliage), c.a * above);

    let e_sun = frame.sun_color.rgb * sw(SW_SUN);
    let e_sky = sky_irradiance(s.normal) * sw(SW_SKY_LIGHT);
    let ndl = max(dot(s.normal, l), 0.0);
    var lit = e_sun * ndl * sun + e_sky * sky;
    if (foliage) {
        // Durchscheinendes Laub, am stärksten gegen die Sonne gesehen.
        let v = normalize(s.world - frame.camera_pos.xyz);
        let back = max(-dot(s.normal, l) * 0.5 + 0.5, 0.0);
        let phase = 0.35 + 1.1 * pow(max(dot(v, l), 0.0), 3.0);
        lit += e_sun * vec3<f32>(0.75, 0.85, 0.25) * back * phase * sun * 0.55;
    }
    return vec4<f32>(lit / max(e_sun * ndl + e_sky, vec3<f32>(1e-3)), 1.0);
}
