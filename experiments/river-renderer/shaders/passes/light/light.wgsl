// Stufe `light`: G-Buffer beleuchten, Himmel zeichnen, Luft davor legen. Diffus
// Lambert mit Sonne, Himmel und Abpraller aus common/light.wgsl; Glanz GGX
// für Sonne und Himmel. `scene_color` ist danach vollständig: Wasser spiegelt
// und bricht ein Bild mit Himmel und Dunst.
#import "common/fullscreen.wgsl"
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"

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

fn sky_pixel(uv: vec2<f32>) -> vec3<f32> {
    let ray = view_ray(uv);
    // Zwischen ferner Schnittebene und wahrem Horizont steht Dunst.
    var c = sky_radiance(normalize(vec3<f32>(ray.x, max(ray.y, 0.003), ray.z)));
    if (sw_on(SW_SUN_DISK)) {
        c += sun_disk(ray);
    }
    return apply_air(c, frame.camera_pos.xyz + ray * AIR_FAR);
}

@fragment
fn fs_main(in: FullscreenOut) -> @location(0) vec4<f32> {
    let pix = vec2<i32>(in.pos.xy);
    let s = gbuffer_load(pix);
    if (s.class_id == CLASS_NONE) {
        return vec4<f32>(select(sky_pixel(in.uv), vec3<f32>(0.0), sw_on(SW_DEBUG_VIEW)), 1.0);
    }
    let point = ShadePoint(s.world, s.normal, in.uv, s.class_id);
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
        case 8u: { return vec4<f32>(sky_light(s.world, s.normal), 1.0); }
        case 9u: { return vec4<f32>(bounce_light(s.world, s.normal), 1.0); }
        default: { return vec4<f32>(sky_light(s.world, s.normal) / sky_irradiance(s.normal), 1.0); }
    }
    let v = normalize(frame.camera_pos.xyz - s.world);
    if (s.class_id == CLASS_WATER) {
        let c = s.albedo * irradiance(s.world, s.normal);
        let r = reflect(-v, s.normal);
        let f = 0.02 + 0.98 * pow(1.0 - max(dot(s.normal, v), 0.0), 5.0);
        return vec4<f32>(apply_air(mix(c, scene_radiance(s.world, r, 0.02), f), s.world), 1.0);
    }
    let albedo = surface_albedo(s.albedo);
    var c = vec3<f32>(0.0);
    let f0 = 0.04;
    if (sw_on(SW_SUN)) {
        let ndl = dot(s.normal, sun_dir);
        if (ndl > 0.0) {
            let e = sun_light(s.world.y) * ndl * sun_visibility(point);
            c += e * (albedo + PI * ggx(s.normal, v, sun_dir, s.roughness, f0));
        }
    }
    if (sw_on(SW_SKY_LIGHT)) {
        let sky = sky_light(s.world, s.normal);
        c += albedo * (sky + bounce_light(s.world, s.normal));
        // Himmelsglanz rauer Flächen: Himmel in Spiegelrichtung, so weit
        // verdeckt wie das diffuse Himmelslicht.
        let r = normalize(mix(reflect(-v, s.normal), s.normal, s.roughness * s.roughness));
        let open = clamp(sky.g / max(sky_irradiance(s.normal).g, 1e-4), 0.0, 1.0);
        c += env_brdf(f0, s.roughness, max(dot(s.normal, v), 0.0)) * open
            * mix(sky_radiance(vec3<f32>(r.x, max(r.y, 0.02), r.z)), sky_irradiance(r), s.roughness);
    }
    return vec4<f32>(apply_air(c, s.world), 1.0);
}
