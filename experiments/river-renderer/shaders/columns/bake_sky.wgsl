// Einfachstreuung durch Rayleigh, Mie und Ozon plus isotroper Mehrfachanteil
// (Aufbau nach Hillaire 2020, hier direkt integriert statt über LUT-Kette).
#import "sky.wgsl"

@bind var src: texture_2d<f32>;
@bind var out_skymap: texture_storage_2d<rgba16float, write>;

const RG: f32 = 6360.0;
const RT: f32 = 6460.0;
const BR: vec3f = vec3f(5.802e-3, 13.558e-3, 33.1e-3);
const BO: vec3f = vec3f(0.650e-3, 1.881e-3, 0.085e-3);

fn dens(h: f32) -> vec3f {
    return vec3f(exp(-h / 8.0), exp(-h / 1.2), max(0.0, 1.0 - abs(h - 25.0) / 15.0));
}
fn hit_sphere(o: vec3f, d: vec3f, r: f32) -> f32 {
    let b = dot(o, d);
    let q = b * b - dot(o, o) + r * r;
    if (q < 0.0) { return -1.0; }
    return -b + sqrt(q);
}
fn depth(o: vec3f, d: vec3f, n: i32) -> vec3f {
    let l = hit_sphere(o, d, RT);
    var s = vec3f(0.0);
    for (var i = 0; i < n; i++) {
        let p = o + d * l * (f32(i) + 0.5) / f32(n);
        s += dens(max(length(p) - RG, 0.0));
    }
    return s * l / f32(n);
}
fn ext(d: vec3f) -> vec3f {
    let bm = 4.4e-3 * $sky_mie;
    return exp(-(BR * d.x + vec3f(bm * 1.1) * d.y + BO * d.z));
}

@compute @workgroup_size(8, 8)
fn sky_bake(@builtin(global_invocation_id) g: vec3u) {
    let uv = (vec2f(g.xy) + 0.5) / vec2f(textureDimensions(out_skymap));
    var d = sky_dir(uv);
    d = normalize(vec3f(d.x, max(d.y, 0.0), d.z));
    let o = vec3f(0.0, RG + 0.4, 0.0);
    let l = hit_sphere(o, d, RT);
    let bm = 4.0e-3 * $sky_mie;
    let c = dot(d, W.sun);
    let pr = 3.0 / (16.0 * PI) * (1.0 + c * c);
    let gg = 0.78;
    let pm = 3.0 / (8.0 * PI) * (1.0 - gg * gg) * (1.0 + c * c) / ((2.0 + gg * gg) * pow(1.0 + gg * gg - 2.0 * gg * c, 1.5));
    var od = vec3f(0.0);
    var sum = vec3f(0.0);
    let n = 48;
    var t0 = 0.0;
    for (var i = 0; i < n; i++) {
        let t1 = l * pow(f32(i + 1) / f32(n), 2.5);
        let dt = t1 - t0;
        let p = o + d * (t0 + 0.5 * dt);
        let q = dens(max(length(p) - RG, 0.0));
        od += q * dt * 0.5;
        let sun_od = depth(p, W.sun, 12);
        let t_sun = ext(sun_od);
        let t_view = ext(od);
        let scat = BR * q.x;
        let single = (scat * pr + vec3f(bm * q.y * pm)) * t_sun;
        // Mehrfachstreuung: isotrop, gespeist aus dem gestreuten Anteil.
        let ms = (scat + vec3f(bm * q.y)) / (4.0 * PI) * (0.35 * t_sun + vec3f(0.12)) ;
        sum += t_view * (single + ms) * dt;
        od += q * dt * 0.5;
        t0 = t1;
    }
    // Weltraum-Sonne passend zur Sonne am Boden.
    let ground = ext(depth(o, W.sun, 24));
    let e0 = lum(sun_e()) / lum(ground);
    textureStore(out_skymap, g.xy, vec4f(sum * e0 * $sky, 1.0));
}

@compute @workgroup_size(8, 8)
fn sky_mip(@builtin(global_invocation_id) g: vec3u) {
    let c = vec2i(g.xy) * 2;
    let v = textureLoad(src, c, 0) + textureLoad(src, c + vec2i(1, 0), 0) + textureLoad(src, c + vec2i(0, 1), 0) + textureLoad(src, c + vec2i(1, 1), 0);
    textureStore(out_skymap, g.xy, v * 0.25);
}
