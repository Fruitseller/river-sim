//! Ausblick: was „Einebnen" und „Spitzhacke" gleich bewegen, vor dem Klick auf dem Gelände.
//! Warm = Abtrag, kühl = Auftrag, je mehr, desto deckender. Er rechnet jedes Bild aus der
//! gezeigten Fläche und der Regel des Werkzeugs (`Spec::after`): Im Zeitraffer wandert er mit dem
//! Gelände, und im Strich verblasst er in dem Maß, in dem die Wirkung eintritt.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;

use crate::tools::Spec;

/// Ringe des Netzes, viermal so viele Speichen; ein kleiner Pinsel braucht weniger.
const RINGS: std::ops::RangeInclusive<f32> = 4.0..=16.0;
/// So viel Höhe (Welteinheiten) färbt mit halber Kraft, bei kleinem Pinsel dieser Anteil am Radius.
const HALF: f32 = 0.8;
const SHARE: f32 = 0.25;
/// Kleinere Wirkung bleibt ohne Farbe, sonst flimmert eine Ebene.
const LEAST: f32 = 0.04;

/// Farben (linear) für Abtrag und Auftrag, auch in der Werkzeugkarte.
pub const CUT: Vec3 = Vec3::new(1.0, 0.27, 0.03);
pub const FILL: Vec3 = Vec3::new(0.05, 0.55, 1.0);

/// Eine Stelle der gezeigten Fläche.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: Vec3,
    /// Höhenänderung (Welteinheiten).
    pub by: f32,
    /// Deckkraft der Farbe, 0…1; 0 auch, wo etwas davor liegt.
    pub cover: f32,
}

/// Ist die Stelle `at` des Geländes von `eye` aus zu sehen? Der Weg beginnt am Boden: Über ihm
/// werden die Schritte schnell groß, ein Strahl von der Kamera her tastet sich an ihn heran und
/// braucht ein Vielfaches.
pub fn open(ground: &Ground, at: Vec3, eye: Vec3) -> bool {
    let way = eye - at;
    let (dir, end) = (way.normalize_or(Vec3::Y), way.length());
    // Der eigene Boden zählt nicht als Hindernis.
    let mut t = 0.6;
    while t < end {
        let p = at + dir * t;
        let gap = p.y - ground.at(Vec2::new(p.x, p.z));
        if gap < 0.0 {
            return false;
        }
        t += (0.6 * gap).max(0.25);
    }
    true
}

/// Dreiecke des Wirkbereichs, `None` = das Werkzeug hat keinen Ausblick. `still`: Hier wirkt kein
/// Werkzeug (Gletscher).
#[allow(clippy::too_many_arguments)]
pub fn triangles(
    ground: &Ground,
    eye: Vec3,
    (center, radius): (Vec2, f32),
    spec: &Spec,
    (level, strength, scale): (f32, f32, f32),
    still: &dyn Fn(Vec2) -> bool,
) -> Option<Vec<[Point; 3]>> {
    spec.after(0.0, 0.0, strength, 0.0, scale)?;
    let half = HALF.min(SHARE * radius);
    let rings = (6.0 * radius).clamp(*RINGS.start(), *RINGS.end()) as usize;
    let spokes = 4 * rings;
    let point = |ring: usize, spoke: usize| {
        let d = ring as f32 / rings as f32;
        let xz = center + Vec2::from_angle(TAU * spoke as f32 / spokes as f32) * radius * d;
        let y = ground.at(xz);
        let after = spec.after(y, level, strength, d, scale).filter(|_| !still(xz));
        // Unter dem Meeresspiegel ist nichts davon zu sehen.
        let by = after.map_or(0.0, |a| a.max(ground.sea()) - y);
        let at = Vec3::new(xz.x, y, xz.y);
        let much = (by.abs() - LEAST).max(0.0);
        Point { at, by, cover: if much > 0.0 && open(ground, at, eye) { much / (much + half) } else { 0.0 } }
    };
    let points: Vec<Point> = (0..(rings + 1) * spokes).map(|k| point(k / spokes, k % spokes)).collect();
    let quad = |r: usize, s: usize| {
        let at = |r: usize, s: usize| points[r * spokes + s % spokes];
        let [a, b, c, d] = [at(r, s), at(r, s + 1), at(r + 1, s), at(r + 1, s + 1)];
        [[a, c, d], [a, d, b]]
    };
    Some((0..rings * spokes).flat_map(|k| quad(k / spokes, k % spokes)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TOOLS;

    const EYE: Vec3 = Vec3::new(0.0, 290.0, 30.0);

    /// Hang, der nach +x steigt: 1 Welteinheit je 2, bei x = 0 liegt er auf 250.
    fn slope() -> Ground {
        let mut ground = Ground::flat(0.0);
        ground.set_heights(&[0.0, 500.0, 0.0, 500.0], 1.0);
        ground
    }

    fn look(ground: &Ground, tool: usize, at: Vec2, radius: f32, still: &dyn Fn(Vec2) -> bool) -> Vec<Point> {
        let effect = (ground.at(at), 1.0, 24.0);
        triangles(ground, EYE, (at, radius), &TOOLS[tool], effect, still).unwrap().into_iter().flatten().collect()
    }

    /// Am Hang trägt „Einebnen" oben ab und füllt unten auf, in der Mitte ganz, am Rand nichts.
    #[test]
    fn levelling_cuts_uphill_and_fills_downhill() {
        for p in look(&slope(), 3, Vec2::ZERO, 8.0, &|_| false) {
            let (d, up) = (Vec2::new(p.at.x, p.at.z).length() / 8.0, 0.5 * p.at.x);
            assert!(p.by * up <= 1e-4, "{p:?}");
            if d < 0.6 {
                assert!((p.by + up).abs() < 0.1 * up.abs() + 1e-3, "bleibt schief: {p:?}");
            }
            if d > 0.99 {
                assert!(p.by.abs() < 1e-3 && p.cover == 0.0, "{p:?}");
            }
            assert_eq!(p.cover > 0.0, p.by.abs() > LEAST, "{p:?}");
        }
    }

    /// Die Kerbe ist überall Abtrag, in der Mitte so tief wie der Hieb; stärker = tiefer.
    #[test]
    fn a_strike_shows_its_depth() {
        let ground = slope();
        let deepest = |strength: f32| {
            let effect = (0.0, strength, 24.0);
            let t = triangles(&ground, EYE, (Vec2::ZERO, 0.45), &TOOLS[5], effect, &|_| false).unwrap();
            assert!(t.iter().flatten().all(|p| p.by <= 0.0));
            t.iter().flatten().map(|p| p.by).fold(0.0, f32::min)
        };
        assert!((deepest(1.0) + 0.72).abs() < 1e-4 && (deepest(3.0) + 2.16).abs() < 1e-4);
    }

    /// Unter dem Gletscher, unter Wasser und hinter einem Berg gibt es nichts zu färben, und die
    /// übrigen Werkzeuge behalten nur ihr Zeichen.
    #[test]
    fn nothing_is_promised_that_nobody_will_see() {
        let ground = slope();
        assert!(look(&ground, 3, Vec2::ZERO, 8.0, &|_| true).iter().all(|p| p.by == 0.0 && p.cover == 0.0));
        let sea = look(&Ground::flat(0.0), 5, Vec2::ZERO, 0.45, &|_| false);
        assert!(sea.iter().all(|p| p.by == 0.0), "die Kerbe liegt unter Wasser");
        let below = Vec3::new(40.0, 240.0, 0.0);
        let t = triangles(&ground, below, (Vec2::ZERO, 8.0), &TOOLS[3], (250.0, 1.0, 24.0), &|_| false).unwrap();
        assert!(t.iter().flatten().all(|p| p.cover == 0.0));
        for tool in [0, 1, 2, 4] {
            assert!(triangles(&ground, EYE, (Vec2::ZERO, 8.0), &TOOLS[tool], (0.0, 1.0, 24.0), &|_| false).is_none());
        }
    }
}
