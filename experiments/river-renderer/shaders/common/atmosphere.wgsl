// Atmosphäre (Hillaire 2020): Dichten, Phasenfunktionen, Koordinaten der
// Tabellen. Zahlen aus generated/atmosphere.wgsl (renderer/src/fields/light/
// atmosphere.rs). Längen in km, Höhe h über dem Meer.
#import "common/frame.wgsl"
#import "generated/atmosphere.wgsl"

const PI: f32 = 3.14159265;

struct Medium {
    scatter_r: vec3<f32>,   // Rayleigh-Streuung
    scatter_m: vec3<f32>,   // Dunst-Streuung
    extinction: vec3<f32>,
}

fn atm_medium(h: f32) -> Medium {
    let r = ATM_RAYLEIGH * exp(-max(h, 0.0) / ATM_RAYLEIGH_KM);
    let m = ATM_HAZE_TINT * (sw(SW_AIR_HAZE) / ATM_HAZE_KM * exp(-max(h, 0.0) / ATM_HAZE_KM));
    let o = ATM_OZONE * max(1.0 - abs(h - 25.0) / 15.0, 0.0);
    return Medium(r, m * ATM_HAZE_ALBEDO, r + m + o);
}

fn phase_rayleigh(mu: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + mu * mu);
}

// Dunst: starke Vorwärtskeule (Cornette-Shanks) plus gleichmäßiger Sockel. Eine
// Keule allein streut quer und rückwärts dreimal zu wenig, der Horizont
// gegenüber der Sonne wird dann braungrau statt hell.
fn phase_mie(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    return ATM_HAZE_SIDE / (4.0 * PI) + (1.0 - ATM_HAZE_SIDE) * 3.0 / (8.0 * PI) * (1.0 - g2) * (1.0 + mu * mu)
        / ((2.0 + g2) * pow(max(1.0 + g2 - 2.0 * g * mu, 1e-4), 1.5));
}

// Entfernung von (r, mu) zur Kugel `radius`, −1 = verfehlt (r in km ab Erdmitte).
fn ray_sphere(r: f32, mu: f32, radius: f32) -> f32 {
    let d = r * r * (mu * mu - 1.0) + radius * radius;
    if (d < 0.0) {
        return -1.0;
    }
    let s = sqrt(d);
    let near = -r * mu - s;
    let far = -r * mu + s;
    return select(select(-1.0, far, far >= 0.0), near, near >= 0.0);
}

// Transmittance-Tabelle: Abbildung nach Bruneton (viel Auflösung am Horizont).
fn transmittance_uv(r: f32, mu: f32) -> vec2<f32> {
    let h_top = sqrt(ATM_TOP * ATM_TOP - ATM_GROUND * ATM_GROUND);
    let rho = sqrt(max(r * r - ATM_GROUND * ATM_GROUND, 0.0));
    let d = max(-r * mu + sqrt(max(r * r * (mu * mu - 1.0) + ATM_TOP * ATM_TOP, 0.0)), 0.0);
    let d_min = ATM_TOP - r;
    let d_max = rho + h_top;
    return vec2<f32>((d - d_min) / (d_max - d_min), rho / h_top);
}

fn transmittance_params(uv: vec2<f32>) -> vec2<f32> {
    let h_top = sqrt(ATM_TOP * ATM_TOP - ATM_GROUND * ATM_GROUND);
    let rho = h_top * uv.y;
    let r = sqrt(rho * rho + ATM_GROUND * ATM_GROUND);
    let d_min = ATM_TOP - r;
    let d = d_min + uv.x * (rho + h_top - d_min);
    let mu = select((h_top * h_top - rho * rho - d * d) / (2.0 * r * d), 1.0, d == 0.0);
    return vec2<f32>(r, clamp(mu, -1.0, 1.0));
}

fn multi_uv(h: f32, sun_mu: f32) -> vec2<f32> {
    let uv = vec2<f32>(sun_mu * 0.5 + 0.5, sqrt(clamp(h / (ATM_TOP - ATM_GROUND), 0.0, 1.0)));
    return (uv * 31.0 + 0.5) / 32.0;
}

// Sky-View-Tabelle: x = Azimut zur Sonne (0…π, symmetrisch), y = Höhe,
// am Horizont verdichtet.
fn sky_view_uv(dir: vec3<f32>, sun: vec3<f32>) -> vec2<f32> {
    let el = asin(clamp(dir.y, -1.0, 1.0));
    let v = 0.5 + 0.5 * sign(el) * sqrt(abs(el) / (0.5 * PI));
    let a = dir.xz / max(length(dir.xz), 1e-5);
    let b = sun.xz / max(length(sun.xz), 1e-5);
    let cos_az = clamp(dot(a, b), -1.0, 1.0);
    return vec2<f32>(sqrt(acos(cos_az) / PI), v);
}

// Umkehrung: (cos Azimut, Höhe).
fn sky_view_params(uv: vec2<f32>) -> vec2<f32> {
    let c = 2.0 * uv.y - 1.0;
    return vec2<f32>(cos(uv.x * uv.x * PI), sign(c) * c * c * 0.5 * PI);
}
