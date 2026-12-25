//! Die sechs Werkzeuge und die Regel, welche Hiebe ein Strich an die Simulation schickt. Was ein Hieb bewirkt, steht allein in `SimCore.BrushTool`.

use glam::{Vec2, Vec3};
use sim::{Command, Dab, Tool};

pub struct Spec {
    pub name: &'static str,
    /// Ein Satz für den Hinweis am Knopf.
    pub about: &'static str,
    pub tool: Tool,
    /// Darauf schaltet Shift um (Platz in [`TOOLS`]).
    pub shift: Option<usize>,
    /// Einzelhiebe in diesem Abstand (Sim-Zellen) statt Dauerwirkung: Stillhalten gräbt nicht.
    pub spacing: Option<f32>,
    /// Faktor auf die eingestellte Stärke.
    pub strength: f32,
    /// Größter wirksamer Radius (Sim-Zellen), `Terrain.pickaxeMaxCells`.
    pub max_cells: Option<f32>,
    /// Exponent p des Gewichts (1 − d²)^p, für die Vorschau.
    pub falloff: i32,
}

const fn spec(name: &'static str, tool: Tool, about: &'static str) -> Spec {
    Spec { name, about, tool, shift: None, spacing: None, strength: 1.0, max_cells: None, falloff: 2 }
}

/// Die Taste ist der Platz (1 bis 6).
pub const TOOLS: [Spec; 6] = [
    Spec { shift: Some(1), ..spec("Anheben", Tool::Raise, "Hebt das Gelände, solange du drückst.") },
    Spec { shift: Some(0), ..spec("Absenken", Tool::Lower, "Senkt das Gelände, solange du drückst.") },
    spec("Glätten", Tool::Smooth, "Gleicht Kanten und Buckel aus."),
    spec("Einebnen", Tool::Flatten, "Zieht alles auf die Höhe, bei der der Strich beginnt."),
    spec("Aufrauen", Tool::Roughen, "Gibt glatten Flächen Rinnen und Kuppen."),
    Spec {
        spacing: Some(1.5),
        strength: 1.5,
        max_cells: Some(3.0),
        falloff: 4,
        ..spec("Spitzhacke", Tool::Pickaxe, "Schlägt eine schmale Kerbe entlang des Strichs.")
    },
];

pub const RAISE: usize = 0;

/// Ab dieser Dicke des Eises wirkt kein Werkzeug, `SimConfig.iceMinThickness`.
pub const ICE: f32 = 0.002;

/// So lange (s) hält der Ausblick das Einebnen gedrückt.
pub const HOLD: f32 = 1.0;

/// Das wirksame Werkzeug: Shift tauscht Anheben und Absenken. Im freien Flug heißt Shift nur „schnell“: Wer
/// eilig heranfliegt und klickt, bekommt das Werkzeug, das er gewählt hat.
pub fn effective(tool: usize, shift: bool, flying: bool) -> usize {
    TOOLS[tool].shift.filter(|_| shift && !flying).unwrap_or(tool)
}

impl Spec {
    /// Gewicht im Abstand `d` (Anteil am Radius), wie in `Terrain.forEachBrushCell`.
    pub fn weight(&self, d: f32) -> f32 {
        (1.0 - d * d).max(0.0).powi(self.falloff)
    }

    /// Höhe `y`, nachdem das Werkzeug hier gewirkt hat, für den Ausblick: „Einebnen" nach
    /// [`HOLD`] Sekunden, „Spitzhacke" nach einem Hieb, wie `Terrain.flatten` und
    /// `Terrain.pickaxe`. `None`: kein Ausblick für dieses Werkzeug. `strength` = eingestellte
    /// Stärke, `level` = Zielhöhe, `scale` = Welteinheiten je Sim-Einheit wie bei `y`.
    pub fn after(&self, y: f32, level: f32, strength: f32, d: f32, scale: f32) -> Option<f32> {
        let (w, strength) = (self.weight(d), strength * self.strength);
        match self.tool {
            Tool::Flatten => {
                let left = 1.0 - (0.18 * strength).clamp(0.0, 1.0) * w;
                Some(level + (y - level) * left.powf(60.0 * HOLD))
            }
            Tool::Pickaxe => Some(y - 0.02 * scale * strength * w),
            _ => None,
        }
    }

    /// So breit wirkt der Pinsel wirklich (Welteinheiten).
    pub fn radius(&self, radius: f32, cell: f32) -> f32 {
        self.max_cells.map_or(radius, |c| radius.min(c * cell))
    }
}

/// Einstellung des Pinsels in einem Bild.
#[derive(Clone, Copy)]
pub struct Setting {
    pub tool: usize,
    pub radius: f32,
    pub strength: f32,
}

/// Ein laufender Strich.
pub struct Stroke {
    /// Höhe, wo er das Gelände zuerst berührt, für „Einebnen": in der Simulation (Sim-Einheiten)
    /// und im Bild (Welt-Y).
    pub touched: Option<(f32, f32)>,
    /// Strahl (Auge, Richtung), mit dem der Spieler zuletzt zielte.
    pub sight: Option<(Vec3, Vec3)>,
    /// Ort des letzten Einzelhiebs und des letzten Ziels.
    last: Option<Vec2>,
    aim: Option<Vec2>,
    /// Ging schon ein Hieb hinaus?
    struck: bool,
}

impl Stroke {
    pub fn new() -> Stroke {
        Stroke { touched: None, sight: None, last: None, aim: None, struck: false }
    }

    /// Diese Hiebe als Befehle. Für die Simulation beginnt der Strich erst mit dem ersten: Ein Klick in den Himmel macht
    /// keinen neuen Weltstand, und eine unberührte Insel bleibt es.
    pub fn commands(&mut self, dabs: Vec<Dab>) -> impl Iterator<Item = Command> + use<> {
        let begins = !dabs.is_empty() && !std::mem::replace(&mut self.struck, true);
        begins.then_some(Command::StrokeBegin).into_iter().chain(dabs.into_iter().map(Command::Dab))
    }

    /// Sein Ende, wenn er je begann.
    pub fn end(self) -> Option<Command> {
        self.struck.then_some(Command::StrokeEnd)
    }

    /// Der Zeiger ist nicht auf dem Gelände: Die Spitzhacke füllt die Lücke danach nicht auf.
    pub fn lift(&mut self) {
        self.last = None;
    }

    /// Der letzte Strahl trifft den Boden jetzt bei `to`. Nur der Weg der Hand wird aufgefüllt, nicht
    /// der des Bodens: Wandert eine Uferkante unter dem Zeiger durch, liegt sein Ziel im nächsten Bild
    /// am Hang dahinter, und die Spitzhacke zöge einen Graben bis dorthin.
    pub fn drift(&mut self, to: Vec2) {
        if let (Some(last), Some(aim)) = (&mut self.last, &mut self.aim) {
            *last += to - *aim;
            *aim = to;
        }
    }

    /// Hiebe eines Bilds von `dt` Sekunden mit dem Zeiger bei `at`; `cell` = Sim-Zelle in
    /// Welteinheiten. `seen`: Ist diese Stelle im Bild zu sehen? Führt der Weg der Hand über einen Grat zum
    /// Hang dahinter, liegt ein Tal dazwischen, das niemand sieht: Dort schlägt die Spitzhacke nicht.
    pub fn dabs(&mut self, set: Setting, at: Vec2, cell: f32, dt: f32, seen: impl Fn(Vec2) -> bool) -> Vec<Dab> {
        let spec = &TOOLS[set.tool];
        let dab = |p: Vec2, strength: f32| Dab {
            tool: spec.tool,
            x: p.x,
            z: p.y,
            radius: set.radius,
            strength: strength * spec.strength,
            target: self.touched.map_or(0.0, |t| t.0),
        };
        self.aim = Some(at);
        let Some(spacing) = spec.spacing.map(|s| s * cell) else {
            self.last = None;
            // Wirkung nach Zeit, nicht nach Bildern; nach einem Ruck kein Riesenhieb.
            return vec![dab(at, set.strength * dt.min(0.05) * 60.0)];
        };
        let Some(mut p) = self.last else {
            self.last = Some(at);
            return vec![dab(at, set.strength)];
        };
        let (mut out, mut hidden) = (Vec::new(), false);
        while p.distance(at) >= spacing {
            p += (at - p).normalize() * spacing;
            hidden = !seen(p);
            if !hidden {
                out.push(dab(p, set.strength));
            }
        }
        if hidden {
            // Gleich hinter dem Grat: Wie nach dem Abheben beginnt die Kerbe unter dem Zeiger neu.
            p = at;
            out.push(dab(at, set.strength));
        }
        self.last = Some(p);
        out
    }
}

/// Höhe zwischen den Zellen eines n×n-Felds, bilinear; am Rand geklemmt.
pub fn sample(field: &[f32], n: usize, at: Vec2) -> f32 {
    let p = at.clamp(Vec2::ZERO, Vec2::splat((n - 1) as f32));
    let base = p.floor().min(Vec2::splat(n.saturating_sub(2) as f32));
    let f = p - base;
    let k = base.y as usize * n + base.x as usize;
    let row = |k: usize| field[k] + (field[k + 1] - field[k]) * f.x;
    row(k) + (row(k + n) - row(k)) * f.y
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: f32 = 0.15;
    /// Alles ist zu sehen.
    const ALL: fn(Vec2) -> bool = |_| true;

    fn set(tool: usize) -> Setting {
        Setting { tool, radius: 10.0, strength: 2.0 }
    }

    /// Zwei Zahlen stehen auch in der Simulation; weichen sie ab, zeigt der Ausblick etwas anderes,
    /// als der Hieb tut.
    #[test]
    fn the_caps_match_the_simulation() {
        let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../SimCore/Sources/SimCore");
        let read = |file: &str| std::fs::read_to_string(core.join(file)).unwrap();
        let terrain = read("Terrain.swift");
        let cap = terrain.split("pickaxeMaxCells = ").nth(1).unwrap().lines().next().unwrap();
        assert_eq!(cap.trim().parse().ok(), TOOLS[5].max_cells);
        assert!(read("Config.swift").contains(&format!("var iceMinThickness: Double = {ICE}\n")), "Eisgrenze");
    }

    #[test]
    fn shift_swaps_raise_and_lower_only() {
        assert_eq!((0..6).map(|t| effective(t, true, false)).collect::<Vec<_>>(), [1, 0, 2, 3, 4, 5]);
        assert!((0..6).all(|t| effective(t, false, false) == t && effective(t, true, true) == t));
    }

    /// Eine Sekunde wirkt bei jeder Bildrate gleich, ein Ruck höchstens wie 0,05 s.
    #[test]
    fn a_held_brush_works_by_time_not_by_frames() {
        for fps in [30, 60, 144] {
            let mut s = Stroke::new();
            let sum: f32 = (0..fps)
                .flat_map(|_| s.dabs(set(RAISE), Vec2::ONE, CELL, 1.0 / fps as f32, ALL))
                .map(|d| d.strength)
                .sum();
            assert!((sum - 120.0).abs() < 1e-2, "{fps}: {sum}");
        }
        let long = Stroke::new().dabs(set(RAISE), Vec2::ONE, CELL, 2.0, ALL);
        assert_eq!((long.len(), long[0].strength), (1, 6.0));
    }

    /// Die Spitzhacke schlägt beim Drücken einmal, gräbt im Stillstand nicht weiter und füllt
    /// einen schnellen Strich lückenlos auf.
    #[test]
    fn the_pickaxe_strikes_along_the_way() {
        let mut s = Stroke::new();
        let first = s.dabs(set(5), Vec2::ZERO, CELL, 0.016, ALL);
        assert_eq!((first.len(), first[0].strength, first[0].tool), (1, 3.0, Tool::Pickaxe));
        assert!((0..100).all(|_| s.dabs(set(5), Vec2::ZERO, CELL, 0.016, ALL).is_empty()));
        let way = s.dabs(set(5), Vec2::new(3.0, 0.0), CELL, 0.016, ALL);
        assert_eq!(way.len(), 13);
        for (k, d) in way.iter().enumerate() {
            assert!((d.x - (k + 1) as f32 * 1.5 * CELL).abs() < 1e-4 && d.z == 0.0);
        }
        // Kleine Bewegungen sammeln sich, statt zu verfallen.
        let mut s = Stroke::new();
        let hits: usize =
            (0..=300).map(|k| s.dabs(set(5), Vec2::new(k as f32 * 0.01, 0.0), CELL, 0.016, ALL).len()).sum();
        assert_eq!(hits, 14);
        // Nach dem Abheben beginnt eine neue Kerbe, ohne Linie dorthin.
        s.lift();
        assert_eq!(s.dabs(set(5), Vec2::new(9.0, 0.0), CELL, 0.016, ALL).len(), 1);
        assert!((TOOLS[5].radius(10.0, CELL) - 0.45).abs() < 1e-6 && TOOLS[0].radius(10.0, CELL) == 10.0);
    }

    /// Ein Klick in den Himmel: Die Simulation erfährt nichts davon. Kommt der Zeiger noch aufs Gelände, beginnt der
    /// Strich dort, und nur einmal.
    #[test]
    fn a_click_into_the_sky_is_no_stroke() {
        let mut sky = Stroke::new();
        sky.lift();
        assert_eq!((sky.commands(Vec::new()).count(), sky.end()), (0, None));
        let mut stroke = Stroke::new();
        let mut sent: Vec<Command> = stroke.commands(Vec::new()).collect();
        for _ in 0..2 {
            let dabs = stroke.dabs(set(RAISE), Vec2::ZERO, CELL, 1.0 / 60.0, ALL);
            assert_eq!(dabs.len(), 1);
            sent.extend(stroke.commands(dabs));
        }
        sent.extend(stroke.end());
        assert!(
            matches!(sent[..], [Command::StrokeBegin, Command::Dab(_), Command::Dab(_), Command::StrokeEnd]),
            "{sent:?}"
        );
    }

    /// Was auf dem Weg verdeckt ist, bleibt stehen, davor und dahinter schlägt sie wie sonst. Endet der Weg
    /// gleich hinter dem Verdeckten, trifft sie unter dem Zeiger und geht von dort lückenlos weiter.
    #[test]
    fn the_pickaxe_spares_what_nobody_sees() {
        let spacing = 1.5 * CELL;
        let strike = |s: &mut Stroke, x: f32, seen: fn(Vec2) -> bool| -> Vec<f32> {
            s.dabs(set(5), Vec2::new(x, 0.0), CELL, 0.016, seen).iter().map(|d| d.x).collect()
        };
        const VALLEY: std::ops::Range<f32> = 1.0..2.05;
        let seen: fn(Vec2) -> bool = |p| !VALLEY.contains(&p.x);
        let (mut open, mut s) = (Stroke::new(), Stroke::new());
        let all = [0.0, 3.0].map(|x| strike(&mut open, x, ALL)).concat();
        let some = [0.0, 3.0].map(|x| strike(&mut s, x, seen)).concat();
        let want: Vec<f32> = all.iter().copied().filter(|x| !VALLEY.contains(x)).collect();
        assert!((all.len(), want.len()) == (14, 9) && some == want, "{some:?}");
        let mut s = Stroke::new();
        strike(&mut s, 0.0, seen);
        let end = strike(&mut s, 2.1, seen);
        assert_eq!((end.len(), end.last()), (5, Some(&2.1)), "{end:?}");
        assert!((strike(&mut s, 2.1 + 1.1 * spacing, seen)[0] - 2.1 - spacing).abs() < 1e-5);
        // Nur sie füllt auf. Die anderen wirken unter dem Zeiger, und der ist immer zu sehen.
        for (tool, spec) in TOOLS.iter().enumerate().take(5) {
            let mut s = Stroke::new();
            for x in [0.0, 1.5, 3.0] {
                let d = s.dabs(set(tool), Vec2::new(x, 0.0), CELL, 0.016, |_| false);
                assert!(d.len() == 1 && d[0].x == x, "{}", spec.name);
            }
        }
    }

    /// Der Boden springt unter dem ruhenden Zeiger fort und zurück: Das ist kein Weg. Von dort geht
    /// der Strich lückenlos weiter, sobald die Hand sich regt.
    #[test]
    fn wandering_ground_is_no_way_for_the_pickaxe() {
        let (near, far) = (Vec2::new(-11.2, 14.9), Vec2::new(35.2, 54.0));
        let mut s = Stroke::new();
        assert_eq!(s.dabs(set(5), near, CELL, 0.016, ALL).len(), 1);
        for at in [far, near, near, far] {
            s.drift(at);
            assert!(s.dabs(set(5), at, CELL, 0.016, ALL).is_empty(), "Graben nach {at}");
        }
        let way: Vec<f32> = (1..=20)
            .flat_map(|k| s.dabs(set(5), far + Vec2::new(0.1 * k as f32, 0.0), CELL, 0.016, ALL))
            .map(|d| d.x - far.x)
            .collect();
        assert!(way.len() == 8 && way.iter().enumerate().all(|(k, x)| (x - 0.225 * (k + 1) as f32).abs() < 1e-3));
    }

    #[test]
    fn flatten_keeps_the_height_of_the_first_touch() {
        let mut s = Stroke::new();
        s.touched = Some((0.42, 10.0));
        for x in 0..5 {
            assert_eq!(s.dabs(set(3), Vec2::splat(x as f32), CELL, 0.016, ALL)[0].target, 0.42);
        }
    }

    /// Der Ausblick verspricht, was die Simulation tut: „Einebnen", so lange gedrückt wie
    /// [`HOLD`], und ein Hieb der Spitzhacke, beides am steilsten Hang einer echten Insel.
    #[cfg(feature = "bridge")]
    #[test]
    fn the_outlook_is_what_the_simulation_does() {
        let mut world = simbridge::World::with_grid(1337, 128, Some(0.0)).unwrap();
        let (n, cell) = (world.grid_size(), world.cell_size() as f32);
        let read = |w: &mut simbridge::World| {
            w.prepare_frame().unwrap();
            w.field::<f32>("heights").unwrap()
        };
        let steep = |h: &[f32]| {
            let inner = (20..n - 20).flat_map(|j| (20..n - 20).map(move |i| j * n + i));
            let rise = |k: usize| (h[k + 3] - h[k - 3]).abs() + (h[k + 3 * n] - h[k - 3 * n]).abs();
            inner.filter(|&k| h[k] > 0.45).max_by(|&a, &b| rise(a).total_cmp(&rise(b))).unwrap()
        };
        for (tool, radius) in [(3, 1.5), (5, 10.0)] {
            let before = read(&mut world);
            let k = steep(&before);
            let place = |k: usize| (Vec2::new((k % n) as f32, (k / n) as f32) - (n - 1) as f32 * 0.5) * cell;
            let (at, spec) = (place(k), &TOOLS[tool]);
            let set = Setting { tool, radius, strength: 0.8 };
            let mut stroke = Stroke::new();
            stroke.touched = Some((before[k], 0.0));
            for _ in 0..(60.0 * HOLD) as usize {
                for d in stroke.dabs(set, at, cell, 1.0 / 60.0, ALL) {
                    let how = match d.tool {
                        Tool::Flatten => simbridge::Tool::Flatten { target: d.target.into() },
                        _ => simbridge::Tool::Pickaxe,
                    };
                    world.brush(how, d.x.into(), d.z.into(), d.radius.into(), d.strength.into()).unwrap();
                }
            }
            let (after, mut moved) = (read(&mut world), 0.0f32);
            for c in 0..n * n {
                let d = place(c).distance(at) / spec.radius(radius, cell);
                let hoped = if d > 1.0 { before[c] } else { spec.after(before[c], before[k], 0.8, d, 1.0).unwrap() };
                assert!((after[c] - hoped).abs() < 2e-4, "{}: {} statt {hoped}", spec.name, after[c]);
                moved = moved.max((after[c] - before[c]).abs());
            }
            assert!(moved > 0.01, "{}: nichts bewegt ({moved})", spec.name);
        }
    }

    /// An der Grenze eines Gletschers endet der Hieb in der Simulation dort, wo es der Ausblick sagt.
    #[cfg(feature = "bridge")]
    #[test]
    fn a_strike_stops_at_the_ice_like_in_the_simulation() {
        use crate::outlook::{Cells, Strike};
        let mut world = simbridge::World::with_grid(1337, 128, Some(400.0)).unwrap();
        let scene = sim::build_scene(&mut world).unwrap();
        let ground = renderer::orbit::Ground::new(&scene).unwrap();
        let (w, ice) = (&scene.manifest.world, scene.buffer("sim_ice").unwrap().f32s().unwrap());
        let (n, origin) = (w.n, Vec2::from(w.grid_origin));
        let place = |k: usize| origin + Vec2::new((k % n) as f32, (k / n) as f32) * w.cell;
        let still = |at: Vec2| {
            let c = ((at - origin) / w.cell).round();
            ice[c.y as usize * n + c.x as usize] > ICE
        };
        // Eine freie Zelle am Eis, der Zeiger zwischen den Zellen.
        let mut inner = (8..n - 8).flat_map(|j| (8..n - 8).map(move |i| j * n + i));
        let edge = |k: &usize| ice[*k] <= ICE && ice[k + 1] > ICE && ice[k - 1] <= ICE;
        let at = place(inner.find(edge).expect("kein Eis in dieser Welt")) + 0.3 * w.cell;
        let (cells, spec) = (Cells { origin, cell: w.cell, still: &still }, &TOOLS[5]);
        let strike = Strike::new(&ground, &cells, (at, spec.radius(10.0, w.cell)), spec, (0.8, w.height_scale));
        let set = Setting { tool: 5, radius: 10.0, strength: 0.8 };
        for d in Stroke::new().dabs(set, at, w.cell, 0.016, ALL) {
            world.brush(simbridge::Tool::Pickaxe, d.x.into(), d.z.into(), d.radius.into(), d.strength.into()).unwrap();
        }
        world.prepare_frame().unwrap();
        let after = world.field::<f32>("heights").unwrap();
        let (mut cut, mut stopped) = (0, 0);
        for (k, &after) in after.iter().enumerate() {
            let (now, hoped) = strike.at(place(k));
            let after = (after * w.height_scale).max(ground.sea());
            assert!((after - hoped).abs() < 5e-3, "{k}: {after} statt {hoped}");
            cut += usize::from(now - hoped > 0.01);
            stopped += usize::from(still(place(k)) && place(k).distance(at) < 2.0 * w.cell);
        }
        assert!(cut > 4 && stopped > 0, "{cut} {stopped}");
    }

    #[test]
    fn samples_lie_between_the_cells() {
        let field = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert_eq!(sample(&field, 3, Vec2::new(0.5, 0.5)), 2.0);
        assert_eq!(sample(&field, 3, Vec2::new(2.0, 2.0)), 8.0);
        assert_eq!(sample(&field, 3, Vec2::new(-4.0, 9.0)), 6.0);
    }
}
