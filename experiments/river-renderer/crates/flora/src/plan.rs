//! Zwischenform eines Baums: Astgerüst und Laub, bevor Dreiecke entstehen.
//! Alle LOD-Stufen werden aus EINEM `Plan` abgeleitet.

use glam::Vec3;

/// Umriss eines Laub-Elements vom Ansatz (0, 0) zur Spitze (1, 0). Punkte sind
/// (längs, quer in halben Breiten).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Outline {
    /// Ein Dreieck mit der vollen Breite am Ansatz: Nadelbündel, Halm.
    Needle,
    /// Randpunkte rechts und links, vom Ansatz zur Spitze. Als Fächer vom
    /// Ansatz gezeichnet: ein Dreieck je Punkt.
    Leaf(&'static [(f32, f32)], &'static [(f32, f32)]),
    /// Laubblatt nahe am Auge: zwei Dreiecke mit Knick an der Mittelrippe,
    /// jede Hälfte mit eigener Normale. Längs-Lage der breitesten Stelle
    /// rechts und links.
    Fold(f32, f32),
}

/// Drachenviereck: Zweigfächer, Büschel ferner Stufen.
pub(crate) const KITE: Outline = Outline::Leaf(&[(0.45, 1.0)], &[(0.45, 1.0)]);

/// Splitter: das einzige Dreieck eines Blattbüschels in LOD1 und LOD2. Schief,
/// damit viele davon nicht nach Muster aussehen.
pub(crate) const SHARD: Outline = Outline::Leaf(&[(0.38, 1.0)], &[]);

/// Gezackter Büschelumriss: dunkle Füllung hinter den Blättern.
pub(crate) const RAGGED: Outline =
    Outline::Leaf(&[(0.22, 0.95), (0.42, 0.50), (0.74, 0.90)], &[(0.30, 1.0), (0.52, 0.45), (0.80, 0.75)]);

/// Dasselbe für Nadelquirle: tiefer geschlitzt.
pub(crate) const SPIKY: Outline =
    Outline::Leaf(&[(0.22, 0.95), (0.40, 0.22), (0.78, 0.70)], &[(0.30, 1.0), (0.46, 0.25), (0.84, 0.55)]);

impl Outline {
    /// Fläche je Länge × Breite.
    pub fn fill(self) -> f32 {
        let side = |points: &[(f32, f32)]| {
            let (mut last, mut sum) = ((0.0, 0.0), 0.0);
            for &p in points.iter().chain(&[(1.0, 0.0)]) {
                sum += (p.0 - last.0) * (p.1 + last.1) * 0.25;
                last = p;
            }
            sum
        };
        match self {
            Outline::Needle | Outline::Fold(..) => 0.5,
            Outline::Leaf(right, left) => side(right) + side(left),
        }
    }
}

/// Einziges Laub-Element: ein gewölbter, längs gefalteter Umriss. Je nach Maß
/// ist es ein Blatt, ein benadelter Zweig, ein Halm oder ein Nadelbündel.
#[derive(Clone, Copy)]
pub(crate) struct Blade {
    pub outline: Outline,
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
    /// Zusätzliches Auslenk-Gewicht an der Spitze.
    pub flex: f32,
    pub phase: f32,
    /// Örtliche Verschattung, feiner als das Dichtegitter: ganzes Element …
    pub shade: f32,
    /// … und zusätzlich an seinem Ansatz (Spitze 1).
    pub root_shade: f32,
    /// 1 Laub, 0 Holz (Aststummel ferner Totholz-Stufen).
    pub leaf: f32,
}

impl Blade {
    pub fn area(&self) -> f32 {
        self.len * self.width * self.outline.fill()
    }
}

/// Oberfläche eines Stamms, als Vertexfarbe und Fußform.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bark {
    /// Anteil dunkler Querbänder (Birke).
    pub spots: f32,
    /// Hell-dunkel-Kontrast der Längsrisse.
    pub streaks: f32,
    /// Verdickung am Fuß, in Wurzelanläufe aufgelöst.
    pub roots: f32,
    /// Rippen des ganzen Querschnitts, zum Fuß hin stärker (Stumpf).
    pub buttress: f32,
    /// Moos auf der Oberseite (liegendes Holz).
    pub moss: f32,
}

/// Verjüngte Röhre: Stamm (`order` 0), Ast (1), Zweig (2) oder Totholz am
/// Boden mit Schnittflächen (3).
#[derive(Clone)]
pub(crate) struct Tube {
    pub points: Vec<Vec3>,
    pub radii: Vec<f32>,
    pub wind: Vec<f32>,
    pub order: u8,
    pub phase: f32,
    pub color: [Vec3; 2],
    pub bark: Bark,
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

/// Üblicher `flex` von Baumlaub.
pub(crate) const FLEX: f32 = 0.08;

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
