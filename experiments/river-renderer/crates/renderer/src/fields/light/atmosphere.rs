//! Die Atmosphäre: EIN Satz Konstanten für Himmel, Sonnenfarbe am Boden,
//! Himmelslicht und Luftperspektive. Rust rechnet damit die Sonnenfarbe der
//! Frame-Uniforms, WGSL bekommt dieselben Zahlen als `generated/atmosphere.wgsl`.
//!
//! Längen in km, Koeffizienten je km, Kanäle lineares sRGB. Rayleigh und Ozon
//! sind WIRKSAME Werte für die breiten sRGB-Bänder, spektral angepasst mit
//! `scripts/sky_coefficients.py`; die üblichen Einzelwellenlängen (Hillaire
//! 2020) machen Horizont und Abendsonne lila. Der Dunst (Mie) ist spektral: ein
//! klarer, warmer Tag hat eine optische Dicke von 0,1–0,2 bei 550 nm und
//! nimmt mit λ^−1,3 ab (Ångström). Daraus, nicht aus einer Farbkonstanten,
//! kommt die warme Sonne: bei 26° Höhe bleibt vom weißen Sonnenlicht ≈ (1 : 0,9 : 0,65).

use glam::Vec3;

pub const GROUND_KM: f32 = 6360.0;
pub const TOP_KM: f32 = 6460.0;
pub const RAYLEIGH: Vec3 = Vec3::new(6.21e-3, 12.66e-3, 29.83e-3);
pub const RAYLEIGH_KM: f32 = 8.0;
pub const OZONE: Vec3 = Vec3::new(2.86e-3, 1.48e-3, 0.015e-3);
pub const HAZE_KM: f32 = 1.0;
/// Extinktion des Dunsts relativ zu 550 nm.
pub const HAZE_TINT: Vec3 = Vec3::new(0.87, 1.0, 1.24);
/// Dasselbe für feinen Dunst (Ångström-Exponent 1,9) der bodennahen Schicht.
pub const FINE_TINT: Vec3 = Vec3::new(0.82, 1.0, 1.37);
/// Einfachstreu-Albedo des Dunsts: Seesalz verschluckt fast nichts (Festland-Dunst 0,9).
pub const HAZE_ALBEDO: f32 = 0.985;
pub const HAZE_G: f32 = 0.78;
/// Anteil des Dunsts, der gleichmäßig in alle Richtungen streut.
pub const HAZE_SIDE: f32 = 0.4;
/// Bestrahlungsstärke der Sonne über der Atmosphäre, geteilt durch π
/// (mit der Albedo multipliziert ergibt sie eine Leuchtdichte).
pub const SUN_E: f32 = 5.0;

/// Weltmaßstab: 1 Welteinheit = 100 m.
pub const KM_PER_UNIT: f32 = 0.1;

/// Extinktion in Höhe `h` km bei Dunst-Dicke `aod` (550 nm, senkrecht).
fn extinction(h: f32, aod: f32) -> Vec3 {
    let ozone = (1.0 - (h - 25.0).abs() / 15.0).max(0.0);
    RAYLEIGH * (-h / RAYLEIGH_KM).exp() + OZONE * ozone + HAZE_TINT * (aod / HAZE_KM * (-h / HAZE_KM).exp())
}

/// Durchlass von Meereshöhe zur Sonne in Höhe asin(`sin_el`).
pub fn sun_transmittance(sin_el: f32, aod: f32) -> Vec3 {
    let r0 = GROUND_KM + 0.001;
    let b = r0 * sin_el;
    let len = -b + (b * b - r0 * r0 + TOP_KM * TOP_KM).sqrt();
    let n = 400;
    let mut tau = Vec3::ZERO;
    for k in 0..n {
        // Quadratisch verteilt: unten ist die Luft dicht.
        let (a, c) = ((k as f32 / n as f32).powi(2), ((k + 1) as f32 / n as f32).powi(2));
        let t = 0.5 * (a + c) * len;
        let r = (r0 * r0 + t * t + 2.0 * t * b).sqrt();
        tau += extinction(r - GROUND_KM, aod) * ((c - a) * len);
    }
    (-tau).exp()
}

/// `generated/atmosphere.wgsl`.
pub fn wgsl() -> String {
    let v = |c: Vec3| format!("vec3<f32>({:?}, {:?}, {:?})", c.x, c.y, c.z);
    format!(
        "// generiert aus renderer/src/fields/light/atmosphere.rs, nicht editieren\n\
         const ATM_GROUND: f32 = {GROUND_KM:?};\nconst ATM_TOP: f32 = {TOP_KM:?};\n\
         const ATM_RAYLEIGH = {};\nconst ATM_RAYLEIGH_KM: f32 = {RAYLEIGH_KM:?};\n\
         const ATM_OZONE = {};\n\
         const ATM_HAZE_TINT = {};\nconst ATM_HAZE_KM: f32 = {HAZE_KM:?};\n\
         const ATM_HAZE_ALBEDO: f32 = {HAZE_ALBEDO:?};\nconst ATM_HAZE_G: f32 = {HAZE_G:?};\nconst ATM_HAZE_SIDE: f32 = {HAZE_SIDE:?};\n\
         const ATM_FINE_TINT = {};\n\
         const ATM_SUN_E: f32 = {SUN_E:?};\nconst ATM_KM_PER_UNIT: f32 = {KM_PER_UNIT:?};\n",
        v(RAYLEIGH),
        v(OZONE),
        v(HAZE_TINT),
        v(FINE_TINT)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die warme Sonne folgt aus der Luft: rot > grün > blau, tiefer = röter
    /// und dunkler, senkrecht ohne Dunst fast weiß.
    #[test]
    fn sun_reddens_with_air_mass() {
        let ratio = |t: Vec3| t.z / t.x;
        let noon = sun_transmittance(1.0, 0.0);
        let day = sun_transmittance(26f32.to_radians().sin(), 0.15);
        let dusk = sun_transmittance(4f32.to_radians().sin(), 0.15);
        assert!(ratio(noon) > 0.75, "{noon}");
        assert!(day.x > day.y && day.y > day.z, "{day}");
        assert!((0.5..0.75).contains(&ratio(day)), "{day}");
        assert!(ratio(dusk) < 0.25 && dusk.x < 0.6 * day.x, "{dusk}");
        // Kein Magenta bei tiefer Sonne: Grün liegt über dem Mittel von Rot und Blau.
        let evening = sun_transmittance(12f32.to_radians().sin(), 0.15);
        assert!(evening.y > 0.5 * (evening.x + evening.z), "{evening}");
    }
}
