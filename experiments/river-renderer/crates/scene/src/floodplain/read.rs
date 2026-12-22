//! Rust-Spiegel von `shaders/common/aue.wgsl`: gleiche Namen, gleiche Zahlen,
//! gleiche Reihenfolge. Damit prüfen die Tests ohne GPU, was der Renderer sieht,
//! und `aue-debug` zeichnet es. Wer hier ändert, ändert dort mit; dass die
//! Konstanten übereinstimmen, prüft `tests.rs`.

use super::{AueFields, CHRON_SIZE};
use crate::channel::{lerp, smoothstep};

pub const HUB: f32 = 0.03;
pub const AMP_MAX: f32 = 0.044;
pub const SLOPE: f32 = 0.22;
pub const MIN_SPACING: f32 = 0.2;
pub const MIN_PX: f32 = 8.0;
pub const SWALE_AT: f32 = 0.62;
pub const FLAT: f32 = 0.25;
pub const BURY_FROM: f32 = 1500.0;
pub const BURY_TO: f32 = 12000.0;
pub const BURY_KEEP: f32 = 0.35;
pub const ARM_FROM: f32 = 1.0;
pub const ARM_TO: f32 = 1.9;
pub const SCARP_FROM: f32 = 0.02;
pub const SCARP_TO: f32 = 0.06;

/// Felder wie im Struct `Aue` der WGSL-Datei, dazu `level` (Stufe der Uferlinien)
/// und `spacing` (ihr Abstand hier, Welt).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aue {
    pub on: f32,
    pub age: f32,
    pub ridge: f32,
    pub line: f32,
    pub amp: f32,
    pub young_dir: [f32; 2],
    pub disc: f32,
    pub scarp: f32,
    pub oxq: f32,
    pub oxbow: f32,
    pub fill: f32,
    pub w_near: f32,
    pub level: f32,
    pub spacing: f32,
}

pub fn scroll_profile(p: f32) -> f32 {
    let t = if p < SWALE_AT { p / SWALE_AT } else { (1.0 - p) / (1.0 - SWALE_AT) };
    let c = (std::f32::consts::PI * t).cos();
    c - FLAT * (1.0 - c * c)
}

/// Höhe des Walls `k` der Stufe `level` gegenüber dem Mittel.
fn wall_hub(fields: &AueFields, k: usize, level: usize) -> f32 {
    fields.chron[k % (CHRON_SIZE[0] * (CHRON_SIZE[1] - 1))][level]
}

fn ridge_level(fields: &AueFields, phase: f32, level: usize) -> [f32; 2] {
    let phi = phase.max(0.0) / (1 << level) as f32;
    let k = phi as usize;
    let p = phi - k as f32;
    let (a, b) = (wall_hub(fields, k, level), wall_hub(fields, k + 1, level));
    [scroll_profile(p), lerp(a, b, smoothstep(0.2, 0.8, p))]
}

/// Die vier Texel um `uv` und ihre bilinearen Anteile, am Rand geklemmt.
fn corners(res: usize, uv: [f32; 2]) -> [(usize, f32); 4] {
    let axis = |v: f32| {
        let p = v * res as f32 - 0.5;
        let lo = p.floor();
        let at = |i: f32| i.clamp(0.0, res as f32 - 1.0) as usize;
        (at(lo), at(lo + 1.0), p - lo)
    };
    let ((i, i2, u), (j, j2, v)) = (axis(uv[0]), axis(uv[1]));
    [
        (j * res + i, (1.0 - u) * (1.0 - v)),
        (j * res + i2, u * (1.0 - v)),
        (j2 * res + i, (1.0 - u) * v),
        (j2 * res + i2, u * v),
    ]
}

pub fn aue_at(fields: &AueFields, xz: [f32; 2], px: f32) -> Aue {
    let uv = [0, 1].map(|k| (xz[k] - fields.rect[k]) * fields.rect[2]);
    let near = corners(fields.res, uv);
    let time =
        |uv: [f32; 2], c: usize| corners(fields.res, uv).iter().map(|&(k, w)| w * fields.time[k][c]).sum::<f32>();
    let form = |c: usize| near.iter().map(|&(k, w)| w * from_half(fields.form[k][c])).sum::<f32>();
    let [year, phase, disc, w_near] = [0, 1, 2, 3].map(|c| time(uv, c));
    let now = fields.chron[(CHRON_SIZE[1] - 1) * CHRON_SIZE[0]][3];
    let step_uv = 1.0 / fields.res as f32;
    let texel = fields.rect[3] * step_uv;
    let (on, age, fill) = (form(3), (now - year).max(0.0), form(2));
    let oxq = if fill >= 0.0 { form(1) } else { 4.0 };
    let oxbow = 1.0 - oxq.clamp(0.0, 1.0);

    let e = 1.5 * step_uv;
    let slope = [
        time([uv[0] + e, uv[1]], 1) - time([uv[0] - e, uv[1]], 1),
        time([uv[0], uv[1] + e], 1) - time([uv[0], uv[1] - e], 1),
    ];
    let len = slope[0].hypot(slope[1]) / (3.0 * texel);
    let known = len > 0.1 && len < 12.0;
    let young_dir = if known { slope.map(|g| -g / (3.0 * texel * len)) } else { [0.0; 2] };

    let d4 = near.map(|(k, _)| fields.time[k][2]);
    let closest = d4.iter().fold(f32::MAX, |m, d| m.min(d.abs()));
    let flips = d4.iter().copied().fold(f32::MAX, f32::min) * d4.iter().copied().fold(f32::MIN, f32::max) < 0.0;
    let apart = if flips && closest > texel { closest } else { disc.abs() };
    let arm = 1.0 - smoothstep(ARM_FROM, ARM_TO, oxq);
    let solid = ((on - arm) / (1.01 - arm)).clamp(0.0, 1.0) * smoothstep(0.9, 1.3, oxq);
    let disc = if disc >= 0.0 { apart } else { -apart };
    let scarp = disc.signum() * (1.0 - smoothstep(SCARP_FROM, SCARP_TO, apart)) * solid;

    let spacing0 = 1.0 / len.max(1e-3);
    let need = MIN_SPACING.max(MIN_PX * px);
    let level = (need / spacing0).log2().clamp(0.0, 3.0);
    let l0 = level as usize;
    let (a, b) = (ridge_level(fields, phase, l0), ridge_level(fields, phase, (l0 + 1).min(3)));
    let t = smoothstep(0.0, 1.0, level - l0 as f32);
    let spacing = spacing0 * level.exp2();
    let amp = (HUB * lerp(a[1], b[1], t)).min(AMP_MAX).min(SLOPE * spacing / std::f32::consts::PI);
    let resolved = smoothstep(0.7, 1.0, spacing / need);
    let whole = smoothstep(1.4 * texel, 3.4 * texel, apart);
    let alive = lerp(1.0, BURY_KEEP, smoothstep(BURY_FROM, BURY_TO, age));
    // Ein Wall ohne Höhe (Lage unbekannt) ist auch für Material und Bewuchs keiner.
    let sure = smoothstep(0.0, 0.6, lerp(a[1], b[1], t));
    let line = lerp(a[0], b[0], t) * sure * resolved * whole * solid;
    let ridge = line * alive;
    Aue {
        on,
        age,
        ridge,
        line,
        amp,
        young_dir,
        disc,
        scarp,
        oxq,
        oxbow,
        fill: fill.clamp(0.0, 1.0),
        w_near,
        level,
        spacing,
    }
}

/// Höhenbeitrag (Welt-Y), vor `channel_carve` zu addieren.
pub fn aue_relief(fields: &AueFields, xz: [f32; 2]) -> f32 {
    let a = aue_at(fields, xz, 0.0);
    mean_form(fields, xz) + 0.5 * a.amp * a.ridge
}

/// Nur `aue_form.R`.
pub fn mean_form(fields: &AueFields, xz: [f32; 2]) -> f32 {
    let uv = [0, 1].map(|k| (xz[k] - fields.rect[k]) * fields.rect[2]);
    corners(fields.res, uv).iter().map(|&(k, w)| w * from_half(fields.form[k][0])).sum()
}

/// IEEE-Halbfloat → f32 (die Felder sind endlich).
pub fn from_half(b: u16) -> f32 {
    let (s, e, m) = (if b >> 15 == 1 { -1.0 } else { 1.0 }, (b >> 10) & 31, (b & 1023) as f32);
    s * if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15) }
}
