//! `riversim <szene> --between <ziel>`: eine feste Folge durch den Ablauf mit Zwischenbildern (`twice.rs`), ohne
//! Fenster. Jedes gezeigte Bild wird eine Datei, dazu nennt `folge.txt` je echtem Bild die Entscheidung. Für das
//! Spiel vergeht von Bild zu Bild genau der Abstand des Plans (1/60 s mit einem Zwischenbild, 1/40 s mit zweien), auf
//! die Interpolatoren wartet es: Gezeigt wird, was ein Fenster bei gehaltenem Takt zeigte. Über den Takt selbst sagt
//! es nichts. Fehlen Zwischenbilder, wo welche sein müssen, endet der Lauf mit einem Fehler.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Context;
use glam::Vec2;
use renderer::between::{Picture, Plan, Verdict};
use renderer::shown::Image;
use renderer::timer::GpuTimer;
use renderer::{Gpu, Offscreen};

use crate::game::{Action, Game};
use crate::twice::{Canvas, Twice};
use crate::ui::{Paint, Ui};

/// Bei 120 Hz: 60 echte Bilder/s mit je einem Zwischenbild, 40 mit je zweien.
const ONE: Plan = Plan { pictures: 1, interval: 1.0 / 60.0 };
const TWO: Plan = Plan { pictures: 2, interval: 1.0 / 40.0 };
/// So viele echte Bilder darf das Laden und das Warten auf einen Weltstand dauern.
const PATIENCE: usize = 4000;

pub struct Sequence {
    pub out: PathBuf,
    pub size: [u32; 2],
}

/// Die Dateien als Leinwand.
struct Files<'a> {
    out: &'a Sequence,
    target: Offscreen,
    size: [u32; 2],
    ui: Ui,
    paint: Paint,
    /// Name des Abschnitts, solange er seine Bilder behält.
    keep: Option<&'static str>,
    number: usize,
    /// Dateien seit der letzten Zeile in `folge.txt`.
    names: Vec<String>,
    failed: Option<anyhow::Error>,
}

impl Canvas for Files<'_> {
    fn open(&mut self, _: &mut Game) -> Option<wgpu::TextureView> {
        Some(self.target.view.clone())
    }

    fn touches(&self, low: Vec2, high: Vec2) -> bool {
        self.ui.touches(low, high)
    }

    fn close(&mut self, game: &mut Game, which: Picture, _: Image, timer: Option<&GpuTimer>) {
        self.ui.draw(&mut self.paint, game.gpu(), &self.target.view, self.size, timer);
        if let Some(part) = self.keep {
            self.number += 1;
            let kind = match which {
                Picture::Real => "echt".to_string(),
                Picture::Middle(t) => format!("bei{:.0}", 100.0 * t),
                Picture::Before => "nochmal".to_string(),
            };
            let name = format!("{:03}-{part}-{kind}.png", self.number);
            let done = image::RgbaImage::from_raw(self.size[0], self.size[1], self.target.read(game.gpu()))
                .context("Bildgröße")
                .and_then(|image| Ok(image.save(self.out.out.join(&name))?));
            self.failed = self.failed.take().or(done.err());
            self.names.push(name);
        }
    }
}

/// Was in einem Abschnitt vor jedem echten Bild geschieht, `k` zählt darin.
type Act = fn(&mut Game, usize);

struct Part {
    name: &'static str,
    plan: Plan,
    /// Echte Bilder, davon behalten (die letzten).
    rounds: usize,
    kept: usize,
    /// So viele echte haben Zwischenbilder, mindestens und höchstens.
    between: [usize; 2],
    act: Act,
}

impl Sequence {
    pub fn run(&self, gpu: impl FnOnce() -> anyhow::Result<Gpu>, game: impl FnOnce(Gpu) -> Game) -> anyhow::Result<()> {
        let gpu = gpu()?;
        std::fs::create_dir_all(&self.out).with_context(|| format!("Ordner {}", self.out.display()))?;
        let target = Offscreen::new(&gpu.device, self.size);
        let mut game = game(gpu);
        let paint = Paint::new(game.gpu(), Offscreen::FORMAT);
        let mut files = Files {
            out: self,
            target,
            size: self.size,
            ui: Ui::new(),
            paint,
            keep: None,
            number: 0,
            names: Vec::new(),
            failed: None,
        };
        if game.between() == 0.0 {
            game.toggle_between();
        }
        let mut twice = Twice::new(&game, Offscreen::FORMAT)?;
        let (mut now, mut count, mut text) = (Instant::now(), 0usize, String::new());

        // Ein echtes Bild samt allem, was dazu gezeigt wird. Das wartende kommt am Anfang des nächsten.
        let mut round = |game: &mut Game, files: &mut Files, plan: Plan, part: &str| -> anyhow::Result<bool> {
            count += 1;
            now += Duration::from_secs_f32(plan.interval);
            twice.fixed = Some(plan);
            loop {
                files.ui.run(&game.hud(), files.size, 1.0);
                twice.turn(game, now, files);
                game.gpu().device.poll(wgpu::PollType::wait_indefinitely())?;
                if twice.starts() {
                    break;
                }
            }
            if let Some(e) = files.failed.take() {
                return Err(e);
            }
            if !files.names.is_empty() {
                let what = match twice.verdict {
                    Some(Verdict::Between) => format!("{} dazwischen", plan.pictures),
                    Some(Verdict::Begin(why)) => format!("keins, beginnt neu: {}", why.name()),
                    Some(Verdict::Real(why)) => format!("keins: {}", why.name()),
                    None => "?".into(),
                };
                writeln!(text, "{count:5} {part:<10} {what:<34} {}", std::mem::take(&mut files.names).join(" "))?;
            }
            renderer::gpu::check_errors()?;
            Ok(twice.verdict == Some(Verdict::Between))
        };

        // Laden, bis alle Felder da sind.
        files.keep = Some("laden");
        round(&mut game, &mut files, ONE, "laden")?;
        files.keep = None;
        for k in 0.. {
            anyhow::ensure!(k < PATIENCE, "die Szene lädt nicht");
            if let Some(e) = game.failure() {
                anyhow::bail!("{e}");
            }
            if game.ready() && game.settled() && k > 90 {
                break;
            }
            round(&mut game, &mut files, ONE, "laden")?;
            std::thread::sleep(Duration::from_millis(if game.ready() { 0 } else { 5 }));
        }
        game.cursor = Some(Vec2::new(self.size[0] as f32 * 0.52, self.size[1] as f32 * 0.6));

        let turn: Act = |g, _| g.camera.turn(Vec2::new(6.0, 0.0));
        let part = |name, plan, rounds, kept, between, act| Part { name, plan, rounds, kept, between, act };
        let parts = [
            // Erst rührt sich noch etwas, dann steht alles.
            part("ruhe", ONE, 30, 2, [0, 29], |_, _| ()),
            part("fahrt", ONE, 8, 8, [7, 8], turn),
            part("fahrt40", TWO, 8, 8, [7, 8], turn),
            part("neigung40", TWO, 6, 6, [5, 6], |g, _| g.camera.turn(Vec2::new(0.0, 4.0))),
            part("strich", ONE, 5, 5, [0, 0], |g, k| {
                if k == 0 {
                    g.press();
                }
                g.camera.turn(Vec2::new(6.0, 0.0));
            }),
            part("danach", ONE, 6, 6, [3, 6], |g, k| {
                if k == 0 {
                    g.end_stroke();
                }
                g.camera.turn(Vec2::new(6.0, 0.0));
            }),
            part("schnitt", ONE, 6, 6, [4, 5], |g, k| {
                if k == 1 {
                    g.preset(1, true);
                }
                g.camera.turn(Vec2::new(3.0, 0.0));
            }),
            part("einlauf", ONE, 60, 0, [50, 60], turn),
            part("nah", TWO, 5, 5, [4, 5], turn),
        ];
        for Part { name, plan, rounds, kept, between: [least, most], act } in parts {
            let mut between = 0;
            for k in 0..rounds {
                files.keep = (k + kept >= rounds).then_some(name);
                act(&mut game, k);
                between += round(&mut game, &mut files, plan, name)? as usize;
            }
            let few = format!("Abschnitt {name}: {between} von {rounds} mit Zwischenbildern statt {least} bis {most}");
            anyhow::ensure!((least..=most).contains(&between), few);
        }

        // Zeitraffer bis zum ersten Weltstandstausch in Fahrt und kurz darüber hinaus.
        game.act(Action::Speed(2));
        game.set_running(true);
        let (before, mut left) = (game.takeovers(), 6);
        for k in 0.. {
            anyhow::ensure!(k < PATIENCE, "im Zeitraffer kam kein neuer Weltstand");
            if left == 0 {
                break;
            }
            let swapped = game.takeovers() > before;
            left -= swapped as usize;
            files.keep = (k < 4 || swapped).then_some("raffer");
            turn(&mut game, k);
            round(&mut game, &mut files, ONE, "raffer")?;
        }

        // Kleineres Fenster.
        files.size = self.size.map(|s| s * 3 / 4);
        files.target = Offscreen::new(&game.gpu().device, files.size);
        game.resize(files.size);
        files.keep = Some("klein");
        let mut between = 0;
        for k in 0..4 {
            turn(&mut game, k);
            between += round(&mut game, &mut files, ONE, "klein")? as usize;
        }
        std::fs::write(self.out.join("folge.txt"), &text)?;
        print!("{text}");
        game.finish();
        anyhow::ensure!(between >= 2, "nach dem Ziehen am Fenster fehlen die Zwischenbilder");
        Ok(())
    }
}
