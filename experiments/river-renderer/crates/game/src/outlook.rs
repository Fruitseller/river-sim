//! Ausblick: was „Einebnen" und „Spitzhacke" gleich bewegen, vor dem Klick auf dem Gelände.
//! Warm = Abtrag, kühl = Auftrag, je mehr, desto deckender. Er rechnet jedes Bild aus der
//! gezeigten Fläche und der Regel des Werkzeugs (`Spec::after`): Im Zeitraffer wandert er mit dem
//! Gelände, und im Strich verblasst er in dem Maß, in dem die Wirkung eintritt. Die Spitzhacke
//! trifft nur wenige Zellen. Ihr Hieb steht deshalb Zelle für Zelle da (`Strike`), mit der Kante,
//! an der er endet (`edge`), und einem Schnitt quer zum Blick (`section`).

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use renderer::Camera;
use renderer::orbit::Ground;
use sim::Tool;

use crate::tools::Spec;

/// Spalten und Reihen des Netzes; unter `WIDE` Zellen Radius braucht der Pinsel weniger.
const NET: [f32; 2] = [64.0, 80.0];
const WIDE: f32 = 8.0;
/// So viel Höhe (Welteinheiten) färbt mit halber Kraft, bei kleinem Pinsel dieser Anteil am Radius.
const HALF: f32 = 0.8;
const SHARE: f32 = 0.25;
/// Kleinere Wirkung bleibt ohne Farbe, sonst flimmert eine Ebene.
pub const LEAST: f32 = 0.04;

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
    /// Liegt etwas davor, ist sie bis an dessen Kante angehoben.
    pub at: Vec3,
    /// Höhenänderung (Welteinheiten).
    pub by: f32,
    /// Steigung des Blicks vom Auge nach `at`.
    slope: f32,
}

/// Der Wirkbereich als Netz, das genau das deckt, was von ihm zu sehen ist, und nichts doppelt.
#[derive(Default)]
pub struct Net {
    /// Spalte für Spalte, in jeder vom Auge weg.
    pub points: Vec<Point>,
    rows: usize,
}

impl Net {
    /// Dreiecke, auf denen es etwas zu färben gibt, als Plätze in `points`.
    pub fn triangles(&self) -> impl Iterator<Item = [usize; 3]> {
        let column = self.rows + 1;
        let quad = move |k: usize| {
            let [a, b, c, d] = [k, k + 1, k + column, k + column + 1];
            let [p, q, r, s] = [a, b, c, d].map(|k| self.points[k]);
            let moved = [p, q, r, s].iter().any(|p| p.by.abs() > LEAST);
            // Verdeckt: Beide Reihen liegen auf derselben Kante.
            let shown = p.slope != q.slope || r.slope != s.slope;
            (moved && shown).then_some([[a, b, d], [a, d, c]])
        };
        let last = self.points.len().saturating_sub(column);
        (0..last).filter(move |k| k % column < self.rows).filter_map(quad).flatten()
    }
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

/// Höhenänderung, ab der die Farbe mit halber Kraft deckt.
pub fn half(radius: f32) -> f32 {
    HALF.min(SHARE * radius)
}

/// Netz über dem Wirkbereich, leer = das Werkzeug hat keinen Ausblick. `strike` ist der Hieb der
/// Spitzhacke, die übrigen Werkzeuge haben keinen.
///
/// Gezeichnet wird es ohne Tiefe. Deshalb läuft es in Spalten vom Auge weg über das Gelände, und was
/// flacher zu sehen wäre als alles davor, liegt verdeckt und rückt an die Kante, die es verdeckt: Im
/// Bild steigt jede Spalte nur, und kein Dreieck steht vor einem anderen oder vor dem Fels.
#[allow(clippy::too_many_arguments)]
pub fn net(
    ground: &Ground,
    camera: &Camera,
    aspect: f32,
    (center, radius): (Vec2, f32),
    spec: &Spec,
    (level, strength, scale): (f32, f32, f32),
    cells: &Cells,
    strike: Option<&Strike>,
) -> Net {
    debug_assert_eq!(strike.is_some(), spec.tool == Tool::Pickaxe);
    if spec.after(0.0, 0.0, strength, 0.0, scale).is_none() {
        return Net::default();
    }
    /// So nah am Auge (waagerecht) beginnt der Boden.
    const NEAR: f32 = 0.05;
    let flat = |v: Vec3| Vec2::new(v.x, v.z);
    let (eye, forward, up) = (camera.position(), camera.forward(), camera.world_from_camera.y_axis.truncate());
    let (foot, to) = (flat(eye), center - flat(eye));
    // Etwas mehr als das Bild, damit sein Rand gefärbt ist.
    let tan = (0.5 * camera.fov_y).tan() * 1.02;
    let ahead = flat(forward).normalize_or(Vec2::X);

    // Von wo bis wo (Winkel ab `ahead`) der Pinsel reicht, und davon, was im Bild liegt. Steht das Auge
    // über ihm oder blickt es bis unter sich, ist es der volle Kreis.
    let reach = if to.length() > radius { (radius / to.length()).asin() } else { TAU };
    let wide = [-tan, tan].map(|v| match flat(forward + up * v).dot(ahead) {
        f if f > 0.0 => (tan * aspect).atan2(f),
        _ => TAU,
    });
    let (wide, turn) = (wide[0].max(wide[1]), ahead.angle_to(to));
    let (from, till) = ((turn - reach).max(-wide), (turn + reach).min(wide));
    let till = till.min(from + TAU);
    if from >= till {
        return Net::default();
    }

    let [columns, rows] = NET.map(|n| (n * (radius / (WIDE * cells.cell)).clamp(0.25, 1.0)).round() as usize);
    let mut points = Vec::with_capacity((columns + 1) * (rows + 1));
    for column in 0..=columns {
        let dir = Vec2::from_angle(from + (till - from) * column as f32 / columns as f32).rotate(ahead);
        let slope = |t: f32| (ground.at(foot + dir * t) - eye.y) / t;
        let (middle, chord) = (dir.dot(to), (radius * radius - dir.perp_dot(to).powi(2)).max(0.0).sqrt());
        let first = (middle - chord).max(NEAR);
        let last = (middle + chord).max(first);
        // Unter- und Oberkante des Bilds in dieser Spalte.
        let (mut low, mut high) = (f32::MIN, f32::MAX);
        for edge in [forward * tan + up, forward * tan - up] {
            let at = -flat(edge).dot(dir) / edge.y;
            if edge.y > 0.0 { low = low.max(at) } else { high = high.min(at) }
        }
        // Was vor dem Pinsel steht, in Schritten wie `open`.
        let mut horizon = slope(first);
        let mut t = first - 0.5 * cells.cell;
        while t > NEAR {
            let here = slope(t);
            let gap = (horizon - here) * t;
            horizon = horizon.max(here);
            t -= (gap / (STEEP + horizon).max(1e-3)).max(0.5 * cells.cell);
        }
        for row in 0..=rows {
            let t = first + (last - first) * row as f32 / rows as f32;
            let xz = foot + dir * t;
            let (y, after) = strike.map_or_else(
                || {
                    let (y, d) = (ground.at(xz), xz.distance(center) / radius);
                    let after = spec.after(y, level, strength, d, scale).filter(|_| !(cells.still)(xz));
                    (y, after.map_or(y, |a| a.max(ground.sea())))
                },
                |s| s.at(xz),
            );
            horizon = horizon.max((y - eye.y) / t);
            let slope = horizon.max(low).min(high);
            points.push(Point { at: Vec3::new(xz.x, eye.y + slope * t, xz.y), by: after - y, slope });
        }
    }
    Net { points, rows }
}

#[cfg(test)]
mod tests {
    use glam::Mat4;
    use renderer::orbit::Orbit;

    use super::*;
    use crate::tools::TOOLS;

    /// Optik des Spiels.
    const LENS: Camera = Camera { world_from_camera: Mat4::IDENTITY, fov_y: 0.96, near: 0.05, far: 1000.0 };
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

    /// Kamera in `eye`, die nach `at` blickt.
    fn toward(eye: Vec3, at: Vec3) -> Camera {
        let back = eye - at;
        let (dist, yaw, pitch) = (back.length(), back.x.atan2(back.z), back.y.atan2(back.x.hypot(back.z)));
        Orbit { target: at, dist, yaw, pitch }.camera(&LENS)
    }

    fn look(ground: &Ground, tool: usize, at: Vec2, radius: f32, still: &dyn Fn(Vec2) -> bool) -> Net {
        let (spec, cells, level) = (&TOOLS[tool], cells(still), ground.at(at));
        let strike = (tool == 5).then(|| Strike::new(ground, &cells, (at, radius), spec, (1.0, 24.0)));
        let camera = toward(EYE, Vec3::new(at.x, level, at.y));
        net(ground, &camera, 1.6, (at, radius), spec, (level, 1.0, 24.0), &cells, strike.as_ref())
    }

    /// Am Hang trägt „Einebnen" oben ab und füllt unten auf, in der Mitte ganz, am Rand nichts.
    #[test]
    fn levelling_cuts_uphill_and_fills_downhill() {
        let net = look(&slope(), 3, Vec2::ZERO, 8.0, &|_| false);
        assert!(net.triangles().count() > 5000);
        for p in &net.points {
            let (d, up) = (Vec2::new(p.at.x, p.at.z).length() / 8.0, 0.5 * p.at.x);
            assert!(p.by * up <= 1e-4 && (p.at.y - 250.0 - up).abs() < 1e-3, "{p:?}");
            if d < 0.6 {
                assert!((p.by + up).abs() < 0.1 * up.abs() + 1e-3, "bleibt schief: {p:?}");
            }
            if d > 0.99 {
                assert!(p.by.abs() < 0.02, "{p:?}");
            }
        }
    }

    /// Die Kerbe ist überall Abtrag, auf einer Zelle so tief wie der Hieb; stärker = tiefer.
    #[test]
    fn a_strike_shows_its_depth() {
        let ground = slope();
        let deepest = |strength: f32| {
            let (place, free, effect) = ((Vec2::ZERO, 0.45), cells(&|_| false), (0.0, strength, 24.0));
            let strike = Strike::new(&ground, &free, place, &TOOLS[5], (strength, 24.0));
            let camera = toward(EYE, Vec3::Y * 250.0);
            let net = net(&ground, &camera, 1.6, place, &TOOLS[5], effect, &free, Some(&strike));
            assert!(net.points.iter().all(|p| p.by <= 0.0));
            net.points.iter().map(|p| p.by).fold(0.0, f32::min)
        };
        // Auf 250 Höhe rechnet f32 noch auf 2e-5 genau. Die Mitte der Zelle trifft das Netz nur fast.
        let [one, three] = [1.0, 3.0].map(deepest);
        assert!((-0.7201..-0.68).contains(&one) && (three - 3.0 * one).abs() < 1e-3, "{one} {three}");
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

    /// Gelände mit eigenem Raster statt einer Ebene.
    fn raster(name: &str) -> (Ground, scene::World) {
        let dir = std::env::temp_dir().join(format!("riversim-{name}-{}", std::process::id()));
        scene::synth::write(&dir, 128).unwrap();
        let scene = scene::Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        (Ground::new(&scene).unwrap(), scene.manifest.world.clone())
    }

    /// Von Nahem, an einer Steilwand mit Zinnen davor und dahinter, liegt die Farbe auf dem, was dort zu
    /// sehen ist: Je Bildpunkt deckt höchstens ein Dreieck, und seine Höhenänderung ist die der Stelle,
    /// die der Blick trifft.
    #[test]
    fn the_colour_lies_on_what_is_seen() {
        let (mut ground, w) = raster("wand");
        let place = |k: usize| Vec2::from(w.grid_origin) + Vec2::new((k % w.n) as f32, (k / w.n) as f32) * w.cell;
        // Fuß bei z = 0, zwei Zellen bis oben, die Kante gezackt. Davor und dahinter Nadeln.
        let height = |k: usize| {
            let p = place(k) / w.cell;
            let wall = ((-p.y + 2.0 * (0.9 * p.x).sin()) * 0.5).clamp(0.0, 1.0) * 24.0;
            let needle = (12.0 - 3.0 * (Vec2::new(p.x.rem_euclid(9.0), p.y.rem_euclid(11.0)) - 4.5).length()).max(0.0);
            20.0 + (wall + needle) * w.cell
        };
        ground.set_heights(&(0..w.n * w.n).map(height).collect::<Vec<_>>(), 1.0);
        let grid = Cells { origin: w.grid_origin.into(), cell: w.cell, still: &|_| false };
        let (size, spec) = ([800, 500], &TOOLS[3]);
        // Im letzten Fall blickt die Kamera bis unter sich, ein Teil des Pinsels liegt hinter ihr, und
        // die Spalten verteilen sich auf den vollen Kreis.
        let views = [
            (50.0, 55.0, 0.5, 0.45, 10),
            (90.0, 55.0, -0.4, 0.45, 10),
            (50.0, 75.0, 0.3, 1.45, 10),
            (90.0, 20.0, 0.2, 1.12, 20),
        ];
        for (radius, dist, yaw, pitch, most) in views {
            let (radius, middle, level) = (radius * w.cell, Vec2::ZERO, 20.0 + 14.0 * w.cell);
            let camera = Orbit { target: Vec3::Y * level, dist: dist * w.cell, yaw, pitch }.camera(&LENS);
            let net = net(&ground, &camera, 1.6, (middle, radius), spec, (level, 1.0, 24.0), &grid, None);
            let project = camera.projector(size);
            let corner = |k: usize| {
                let (x, y, _) = project(net.points[k].at).unwrap();
                (Vec2::new(x, y), net.points[k].by)
            };
            let shown: Vec<_> = net.triangles().map(|t| t.map(corner)).collect();
            let line = |y: usize| (0..800).step_by(12).map(move |x| Vec2::new(x as f32, y as f32) + 0.37);
            let (mut all, mut off, mut twice) = (0, 0, 0);
            for pixel in (0..500).step_by(12).flat_map(line) {
                let ray = camera.ray(pixel.into(), size);
                let Some(t) = ground.trace(camera.position(), ray, 900.0 * w.cell) else { continue };
                let hit = camera.position() + ray * t;
                let d = Vec2::new(hit.x, hit.z).distance(middle) / radius;
                let real = if d < 1.0 { spec.after(hit.y, level, 1.0, d, 24.0).unwrap() - hit.y } else { 0.0 };
                let over = |[(a, u), (b, v), (c, s)]: &[(Vec2, f32); 3]| {
                    let [a, b, c] = [a, b, c].map(|p| *p - pixel);
                    let (part, area) = ([b.perp_dot(c), c.perp_dot(a), a.perp_dot(b)], (b - a).perp_dot(c - a));
                    let inside = part.iter().all(|e| e * area > 0.0);
                    inside.then(|| (part[0] * u + part[1] * v + part[2] * s) / area)
                };
                let mut drawn = shown.iter().filter_map(over);
                all += 1;
                off += ((drawn.next().unwrap_or(0.0) - real).abs() > 2.0 * w.cell) as usize;
                twice += drawn.next().is_some() as usize;
            }
            assert!(
                all > 2000 && twice == 0 && 100 * off < most * all,
                "{radius}: {off} von {all} daneben, {twice} doppelt"
            );
        }
    }

    /// Auch ein schmaler Grat (Flanken 4:1) verdeckt, was hinter ihm liegt, wo immer er steht, auch einen
    /// ganzen Pinsel.
    #[test]
    fn a_thin_ridge_hides_what_is_behind_it() {
        let (mut ground, w) = raster("grat");
        ground.set_heights(&vec![20.0; w.n * w.n], 1.0);
        let place = |i: usize| w.grid_origin[0] + i as f32 * w.cell;
        let at = Vec3::new(place(8), 20.0, 0.0);
        let eye = at + Vec3::new(400.0, 120.0, 0.0) * w.cell;
        assert!(open(&ground, at, eye, w.cell));
        let camera = toward(eye, at);
        let grid = Cells { origin: w.grid_origin.into(), cell: w.cell, still: &|_| false };
        let brush = (Vec2::new(at.x, at.z), 2.0 * w.cell);
        let bare = |ground: &Ground| {
            net(ground, &camera, 1.6, brush, &TOOLS[3], (25.0, 1.0, 24.0), &grid, None).triangles().next().is_none()
        };
        assert!(!bare(&ground));
        for ridge in 20..100 {
            // So viele Zellen höher als der Blick, der über ihn geht.
            let raise = |ground: &mut Ground, by: f32| {
                let top = at.lerp(eye, (place(ridge) - at.x) / (eye.x - at.x)).y + by * w.cell;
                let height = |k: usize| (top - 4.0 * w.cell * (k % w.n).abs_diff(ridge) as f32).max(at.y);
                ground.set_heights(&(0..w.n * w.n).map(height).collect::<Vec<_>>(), 1.0);
            };
            raise(&mut ground, 1.0);
            assert!(!open(&ground, at, eye, w.cell), "Grat {} Zellen weiter", ridge - 8);
            raise(&mut ground, 3.0);
            assert!(bare(&ground), "Grat {} Zellen weiter", ridge - 8);
        }
    }

    /// Unter dem Gletscher, unter Wasser und hinter einem Berg gibt es nichts zu färben, und die
    /// übrigen Werkzeuge behalten nur ihr Zeichen.
    #[test]
    fn nothing_is_promised_that_nobody_will_see() {
        let ground = slope();
        let bare = |net: Net| net.triangles().next().is_none();
        for (tool, radius) in [(3, 8.0), (5, 0.45)] {
            assert!(!bare(look(&ground, tool, Vec2::ZERO, radius, &|_| false)));
            assert!(bare(look(&ground, tool, Vec2::ZERO, radius, &|_| true)), "nur Eis");
        }
        assert!(bare(look(&Ground::flat(0.0), 5, Vec2::ZERO, 0.45, &|_| false)), "die Kerbe liegt unter Wasser");
        // Dieselbe Blickrichtung aus dem Inneren des Bergs.
        let (free, mut camera) = (cells(&|_| false), toward(EYE, Vec3::Y * 250.0));
        camera.world_from_camera.w_axis.y = 240.0;
        assert!(bare(net(&ground, &camera, 1.6, (Vec2::ZERO, 8.0), &TOOLS[3], (250.0, 1.0, 24.0), &free, None)));
        for tool in [0, 1, 2, 4] {
            assert!(bare(look(&ground, tool, Vec2::ZERO, 8.0, &|_| false)));
        }
    }
}
