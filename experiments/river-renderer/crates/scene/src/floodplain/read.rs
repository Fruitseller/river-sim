//! Rust-Spiegel von `shaders/common/aue.wgsl`: gleiche Namen, gleiche Zahlen,
//! gleiche Reihenfolge. Damit prüfen die Tests ohne GPU, was der Renderer sieht,
//! und `aue-debug` zeichnet es. Wer hier ändert, ändert dort mit; dass die
//! Konstanten übereinstimmen, prüft `tests.rs`.

use super::{AueFields, CHRON_SIZE};
use crate::channel::{lerp, smoothstep};

pub const HUB: f32 = 0.055;
pub const AMP_MAX: f32 = 0.115;
pub const SLOPE: f32 = 0.45;
pub const LAND: f32 = 0.38;
pub const RIVER: f32 = 0.28;
pub const FLOOR: f32 = 0.55;
pub const SPACING: f32 = 0.5;
pub const MIN_SPACING: f32 = 0.2;
pub const MIN_PX: f32 = 8.0;
pub const SWALE_AT: f32 = 0.58;
pub const AGE_FROM: f32 = 6.37;
pub const AGE_SPAN: f32 = 3.54;
pub const OLD_KEEP: f32 = 0.22;
pub const OLD_WIDEN: f32 = 0.9;
pub const OLD_LEVELS: f32 = 1.2;
pub const EDGE: f32 = 0.085;
pub const ARM_FROM: f32 = 1.0;
pub const ARM_TO: f32 = 1.9;
pub const SCARP_FROM: f32 = 0.02;
pub const SCARP_TO: f32 = 0.06;

/// Zeilen von `aue_chron`: Weg → Phase, dann Höhe und Weg der Wälle.
pub const WAY_ROWS: usize = 8;
pub const WALL_ROWS: usize = 2;

/// Felder wie im Struct `Aue` der WGSL-Datei, dazu `level` (Stufe der Uferlinien)
/// und `spacing` (ihr mittlerer Abstand hier, Welt).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aue {
    pub on: f32,
    pub age: f32,
    pub age01: f32,
    pub set01: f32,
    pub ridge: f32,
    pub line: f32,
    pub amp: f32,
    pub young_dir: [f32; 2],
    pub disc: f32,
    pub scarp: f32,
    pub cut: f32,
    pub oxq: f32,
    pub oxbow: f32,
    pub oxbank: f32,
    pub fill: f32,
    pub w_near: f32,
    pub level: f32,
    pub spacing: f32,
}

/// Lage auf der Altersskala: 0 frisch … 1 sehr alt. Die Drittel der Bankfläche liegen
/// bei 1/3 (1600 Jahre) und 2/3 (5900).
pub fn age01(age: f32) -> f32 {
    (((age + 300.0).ln() - AGE_FROM) / AGE_SPAN).clamp(0.0, 1.0)
}

/// Boden zwischen zwei Wällen im Abstand `gap` (Kanalbreiten): dicht stehende trennt
/// eine tiefe Senke, weite ein breiter, flacherer Boden. Flacher als für ein Mittel von
/// 0 nötig: das gleicht `form::mean_form` über zwei Kanalbreiten aus.
pub fn floor(gap: f32) -> f32 {
    -(FLOOR / gap.max(FLOOR)).sqrt()
}

fn wall_bump(t: f32, old: f32) -> f32 {
    (0.5 + 0.5 * (std::f32::consts::PI * t.min(1.0)).cos()).max(0.0).powf(lerp(1.2, 1.0, old))
}

fn wall_girth(hub: f32) -> f32 {
    hub.sqrt().clamp(0.7, 1.6)
}

/// Profil −1…1 und Höhe gegenüber dem Mittel zu einer Phase der Stufe `level`.
fn wall_level(fields: &AueFields, phase: f32, level: usize, old: f32) -> [f32; 2] {
    let w = CHRON_SIZE[0];
    let k = phase as usize;
    let p = phase - k as f32;
    if k + 1 >= w * WALL_ROWS {
        return [0.0; 2];
    }
    let at = |row: usize, k: usize| fields.chron[(row + k / w) * w + k % w][level];
    let (ha, hb) = (at(WAY_ROWS, k), at(WAY_ROWS, k + 1));
    let gap = at(WAY_ROWS + WALL_ROWS, k + 1) - at(WAY_ROWS + WALL_ROWS, k);
    // Ein hoher Wall ist auch breiter.
    let soft = |hub: f32| (1.0 + OLD_WIDEN * old) * wall_girth(hub);
    let land = (LAND * soft(ha)).min(SWALE_AT * gap);
    let river = (RIVER * soft(hb)).min((1.0 - SWALE_AT) * gap);
    let wall = wall_bump(p * gap / land, old).max(wall_bump((1.0 - p) * gap / river, old));
    [lerp(floor(gap), 1.0, wall), lerp(ha, hb, smoothstep(0.2, 0.8, p))]
}

/// Höhe an einer Schnittkante im Abstand `d` (Welt, + ältere Seite): oben ein Uferwall,
/// eine Böschung, am Fuß eine Senke.
fn edge_profile(d: f32) -> f32 {
    let top = 0.45 * (1.0 - smoothstep(0.06, 0.40, d));
    let foot = -0.55 * (1.0 - smoothstep(0.10, 0.48, -d));
    lerp(foot, top, smoothstep(-0.17, 0.13, d))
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
    let half = fields.res * fields.res;
    let more = |c: usize| near.iter().map(|&(k, w)| w * from_half(fields.form[half + k][c])).sum::<f32>();
    let [year, way, disc, w_near] = [0, 1, 2, 3].map(|c| time(uv, c));
    let info = fields.chron[(CHRON_SIZE[1] - 1) * CHRON_SIZE[0]];
    let step_uv = 1.0 / fields.res as f32;
    let texel = fields.rect[3] * step_uv;
    let (on, age, fill) = (form(3), (info[3] - year).max(0.0), form(2));
    let oxq = if fill >= 0.0 { form(1) } else { 4.0 };
    let oxbow = 1.0 - oxq.clamp(0.0, 1.0);
    let old = age01(age);

    let e = 1.5 * step_uv;
    let slope = [
        time([uv[0] + e, uv[1]], 1) - time([uv[0] - e, uv[1]], 1),
        time([uv[0], uv[1] + e], 1) - time([uv[0], uv[1] - e], 1),
    ]
    .map(|v| v * info[1] / (3.0 * texel));
    let len = slope[0].hypot(slope[1]);
    let known = len > 0.05 && len < 6.0;
    let young_dir = if known { slope.map(|g| -g / len) } else { [0.0; 2] };

    let d4 = near.map(|(k, _)| fields.time[k][2]);
    let closest = d4.iter().fold(f32::MAX, |m, d| m.min(d.abs()));
    let flips = d4.iter().copied().fold(f32::MAX, f32::min) * d4.iter().copied().fold(f32::MIN, f32::max) < 0.0;
    let apart = if flips && closest > texel { closest } else { disc.abs() };
    let disc = if disc >= 0.0 { apart } else { -apart };
    let cut = more(3);
    let scarp = disc.signum() * (1.0 - smoothstep(SCARP_FROM, SCARP_TO, apart)) * cut;
    let arm = 1.0 - smoothstep(ARM_FROM, ARM_TO, oxq);
    let solid = ((on - arm) / (1.01 - arm)).clamp(0.0, 1.0) * smoothstep(0.9, 1.3, oxq);

    let spacing0 = SPACING / len.max(1e-3);
    let need = MIN_SPACING.max(MIN_PX * px);
    let level = ((need / spacing0).log2().max(0.0) + OLD_LEVELS * old).min(3.0);
    let l0 = level as usize;
    let at = way.max(0.0);
    let i = (at as usize).min(CHRON_SIZE[0] * WAY_ROWS - 2);
    let phase = |l: usize| lerp(fields.chron[i][l], fields.chron[i + 1][l], at - i as f32);
    let l1 = (l0 + 1).min(3);
    let (a, b) = (wall_level(fields, phase(l0), l0, old), wall_level(fields, phase(l1), l1, old));
    let t = smoothstep(0.0, 1.0, level - l0 as f32);
    let mean = lerp(a[1], b[1], t);
    let hub = mean * more(0);
    let widest = RIVER * (1.0 + OLD_WIDEN * old) * wall_girth(mean) / len.max(1e-3);
    let amp = (HUB * hub).min(AMP_MAX).min(2.0 * SLOPE * widest / std::f32::consts::PI);
    let spacing = spacing0 * level.exp2();
    let resolved = smoothstep(0.7, 1.0, spacing / need);
    let whole = smoothstep(1.1 * texel, 2.2 * texel, apart);
    let sure = smoothstep(0.0, 0.5, hub);
    let line = lerp(a[0], b[0], t) * sure * resolved * whole * solid;
    let ridge = line * lerp(1.0, OLD_KEEP, old);
    Aue {
        on,
        age,
        age01: old,
        set01: more(1),
        ridge,
        line,
        amp,
        young_dir,
        disc,
        scarp,
        cut,
        oxq,
        oxbow,
        oxbank: more(2),
        fill: fill.clamp(0.0, 1.0),
        w_near,
        level,
        spacing,
    }
}

/// Höhenbeitrag (Welt-Y), vor `channel_carve` zu addieren.
pub fn aue_relief(fields: &AueFields, xz: [f32; 2]) -> f32 {
    let a = aue_at(fields, xz, 0.0);
    mean_form(fields, xz) + 0.5 * a.amp * a.ridge + EDGE * a.cut * edge_profile(a.disc)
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
