// Himmels-Tabellen nach Hillaire 2020: Durchlass, Mehrfachstreuung, Himmel;
// dazu die Himmels-Integrale je Azimut und Horizonthöhe für das Lichtfeld.
#import "common/light_fields.wgsl"
#import "fields/light/sky_table.wgsl"

@group(3) @binding(0) var lut_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var<storage, read_write> sky_table: array<vec4<f32>>;
@group(3) @binding(2) var<storage, read_write> globals_out: LightGlobals;

const GROUND_ALBEDO = vec3<f32>(0.08, 0.10, 0.12);   // offenes Meer: Spiegelung, Gischt und Wasserkörper

@compute @workgroup_size(8, 8)
fn cs_transmittance(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(lut_out));
    let p = transmittance_params((vec2<f32>(id.xy) + 0.5) / size);
    let len = max(ray_sphere(p.x, p.y, ATM_TOP), 0.0);
    var tau = vec3<f32>(0.0);
    let steps = 64;
    var t0 = 0.0;
    for (var k = 0; k < steps; k++) {
        let s = f32(k + 1) / f32(steps);
        let t1 = s * s * len;
        let t = 0.5 * (t0 + t1);
        let r = sqrt(p.x * p.x + t * t + 2.0 * p.x * p.y * t);
        tau += atm_medium(r - ATM_GROUND).extinction * (t1 - t0);
        t0 = t1;
    }
    textureStore(lut_out, id.xy, vec4<f32>(exp(-tau), 1.0));
}

struct March {
    light: vec3<f32>,
    multi_as_one: vec3<f32>,
}

// Einfachstreuung entlang eines Strahls. `isotropic`: für die Mehrfachstreu-
// Tabelle (Phase 1/4π, ohne sie selbst), sonst mit Phasen und Tabelle.
fn march(h0: f32, dir_mu: f32, sun_mu: f32, cos_vs: f32, steps: i32, isotropic: bool) -> March {
    let r0 = ATM_GROUND + h0;
    let ground = ray_sphere(r0, dir_mu, ATM_GROUND);
    let len = select(ray_sphere(r0, dir_mu, ATM_TOP), ground, ground > 0.0);
    var out = March(vec3<f32>(0.0), vec3<f32>(0.0));
    var through = vec3<f32>(1.0);
    var t0 = 0.0;
    for (var k = 0; k < steps; k++) {
        let s = f32(k + 1) / f32(steps);
        let t1 = s * s * len;
        let t = mix(t0, t1, 0.4);
        let dt = t1 - t0;
        t0 = t1;
        let r = sqrt(r0 * r0 + t * t + 2.0 * r0 * dir_mu * t);
        let h = r - ATM_GROUND;
        let mu_s = (r0 * sun_mu + t * cos_vs) / r;
        let m = atm_medium(h);
        let step_t = exp(-m.extinction * dt);
        let shadow = select(1.0, 0.0, ray_sphere(r, mu_s, ATM_GROUND) > 0.0);
        let sun = atm_transmittance(h, mu_s) * shadow;
        let all = m.scatter_r + m.scatter_m;
        var source: vec3<f32>;
        if (isotropic) {
            source = sun * all / (4.0 * PI);
        } else {
            source = sun * (m.scatter_r * phase_rayleigh(cos_vs) + m.scatter_m * phase_mie(cos_vs, ATM_HAZE_G))
                + all * atm_multi(h, mu_s);
        }
        let ext = max(m.extinction, vec3<f32>(1e-9));
        out.light += through * (source - source * step_t) / ext;
        out.multi_as_one += through * (all - all * step_t) / ext;
        through *= step_t;
    }
    if (ground > 0.0) {
        let mu_s = (r0 * sun_mu + len * cos_vs) / ATM_GROUND;
        let e = atm_transmittance(0.0, mu_s) * max(mu_s, 0.0) + 0.2 * vec3<f32>(0.3, 0.45, 0.8) * max(mu_s, 0.0);
        out.light += through * e * GROUND_ALBEDO / PI;
    }
    return out;
}

@compute @workgroup_size(8, 8)
fn cs_multi(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = vec2<f32>(id.xy) / 31.0;
    let sun_mu = uv.x * 2.0 - 1.0;
    let h = max(uv.y * uv.y * (ATM_TOP - ATM_GROUND), 0.001);
    let sun = vec3<f32>(sqrt(max(1.0 - sun_mu * sun_mu, 0.0)), sun_mu, 0.0);
    var light = vec3<f32>(0.0);
    var feedback = vec3<f32>(0.0);
    let n = 8;
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let mu = 1.0 - 2.0 * (f32(j) + 0.5) / f32(n);
            let phi = 2.0 * PI * (f32(i) + 0.5) / f32(n);
            let s = sqrt(1.0 - mu * mu);
            let d = vec3<f32>(s * cos(phi), mu, s * sin(phi));
            let m = march(h, mu, sun_mu, dot(d, sun), 24, true);
            light += m.light / f32(n * n);
            feedback += m.multi_as_one / f32(n * n);
        }
    }
    textureStore(lut_out, id.xy, vec4<f32>(light / (1.0 - feedback), 1.0));
}

@compute @workgroup_size(8, 8)
fn cs_sky(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(lut_out));
    let p = sky_view_params((vec2<f32>(id.xy) + 0.5) / size);
    let sun_mu = frame.sun_dir.y;
    let mu = sin(p.y);
    let cos_vs = mu * sun_mu + cos(p.y) * sqrt(max(1.0 - sun_mu * sun_mu, 0.0)) * p.x;
    // Beobachter 300 m über dem Meer.
    let m = march(0.3, mu, sun_mu, cos_vs, 64, false);
    // Der klare Himmel wird bis zum Horizont heller (CIE-Klarhimmel: 0° rund 2 % über
    // 4,5°). Die richtungslose Mehrfachstreuung verliert dort in der dichten Luft
    // gegen ihn einige Prozent, der Horizont stünde als graues Band.
    let horizon = 1.0 + 0.18 * exp(-abs(p.y) / 0.03);
    textureStore(lut_out, id.xy, vec4<f32>(m.light * ATM_SUN_E * PI * horizon, 1.0));
}

// Je Azimut (eine Workgroup) die Himmels-SH von der Horizonthöhe bis zum
// Zenit, aufsummiert von oben: Eintrag k gilt für Horizonte bei table_elevation(k).
@compute @workgroup_size(1)
fn cs_table(@builtin(workgroup_id) id: vec3<u32>) {
    let phi = f32(id.x) * SKY_DPHI;
    var sum = array<vec4<f32>, 3>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var k = SKY_BINS; k >= 0; k--) {
        if (k < SKY_BINS) {
            let t0 = table_elevation(f32(k));
            let t1 = table_elevation(f32(k + 1));
            var l = vec3<f32>(0.0);
            for (var s = 0; s < 16; s++) {
                let e = mix(t0, t1, (f32(s / 4) + 0.5) / 4.0);
                let a = phi + SKY_DPHI * ((f32(s % 4) + 0.5) / 4.0 - 0.5);
                let d = vec3<f32>(cos(e) * cos(a), sin(e), cos(e) * sin(a));
                l += textureSampleLevel(lut_sky, samp_linear, sky_view_uv(d, frame.sun_dir.xyz), 0.0).rgb / 16.0;
            }
            let w = sh_wedge(phi, t0, t1, SKY_DPHI);
            sum[0] += l.r * w;
            sum[1] += l.g * w;
            sum[2] += l.b * w;
        }
        for (var c = 0; c < 3; c++) {
            sky_table[table_index(i32(id.x), k) + c] = sum[c];
        }
    }
}

// Lineares sRGB eines Schwarzen Körpers von `k` Kelvin, Grün = 1
// (Kim u. a. 2002, 4000–25000 K, darunter ihr zweiter Ast).
fn planck_rgb(k: f32) -> vec3<f32> {
    let i = 1000.0 / clamp(k, 1700.0, 25000.0);
    let x = select(-3.0258469 * i * i * i + 2.1070379 * i * i + 0.2226347 * i + 0.24039,
        -0.2661239 * i * i * i - 0.2343589 * i * i + 0.8776956 * i + 0.17991, k < 4000.0);
    let y = select(3.081758 * x * x * x - 5.8733867 * x * x + 3.75112997 * x - 0.37001483,
        -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867, k < 4000.0);
    let xyz = vec3<f32>(x / y, 1.0, (1.0 - x - y) / y);
    let c = vec3<f32>(dot(xyz, vec3<f32>(3.2406, -1.5372, -0.4986)), dot(xyz, vec3<f32>(-0.9689, 1.8758, 0.0415)),
        dot(xyz, vec3<f32>(0.0557, -0.2040, 1.0570)));
    return max(c, vec3<f32>(0.01)) / c.g;
}

@compute @workgroup_size(1)
fn cs_globals() {
    var sh = array<vec4<f32>, 3>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var a = 0; a < SKY_AZIMUTHS; a++) {
        for (var c = 0; c < 3; c++) {
            sh[c] += sky_table[table_index(a, 0) + c];
        }
    }
    globals_out.sky_sh = sh;
    // Belichtungsmesser: Licht, das hier einfällt, nicht, was die Kamera sieht.
    // Graukarte 18 %, halb zur Sonne geneigt.
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let half_up = normalize(up + frame.sun_dir.xyz);
    let sun = ATM_SUN_E * atm_transmittance(0.0, frame.sun_dir.y) * dot(half_up, frame.sun_dir.xyz);
    let sky = vec3<f32>(sh_irradiance(sh[0], up), sh_irradiance(sh[1], up), sh_irradiance(sh[2], up));
    globals_out.meter = vec4<f32>(0.18 * dot(sun + sky, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 0.0, 0.0);
    // Gerechnet wird mit weißer Sonne im All; sie hat 5778 K, sRGB-Weiß ist D65.
    // Die Kamera ist auf `camera_kelvin` abgeglichen.
    globals_out.balance = vec4<f32>(planck_rgb(5778.0) / planck_rgb(sw(SW_CAMERA_KELVIN)), 0.0);
}
