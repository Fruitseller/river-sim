//! Das Spiel ohne Menschen: `--check` prüft die Bildzeiten im echten Fenster mit
//! Wanduhr, `--demo` spielt Strich und Zeitraffer vor (Fenster oder Bilder).

use std::time::{Duration, Instant};

use glam::Vec2;

use crate::game::Game;
use crate::journal::{describe, ms, quantile};

/// Grenzen der Prüfung (ms).
const MAX_MS: f64 = 100.0;
const P95_MS: f64 = 33.3;
/// Absichtlicher Hänger, und so viele Bilder darf die Erholung dauern.
const HANG: Duration = Duration::from_millis(1500);
const RECOVERY: usize = 5;

enum Until {
    Ready,
    /// Sekunden.
    After(f32),
    /// Das Bild zeigt den neuesten Stand.
    Settled,
}

struct Phase {
    name: &'static str,
    until: Until,
    /// Zählen die Bilder für das Urteil? Ab dem wievielten?
    judged: Option<usize>,
    /// Am Ende ein Bild speichern (nur ohne Fenster).
    shot: Option<&'static str>,
}

fn phase(name: &'static str, until: Until) -> Phase {
    Phase { name, until, judged: None, shot: None }
}

pub struct Script {
    phases: Vec<Phase>,
    at: usize,
    since: Instant,
    frames: Vec<f64>,
    last: Option<Instant>,
    failures: Vec<String>,
}

pub enum Step {
    Go,
    /// Dieses Bild speichern.
    Shot(&'static str),
    Done,
}

impl Script {
    pub fn check(seconds: f32) -> Script {
        let judged = |name, s, from| Phase { judged: Some(from), ..phase(name, Until::After(s)) };
        Script::new(vec![
            phase("Laden", Until::Ready),
            phase("Start", Until::After(2.0)),
            judged("Stand", seconds * 0.5, 0),
            judged("Fahrt", seconds * 0.5, 0),
            judged("Hänger", 3.0, RECOVERY),
        ])
    }

    pub fn demo() -> Script {
        let shot = |name, until, file| Phase { shot: Some(file), ..phase(name, until) };
        Script::new(vec![
            phase("Laden", Until::Ready),
            shot("Start", Until::After(3.0), "01-start"),
            phase("Strich", Until::After(0.7)),
            phase("Strich übernehmen", Until::Settled),
            shot("nach dem Strich", Until::After(3.0), "02-strich"),
            phase("Zeitraffer", Until::After(15.0)),
            phase("Zeitraffer übernehmen", Until::Settled),
            shot("nach dem Zeitraffer", Until::After(3.0), "03-zeitraffer"),
        ])
    }

    fn new(phases: Vec<Phase>) -> Script {
        Script { phases, at: 0, since: Instant::now(), frames: Vec::new(), last: None, failures: Vec::new() }
    }

    /// Vor jedem Bild, `now` = sein Beginn.
    pub fn step(&mut self, game: &mut Game, size: [u32; 2], now: Instant) -> Step {
        if let Some(t) = self.last.replace(now) {
            self.frames.push(ms(now - t));
        }
        if let Some(e) = game.failure() {
            self.failures.push(e.to_owned());
            return Step::Done;
        }
        let dt = self.frames.last().map_or(0.0, |t| (t * 1e-3) as f32).min(0.1);
        let Some(p) = self.phases.get(self.at) else { return Step::Done };
        match p.name {
            "Fahrt" => {
                // 0,3 rad/s um den Fluss, dabei hinaus und wieder hinein.
                let t = self.since.elapsed().as_secs_f32();
                game.camera.turn(Vec2::new(60.0 * dt, 0.0));
                game.camera.zoom(12.0 * (t * 0.8).cos() * dt, 1.0);
            }
            "Zeitraffer" => game.camera.turn(Vec2::new(20.0 * dt, 0.0)),
            _ => {}
        }
        let over = match p.until {
            Until::Ready => game.ready(),
            Until::After(s) => self.since.elapsed().as_secs_f32() >= s,
            Until::Settled => game.settled(),
        };
        if !over {
            return Step::Go;
        }
        let shot = p.shot;
        self.leave();
        self.enter(game, size);
        match shot {
            Some(name) => Step::Shot(name),
            None if self.at >= self.phases.len() => Step::Done,
            None => Step::Go,
        }
    }

    fn leave(&mut self) {
        let p = &self.phases[self.at];
        let v = &mut self.frames;
        let mut verdict = String::new();
        if let Some(from) = p.judged {
            v.drain(..from.min(v.len()));
            let (p95, max) = (quantile(v, 0.95), quantile(v, 1.0));
            if v.len() < 10 {
                self.failures.push(format!("{}: nur {} Bilder, Fenster verdeckt?", p.name, v.len()));
            }
            if max > MAX_MS || p95 > P95_MS {
                self.failures.push(format!("{}: p95 {p95:.1} ms, längstes Bild {max:.1} ms", p.name));
            }
            verdict = format!(" | geprüft ab Bild {from}");
        }
        eprintln!("{:>22}: {}{verdict}", p.name, describe(v));
        v.clear();
        self.at += 1;
        self.since = Instant::now();
    }

    fn enter(&mut self, game: &mut Game, size: [u32; 2]) {
        let Some(p) = self.phases.get(self.at) else { return };
        game.journal.write(&format!("PHASE {}", p.name));
        let middle = Vec2::new(size[0] as f32, size[1] as f32) * 0.5;
        match p.name {
            // Die Nahsicht ist die teuerste Ansicht.
            "Start" => {
                game.preset(2, true);
                game.cursor = Some(middle);
            }
            "Strich" => game.begin_stroke(),
            "Strich übernehmen" => game.end_stroke(),
            "Zeitraffer" => {
                game.change_speed(1);
                game.set_running(true);
            }
            "Zeitraffer übernehmen" => game.set_running(false),
            "Hänger" => {
                game.journal.event("absichtlicher Hänger");
                std::thread::sleep(HANG);
            }
            _ => {}
        }
    }

    pub fn result(self) -> anyhow::Result<()> {
        anyhow::ensure!(self.at >= self.phases.len() || !self.failures.is_empty(), "vorzeitig geschlossen");
        anyhow::ensure!(self.failures.is_empty(), "nicht bestanden: {}", self.failures.join("; "));
        eprintln!("bestanden");
        Ok(())
    }
}
