//! Zwischenform eines Baums: Astgerüst und Laub, bevor Dreiecke entstehen.
//! Alle LOD-Stufen werden aus EINEM `Plan` abgeleitet.

use glam::Vec3;

/// Einziges Laub-Element: ein längs gefaltetes Drachenviereck (2 Dreiecke).
/// Je nach Maß ist es ein Blattbüschel, ein benadelter Zweig oder ein
/// Nadelbüschel-Strahl.
#[derive(Clone, Copy)]
pub(crate) struct Blade {
    pub base: Vec3,
    pub dir: Vec3,
    /// Flächennormale vor der Biegung zur Kronenkugel.
    pub up: Vec3,
    pub len: f32,
    pub width: f32,
    /// Spitze sinkt um `len · droop`.
    pub droop: f32,
    /// Auswärtsrichtung der Teilkrone bzw. Etage an dieser Stelle.
    pub bend: Vec3,
    pub color: Vec3,
    pub wind: f32,
    pub phase: f32,
    /// Örtliche Verschattung, feiner als das Dichtegitter: ganzes Element …
    pub shade: f32,
    /// … und zusätzlich an seinem Ansatz (Spitze 1).
    pub root_shade: f32,
    /// 1 Laub, 0 Holz (Aststummel ferner Totholz-Stufen).
    pub leaf: f32,
}

/// Verjüngte Röhre: Stamm (`order` 0), Ast (1) oder Zweig (2).
#[derive(Clone)]
pub(crate) struct Tube {
    pub points: Vec<Vec3>,
    pub radii: Vec<f32>,
    pub wind: Vec<f32>,
    pub order: u8,
    pub phase: f32,
    pub color: [Vec3; 2],
    /// Anteil dunkler Borkenflecken (Birke).
    pub spots: f32,
}

/// Form der fernsten Stufe.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Shell {
    /// Gestapelte Schirme (Nadelbäume mit Etagen).
    Tiers,
    /// Geschlossene Hülle um die Krone.
    Hull,
    /// Keine Krone.
    Bare,
}

pub(crate) struct Plan {
    pub height: f32,
    pub tubes: Vec<Tube>,
    /// Laub für LOD0, LOD1, LOD2.
    pub blades: [Vec<Blade>; 3],
    pub shell: Shell,
    /// Lichtundurchlässigkeit des Laubs im Dichtegitter.
    pub opacity: f32,
}

/// Auslenk-Gewicht: der Stamm schwankt mit der Höhe, Äste zusätzlich mit dem
/// Weg vom Stamm. `reach` ist dieser Weg in Kronenradien.
pub(crate) fn wind(y: f32, height: f32, reach: f32) -> f32 {
    let h = (y / height).clamp(0.0, 1.1);
    (0.35 * h * h + 0.5 * reach.max(0.0).powf(1.3)).min(1.0)
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Lebensalter → Anteil an der Reifehöhe: schnelles Jugendwachstum, das zum
/// Alter hin ausläuft (0 → 0,12; 0,7 → 0,97; 1 → 1,08).
pub(crate) fn growth(age: f32) -> f32 {
    0.12 + 0.96 * (1.0 - (1.0 - age).powf(1.8))
}

/// Punkt auf einem Linienzug bei Anteil `t` seiner Stützstellen.
pub(crate) fn along(points: &[Vec3], t: f32) -> Vec3 {
    let f = t.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let i = (f as usize).min(points.len() - 2);
    points[i].lerp(points[i + 1], f - i as f32)
}
