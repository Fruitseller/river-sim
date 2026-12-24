//! Ausblick: was „Einebnen" und „Spitzhacke" gleich bewegen, vor dem Klick auf dem Gelände.
//! Warm = Abtrag, kühl = Auftrag, je mehr, desto deckender. Er rechnet jedes Bild aus der
//! gezeigten Fläche und der Regel des Werkzeugs (`Spec::after`): Im Zeitraffer wandert er mit dem
//! Gelände, und im Strich verblasst er in dem Maß, in dem die Wirkung eintritt. Die Spitzhacke
//! trifft nur wenige Zellen. Ihr Hieb steht deshalb Zelle für Zelle da (`Strike`), mit der Kante,
//! an der er endet (`edge`), und einem Schnitt quer zum Blick (`section`).

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::orbit::Ground;
use sim::Tool;

use crate::tools::Spec;

/// Ringe des Netzes, viermal so viele Speichen; ein kleiner Pinsel braucht weniger.
const RINGS: std::ops::RangeInclusive<f32> = 4.0..=16.0;
/// So viel Höhe (Welteinheiten) färbt mit halber Kraft, bei kleinem Pinsel dieser Anteil am Radius.
const HALF: f32 = 0.8;
const SHARE: f32 = 0.25;
/// Kleinere Wirkung bleibt ohne Farbe, sonst flimmert eine Ebene.
const LEAST: f32 = 0.04;

/// Farben (linear) für Abtrag, Auftrag und Eis, auch in der Werkzeugkarte.
pub const CUT: Vec3 = Vec3::new(1.0, 0.27, 0.03);
pub const FILL: Vec3 = Vec3::new(0.05, 0.55, 1.0);
pub const ICE: Vec3 = Vec3::new(0.42, 0.88, 1.0);

/// Das Raster der Simulation in der Welt.
pub struct Cells<'a> {
    pub origin: Vec2,
    pub cell: f32,
    /// Hier wirkt kein Werkzeug (Gletscher).
    pub still: &'a dyn Fn(Vec2) -> bool,
}

/// Eine Stelle der gezeigten Fläche.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: Vec3,
    /// Höhenänderung (Welteinheiten).
    pub by: f32,
    /// Deckkraft der Farbe, 0…1; 0 auch, wo etwas davor liegt.
    pub cover: f32,
}

/// Steiler steigt das Gelände selten (gemessen 99 % der Landzellen unter 3,5).
const STEEP: f32 = 4.0;

/// Ist die Stelle `at` des Geländes von `eye` aus zu sehen? Der Weg beginnt am Boden. Kein Schritt
/// führt weiter, als ein Hang der Steigung `STEEP` bis zum Strahl braucht, mindestens aber eine
/// halbe Zelle.
pub fn open(ground: &Ground, at: Vec3, eye: Vec3, cell: f32) -> bool {
    let way = eye - at;
    let (dir, end) = (way.normalize_or(Vec3::Y), way.length());
    let nearing = (STEEP * Vec2::new(dir.x, dir.z).length() - dir.y).max(1e-3);
    // Der eigene Boden zählt nicht als Hindernis.
    let mut t = 0.6;
    while t < end {
        let p = at + dir * t;
        let gap = p.y - ground.at(Vec2::new(p.x, p.z));
        if gap < 0.0 {
            return false;
        }
        t += (gap / nearing).max(0.5 * cell);
    }
    true
}

/// Ein Hieb der Spitzhacke auf die Zellen der Simulation. Er ist nur drei Zellen breit: Wo ihre
/// Mitten liegen und welche davon vereist ist, entscheidet, was von ihm zu sehen ist.
pub struct Strike<'a> {
    ground: &'a Ground,
    pub cells: &'a Cells<'a>,
    /// Erste Zelle und Zellen je Seite.
    first: Vec2,
    side: usize,
    /// Abtrag je Zelle (Welteinheiten), ohne und mit Rücksicht auf das Eis.
    deep: Vec<[f32; 2]>,
}

/// Eine Stelle im Schnitt durch den Hieb, `along` = Weg ab der Mitte.
#[derive(Clone, Copy, Debug)]
pub struct Slice {
    pub along: f32,
    pub now: f32,
    pub after: f32,
    /// Hier liegt Eis: Die Mitte der Zelle bleibt stehen, daneben fällt es wie die Fläche ab.
    pub ice: bool,
}

impl Slice {
    pub fn cut(&self) -> bool {
        self.now - self.after > LEAST
    }
}

impl<'a> Strike<'a> {
    pub fn new(
        ground: &'a Ground,
        cells: &'a Cells<'a>,
        (center, radius): (Vec2, f32),
        spec: &Spec,
        (strength, scale): (f32, f32),
    ) -> Strike<'a> {
        let c = (center - cells.origin) / cells.cell;
        let r = radius / cells.cell;
        let first = (c - r).floor();
        let side = (2.0 * r).ceil() as usize + 2;
        let deep = |k: usize| {
            let p = first + Vec2::new((k % side) as f32, (k / side) as f32);
            let by = -spec.after(0.0, 0.0, strength, p.distance(c) / r, scale).unwrap_or(0.0);
            [by, if (cells.still)(cells.origin + p * cells.cell) { 0.0 } else { by }]
        };
        Strike { ground, cells, first, side, deep: (0..side * side).map(deep).collect() }
    }

    /// Abtrag an dieser Stelle ohne und mit Eis, zwischen den Zellen bilinear wie die Fläche.
    fn deep(&self, xz: Vec2) -> Vec2 {
        let p = (xz - self.cells.origin) / self.cells.cell - self.first;
        let top = (self.side - 1) as f32;
        if p.min_element() < 0.0 || p.max_element() > top {
            return Vec2::ZERO;
        }
        let base = p.floor().min(Vec2::splat(top - 1.0));
        let (f, k) = (p - base, base.y as usize * self.side + base.x as usize);
        let at = |k: usize| Vec2::from(self.deep[k]);
        let row = |k: usize| at(k).lerp(at(k + 1), f.x);
        row(k).lerp(row(k + self.side), f.y)
    }

    /// Höhe jetzt und nach dem Hieb. Unter dem Meeresspiegel ist nichts davon zu sehen.
    pub fn at(&self, xz: Vec2) -> (f32, f32) {
        let y = self.ground.at(xz);
        (y, (y - self.deep(xz).y).max(self.ground.sea()).min(y))
    }

    /// Die Kante, an der der Hieb endet, als Strecken; `true` = weil dort Eis liegt.
    pub fn edge(&self) -> Vec<(Vec2, Vec2, bool)> {
        const FINE: usize = 4;
        let count = (self.side - 1) * FINE;
        let place = |i: f32, j: f32| self.cells.origin + (self.first + Vec2::new(i, j) / FINE as f32) * self.cells.cell;
        let over = |xz: Vec2| {
            let (now, after) = self.at(xz);
            now - after - LEAST
        };
        let row = |j: usize| (0..=count).map(|i| place(i as f32, j as f32)).map(|p| (p, over(p))).collect::<Vec<_>>();
        let rows: Vec<_> = (0..=count).map(row).collect();
        let mut out = Vec::new();
        for (j, i) in (0..count).flat_map(|j| (0..count).map(move |i| (j, i))) {
            let (a, b, c, d) = (rows[j][i], rows[j][i + 1], rows[j + 1][i + 1], rows[j + 1][i]);
            // Zwei Dreiecke je Feld: Durch jedes läuft die Kante höchstens einmal.
            for t in [[a, b, c], [a, c, d]] {
                let cross =
                    |(p, u): (Vec2, f32), (q, v): (Vec2, f32)| ((u > 0.0) != (v > 0.0)).then(|| p.lerp(q, u / (u - v)));
                let mut hits = [cross(t[0], t[1]), cross(t[1], t[2]), cross(t[2], t[0])].into_iter().flatten();
                if let (Some(p), Some(q)) = (hits.next(), hits.next()) {
                    let deep = self.deep((p + q) * 0.5);
                    out.push((p, q, deep.x - deep.y > 0.5 * LEAST));
                }
            }
        }
        out
    }

    /// Schnitt durch `center` in Richtung `dir`, `reach` weit nach beiden Seiten.
    pub fn section(&self, center: Vec2, dir: Vec2, reach: f32) -> Vec<Slice> {
        const HALF: i32 = 32;
        let slice = |k: i32| {
            let along = reach * k as f32 / HALF as f32;
            let xz = center + dir * along;
            let (now, after) = self.at(xz);
            Slice { along, now, after, ice: (self.cells.still)(xz) }
        };
        (-HALF..=HALF).map(slice).collect()
    }
}

/// Dreiecke des Wirkbereichs, leer = das Werkzeug hat keinen Ausblick. `strike` ist der Hieb der
/// Spitzhacke, die übrigen Werkzeuge haben keinen.
pub fn triangles(
    ground: &Ground,
    eye: Vec3,
    (center, radius): (Vec2, f32),
    spec: &Spec,
    (level, strength, scale): (f32, f32, f32),
    cells: &Cells,
    strike: Option<&Strike>,
) -> Vec<[Point; 3]> {
    debug_assert_eq!(strike.is_some(), spec.tool == Tool::Pickaxe);
    if spec.after(0.0, 0.0, strength, 0.0, scale).is_none() {
        return Vec::new();
    }
    let half = HALF.min(SHARE * radius);
    let rings = (6.0 * radius).clamp(*RINGS.start(), *RINGS.end()) as usize;
    let spokes = 4 * rings;
    let point = |ring: usize, spoke: usize| {
        let d = ring as f32 / rings as f32;
        let xz = center + Vec2::from_angle(TAU * spoke as f32 / spokes as f32) * radius * d;
        let (y, after) = strike.map_or_else(
            || {
                let y = ground.at(xz);
                let after = spec.after(y, level, strength, d, scale).filter(|_| !(cells.still)(xz));
                (y, after.map_or(y, |a| a.max(ground.sea())))
            },
            |s| s.at(xz),
        );
        let by = after - y;
        let at = Vec3::new(xz.x, y, xz.y);
        let much = (by.abs() - LEAST).max(0.0);
        Point {
            at,
            by,
            cover: if much > 0.0 && open(ground, at, eye, cells.cell) { much / (much + half) } else { 0.0 },
        }
    };
    let points: Vec<Point> = (0..(rings + 1) * spokes).map(|k| point(k / spokes, k % spokes)).collect();
    let quad = |r: usize, s: usize| {
        let at = |r: usize, s: usize| points[r * spokes + s % spokes];
        let [a, b, c, d] = [at(r, s), at(r, s + 1), at(r + 1, s), at(r + 1, s + 1)];
        [[a, c, d], [a, d, b]]
    };
    (0..rings * spokes).flat_map(|k| quad(k / spokes, k % spokes)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TOOLS;

    const EYE: Vec3 = Vec3::new(0.0, 290.0, 30.0);
    const CELL: f32 = 0.15;

    /// Hang, der nach +x steigt: 1 Welteinheit je 2, bei x = 0 liegt er auf 250.
    fn slope() -> Ground {
        let mut ground = Ground::flat(0.0);
        ground.set_heights(&[0.0, 500.0, 0.0, 500.0], 1.0);
        ground
    }

    fn cells(still: &dyn Fn(Vec2) -> bool) -> Cells<'_> {
        Cells { origin: Vec2::ZERO, cell: CELL, still }
    }

    fn look(ground: &Ground, tool: usize, at: Vec2, radius: f32, still: &dyn Fn(Vec2) -> bool) -> Vec<Point> {
        let (spec, cells, effect) = (&TOOLS[tool], cells(still), (ground.at(at), 1.0, 24.0));
        let strike = (tool == 5).then(|| Strike::new(ground, &cells, (at, radius), spec, (1.0, 24.0)));
        triangles(ground, EYE, (at, radius), spec, effect, &cells, strike.as_ref()).into_iter().flatten().collect()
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

    /// Die Kerbe ist überall Abtrag, auf einer Zelle so tief wie der Hieb; stärker = tiefer.
    #[test]
    fn a_strike_shows_its_depth() {
        let ground = slope();
        let deepest = |strength: f32| {
            let (place, free, effect) = ((Vec2::ZERO, 0.45), cells(&|_| false), (0.0, strength, 24.0));
            let strike = Strike::new(&ground, &free, place, &TOOLS[5], (strength, 24.0));
            let t = triangles(&ground, EYE, place, &TOOLS[5], effect, &free, Some(&strike));
            assert!(t.iter().flatten().all(|p| p.by <= 0.0));
            t.iter().flatten().map(|p| p.by).fold(0.0, f32::min)
        };
        // Auf 250 Höhe rechnet f32 noch auf 2e-5 genau.
        assert!((deepest(1.0) + 0.72).abs() < 1e-3 && (deepest(3.0) + 2.16).abs() < 1e-3);
    }

    /// Die Schnittkante ist geschlossen, liegt im Pinsel, umschließt genau, was sichtbar sinkt, und
    /// wächst mit der Stärke. Wo Eis den Hieb aufhält, sagt sie es, und dahinter bleibt alles stehen.
    #[test]
    fn the_edge_is_where_the_strike_ends() {
        let ground = slope();
        let at = Vec2::new(0.04, 0.07);
        let edge = |strength: f32, still: &dyn Fn(Vec2) -> bool| {
            Strike::new(&ground, &cells(still), (at, 0.45), &TOOLS[5], (strength, 24.0)).edge()
        };
        let long = |e: &[(Vec2, Vec2, bool)]| e.iter().map(|(a, b, _)| a.distance(*b)).sum::<f32>();
        let [free, hard] = [1.0, 3.0].map(|s| edge(s, &|_| false));
        for e in [&free, &hard] {
            assert!(e.iter().all(|(a, b, ice)| !ice && a.distance(at) < 0.45 && b.distance(at) < 0.45));
            // Geschlossen: Die Strecken heben sich ringsum auf, jede Ecke gehört zu zweien.
            let near = |p: Vec2| e.iter().flat_map(|(a, b, _)| [a, b]).filter(|q| q.distance(p) < 1e-4).count();
            assert!(e.iter().all(|(a, b, _)| near(*a) >= 2 && near(*b) >= 2));
        }
        assert!(long(&free) > 1.5 && long(&hard) > 1.1 * long(&free), "{} {}", long(&free), long(&hard));

        let ice = |p: Vec2| p.x > 0.1;
        let stopped = edge(1.0, &ice);
        assert!(stopped.iter().any(|e| e.2) && stopped.iter().any(|e| !e.2));
        assert!(stopped.iter().all(|(a, _, _)| a.x < 0.151), "über die erste Eiszelle hinaus");
        assert!(stopped.iter().filter(|e| e.2).all(|(a, _, _)| a.x > 0.0));
        assert!(edge(1.0, &|_| true).is_empty(), "nur Eis: kein Schnitt");
    }

    /// Der Schnitt zeigt dasselbe wie die Fläche: Abtrag bis zur Kante, und eine Zelle Eis mitten
    /// im Hieb steht danach als Turm da.
    #[test]
    fn the_section_shows_what_stays() {
        let ground = slope();
        let ice = |p: Vec2| (p.x - CELL).abs() < 0.5 * CELL;
        let grid = cells(&ice);
        let strike = Strike::new(&ground, &grid, (Vec2::ZERO, 0.45), &TOOLS[5], (1.0, 24.0));
        let line = strike.section(Vec2::ZERO, Vec2::X, 0.9);
        let cut: Vec<f32> = line.iter().filter(|s| s.cut()).map(|s| s.along).collect();
        assert!((-0.45..-0.25).contains(&cut[0]) && (0.25..0.45).contains(cut.last().unwrap()), "{cut:?}");
        assert!((line[32].now - line[32].after - 0.72).abs() < 1e-3 && line[32].along == 0.0);
        let tower = line.iter().min_by(|a, b| (a.along - CELL).abs().total_cmp(&(b.along - CELL).abs())).unwrap();
        assert!(tower.ice && tower.now - tower.after < 0.08, "{tower:?}");
        assert!(line.iter().all(|s| s.after <= s.now && s.ice == ((s.along - CELL).abs() < 0.5 * CELL)));
    }

    /// Auch ein schmaler Grat (Flanken 4:1) verdeckt, was hinter ihm liegt, wo immer er steht.
    #[test]
    fn a_thin_ridge_hides_what_is_behind_it() {
        let dir = std::env::temp_dir().join(format!("riversim-grat-{}", std::process::id()));
        scene::synth::write(&dir, 128).unwrap();
        let scene = scene::Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let (mut ground, w) = (Ground::new(&scene).unwrap(), &scene.manifest.world);
        ground.set_heights(&vec![20.0; w.n * w.n], 1.0);
        let place = |i: usize| w.grid_origin[0] + i as f32 * w.cell;
        let at = Vec3::new(place(8), 20.0, 0.0);
        let eye = at + Vec3::new(400.0, 120.0, 0.0) * w.cell;
        assert!(open(&ground, at, eye, w.cell));
        for ridge in 20..100 {
            // Eine Zelle höher als der Blick, der über ihn geht.
            let top = at.lerp(eye, (place(ridge) - at.x) / (eye.x - at.x)).y + w.cell;
            let height = |k: usize| (top - 4.0 * w.cell * (k % w.n).abs_diff(ridge) as f32).max(at.y);
            ground.set_heights(&(0..w.n * w.n).map(height).collect::<Vec<_>>(), 1.0);
            assert!(!open(&ground, at, eye, w.cell), "Grat {} Zellen weiter", ridge - 8);
        }
    }

    /// Unter dem Gletscher, unter Wasser und hinter einem Berg gibt es nichts zu färben, und die
    /// übrigen Werkzeuge behalten nur ihr Zeichen.
    #[test]
    fn nothing_is_promised_that_nobody_will_see() {
        let ground = slope();
        for tool in [3, 5] {
            assert!(look(&ground, tool, Vec2::ZERO, 8.0, &|_| true).iter().all(|p| p.by == 0.0 && p.cover == 0.0));
        }
        let sea = look(&Ground::flat(0.0), 5, Vec2::ZERO, 0.45, &|_| false);
        assert!(sea.iter().all(|p| p.by == 0.0), "die Kerbe liegt unter Wasser");
        let below = Vec3::new(40.0, 240.0, 0.0);
        let free = cells(&|_| false);
        let t = triangles(&ground, below, (Vec2::ZERO, 8.0), &TOOLS[3], (250.0, 1.0, 24.0), &free, None);
        assert!(!t.is_empty() && t.iter().flatten().all(|p| p.cover == 0.0));
        for tool in [0, 1, 2, 4] {
            let t = triangles(&ground, EYE, (Vec2::ZERO, 8.0), &TOOLS[tool], (0.0, 1.0, 24.0), &free, None);
            assert!(t.is_empty());
        }
    }
}
