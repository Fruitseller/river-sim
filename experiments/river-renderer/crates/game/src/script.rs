//! Das Spiel ohne Menschen: `--check` prüft die Bildzeiten im echten Fenster mit
//! Wanduhr, `--demo` spielt Strich und Zeitraffer vor (Fenster oder Bilder), `--input`
//! schickt dem Fenster Maus- und Tastenereignisse und prüft ihre Wirkung, `--pad` ebenso
//! gespielte Meldungen eines Controllers.

use std::time::{Duration, Instant};

use glam::Vec2;

use renderer::timer::FrameTimes;

use crate::game::Game;
use crate::journal::{describe, ms, quantile};

/// Grenzen der Prüfung (ms).
const MAX_MS: f64 = 100.0;
const P95_MS: f64 = 33.3;
/// Absichtlicher Hänger, und so viele Bilder darf die Erholung dauern.
const HANG: Duration = Duration::from_millis(1500);
const RECOVERY: usize = 5;

/// Was am Anfang einer Phase geschieht oder sie durchzieht.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Nothing,
    /// Ansicht F1–F3 (0–2), ohne Fahrt dorthin.
    View(usize),
    /// Diese Kamera: x, z, Abstand, Gier, Neigung um einen Geländepunkt.
    Orbit([f32; 5]),
    /// Kamera des Exports, falls es sie gibt.
    ExportView,
    Drive,
    Stroke,
    /// Strich an dieser Stelle des Bilds (Anteile), `invert` = absenken. Wieder an derselben
    /// Stelle trifft er denselben Ort der Welt: Der Hügel davor verdeckt ihn sonst.
    StrokeAt(Vec2, bool),
    StrokeEnd,
    /// Kamera auf den Durchlass, Pinsel auf seinen Anfang.
    Approach(Cut),
    /// „Absenken" entlang des Durchlasses, über die Dauer der Phase.
    Dig(Cut),
    /// Loslassen und zusehen.
    Watch,
    Run,
    /// Zeitraffer mit diesem Tempo (J./s), Pinselkuppel aus.
    RunAt(f64),
    Pause,
    Hang,
    #[cfg(target_os = "macos")]
    Input(usize),
    Pad(usize),
}

/// Schmaler Durchlass vom Fluss (`from`) zum Altarm (`to`), Welt-xz.
#[derive(Clone, Copy, PartialEq)]
pub struct Cut {
    pub from: Vec2,
    pub to: Vec2,
    /// Sekunden Pinsel.
    pub seconds: f32,
}

impl std::str::FromStr for Cut {
    type Err = anyhow::Error;

    /// `x0,z0,x1,z1,sekunden`
    fn from_str(s: &str) -> anyhow::Result<Cut> {
        let v = s.split(',').map(|p| Ok(p.trim().parse::<f32>()?)).collect::<anyhow::Result<Vec<_>>>()?;
        let [a, b, c, d, seconds] = v[..] else { anyhow::bail!("{s}: erwartet x0,z0,x1,z1,sekunden") };
        Ok(Cut { from: Vec2::new(a, b), to: Vec2::new(c, d), seconds })
    }
}

enum Until {
    Ready,
    /// Sekunden.
    After(f32),
    /// So viele gezeigte Jahre seit Beginn der Phase; die Simulation ist weiter.
    Years(f64),
    /// Das Bild zeigt den neuesten Stand.
    Settled,
}

struct Phase {
    name: String,
    act: Act,
    until: Until,
    /// Zählen die Bilder für das Urteil? Ab dem wievielten?
    judged: Option<usize>,
    /// Pass-Tabelle dieser Phase am Ende drucken.
    table: bool,
    /// Am Ende ein Bild speichern (nur ohne Fenster).
    shot: Option<&'static str>,
}

fn phase(name: impl Into<String>, act: Act, until: Until) -> Phase {
    Phase { name: name.into(), act, until, judged: None, table: false, shot: None }
}

pub struct Script {
    phases: Vec<Phase>,
    at: usize,
    since: Instant,
    year: f64,
    frames: Vec<f64>,
    last: Option<Instant>,
    failures: Vec<String>,
    /// Je Phase mit Tabelle: Name, Median (ms), mittlere GPU-Zeit je Pass.
    tables: Vec<(String, f64, FrameTimes)>,
    /// Ort des Strichs und die Höhen vor ihm (ganze Welt).
    mark: Option<(Vec2, Vec<f32>)>,
    /// Ausgefallene Weltstände (`Game::faults`).
    faults: u32,
    /// Orte der Striche an festen Bildstellen (`Act::StrokeAt`).
    spots: Vec<(Vec2, Vec2)>,
    /// Ansichten statt Urteil: nur messen.
    judge: bool,
    /// Längstes erlaubtes Bild (ms).
    longest: f64,
    /// Striche des Ablaufs; mehr Übernahmen darf es nicht geben. 0 = egal.
    strokes: usize,
    taken: usize,
}

pub enum Step {
    Go,
    /// Dieses Bild speichern.
    Shot(&'static str),
    Done,
}

impl Script {
    /// `seconds` verteilen sich auf die Abschnitte. `view` = nur diese Ansicht (0–2),
    /// `judge` = Grenzen gelten.
    pub fn check(seconds: f32, view: Option<usize>, judge: bool) -> Script {
        let views = view.map_or(0..3, |k| k..k + 1);
        let each = seconds / (2 * views.len()) as f32;
        let part =
            |name: String, act, from| Phase { judged: Some(from), table: true, ..phase(name, act, Until::After(each)) };
        let mut phases =
            vec![phase("Laden", Act::Nothing, Until::Ready), phase("Start", Act::Nothing, Until::After(2.0))];
        for k in views {
            phases.push(phase(format!("nach F{}", k + 1), Act::View(k), Until::After(1.0)));
            phases.push(part(format!("F{} steht", k + 1), Act::Nothing, 0));
            phases.push(part(format!("F{} fährt", k + 1), Act::Drive, 0));
        }
        if view.is_none() {
            phases.push(phase("Exportkamera", Act::ExportView, Until::After(1.0)));
            phases.push(Phase { table: true, ..phase("Export steht", Act::Nothing, Until::After(each)) });
        }
        phases.push(Phase { judged: Some(RECOVERY), ..phase("Hänger", Act::Hang, Until::After(3.0)) });
        Script { judge, ..Script::new(phases) }
    }

    /// Wie der Eigner am 2026-12-22 spielte: `count` Striche mit Pausen, Kamera in
    /// Bewegung. Kein Bild über 50 ms, höchstens eine Übernahme je Strich.
    pub fn strokes(count: usize, judge: bool) -> Script {
        let mut phases =
            vec![phase("Laden", Act::Nothing, Until::Ready), phase("Start", Act::View(2), Until::After(2.0))];
        for k in 1..=count {
            let judged = |name: String, act, s| Phase { judged: Some(0), ..phase(name, act, Until::After(s)) };
            // Kurze und lange Striche, mal dicht aufeinander, mal mit Ruhe danach.
            phases.push(judged(format!("Strich {k}"), Act::Stroke, [0.3, 0.8, 1.6][k % 3]));
            phases.push(judged(format!("danach {k}"), Act::StrokeEnd, [1.0, 4.0, 5.0][k % 3]));
        }
        phases.push(phase("letztes Detail", Act::Nothing, Until::Settled));
        Script { judge, longest: 50.0, strokes: count, ..Script::new(phases) }
    }

    /// Zeitraffer mit `rate` J./s über `seconds`, danach Pause bis zur Ruhe: Stände entstehen und gleiten fast durchgehend.
    /// Alle 1000 Jahre springen dazu die Flussläufe der Sim.
    /// `view`: Ansicht (0–2), Vorgabe das Tal.
    pub fn lapse(seconds: f32, view: Option<usize>, rate: f64, judge: bool) -> Script {
        let part = |name: &str, act, shot| Phase {
            judged: Some(0),
            table: true,
            shot: Some(shot),
            ..phase(name, act, Until::After(0.5 * seconds))
        };
        let phases = vec![
            phase("Laden", Act::Nothing, Until::Ready),
            phase("Start", Act::View(view.unwrap_or(1)), Until::After(2.0)),
            phase("Anlauf", Act::RunAt(rate), Until::After(3.0)),
            part("Zeitraffer steht", Act::Nothing, "01-steht"),
            part("Zeitraffer fährt", Act::Drive, "02-faehrt"),
            phase("letztes Detail", Act::Pause, Until::Settled),
        ];
        Script { judge, longest: 50.0, ..Script::new(phases) }
    }

    /// Zusehen, wie sich die Welt verändert: Zeitraffer bei stehender Kamera, für die
    /// Tick-Kurve (`tick.rs`). `brush`: alle sechs Sekunden ein Strich, reihum an drei Stellen,
    /// erst heben, dann senken. Immer an derselben wüchse ein Turm aus dem Bild. `whole`: ab dem Druck
    /// auf Start, sonst ohne die ersten sechs Sekunden, in denen der erste Übergang anläuft.
    pub fn watch(seconds: f32, view: usize, orbit: Option<[f32; 5]>, rate: f64, brush: bool, whole: bool) -> Script {
        let start = orbit.map_or(Act::View(view), Act::Orbit);
        let mut phases = vec![
            phase("Laden", Act::Nothing, Until::Ready),
            phase("Start", start, Until::After(2.0)),
            phase("Anlauf", Act::RunAt(rate), Until::After(6.0)),
        ];
        let first = phases.len();
        for k in 0..if brush { (seconds / 6.0).ceil() as usize } else { 0 } {
            let at = [Vec2::new(0.5, 0.5), Vec2::new(0.3, 0.45), Vec2::new(0.66, 0.6)][k % 3];
            phases.push(phase("Strich", Act::StrokeAt(at, k / 3 % 2 == 1), Until::After(0.5)));
            phases.push(phase("danach", Act::StrokeEnd, Until::After(5.5)));
        }
        if !brush {
            phases.push(phase("Zeitraffer", Act::Nothing, Until::After(seconds)));
        }
        phases[first - usize::from(whole)].shot = Some("anfang");
        phases.last_mut().expect("eben gefüllt").shot = Some("ende");
        Script { judge: false, ..Script::new(phases) }
    }

    pub fn demo() -> Script {
        let shot = |name: &str, file| Phase { shot: Some(file), ..phase(name, Act::Nothing, Until::After(3.0)) };
        Script::new(vec![
            phase("Laden", Act::Nothing, Until::Ready),
            phase("Ansicht", Act::View(2), Until::After(1.0)),
            shot("Start", "01-start"),
            phase("Strich", Act::Stroke, Until::After(0.7)),
            phase("Strich übernehmen", Act::StrokeEnd, Until::Settled),
            shot("nach dem Strich", "02-strich"),
            phase("100 Jahre", Act::Run, Until::Years(100.0)),
            phase("100 Jahre übernehmen", Act::Pause, Until::Settled),
            shot("nach 100 Jahren", "03-100-jahre"),
            phase("1.000 Jahre", Act::Run, Until::Years(900.0)),
            phase("1.000 J. übernehmen", Act::Pause, Until::Settled),
            shot("nach 1.000 Jahren", "04-1000-jahre"),
        ])
    }

    /// Einen Damm durchstechen und zusehen (Clip, ohne Bedienung im Bild).
    pub fn cut(cut: Cut) -> Script {
        Script::new(vec![
            phase("Laden", Act::Nothing, Until::Ready),
            phase("Welt zeigen", Act::Nothing, Until::Settled),
            phase("Ansicht", Act::Approach(cut), Until::After(3.0)),
            Phase { shot: Some("01-vorher"), ..phase("vorher", Act::Nothing, Until::After(2.5)) },
            phase("Durchstich", Act::Dig(cut), Until::After(cut.seconds)),
            phase("bis sichtbar", Act::Watch, Until::Settled),
            Phase { shot: Some("02-offen"), ..phase("offen", Act::Watch, Until::After(3.0)) },
            Phase { shot: Some("03-spaeter"), ..phase("später", Act::Watch, Until::After(20.0)) },
        ])
    }

    /// Eingabe-Prüfung, s. `events.rs`.
    #[cfg(target_os = "macos")]
    pub fn input() -> Script {
        let mut phases =
            vec![phase("Laden", Act::Nothing, Until::Ready), phase("Start", Act::View(2), Until::After(1.0))];
        for (k, case) in crate::events::CASES.iter().enumerate() {
            phases.push(phase(case.name, Act::Input(k), Until::After(case.seconds)));
        }
        Script::new(phases)
    }

    /// Controller-Prüfung, s. `pad/check.rs`.
    pub fn pad() -> Script {
        let start = [phase("Laden", Act::Nothing, Until::Ready), phase("Start", Act::View(2), Until::After(1.0))];
        let cases = crate::pad::check::CASES.iter().enumerate();
        let cases = cases.map(|(k, case)| phase(case.name, Act::Pad(k), Until::After(case.seconds)));
        Script::new(start.into_iter().chain(cases).collect())
    }

    fn new(phases: Vec<Phase>) -> Script {
        Script {
            phases,
            at: 0,
            since: Instant::now(),
            year: 0.0,
            frames: Vec::new(),
            last: None,
            failures: Vec::new(),
            tables: Vec::new(),
            mark: None,
            faults: 0,
            spots: Vec::new(),
            judge: true,
            longest: MAX_MS,
            strokes: 0,
            taken: 0,
        }
    }

    /// Vor jedem Bild, `now` = sein Beginn.
    pub fn step(&mut self, game: &mut Game, size: [u32; 2], now: Instant) -> Step {
        if let Some(t) = self.last.replace(now) {
            self.frames.push(ms(now - t));
        }
        self.faults = game.faults();
        if let Some(e) = game.failure() {
            self.failures.push(e.to_owned());
            return Step::Done;
        }
        let dt = self.frames.last().map_or(0.0, |t| (t * 1e-3) as f32).min(0.1);
        let Some(p) = self.phases.get(self.at) else { return Step::Done };
        if p.act == Act::Drive {
            // 0,3 rad/s um den Blickpunkt, dabei hinaus und wieder hinein.
            let t = self.since.elapsed().as_secs_f32();
            game.camera.turn(Vec2::new(60.0 * dt, 0.0));
            game.camera.zoom(12.0 * (t * 0.8).cos() * dt, 1.0);
        }
        if let Act::Dig(cut) = p.act {
            let t = (self.since.elapsed().as_secs_f32() / cut.seconds).min(1.0);
            game.aim = Some(cut.from.lerp(cut.to, t));
        }
        let over = match p.until {
            Until::Ready => game.ready(),
            Until::After(s) => self.since.elapsed().as_secs_f32() >= s,
            Until::Years(y) => game.shown_year() >= self.year + y,
            Until::Settled => game.settled(),
        };
        if !over {
            return Step::Go;
        }
        let shot = p.shot;
        self.leave(game);
        self.enter(game, size);
        // Der Zeiger steht noch vom letzten Strich. Läuft die Zeit, bleibt der Pinsel aus dem Bild.
        game.watching = game.passing();
        match shot {
            Some(name) => Step::Shot(name),
            None if self.at >= self.phases.len() => Step::Done,
            None => Step::Go,
        }
    }

    fn leave(&mut self, game: &mut Game) {
        self.taken = game.takeovers();
        if self.strokes > 0 && self.taken > self.strokes && self.at + 1 == self.phases.len() {
            self.failures.push(format!("{} Übernahmen auf {} Striche", self.taken, self.strokes));
        }
        let p = &self.phases[self.at];
        let v = &mut self.frames;
        let mut verdict = String::new();
        let gpu = game.journal.take_phase();
        let paced = game.journal.take_paced().describe();
        if p.table {
            self.tables.push((p.name.clone(), quantile(v, 0.5), gpu));
        }
        if let Some(from) = p.judged {
            // `quantile` hat sortiert: für Phasen mit Anlauf vorher kürzen.
            if from > 0 && !p.table {
                v.drain(..from.min(v.len()));
            }
            let (p95, max) = (quantile(v, 0.95), quantile(v, 1.0));
            if v.len() < 10 {
                self.failures.push(format!("{}: nur {} Bilder, Fenster verdeckt?", p.name, v.len()));
            }
            if self.judge && (max > self.longest || p95 > P95_MS) {
                self.failures.push(format!("{}: p95 {p95:.1} ms, längstes Bild {max:.1} ms", p.name));
            }
            verdict = format!(" | geprüft ab Bild {from}");
        }
        game.journal.say(format!("{:>22}: {}{verdict}{paced}", p.name, describe(v)));
        v.clear();
        let checked = match p.act {
            #[cfg(target_os = "macos")]
            Act::Input(k) => Some(crate::events::CASES[k].check(game)),
            Act::Pad(k) => Some(crate::pad::check::CASES[k].check(game)),
            _ => None,
        };
        match checked {
            Some(Ok(seen)) => game.journal.say(format!("{:>22}  ok: {seen}", "")),
            Some(Err(e)) => {
                game.journal.say(format!("{:>22}  FEHLT: {e}", ""));
                self.failures.push(format!("{}: {e}", p.name));
            }
            None => {}
        }
        if p.shot.is_some()
            && let Some((at, before)) = &self.mark
        {
            let now = game.heights();
            let (mut moved, mut sum) = (0, 0.0);
            for (a, b) in before.iter().zip(&now) {
                moved += ((a - b).abs() > 0.01) as usize;
                sum += (a - b).abs();
            }
            let n = before.len() as f32;
            let line = format!(
                "Höhe am Strich {:.2}; Welt gegen vorher: {:.0} % der Zellen verändert, im Mittel {:.3} (Welteinheiten), Jahr {:.0}",
                game.height_at(*at),
                100.0 * moved as f32 / n,
                sum / n,
                game.shown_year()
            );
            game.journal.write(&line);
            game.journal.say(format!("{:>22}  {line}", ""));
        }
        self.at += 1;
        self.since = Instant::now();
        self.year = game.shown_year();
    }

    fn enter(&mut self, game: &mut Game, size: [u32; 2]) {
        let Some(p) = self.phases.get(self.at) else { return };
        game.journal.write(&format!("PHASE {}", p.name));
        match p.act {
            Act::View(k) => {
                game.preset(k, true);
                game.cursor = Some(Vec2::new(size[0] as f32, size[1] as f32) * 0.5);
            }
            Act::Orbit([x, z, dist, yaw, pitch]) => {
                let y = game.height_at(Vec2::new(x, z));
                game.camera.orbit = renderer::orbit::Orbit { target: glam::Vec3::new(x, y, z), dist, yaw, pitch };
            }
            Act::ExportView => game.export_view(),
            Act::Stroke => {
                if let Some(at) = game.pointer() {
                    let at = Vec2::new(at.x, at.z);
                    game.journal.say(format!("{:>22}  Höhe am Strich vorher {:.2}", "", game.height_at(at)));
                    self.mark = Some((at, game.heights()));
                }
                game.begin_stroke();
            }
            Act::StrokeAt(at, invert) => {
                game.cursor = Some(at * Vec2::new(size[0] as f32, size[1] as f32));
                game.aim = None;
                let known = self.spots.iter().find(|s| s.0 == at).map(|s| s.1);
                let spot = known.or(game.pointer().map(|p| Vec2::new(p.x, p.z)));
                if let Some(spot) = spot.filter(|_| known.is_none()) {
                    self.spots.push((at, spot));
                }
                game.aim = spot;
                game.invert = invert;
                game.begin_stroke();
            }
            Act::StrokeEnd => game.end_stroke(),
            Act::Approach(cut) => {
                let mid = (cut.from + cut.to) * 0.5;
                // Quer zum Durchlass, damit Fluss und Altarm nebeneinander liegen.
                let along = cut.to - cut.from;
                let target = glam::Vec3::new(mid.x, game.height_at(mid), mid.y);
                let yaw = (-along.y).atan2(along.x);
                game.camera.orbit = renderer::orbit::Orbit { target, dist: 9.0, yaw, pitch: 0.75 };
                game.set_radius(0.6);
                game.show_rim = false;
                game.aim = Some(cut.from);
            }
            Act::Dig(_) => {
                game.invert = true;
                game.begin_stroke();
            }
            Act::Watch => {
                game.end_stroke();
                game.aim = None;
                game.cursor = None;
            }
            Act::Run => {
                game.change_speed(1);
                game.set_running(true);
            }
            Act::RunAt(rate) => {
                game.set_speed(rate);
                game.show_rim = false;
                game.set_running(true);
            }
            Act::Pause => game.set_running(false),
            Act::Hang => {
                game.journal.event("absichtlicher Hänger");
                std::thread::sleep(HANG);
            }
            #[cfg(target_os = "macos")]
            Act::Input(k) => crate::events::CASES[k].start(game),
            Act::Pad(k) => crate::pad::check::CASES[k].start(game),
            Act::Nothing | Act::Drive => {}
        }
    }

    /// Läuft der Teil, der in den Film gehört?
    pub fn filming(&self) -> bool {
        let start = self.phases.iter().position(|p| p.shot.is_some());
        start.is_some_and(|k| self.at >= k)
    }

    /// Mittlere GPU-Zeit je Pass (Zeilen) und Phase (Spalten).
    fn table(&self) -> String {
        let mut passes: Vec<(&str, f64)> = Vec::new();
        for (name, t) in self.tables.iter().flat_map(|t| &t.2) {
            match passes.iter_mut().find(|p| p.0 == *name) {
                Some(p) => p.1 = p.1.max(*t),
                None => passes.push((name, *t)),
            }
        }
        passes.retain(|p| p.1 >= 0.05);
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        let row = |name: &str, cells: Vec<String>| format!("| {name} | {} |\n", cells.join(" | "));
        let mut s = row("GPU im Mittel (ms)", self.tables.iter().map(|t| t.0.clone()).collect());
        s += &row("---", vec!["---:".into(); self.tables.len()]);
        s += &row("Bildzeit, Median", self.tables.iter().map(|t| format!("{:.1}", t.1)).collect());
        for (pass, _) in passes {
            let cell = |t: &(_, _, FrameTimes)| t.2.iter().find(|p| p.0 == pass).map_or(0.0, |p| p.1);
            s += &row(pass, self.tables.iter().map(|t| format!("{:.2}", cell(t))).collect());
        }
        s
    }

    pub fn result(self) -> anyhow::Result<()> {
        if !self.tables.is_empty() {
            eprint!("{}", self.table());
        }
        if self.strokes > 0 {
            eprintln!("{} Übernahmen auf {} Striche", self.taken, self.strokes);
        }
        anyhow::ensure!(self.at >= self.phases.len() || !self.failures.is_empty(), "vorzeitig geschlossen");
        anyhow::ensure!(self.faults == 0, "nicht bestanden: {} Weltstände ausgefallen", self.faults);
        anyhow::ensure!(self.failures.is_empty(), "nicht bestanden: {}", self.failures.join("; "));
        eprintln!("{}", if self.judge { "bestanden" } else { "gemessen, ohne Urteil" });
        Ok(())
    }
}
