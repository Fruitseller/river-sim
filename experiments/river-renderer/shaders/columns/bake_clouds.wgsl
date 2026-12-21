#import "clouds.wgsl"
#import "shell.wgsl"

@bind var noise2: texture_2d<f32>;
@bind var clouddens: texture_3d<f32>;
@bind var out_clouddens: texture_storage_3d<rgba8unorm, write>;
@bind var out_cloudvol: texture_storage_3d<rgba8unorm, write>;
@bind var out_cloudsh: texture_storage_2d<r8unorm, write>;

// Türme über Feuchte und Relief: Haufenwolken mit ebener Basis.
@compute @workgroup_size(4, 4, 4)
fn cloud_dens(@builtin(global_invocation_id) g: vec3u) {
    let q = (vec3f(g) + 0.5) / vec3f(textureDimensions(out_clouddens));
    let xz = (q.xz - 0.5) * CL_SPAN;
    let o = vec2f($cloud_x, $cloud_z);
    let big = textureSampleLevel(noise2, rep, (xz + o) * 0.0042, 0.0).x;
    let mid = textureSampleLevel(noise2, rep, (xz + o) * 0.0190 + 0.37, 0.0).x;
    let uv = to_uv(xz);
    var oro = 0.0;
    if (all(abs(uv - 0.5) < vec2f(0.5))) { oro = smoothstep(11.0, 16.0, bed_h(uv, 8.0)); }
    let edge = smoothstep(0.5, 0.42, max(abs(q.x - 0.5), abs(q.z - 0.5)));
    let cover = smoothstep(1.0 - $clouds, 1.28 - $clouds, big * 0.55 + mid * 0.62 + 0.10 * oro) * edge;
    let h = q.y / max(0.16 + 0.80 * cover, 0.05);
    let prof = smoothstep(0.0, 0.10, q.y) * sat(1.25 - h * h);
    let p = vec3f(xz.x, q.y * (CL_Y1 - CL_Y0), xz.y);
    let w = textureSampleLevel(noise3, rep, p * 0.055, 0.0).y;
    let b = textureSampleLevel(noise3, rep, p * 0.13 + 0.2, 0.0).y;
    let billow = 1.0 - 0.7 * w - 0.4 * b;
    let d = sat(cover * prof * 1.9 * (0.35 + billow) - 0.30);
    textureStore(out_clouddens, g, vec4f(sat(d * 1.3), 0.0, sat(h), 1.0));
}

@compute @workgroup_size(4, 4, 4)
fn cloud_light(@builtin(global_invocation_id) g: vec3u) {
    let dim = vec3f(textureDimensions(out_cloudvol));
    let q = (vec3f(g) + 0.5) / dim;
    let v = textureLoad(clouddens, g, 0);
    let p = vec3f((q.x - 0.5) * CL_SPAN, mix(CL_Y0, CL_Y1, q.y), (q.z - 0.5) * CL_SPAN);
    var tau = 0.0;
    var t = 0.15;
    for (var i = 0; i < 14; i++) {
        let s = 0.28 + 0.05 * f32(i);
        let c = cloud_uvw(p + W.sun * (t + 0.5 * s));
        if (c.y > 1.0) { break; }
        tau += textureSampleLevel(clouddens, lin, c, 0.0).x * s;
        t += s;
    }
    textureStore(out_cloudvol, g, vec4f(v.x, exp(-tau * CL_SIGMA * 0.33), v.z, 1.0));
}

@compute @workgroup_size(8, 8)
fn cloud_shade(@builtin(global_invocation_id) g: vec3u) {
    let q = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_cloudsh));
    let p = vec3f((q.x - 0.5) * CL_SPAN, CL_REF, (q.y - 0.5) * CL_SPAN);
    var tau = 0.0;
    let t0 = (CL_Y0 - CL_REF) / W.sun.y; let t1 = (CL_Y1 - CL_REF) / W.sun.y;
    for (var i = 0; i < 32; i++) {
        tau += textureSampleLevel(clouddens, lin, cloud_uvw(p + W.sun * mix(t0, t1, (f32(i) + 0.5) / 32.0)), 0.0).x;
    }
    textureStore(out_cloudsh, g.xy, vec4f(exp(-tau * (t1 - t0) / 32.0 * CL_SIGMA * 0.45)));
}
