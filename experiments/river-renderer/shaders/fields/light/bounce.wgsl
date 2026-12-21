// Höhenfeld-Radiosity: `cs_rad` rechnet die Abstrahlung jeder Geländezelle aus
// Sonne, Himmel und dem Abpraller des vorigen Durchgangs, `cs_gather` sammelt
// sie je Texel entlang von 16 Azimuten ein. Jeder Punkt, der über den bisher
// höchsten Winkel steigt, ist sichtbar und belegt genau dieses Intervall.
#import "common/light.wgsl"
#import "fields/light/sky_table.wgsl"

@group(3) @binding(0) var rad_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var rad_src: texture_2d<f32>;
@group(3) @binding(2) var out_r: texture_storage_2d<rgba16float, write>;
@group(3) @binding(3) var out_g: texture_storage_2d<rgba16float, write>;
@group(3) @binding(4) var out_b: texture_storage_2d<rgba16float, write>;
@group(3) @binding(5) var field_color: texture_2d<f32>;
@group(3) @binding(6) var field_filled: texture_2d<f32>;
@group(3) @binding(7) var field_heights: texture_2d<f32>;
@group(3) @binding(8) var field_surface: texture_2d<f32>;    // G Fels, B Schnee

fn xz_of(id: vec2<u32>, size: f32) -> vec2<f32> {
    return frame.field_rect.xy + (vec2<f32>(id) + 0.5) / size * frame.field_rect.w;
}

// Mittlere Albedo der Landfläche, wie der G-Buffer sie zeigt. Mittelwerte der
// Schichten in passes/terrain/material.wgsl (gemessen mit debug_view=1), für
// Wald der Kronenhüllen. Die Makrofarbe taugt nicht: linear gelesen ist ihre
// Wiese mehr als doppelt so hell wie das gezeichnete Material.
fn land_albedo(xz: vec2<f32>, n: vec3<f32>) -> vec3<f32> {
    let uv = sim_uv(xz);
    let surf = textureSampleLevel(field_surface, samp_linear, uv, 0.0);
    let sand = textureSampleLevel(field_color, samp_linear, uv, 0.0).a;
    let slope = length(n.xz) / max(n.y, 0.05);
    var c = vec3<f32>(0.125, 0.122, 0.060);
    c = mix(c, vec3<f32>(0.050, 0.080, 0.025), textureSampleLevel(field_crown, samp_linear, uv, 1.0).a);
    c = mix(c, vec3<f32>(0.175, 0.150, 0.115), max(surf.g, smoothstep(0.9, 1.6, slope)));
    c = mix(c, vec3<f32>(0.300, 0.260, 0.200), sand);
    return mix(c, vec3<f32>(0.75, 0.77, 0.80), surf.b);
}

fn radiosity(id: vec2<u32>, with_bounce: bool) {
    let xz = xz_of(id, f32(textureDimensions(rad_out).x));
    let h = surface_height_lod(xz, 1.0);
    // See nur, wo auch die Sim einen hat (an Land ist `filled` die Sim-Höhe,
    // die Verfeinerung liegt stellenweise darunter).
    let lake = textureSampleLevel(field_filled, samp_linear, sim_uv(xz), 0.0).r * frame.world.x;
    let sim = textureSampleLevel(field_heights, samp_linear, sim_uv(xz), 0.0).r * frame.world.x;
    let level = max(select(-1e3, lake, lake - sim > 0.01), frame.grid.w);
    var n = surface_normal_lod(xz, 1.0);
    var y = h;
    var albedo = surface_albedo(land_albedo(xz, n));
    let water = smoothstep(0.02, 0.08, level - h);
    if (water > 0.5) {
        n = vec3<f32>(0.0, 1.0, 0.0);
        y = level;
        albedo = vec3<f32>(0.02, 0.05, 0.06);
    }
    let p = vec3<f32>(xz.x, y, xz.y);
    // Von außen gesehen strahlt im Wald das Kronendach ab, nicht der dunkle
    // Boden (die Makrofarbe meint den Bewuchs): ohne Verdeckung durch Kronen.
    var e = terrain_sky_light(p, n);
    if (sw_on(SW_SUN)) {
        let v = sun_visibility_lod(p + n * 0.04, 1.0);
        e += sun_light(y) * max(dot(n, frame.sun_dir.xyz), 0.0) * v;
    }
    if (with_bounce) {
        e += terrain_bounce_light(p, n);
    }
    textureStore(rad_out, id, vec4<f32>(albedo * e, water));
}

@compute @workgroup_size(8, 8)
fn cs_rad_first(@builtin(global_invocation_id) id: vec3<u32>) {
    radiosity(id.xy, false);
}

@compute @workgroup_size(8, 8)
fn cs_rad(@builtin(global_invocation_id) id: vec3<u32>) {
    radiosity(id.xy, true);
}

@compute @workgroup_size(8, 8)
fn cs_rad_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= textureDimensions(rad_out))) {
        return;
    }
    let c = vec2<i32>(id.xy) * 2;
    let s = textureLoad(rad_src, c, 0) + textureLoad(rad_src, c + vec2<i32>(1, 0), 0)
        + textureLoad(rad_src, c + vec2<i32>(0, 1), 0) + textureLoad(rad_src, c + vec2<i32>(1, 1), 0);
    textureStore(rad_out, id.xy, 0.25 * s);
}

// Sonne, die eine Wasserfläche nach `to` (Einheitsvektor weg vom Wasser)
// spiegelt: Mikrofacetten mit der Neigungsstreuung bewegten Wassers.
fn water_glint(q: vec3<f32>, to: vec3<f32>) -> vec3<f32> {
    if (to.y <= 0.0) {
        return vec3<f32>(0.0);
    }
    let s = frame.sun_dir.xyz;
    let m = normalize(s + to);
    let var_slope = 0.02;
    let tan2 = (1.0 - m.y * m.y) / max(m.y * m.y, 1e-4);
    let d = exp(-tan2 / var_slope) / (PI * var_slope * pow(m.y, 4.0));
    let f = 0.02 + 0.98 * pow(1.0 - max(dot(m, to), 0.0), 5.0);
    return PI * sun_light(q.y) * sun_visibility_lod(q, 1.0) * f * d / (4.0 * max(to.y, 0.1));
}

@compute @workgroup_size(8, 8)
fn cs_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let xz = xz_of(id.xy, f32(textureDimensions(out_r).x));
    let sea = frame.grid.w;
    let y0 = max(surface_height_lod(xz, 1.5), sea) + 0.02;
    let n = surface_normal_lod(xz, 1.5);
    let texel = surface_texel();
    let rad_scale = surface_texel() / (frame.field_rect.w / f32(textureDimensions(field_rad).x));
    let glint = sw_on(SW_GI_GLINT) && sw_on(SW_SUN);
    var sh = array<vec4<f32>, 3>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var a = 0; a < SKY_AZIMUTHS; a++) {
        let phi = f32(a) * SKY_DPHI;
        let e = vec2<f32>(cos(phi), sin(phi));
        // Unter der eigenen Tangentialebene sieht die Fläche nichts.
        var top = atan(-dot(n.xz, e) / max(n.y, 0.05));
        var d = 3.0 * texel;
        for (var k = 0; k < 24 && d < 80.0; k++) {
            let q = xz + e * d;
            let lod = max(log2(0.35 * d / texel), 0.0);
            let h = max(surface_height_lod(q, lod), sea);
            let el = atan2(h - y0, d);
            if (el > top + 1e-4) {
                let uv = sim_uv(q);
                if (all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0))) {
                    var l = textureSampleLevel(field_rad, samp_linear, uv, max(lod + log2(rad_scale), 0.0));
                    if (glint && l.a > 0.02) {
                        let at = vec3<f32>(q.x, h, q.y);
                        l += vec4<f32>(l.a * water_glint(at, normalize(vec3<f32>(xz.x, y0, xz.y) - at)), 0.0);
                    }
                    let w = sh_wedge(phi, top, el, SKY_DPHI);
                    sh[0] += l.r * w;
                    sh[1] += l.g * w;
                    sh[2] += l.b * w;
                }
                top = el;
            }
            d *= 1.36;
        }
    }
    textureStore(out_r, id.xy, sh[0]);
    textureStore(out_g, id.xy, sh[1]);
    textureStore(out_b, id.xy, sh[2]);
}
