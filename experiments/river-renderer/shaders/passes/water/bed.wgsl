// Ufer- und Bettmaterial als Abziehbild auf das gezeichnete Gelände (zwischen
// `geometry` und `light`): Kies und Schotter im Gerinne, nasser Saum, Erde am
// Prallhang, Sand auf dem Schelf, Schlick im See. Alles folgt aus den
// Gerinnefeldern. Nur zum Vergleich (`water_bed` = 1): liegt dann über den
// Schichten, die das Gelände-Material immer zeichnet.
#import "common/fullscreen.wgsl"
#import "common/surface.wgsl"
#import "common/channel.wgsl"
#import "common/octa.wgsl"
#import "generated/classes.wgsl"

@group(3) @binding(0) var bed_depth: texture_depth_2d;
@group(3) @binding(1) var bed_id: texture_2d<u32>;
@group(3) @binding(2) var bed_normal: texture_2d<f32>;
@group(3) @binding(3) var noise_tile: texture_2d<f32>;
@group(3) @binding(4) var samp_repeat: sampler;
@group(3) @binding(5) var coast_field: texture_2d<f32>;
@group(3) @binding(6) var color_field: texture_2d<f32>;   // A Sandgewicht

fn noise(xz: vec2<f32>, size: f32, footprint: f32) -> vec4<f32> {
    return textureSampleLevel(noise_tile, samp_repeat, xz / size, log2(max(footprint / size * 512.0, 1.0)));
}

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    let cls = textureLoad(bed_id, pix, 0).r >> 28u;
    if (cls != CLASS_TERRAIN && cls != CLASS_ROCK && cls != CLASS_BED) { discard; }
    let p = world_from_depth(in.uv, textureLoad(bed_depth, pix, 0));
    let n = octa_decode(textureLoad(bed_normal, pix, 0).rg);
    let footprint = distance(frame.camera_pos.xyz, p) * 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w;
    let xz = p.xz;
    let ch = channel_at(xz);
    let hw = flow_at(xz).w;
    let coast = textureSampleLevel(coast_field, samp_linear, sim_uv(xz), 0.0).r;
    if (ch.level < NO_WATER) { discard; }
    let above = p.y - ch.level;

    let coarse = noise(xz, 3.1, footprint);
    let mid = noise(xz + 1.7, 0.83, footprint);
    let fine = noise(xz + 4.1, 0.37, footprint);
    // Körnung: Zellmuster in drei Größen, helle und dunkle Steine.
    let stones = (fine.a - 0.45) * 0.55 + (mid.a - 0.45) * 0.5 + (mid.b - 0.45) * 0.3;

    var albedo = vec3<f32>(0.0);
    var weight = 0.0;

    // Gerinne: Kiesbett, Bank am Gleithang, schmaler Saum sonst.
    if (hw > 1e-3 && ch.shore < 2.0) {
        let inner = max(-ch.side, 0.0);
        let bar = 2.0 * hw * (0.16 + 1.15 * inner * inner);
        let ragged = (mid.r - 0.5) * 0.7 + (fine.g - 0.5) * 0.5 + stones * 0.35;
        let gravel = (1.0 - smoothstep(0.70, 1.0, ch.shore / bar + ragged * smoothstep(0.0, 0.3 * bar, ch.shore)))
            * (1.0 - smoothstep(0.05, 0.35, ch.side) * smoothstep(0.0, 0.03, ch.shore));
        // Sortierung: am Wasser grob und grau, zur Aue hin sandig hell.
        let up_bar = clamp(ch.shore / bar, 0.0, 1.0);
        var kies = mix(vec3<f32>(0.27, 0.255, 0.23), vec3<f32>(0.47, 0.42, 0.33), smoothstep(0.25, 0.9, up_bar + (mid.g - 0.5) * 0.9));
        kies *= 1.0 + stones * mix(1.1, 0.5, up_bar);
        // Bäche: bemooste, dunkle Steine statt heller Bänke.
        kies = mix(vec3<f32>(0.10, 0.105, 0.085) * (1.0 + stones), kies, smoothstep(0.05, 0.16, hw));
        // Unter Wasser: in Kolken Schlick und Algen, auf Riffeln sauberer Kies.
        let pool = smoothstep(0.03, 0.14, -above) * (1.0 - 0.7 * ch.riffle);
        kies = mix(kies, vec3<f32>(0.115, 0.115, 0.075) * (1.0 + 0.6 * stones), 0.75 * pool);
        // Frisch angerissene Erde am Prallhang.
        let cut = smoothstep(0.15, 0.6, ch.side) * smoothstep(0.93, 0.75, n.y) * step(0.0, ch.shore)
            * (1.0 - smoothstep(0.10, 0.30, ch.shore)) * (1.0 - smoothstep(0.15, 0.40, above));
        let soil = vec3<f32>(0.155, 0.118, 0.080) * (0.75 + 0.6 * mid.g + 0.3 * stones);
        albedo = mix(kies, soil, cut);
        weight = max(gravel, cut);
    }

    // Küste: Sand über und unter dem Meeresspiegel, draußen dunkler Grund.
    let sand_weight = textureSampleLevel(color_field, samp_linear, sim_uv(xz), 0.0).a;
    let depth_sea = frame.grid.w - p.y;
    let sea = smoothstep(-0.06, 0.04, coast) * step(-0.02, depth_sea);
    let shelf = max(sea, sand_weight * smoothstep(0.35, 0.05, -depth_sea) * smoothstep(-1.0, -0.2, coast));
    if (shelf > 0.0 && (coast > 0.0 || shelf > weight)) {
        let ripple = 0.85 + 0.22 * mid.g + 0.12 * coarse.g;
        var sand = vec3<f32>(0.60, 0.51, 0.36) * ripple * mix(1.0, 0.72, smoothstep(0.0, 0.5, depth_sea));
        // Seegras und Fels in Flecken, mit der Tiefe häufiger.
        let reef = noise(xz + 9.3, 6.7, footprint);
        let patches = smoothstep(0.46, 0.74, 0.5 * reef.g + 0.3 * coarse.g + 0.2 * mid.g + 0.10 * smoothstep(0.2, 1.5, depth_sea)) * smoothstep(0.08, 0.4, depth_sea);
        sand = mix(sand, vec3<f32>(0.14, 0.16, 0.09), 0.5 * patches);
        albedo = mix(albedo, sand, shelf);
        weight = max(weight, shelf);
    }

    // See: heller Saum, Schlick in der Tiefe.
    if (above < 0.03 && hw < 1e-3 && coast < -0.2) {
        let silt = mix(vec3<f32>(0.30, 0.26, 0.19) * (0.8 + 0.5 * mid.g), vec3<f32>(0.10, 0.10, 0.07), smoothstep(0.0, 0.25, -above));
        albedo = mix(silt, albedo, weight);
        weight = max(weight, 1.0 - smoothstep(0.0, 0.03, above));
    }

    // Nässe: Kapillarsaum über dem Spiegel und alles darunter, dunkler und satter.
    let wet = 1.0 - smoothstep(0.004, 0.016 + 0.02 * mid.r, above);
    albedo *= mix(1.0, 0.5, wet);
    return vec4<f32>(max(albedo, vec3<f32>(0.005)), clamp(weight, 0.0, 1.0));
}
