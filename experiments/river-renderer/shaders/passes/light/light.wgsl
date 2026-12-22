// Stufe `light`: G-Buffer beleuchten, Himmel zeichnen, Luft davor legen. Diffus
// Lambert mit Sonne, Himmel und Abpraller aus common/light.wgsl; Glanz GGX
// für Sonne und Himmel. `scene_color` ist danach vollständig: Wasser spiegelt
// und bricht ein Bild mit Himmel und Dunst.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "common/relief_shade.wgsl"
#import "passes/light/aue_debug.wgsl"
#import "passes/light/wet.wgsl"

// Was ein Blatt durchlässt, bezogen auf das, was es zurückwirft: gelbgrün.
const LEAF_THROUGH = vec3<f32>(0.41, 0.47, 0.14);

fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32, f0: f32) -> f32 {
    let h = normalize(v + l);
    let ndl = max(dot(n, l), 1e-3);
    let ndv = max(dot(n, v), 1e-3);
    let ndh = max(dot(n, h), 0.0);
    let a = max(roughness * roughness, 0.002);
    let a2 = a * a;
    let d = a2 / (PI * pow(ndh * ndh * (a2 - 1.0) + 1.0, 2.0));
    let vis = 0.5 / (ndl * sqrt(ndv * ndv * (1.0 - a2) + a2) + ndv * sqrt(ndl * ndl * (1.0 - a2) + a2));
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
    return d * vis * f;
}

// Anteil des Himmels, den eine raue Fläche spiegelt (Karis 2014, Näherung).
fn env_brdf(f0: f32, roughness: f32, ndv: f32) -> f32 {
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * ndv)) * r.x + r.y;
    return f0 * (-1.04 * a004 + r.z) + 1.04 * a004 + r.w;
}

// Kontaktschatten: ein kurzer Strahl zur Sonne im Tiefenbild für alles, was
// feiner ist als ein Texel der Schattenhöhen (Uferkanten, Felsen, Stämme).
// Bäume wirft das Kronenfeld, ihre Pixel zählen hier nicht.
fn contact_visibility(s: Surface, pix: vec2<i32>) -> f32 {
    let reach = 4.0 * light_info.sun_map.w / f32(textureDimensions(field_sun_h).x);
    let dist = distance(s.world, frame.camera_pos.xyz);
    let pixel = 2.0 * tan(0.5 * frame.camera.y) * frame.viewport.w * dist;
    // Nur wo der Strahl einige Pixel lang ist.
    let fade = smoothstep(3.0, 7.0, reach / pixel);
    if (fade <= 0.0) {
        return 1.0;
    }
    let steps = 12;
    let origin = s.world + s.normal * (0.6 * pixel + 0.004);
    let offset = fract(52.9829189 * fract(dot(vec2<f32>(pix), vec2<f32>(0.06711056, 0.00583715)))
        + noise_phase());
    let near = frame.camera_pos.w;
    let far = frame.camera.x;
    var hit = 0.0;
    for (var k = 0; k < steps; k++) {
        let f = (f32(k) + offset) / f32(steps);
        let clip = frame.view_proj * vec4<f32>(origin + frame.sun_dir.xyz * reach * f, 1.0);
        let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
        if (any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
            break;
        }
        let at = vec2<i32>(uv * frame.viewport.xy);
        // Abstand entlang der Blickachse aus der Reverse-Z-Tiefe (s. `Camera::proj`).
        let behind = clip.w - near * far / (depth_at(at) * (far - near) + near);
        if (behind > 0.3 * pixel && behind < 2.5 * reach && textureLoad(gb_id, at, 0).r >> 28u != CLASS_VEGETATION) {
            hit = max(hit, 1.0 - f * f);
        }
    }
    return 1.0 - hit * fade;
}

// HDR.a (zeitliche Verlässlichkeit): im Halbschatten einer ziehenden Wolke
// ändert sich die Farbe, ohne dass sich etwas bewegt.
fn cloud_shade_trust(world: vec3<f32>) -> f32 {
    let t = cumulus_sun_transmit(world);
    let steady = 1.0 - 1.6 * t * (1.0 - t) * step(1e-6, frame.time.y * sw(SW_CLOUD_WIND));
    if (shower_strength() <= 0.0 || light_info.shower.z == 0.0) {
        return steady;
    }
    // Der Rand des Sonnenfensters: gemeldet wird, was sich wirklich geändert hat.
    let before = shower_at(world, sun_lean(), light_info.shower.x - light_info.shower.z, 0.0).r;
    return min(steady, 1.0 - min(10.0 * abs(shower_sun(world) - before * shower_strength() - 1.0 + shower_strength()), 0.7));
}

// Ganzes HDR.a einer Fläche; das TAAU hält den Verlauf entsprechend kürzer.
fn light_trust(s: Surface) -> f32 {
    let gusty = (s.class_id == CLASS_VEGETATION || s.class_id == CLASS_TERRAIN) && (s.flags & FLAG_GUST) != 0u
        && frame.time.y > 0.0;
    return cloud_shade_trust(s.world) * select(1.0, 0.5, gusty);
}

fn sky_pixel(uv: vec2<f32>) -> vec3<f32> {
    let ray = view_ray(uv);
    // Zwischen ferner Schnittebene und wahrem Horizont steht Dunst.
    let cam = frame.camera_pos.xyz;
    var c = shower_sky(cam, ray, sky_radiance(normalize(vec3<f32>(ray.x, max(ray.y, 0.003), ray.z))), 0.0);
    if (sw_on(SW_SUN_DISK)) {
        c += sun_disk(ray) * shower_sun(cam);
    }
    return apply_air(c, frame.camera_pos.xyz + ray * AIR_FAR);
}

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    var s = gbuffer_load(pix);
    if (s.class_id == CLASS_NONE) {
        return vec4<f32>(select(sky_pixel(in.uv), vec3<f32>(0.0), sw_on(SW_DEBUG_VIEW)), 1.0);
    }
    let point = ShadePoint(s.world, s.normal, in.uv, s.class_id, s.flags);
    let sun_dir = frame.sun_dir.xyz;
    switch (u32(sw(SW_DEBUG_VIEW))) {
        case 0u: {}
        case 1u: { return vec4<f32>(s.albedo, 1.0); }
        case 2u: { return vec4<f32>(s.normal * 0.5 + 0.5, 1.0); }
        case 3u: { return vec4<f32>(vec3<f32>(pow(s.depth, 0.2)), 1.0); }
        case 4u: { return vec4<f32>(0.5 + 0.5 * cos(f32(s.class_id) * vec3<f32>(1.7, 2.9, 4.1)), 1.0); }
        case 5u: { return vec4<f32>(vec3<f32>(s.roughness), 1.0); }
        case 6u: { return vec4<f32>(abs(motion_at(pix)) * frame.viewport.xy / 16.0, 0.0, 1.0); }
        case 7u: { return vec4<f32>(vec3<f32>(sun_visibility(point)), 1.0); }
        case 8u: { return vec4<f32>(terrain_sky_light(s.world, s.normal) * crown_sky_transmit(point), 1.0); }
        case 9u: { return vec4<f32>(terrain_bounce_light(s.world, s.normal) * crown_sky_transmit(point), 1.0); }
        case 11u: {}
        case 12u: { return vec4<f32>(vec3<f32>(light_trust(s)), 1.0); }
        default: { return vec4<f32>(terrain_sky_light(s.world, s.normal) * crown_sky_transmit(point) / sky_irradiance(s.normal), 1.0); }
    }
    // Erst hinter den Prüfbildern: die zeigen den trockenen G-Buffer.
    wet_surface(&s);
    let v = normalize(frame.camera_pos.xyz - s.world);
    let albedo = surface_albedo(s.albedo);
    let relief = relief_shade(s.class_id, s.instance);
    var c = vec3<f32>(0.0);
    let f0 = 0.04;
    let foliage = s.class_id == CLASS_VEGETATION && (s.flags & FLAG_FOLIAGE) != 0u;
    if (sw_on(SW_SUN)) {
        let ndl = dot(s.normal, sun_dir);
        if (ndl > 0.0 || foliage) {
            var lit = sun_visibility(point);
            if (lit > 0.0 && sw_on(SW_SUN_CONTACT) && s.class_id != CLASS_VEGETATION) {
                // Gleiche Werfer wie im Feld: das Minimum, nicht das Produkt.
                lit = min(lit, contact_visibility(s, pix));
            }
            let e = sun_light(s.world.y) * lit * relief.y;
            if (ndl > 0.0) {
                // Laub glänzt nur Blatt für Blatt: als glatte Hülle stünden Kronen gegen
                // die Sonne weiß da.
                let gloss = select(1.0, 0.15, foliage);
                c += e * ndl * (albedo + gloss * PI * ggx(s.normal, v, sun_dir, s.roughness, f0));
            }
            if (foliage) {
                // Durchscheinendes Laub, am stärksten gegen die Sonne gesehen.
                let back = 0.5 - 0.5 * ndl;
                let phase = 0.35 + 1.1 * pow(max(dot(-v, sun_dir), 0.0), 3.0);
                c += e * albedo * LEAF_THROUGH * (back * phase);
            }
        }
    }
    if (sw_on(SW_SKY_LIGHT)) {
        // Das Kronenfeld enthält auch den eigenen Baum, `surface_ao` rechnet dieselbe Krone
        // noch einmal: für Bäume gilt die stärkere Verdeckung, nicht das Produkt. Kraut
        // (Flag 2) steht nicht im Feld.
        let stand = crown_sky_transmit(point);
        let tree = s.class_id == CLASS_VEGETATION && (s.flags & 2u) == 0u;
        let crowns = relief.x * select(stand * surface_ao(s), min(stand, surface_ao(s)), tree);
        let sky = terrain_sky_light(s.world, s.normal) * crowns;
        c += albedo * (sky + terrain_bounce_light(s.world, s.normal) * crowns);
        if (foliage) {
            // Blätter und Nadeln lassen auch das Himmelslicht der Rückseite durch.
            c += albedo * LEAF_THROUGH * terrain_sky_light(s.world, -s.normal) * crowns;
        }
        // Himmelsglanz rauer Flächen: Himmel in Spiegelrichtung, so weit
        // verdeckt wie das diffuse Himmelslicht.
        let r = normalize(mix(reflect(-v, s.normal), s.normal, s.roughness * s.roughness));
        let open = clamp(sky.g / max(free_sky_light(s.world, s.normal).g, 1e-4), 0.0, 1.0);
        c += env_brdf(f0, s.roughness, max(dot(s.normal, v), 0.0)) * open
            * mix(shower_sky(s.world, r, sky_radiance(vec3<f32>(r.x, max(r.y, 0.02), r.z)), s.roughness), free_sky_light(s.world, r), s.roughness);
    }
    if (sw_on(SW_DEBUG_VIEW)) {
        return vec4<f32>(aue_debug(c, s.world), 1.0);
    }
    return vec4<f32>(apply_air(c, s.world), light_trust(s));
}
