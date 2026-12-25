// Volle Auflösung aus halber: jedes Bild marschiert ein Pixel je 2×2-Block, die
// anderen kommen aus dem vorigen Bild, verfolgt über die Entfernung der Wolke
// und auf die Nachbarschaft begrenzt (keine Schlieren). Ohne brauchbares
// Vorbild kantentreu hochskaliert.
#import "common/gbuffer_read.wgsl"
#import "passes/clouds/subpixel.wgsl"

@group(3) @binding(0) var clouds: texture_2d<f32>;
@group(3) @binding(1) var cloud_dist: texture_2d<f32>;       // Szene, Wolke
@group(3) @binding(2) var history: texture_2d<f32>;
@group(3) @binding(3) var history_dist: texture_2d<f32>;     // Szene (0 = leer), Wolke
@group(3) @binding(4) var color_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(5) var dist_out: texture_storage_2d<rg32float, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let pix = vec2<i32>(id.xy);
    if (any(pix >= vec2<i32>(frame.viewport.xy))) {
        return;
    }
    let size = vec2<i32>(textureDimensions(clouds));
    let scale = i32(round(frame.viewport.x / f32(size.x)));
    let sub = cloud_subpixel(scale);
    var dist = CLOUD_FAR;
    if (depth_at(pix) > 0.0) {
        dist = min(distance(world_at(pix), frame.camera_pos.xyz), CLOUD_FAR);
    }
    // Lage im Raster der marschierten Pixel.
    let at = (vec2<f32>(pix) - vec2<f32>(sub)) / f32(scale);
    let base = floor(at);
    let f = at - base;
    // Meist ist ringsum gar keine Wolke, jetzt wie im Vorbild: nichts zu tun.
    let mid = clamp(at + 0.5, vec2<f32>(0.5), vec2<f32>(size) - 0.5) / vec2<f32>(size);
    let e = 1.5 / vec2<f32>(size);
    let clear = min(min(textureSampleLevel(clouds, samp_linear, mid - e, 0.0).a, textureSampleLevel(clouds, samp_linear, mid + e, 0.0).a),
        min(textureSampleLevel(clouds, samp_linear, mid + vec2<f32>(e.x, -e.y), 0.0).a, textureSampleLevel(clouds, samp_linear, mid + vec2<f32>(-e.x, e.y), 0.0).a));
    if (clear >= 1.0 && textureSampleLevel(clouds, samp_linear, mid, 0.0).a >= 1.0) {
        textureStore(color_out, pix, vec4<f32>(0.0, 0.0, 0.0, 1.0));
        textureStore(dist_out, pix, vec4<f32>(dist, 0.0, 0.0, 0.0));
        return;
    }
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    var lo = vec4<f32>(1e9);
    var hi = vec4<f32>(-1e9);
    var cloud = 0.0;
    for (var j = -1; j <= 2; j++) {
        for (var i = -1; i <= 2; i++) {
            let c = clamp(vec2<i32>(base) + vec2<i32>(i, j), vec2<i32>(0), size - 1);
            let v = textureLoad(clouds, c, 0);
            let d = textureLoad(cloud_dist, c, 0).rg;
            let near = abs(d.r - dist) < 0.05 * dist + 0.2;
            if (near) {
                lo = min(lo, v);
                hi = max(hi, v);
            }
            if (i >= 0 && i <= 1 && j >= 0 && j <= 1) {
                let w2 = select(1.0 - f, f, vec2<bool>(i == 1, j == 1));
                let w = (w2.x * w2.y + 1e-3) / (0.02 + abs(d.r - dist) / dist);
                sum += v * w;
                cloud += d.g * w;
                weight += w;
            }
        }
    }
    var color = sum / weight;
    cloud /= weight;
    let marched = all(f < vec2<f32>(1e-3));
    // Nur ein gültiges Vorbild: Beim ersten Bild eines Stands steht hier noch der vorige.
    if (scale > 1 && frame.jitter.w > 0.0 && sw_on(SW_CLOUD_TEMPORAL) && frame.time.w == 0.0) {
        let world = frame.camera_pos.xyz + view_ray(pixel_uv(pix)) * cloud;
        let clip = frame.prev_view_proj * vec4<f32>(world, 1.0);
        let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
        let before = textureLoad(history_dist, vec2<i32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(0.9999)) * vec2<f32>(textureDimensions(history_dist))), 0).r;
        let known = clip.w > 0.0 && all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)) && before > 0.0
            && abs(before - dist) < 0.1 * dist + 0.5;
        if (known) {
            let raw = textureSampleLevel(history, samp_linear, uv, 0.0);
            let old = clamp(raw, min(lo, color), max(hi, color));
            // Passt das Vorbild nicht (schnelle Fahrt nah an der Wolke), zählt überall
            // das neue Bild: verschiedene Anteile zeigten sonst das Marschraster. Ein marschierter Punkt
            // zählt sonst nur 0,4: Nach einem Start sprang mit mehr das Raster.
            let miss = smoothstep(0.02, 0.15, abs(raw.a - old.a));
            color = mix(old, color, mix(select(0.1, 0.4, marched), 1.0, miss));
        }
    }
    textureStore(color_out, pix, color);
    textureStore(dist_out, pix, vec4<f32>(dist, cloud, 0.0, 0.0));
}
