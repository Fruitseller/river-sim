//! `riversim`: das Spiel. Fenster, Eingabe, Hauptschleife; alles Übrige steht in `game.rs`.
//!
//! Die Welt kommt aus `sim::LiveWorld` (Feature `bridge`) oder aus der Attrappe
//! (`mock.rs`), die einen Szenen-Export verformt. Der Hauptthread wartet nie auf sie: `Game::frame` holt nur ab, was
//! fertig ist.

mod age;
mod brush;
mod camera;
mod clock;
#[cfg(windows)]
mod console;
#[cfg(target_os = "macos")]
mod events;
mod fullscreen;
mod game;
mod journal;
mod machine;
mod mock;
mod notice;
mod outlook;
mod pad;
mod presence;
mod refill;
mod saves;
mod script;
mod sequence;
mod still;
mod takeover;
mod tick;
mod tools;
mod trail;
mod twice;
mod ui;
mod worlds;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use glam::Vec2;
use renderer::between::Picture;
use renderer::shown::{self, Image, Kind};
use renderer::timer::GpuTimer;
use renderer::{Gpu, Offscreen, Screen};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Window, WindowId};

use age::Age;
use game::{Action, Game};
use journal::Journal;
use pad::source::Source;
use script::{Script, Step};
use trail::Trail;
use twice::Twice;
use ui::{Request, Ui};

const USAGE: &str =
    "riversim [<export>] [--check [sekunden] | --demo [ordner] | --input | --pad] [--vsync 0] [--fullscreen 0|1] [--seed zahl] [--set name=wert]... [--shaders ordner]
  ohne <export>     die echte Simulation, Seed 1337 (ohne Feature `bridge`: eine kleine Testszene)
  <welt.rsworld>    die echte Simulation ab diesem Spielstand (nur mit Feature `bridge`)
  <export>          Attrappe: ein Szenen-Export oder ein Ordner mit mehreren Ständen derselben Welt
  --check [s]       Echtzeit-Prüfung im Fenster (Vorgabe 30 s): F1 bis F3 stehend und fahrend, mit
                    Pass-Tabelle. Fehler, wenn ein Bild über 100 ms dauert oder p95 über 33,3 ms
                    liegt; die ersten 2 s und 1 s nach jedem Wechsel der Ansicht zählen nicht
  --cut x0,z0,x1,z1,s   mit „Absenken“ (Radius 0,6) in s Sekunden vom ersten zum zweiten Ort graben
  --out ordner      Ablauf ohne Fenster, Bilder dorthin; mit --clip auch ein Film (ffmpeg)
  --input           Eingabe-Prüfung im Fenster: Maus, Tasten, Trackpad (nur macOS)
  --pad             Controller-Prüfung im Fenster mit gespielten Eingaben, ohne Gerät
  --strokes n       Pinsel-Prüfung im Fenster: n Striche. Fehler, wenn ein Bild über 50 ms dauert
                    oder es mehr Übernahmen als Striche gibt
  --rate 10|30|60   mit --lapse: Tempo; dazu mit --out: Kamera steht (--view), Tick-Kurve nach kurve.csv
                    (Auswertung: scripts/tick.py); --brush pinselt dabei alle sechs Sekunden
                    --from-start: ab dem Druck auf Start statt nach sechs Sekunden Anlauf
  --ui              mit --out: die Oberfläche steht mit im Bild
  --lapse [s]       Zeitraffer-Prüfung im Fenster (Vorgabe 40 s mit 60 J./s), stehend und fahrend. Fehler,
                    wenn ein Bild über 50 ms dauert
  --view 1|2|3      nur diese Ansicht prüfen; bei --lapse die Ansicht (Vorgabe 2)
  --still ziel      Standbilder F1 bis F3 (--view: nur eine) in den Ordner ziel, ohne Fenster und Uhr; die
                    Szene steht davor: riversim <szene> --still <ziel>. Dazu --size 1728x1052, --time s,
                    --orbit, --timings
  --between ziel    feste Folge mit Zwischenbildern in den Ordner ziel, ohne Fenster: jedes gezeigte Bild als PNG,
                    dazu folge.txt. Auch mit --size. Im Fenster sind Zwischenbilder (experimentell) ab Werk an und
                    kommen, wenn die Grafikkarte Luft hat. Aus: Taste I für diese Sitzung, --set between=0 beim Start
  --mood name       Lichtstimmung nachmittag (Vorgabe), abend, morgen, sturm, tag, gegenlicht oder schauer; --set gilt darüber
  --quality film    Filmqualität für Standbilder und Clips: langsam, dafür volle Auflösung, alle Pflanzen, mehr Gischt
  --orbit x,z,abstand,gier,neigung   mit --still oder mit --lapse, --rate und --out: diese Kamera statt einer Ansicht
  --vsync 0         ohne Bildsynchronisation; die Prüfung misst dann nur
  --fullscreen 0|1  dieser Start im Fenster oder randlos, auch für die Prüfungen. Sonst gilt, was zuletzt mit F11
                    gewählt war, und davor auf einem Handheld mit Windows randlos. Unter macOS führt nur
                    der grüne Knopf wieder heraus
  --report-memory   Speicher-Aufstellung nach dem Lauf auch auf stderr
  --demo [ordner]   Strich und Zeitraffer vorspielen; mit Ordner ohne Fenster, Bilder dorthin
Bedienung (im Spiel: H)
  linke Maustaste   formen                            1 bis 6    Anheben, Absenken, Glätten,
  Shift             Anheben <-> Absenken                         Einebnen, Aufrauen, Spitzhacke
  [ ] Alt+Mausrad   Pinselradius                      Leertaste  Zeitraffer an/aus
  rechte Maustaste  drehen, neigen (auch Strg+Klick)  , .        langsamer / schneller
  Mausrad, + -      Zoom                              F1 F2 F3   Diorama, Tal, Nah
  F4                Blick merken, von überall dorthin, dort zurück; Shift+F4 merkt neu
  W A S D           schwenken                         F          freier Flug (dazu Q E, Shift)
  F5 F9             speichern, laden (auch Cmd/Strg   Tab        zuschauen (ohne Oberfläche)
                    mit S und O)                      Esc        zurück, abbrechen, beenden
  R                 Shader neu laden                  M          Speicher-Aufstellung
  L                 nächste Lichtstimmung             G          Wind: normal, Sturm, still, leicht
  B                 Pinselring zeigen/verbergen       I          Zwischenbilder an/aus (experimentell)
  F11               randloses Vollbild an/aus (nicht unter macOS)
Controller (Xbox-Namen, sonst zählt die Lage; Hinweise stehen unten im Bild)
  linker Stick      bewegen                           RT oder A  formen
  rechter Stick     drehen, neigen                    X halten   Anheben <-> Absenken, im Flug schnell
  Steuerkreuz       auf, ab: Zoom, im Flug Höhe       LB RB      Pinselradius
                    links, rechts: Werkzeug           Y          Zeitraffer an/aus
  LT halten         linker Stick zielt fein; LB RB Stärke, links rechts Tempo, Y freier Flug, Ansicht gemerkter Blick
  Ansicht           Diorama, Tal, Nah                 Menü       Menüs: A wählt, B schließt, LB RB wechseln
  R3                Ziel in die Mitte                 B          Oberfläche zeigen, Sprung abbrechen, Flug beenden
Spielstand: ein Platz im Datenordner des Systems (RR_SAVES = anderer Ordner), daneben
            bis zu sieben Sicherungen, die das Spiel selbst schreibt (Menü Zeitsprung),
            und als weggelegt-1.rsworld (die jüngste) bis -3 Welten, die einer anderen
            wichen; `riversim <datei>` öffnet eine
Protokoll der Bildzeiten: ~/Library/Logs/RiverSim/frames.log, unter Windows in
            %LOCALAPPDATA%\\io.github.fruitseller.riversim\\logs, ohne Fenster im Ordner der Bilder (RR_LOG = andere Datei)";

/// Ein Prüfablauf gibt auf, wenn ihn so lange niemand sehen kann: Was macOS dann misst, ist
/// gedrosselt.
const UNSEEN: Duration = Duration::from_secs(10);

struct Options {
    world: Option<PathBuf>,
    #[cfg_attr(not(feature = "bridge"), allow(dead_code))]
    seed: u32,
    switches: renderer::Switches,
    /// `--set between=…` steht da. Sonst sagt das Spiel von sich aus nichts über Zwischenbilder.
    asked: bool,
    shaders: PathBuf,
    check: Option<f32>,
    /// Nur diese Ansicht prüfen (0–2).
    view: Option<usize>,
    /// Statt einer Ansicht: x, z, Abstand, Gier, Neigung (rad) um einen Geländepunkt.
    orbit: Option<[f32; 5]>,
    demo: bool,
    strokes: Option<usize>,
    lapse: Option<f32>,
    /// Zeitraffer mit stehender Kamera und Tick-Kurve, J./s.
    rate: Option<f64>,
    brush: bool,
    whole: bool,
    cut: Option<script::Cut>,
    clip: bool,
    ui: bool,
    input: bool,
    pad: bool,
    vsync: bool,
    /// Nur für diesen Start, s. `fullscreen.rs`.
    fullscreen: Option<bool>,
    memory: bool,
    /// Bilder der Vorführung hierhin, ohne Fenster.
    out: Option<PathBuf>,
    /// Standbilder eines Szenen-Ordners hierhin, s. `still.rs`.
    still: Option<still::Still>,
    /// Folge durch den Ablauf mit Zwischenbildern hierhin, s. `sequence.rs`.
    sequence: Option<sequence::Sequence>,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Options> {
        let mut o = Options {
            world: None,
            seed: 1337,
            switches: renderer::default_switches(),
            shaders: renderer::resources::shaders(),
            check: None,
            view: None,
            orbit: None,
            demo: false,
            strokes: None,
            lapse: None,
            rate: None,
            brush: false,
            whole: false,
            cut: None,
            clip: false,
            ui: false,
            input: false,
            pad: false,
            vsync: true,
            fullscreen: None,
            memory: false,
            asked: false,
            out: None,
            still: None,
            sequence: None,
        };
        let (mut size, mut time, mut timings) = (None, None, false);
        let (mut stills, mut between, mut mood, mut quality, mut sets) = (None, None, None, None, Vec::new());
        let mut args = args.peekable();
        while let Some(a) = args.next() {
            let mut value = || args.next_if(|v| !v.starts_with("--"));
            match a.as_str() {
                "--check" => {
                    // Eine Zahl gehört zur Prüfung, alles andere ist die Welt.
                    let seconds = args.next_if(|v| v.parse::<f32>().is_ok()).map(|v| v.parse());
                    o.check = Some(seconds.transpose()?.unwrap_or(30.0));
                }
                "--view" => {
                    let k: usize = value().context("--view 1|2|3")?.parse()?;
                    anyhow::ensure!((1..=3).contains(&k), "--view {k}: bekannt sind 1, 2, 3");
                    o.view = Some(k - 1);
                }
                "--orbit" => {
                    let text = args.next().context("--orbit x,z,abstand,gier,neigung")?;
                    let v = text.split(',').map(str::parse).collect::<Result<Vec<f32>, _>>()?;
                    let v = v.try_into().map_err(|_| anyhow::anyhow!("--orbit {text}: fünf Zahlen"))?;
                    o.orbit = Some(v);
                }
                "--strokes" => o.strokes = Some(value().context("--strokes anzahl")?.parse()?),
                "--lapse" => o.lapse = Some(value().map_or(Ok(40.0), |v| v.parse())?),
                "--rate" => {
                    let rate = value().context("--rate 10|30|60")?.parse()?;
                    anyhow::ensure!(game::SPEEDS.contains(&rate), "--rate {rate}: bekannt sind 10, 30, 60");
                    o.rate = Some(rate);
                }
                "--brush" => o.brush = true,
                "--from-start" => o.whole = true,
                "--input" => o.input = true,
                "--pad" => o.pad = true,
                "--cut" => o.cut = Some(value().context("--cut x0,z0,x1,z1,sekunden")?.parse()?),
                "--out" => o.out = Some(value().context("--out ordner")?.into()),
                "--clip" => o.clip = true,
                "--still" => stills = Some(PathBuf::from(value().context("--still ziel")?)),
                "--between" => between = Some(PathBuf::from(value().context("--between ziel")?)),
                "--size" => {
                    size = Some(still::numbers(&value().context("--size 1728x1052")?, 'x')?.map(|v| v as u32));
                }
                "--time" => time = Some(value().context("--time sekunden")?.parse()?),
                "--timings" => timings = true,
                "--ui" => o.ui = true,
                "--vsync" => o.vsync = value().context("--vsync 0|1")? != "0",
                "--fullscreen" => o.fullscreen = Some(value().context("--fullscreen 0|1")? != "0"),
                "--report-memory" => o.memory = true,
                "--demo" => (o.demo, o.out) = (true, value().map(PathBuf::from)),
                "--set" => sets.push(value().context("--set name=wert")?),
                "--quality" => quality = Some(value().context("--quality spiel|film")?),
                "--mood" => {
                    mood = Some(value().context("--mood nachmittag|abend|morgen|sturm|tag|gegenlicht|schauer")?);
                }
                "--shaders" => o.shaders = value().context("--shaders ordner")?.into(),
                "--seed" => o.seed = value().context("--seed zahl")?.parse()?,
                "--help" | "-h" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                // macOS hängte das beim ersten Start einer heruntergeladenen App an. Ob es noch vorkommt, ist nicht belegt.
                _ if a.starts_with("-psn_") => {}
                _ if a.starts_with('-') || o.world.is_some() => bail!("unbekannte Angabe `{a}`\n{USAGE}"),
                _ => o.world = Some(a.into()),
            }
        }
        // Gleich, in welcher Reihenfolge sie dastehen, wie bei `rr`: Einzelne Schalter gelten über Stimmung und Güte.
        if let Some(name) = mood {
            renderer::fields::light::set_mood(&mut o.switches, &name).map_err(anyhow::Error::msg)?;
        }
        if let Some(name) = quality {
            renderer::set_quality(&mut o.switches, &name).map_err(anyhow::Error::msg)?;
        }
        if stills.is_some() {
            // Ohne Uhr im Nacken läuft die Strömung ganz ein.
            o.switches.set("water_sim_budget", 0.0).map_err(anyhow::Error::msg)?;
        }
        // Ab Werk an, aber nur im Fenster und im Takt des Schirms: Alles andere baut nichts davon.
        if o.vsync && o.out.is_none() && stills.is_none() && between.is_none() {
            o.switches.set("between", 1.0).map_err(anyhow::Error::msg)?;
        }
        for set in sets {
            o.asked |= set.split('=').next().is_some_and(|name| name.trim() == "between");
            o.switches.set_from_arg(&set).map_err(anyhow::Error::msg)?;
        }
        let given = time.is_some() || timings;
        anyhow::ensure!(stills.is_some() || !given, "--time und --timings gelten nur mit --still <ziel>");
        let sized = stills.is_some() || between.is_some();
        anyhow::ensure!(sized || size.is_none(), "--size gilt nur mit --still <ziel> oder --between <ziel>");
        let (orbit, size, time) = (o.orbit, size.unwrap_or([1728, 1052]), time.unwrap_or(12.0));
        o.sequence = between.map(|out| sequence::Sequence { out, size });
        o.still = stills.map(|out| still::Still { out, size, time, orbit, timings });
        Ok(o)
    }

    fn script(&self) -> Option<Script> {
        if let Some(count) = self.strokes {
            return Some(Script::strokes(count, self.vsync));
        }
        if let (Some(seconds), Some(rate), Some(_)) = (self.lapse, self.rate, &self.out) {
            return Some(Script::watch(seconds, self.view.unwrap_or(1), self.orbit, rate, self.brush, self.whole));
        }
        if let Some(seconds) = self.lapse {
            return Some(Script::lapse(seconds, self.view, self.rate.unwrap_or(60.0), self.vsync));
        }
        if let Some(cut) = self.cut {
            return Some(Script::cut(cut));
        }
        if self.pad {
            return Some(Script::pad());
        }
        #[cfg(target_os = "macos")]
        if self.input {
            return Some(Script::input());
        }
        self.check.map(|s| Script::check(s, self.view, self.vsync)).or_else(|| self.demo.then(Script::demo))
    }

    /// Vor Fenster und GPU rufen: Ein Spielstand, der nicht lädt, beendet das Programm.
    fn source(&self) -> anyhow::Result<Box<dyn sim::WorldSource>> {
        #[cfg(feature = "bridge")]
        match &self.world {
            None => return Ok(Box::new(sim::LiveWorld::start(self.seed))),
            Some(file) if file.is_file() || file.extension().is_some_and(|e| e == "rsworld") => {
                let live = sim::LiveWorld::load(file).map_err(anyhow::Error::msg);
                return Ok(Box::new(live.with_context(|| format!("Spielstand {} lädt nicht", file.display()))?));
            }
            Some(_) => {}
        }
        let world = self.world.clone();
        Ok(Box::new(mock::Mock::start(move || {
            let dir = match world {
                Some(dir) => dir,
                None => {
                    let dir = std::env::temp_dir().join("rr-synth");
                    scene::synth::write(&dir, 256)?;
                    dir
                }
            };
            mock::load(&dir)
        })))
    }

    fn log(&self) -> PathBuf {
        // Stehen mehrere Ziele da, gilt das des Ablaufs, den `run` wählt.
        let still = self.still.as_ref().map(|s| &s.out);
        let sequence = self.sequence.as_ref().map(|s| &s.out);
        renderer::resources::log_file(still.or(sequence).or(self.out.as_ref()).map(PathBuf::as_path))
    }

    fn game(
        &self,
        source: Box<dyn sim::WorldSource>,
        gpu: Gpu,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        scale: f32,
    ) -> Game {
        let journal = Journal::open(self.log());
        journal.write(&format!(
            "START {} | Fenster {}×{} | {} | {}",
            gpu.describe(),
            size[0],
            size[1],
            journal.power(),
            self.switches.describe()
        ));
        let gpu = Arc::new(gpu);
        let worker = takeover::Worker::start(gpu.clone(), self.switches.clone(), self.shaders.clone(), format);
        let mut game = Game::new(gpu, source, worker, format, size, scale, journal);
        let scripted = self.out.is_some() || self.sequence.is_some() || self.script().is_some();
        game.begin_with(self.seed, self.world.as_deref(), scripted);
        game.begin_between(self.asked);
        game
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    console::leave();
    // Welches Protokoll gilt, steht erst in den Angaben. Eine falsche kommt in das des Spielers, ohne die Hilfe dahinter.
    journal::log_to(Some(renderer::resources::log_file(None)));
    takeover::watch_panics();
    let wrong =
        |e: &anyhow::Error| journal::last_words(&format!("FEHLER {}", e.to_string().lines().next().unwrap_or("")));
    let options = Options::parse(std::env::args().skip(1)).inspect_err(wrong)?;
    journal::log_to(Some(options.log()));
    run(options).inspect_err(|e| journal::last_words(&format!("FEHLER {e:#}")))
}

fn run(options: Options) -> anyhow::Result<()> {
    if options.check.is_some() || options.strokes.is_some() || options.lapse.is_some() {
        measure_alone(options.world.as_deref())?;
    }
    if let Some(still) = &options.still {
        let world = options
            .world
            .as_deref()
            .context("--still <ziel> braucht dazu eine Szene: riversim <szene> --still <ziel>")?;
        still.run(world, options.view, options.switches.clone(), &options.shaders)?;
    } else if let Some(sequence) = &options.sequence {
        let source = options.source()?;
        sequence.run(Gpu::headless, |gpu| options.game(source, gpu, Offscreen::FORMAT, sequence.size, 1.0))?;
    } else if let Some(out) = options.out.clone() {
        offscreen(&options, &out)?;
    } else {
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        let mut app = App { script: options.script(), options, state: None, error: None };
        event_loop.run_app(&mut app)?;
        if let Some(e) = app.error {
            return Err(e);
        }
        app.script.map_or(Ok(()), Script::result)?;
    }
    renderer::gpu::check_errors()?;
    // Nicht auf Welt und Worker warten, die beim Schließen noch rechnen.
    std::process::exit(0)
}

/// Bildzeiten taugen nur ohne fremde Last: Liegt neben dem Export die Schleuse der
/// Entwickler (`exports/_abgabe/schwer.sh`) oder nennt `RR_GATE` eine, startet die Prüfung sich
/// durch sie neu und meldet sich als Messung an. `RR_MESSUNG=1` heißt: schon geschehen.
/// Das Spiel selbst kennt keine Sperre.
#[cfg(unix)]
fn measure_alone(world: Option<&std::path::Path>) -> anyhow::Result<()> {
    use std::os::unix::process::CommandExt;
    if std::env::var_os("RR_MESSUNG").is_some_and(|v| v == "1") {
        return Ok(());
    }
    let beside = || {
        let path = std::path::absolute(world?).ok()?;
        let root = path.ancestors().find(|p| p.file_name().is_some_and(|n| n == "exports"))?;
        Some(root.join("_abgabe/schwer.sh"))
    };
    let set = std::env::var_os("RR_GATE").map(PathBuf::from);
    if let Some(set) = set.as_ref().filter(|s| !s.as_os_str().is_empty()) {
        anyhow::ensure!(set.is_file(), "RR_GATE: {} ist keine Datei (leer = ohne Schleuse)", set.display());
    }
    let Some(gate) = set.or_else(beside).filter(|g| g.is_file()) else { return Ok(()) };
    let mut job = std::process::Command::new(&gate);
    job.arg(std::env::current_exe()?).args(std::env::args_os().skip(1)).env("RR_MESSUNG", "1");
    // Ersetzt diesen Prozess; kehrt nur bei einem Fehler zurück.
    Err(job.exec()).with_context(|| format!("Schleuse {} nicht startbar", gate.display()))
}

#[cfg(not(unix))]
fn measure_alone(_: Option<&std::path::Path>) -> anyhow::Result<()> {
    Ok(())
}

/// Ablauf ohne Fenster mit Wanduhr, höchstens 30 Bilder/s, damit er den Rechner nicht
/// unnötig heizt. Bilder und, mit `--clip`, ein Film in Echtzeit nach `out`.
fn offscreen(options: &Options, out: &std::path::Path) -> anyhow::Result<()> {
    const SIZE: [u32; 2] = [1728, 1052];
    let source = options.source()?;
    let gpu = Gpu::headless()?;
    std::fs::create_dir_all(out).with_context(|| format!("Ordner {}", out.display()))?;
    let offscreen = Offscreen::new(&gpu.device, SIZE);
    let mut game = options.game(source, gpu, Offscreen::FORMAT, SIZE, 1.0);
    let mut script = options.script().unwrap_or_else(Script::demo);
    let (mut film, mut tick) = (None, None);
    let mut shell = options.ui.then(|| (Ui::new(), ui::Paint::new(game.gpu(), Offscreen::FORMAT)));
    loop {
        let now = Instant::now();
        let step = script.step(&mut game, SIZE, now);
        if let Step::Done = step {
            break;
        }
        game.frame(now, Duration::ZERO, &offscreen.view, &|_, _| false);
        if let Some((ui, paint)) = &mut shell {
            ui.run(&game.hud(), SIZE, 1.0);
            ui.draw(paint, game.gpu(), &offscreen.view, SIZE, None);
        }
        if options.rate.is_some() && script.filming() {
            let tick = match &mut tick {
                Some(t) => t,
                None => tick.insert(tick::Tick::start(out, SIZE[0], game.classes())?),
            };
            let drawn = game.drawn();
            tick.push(&offscreen.read(game.gpu()), drawn.year, drawn.state, game.stroking(), drawn.settle)?;
        }
        if options.clip && script.filming() {
            let film = match &mut film {
                Some(f) => f,
                None => film.insert(Film::start(&out.join("clip.mp4"), SIZE)?),
            };
            film.push(&offscreen.read(game.gpu()))?;
        }
        if let Step::Shot(name) = step {
            let file = out.join(format!("{name}.jpg"));
            let image =
                image::RgbaImage::from_raw(SIZE[0], SIZE[1], offscreen.read(game.gpu())).context("Bildgröße")?;
            image::DynamicImage::from(image).to_rgb8().save(&file)?;
            game.journal.say(file.display().to_string());
            game.suspend();
        }
        game.gpu().device.poll(wgpu::PollType::wait_indefinitely())?;
        std::thread::sleep(Duration::from_millis(33).saturating_sub(now.elapsed()));
    }
    if let Some(f) = film {
        f.finish()?;
    }
    if options.memory {
        game.report_memory();
    }
    game.finish();
    script.result()
}

/// Film mit 30 Bildern/s in Echtzeit: Dauert ein Bild länger, steht es im Film so lange.
struct Film {
    ffmpeg: std::process::Child,
    started: Instant,
    frames: u64,
}

impl Film {
    fn start(file: &std::path::Path, size: [u32; 2]) -> anyhow::Result<Film> {
        let raw = format!("-f rawvideo -pix_fmt rgba -s {}x{} -r 30 -i -", size[0], size[1]);
        let ffmpeg = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error"])
            .args(raw.split(' '))
            .args("-c:v libx264 -crf 20 -pix_fmt yuv420p".split(' '))
            .arg(file)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .context("ffmpeg startet nicht")?;
        Ok(Film { ffmpeg, started: Instant::now(), frames: 0 })
    }

    fn push(&mut self, rgba: &[u8]) -> anyhow::Result<()> {
        use std::io::Write;
        let due = (self.started.elapsed().as_secs_f64() * 30.0) as u64 + 1;
        let pipe = self.ffmpeg.stdin.as_mut().expect("angelegt mit Leitung");
        while self.frames < due {
            pipe.write_all(rgba)?;
            self.frames += 1;
        }
        Ok(())
    }

    fn finish(mut self) -> anyhow::Result<()> {
        drop(self.ffmpeg.stdin.take());
        anyhow::ensure!(self.ffmpeg.wait()?.success(), "ffmpeg ist gescheitert");
        Ok(())
    }
}

struct App {
    options: Options,
    script: Option<Script>,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

/// Erkennt den Klick, der das Fenster nach vorn holt. Er gilt der Oberfläche, formt aber auf keinem System: Wer nur
/// zurück ins Spiel will, soll dabei keinen Hieb setzen. Auf dem Mac folgt der Ring dem Zeiger auch nicht, solange ein
/// anderes Fenster vorn ist, niemand sähe also, wo und wie groß er träfe.
#[derive(Default)]
struct Front {
    /// Ein anderes Fenster ist vorn.
    away: bool,
    /// Seit wann wieder dieses, solange noch der Druck kommen kann, der es geholt hat.
    back: Option<Instant>,
}

impl Front {
    /// So lange nach dem Fokus kann der Druck noch folgen. Wer mit der Tastatur wechselt, klickt später.
    const FETCH: Duration = Duration::from_millis(100);

    fn focus(&mut self, on: bool, now: Instant) {
        *self = Front { away: !on, back: (on && self.away).then_some(now) };
    }

    /// Vor jedem Bild. Nur hier läuft die Frist ab: Nach einem langen Bild kommt der Druck später an, als er geschah.
    fn frame(&mut self, now: Instant) {
        self.back = self.back.filter(|t| now.duration_since(*t) < Self::FETCH);
    }

    /// Hat dieser Druck das Fenster geholt? Ob das System erst ihn oder erst den Fokus meldet, ist gleich.
    fn fetched(&mut self) -> bool {
        std::mem::take(&mut self.away) | self.back.take().is_some()
    }
}

/// Das Warten auf das nächste Bild. Geschlafen wird in der Ereignisschleife statt in `Pace::wait`: Solange dort ein Bild
/// wartet, stellt winit nichts zu. So kommt, was bis kurz vor seinem Beginn getippt und gezogen wird, noch hinein.
#[derive(Default)]
struct Rest {
    /// Seit dem letzten `over` entstand ein Bild.
    drawn: bool,
    /// Seit wann die Schleife schläft, und wie lange sie es vor diesem Bild schon tat.
    asleep: Option<Instant>,
    slept: Duration,
}

impl Rest {
    /// Bis dahin schläft die Schleife, `None` = das Bild ist dran.
    fn until(&mut self, spare: Option<Duration>, now: Instant) -> Option<Instant> {
        self.asleep = spare.map(|_| now);
        spare.map(|left| now + left)
    }

    fn woke(&mut self, now: Instant) {
        self.slept += self.asleep.take().map_or(Duration::ZERO, |t| now - t);
    }

    /// Ein Bild beginnt. Liefert, wie lange die Schleife davor schlief.
    fn frame(&mut self) -> Duration {
        self.drawn = true;
        std::mem::take(&mut self.slept)
    }

    /// Einmal nach jedem Bild wahr.
    fn over(&mut self) -> bool {
        std::mem::take(&mut self.drawn)
    }
}

struct State {
    window: Arc<Window>,
    full: fullscreen::Full,
    screen: Screen,
    game: Game,
    ui: Ui,
    paint: ui::Paint,
    keys: HashSet<KeyCode>,
    control_click: ControlClick,
    hand: Hand,
    modifiers: ModifiersState,
    /// Gewischte Strecke mit Alt, die noch keine Stufe des Radius ergab (logische Pixel).
    wiped: f32,
    /// Rechte Maustaste gedrückt, letzter Ort des Zeigers.
    turning: bool,
    front: Front,
    presence: presence::Presence,
    /// Seit wann niemand das Fenster sieht.
    hidden: Option<Instant>,
    rest: Rest,
    /// Bilder und Zeit seit der letzten Anzeige der Bildzeit.
    counted: (u32, Instant),
    /// Ablauf mit Zwischenbildern, solange der Schalter an ist, und der Schirm dazu, solange jemand zusieht.
    twice: Option<Twice>,
    seat: Option<Seat>,
    /// Nur mit dem Schalter `screen_age`.
    age: Option<Age>,
    /// Jetzt beenden.
    quit: bool,
}

/// Der Controller, und was aus der Maus wird, solange er führt.
struct Hand {
    source: Source,
    control: pad::Control,
    /// Bis zum Neustart kommt nichts mehr von ihm, und der Spieler weiß es noch nicht.
    blind: bool,
    leads: bool,
    /// Griff jemand zu Maus oder Tastatur, seit er zuletzt führte?
    elsewhere: bool,
    /// Hält er X? Das ist sein Shift.
    inverts: bool,
    /// Letzte Eingabe.
    used: Option<Instant>,
    /// Ort der Maus, und wo sie stand, als er übernahm.
    mouse: Option<Vec2>,
    parked: Option<Vec2>,
    /// Wann sie zuletzt fuhr, solange er führt, und wann sich das Rad drehte.
    moved: Option<Instant>,
    wheeled: Option<Instant>,
}

impl Hand {
    /// So weit (logische Pixel) muss die Maus fahren, um wieder zu führen: Am Tisch zu wackeln reicht nicht.
    const NUDGE: f32 = 6.0;
    /// Stand sie so lange still, zählt der Weg von vorn: Viele kleine Stöße sind keine Bewegung.
    const RESTS: Duration = Duration::from_millis(500);
    /// Folgt ein Radereignis so schnell auf das vorige, ist es noch derselbe Wisch oder sein Nachlauf.
    const COASTS: Duration = Duration::from_millis(200);
    /// So lange nach der letzten Eingabe sieht jemand zu.
    const WATCHES: Duration = Duration::from_secs(60);

    fn new(source: Source) -> Hand {
        Hand {
            source,
            control: pad::Control::default(),
            blind: false,
            leads: false,
            elsewhere: false,
            inverts: false,
            used: None,
            mouse: None,
            parked: None,
            moved: None,
            wheeled: None,
        }
    }

    /// Die Maus steht jetzt hier. Fuhr sie weit genug, um wieder zu führen? `scale` = Pixel je logischem.
    fn pushed(&mut self, to: Vec2, now: Instant, scale: f32) -> bool {
        let from = self.mouse.replace(to);
        if self.moved.replace(now).is_none_or(|t| now - t > Hand::RESTS) {
            self.parked = from;
        }
        self.parked.get_or_insert(to).distance(to) >= Hand::NUDGE * scale
    }

    /// Das Fenster liegt anders, etwa im Vollbild: Dieselbe Maus steht darin jetzt woanders, ohne dass sie fuhr.
    fn shifted(&mut self) {
        (self.mouse, self.parked) = (None, None);
    }

    /// Greift jemand mit diesem Ereignis zu Maus oder Tastatur? Der Ort, den ein Fenster meldet, wenn es unter der ruhenden
    /// Maus aufgeht, ist keiner, und der Nachlauf des Trackpads auch nicht.
    fn meant(&mut self, event: &WindowEvent, now: Instant) -> bool {
        match event {
            WindowEvent::CursorMoved { position: p, .. } => {
                self.mouse.is_some_and(|m| m != Vec2::new(p.x as f32, p.y as f32))
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let coasts = self.wheeled.replace(now).is_some_and(|t| now - t < Hand::COASTS);
                let still = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x, *y) == (0.0, 0.0),
                    MouseScrollDelta::PixelDelta(d) => (d.x, d.y) == (0.0, 0.0),
                };
                !coasts && !still
            }
            _ => true,
        }
    }
}

/// Der Schirm, auf dem das Fenster liegt.
struct Seat {
    /// S. `display`.
    display: (Option<u32>, f64),
    /// Zuletzt nachgesehen.
    asked: Instant,
    /// Hält ihn auf dieser Rate.
    _full: Option<presence::FullRate>,
}

/// Das Fenster als Ziel der Bilder: holen, Oberfläche darüber, übergeben.
struct Pane<'a> {
    screen: &'a Screen,
    ui: &'a mut Ui,
    paint: &'a mut ui::Paint,
    frame: Option<(wgpu::SurfaceTexture, wgpu::TextureView)>,
    age: Option<&'a mut Age>,
}

impl twice::Canvas for Pane<'_> {
    fn open(&mut self, game: &mut Game) -> Option<wgpu::TextureView> {
        let since = Instant::now();
        self.frame = self.screen.acquire(game.gpu());
        let Some((_, view)) = &self.frame else {
            // Verdeckt: nicht im Leerlauf drehen.
            std::thread::sleep(Duration::from_millis(20));
            return None;
        };
        game.journal.stage("Warten auf die Bildfläche", since.elapsed());
        Some(view.clone())
    }

    fn touches(&self, low: Vec2, high: Vec2) -> bool {
        self.ui.touches(low, high)
    }

    fn newest(&self) -> Option<f64> {
        self.age.as_ref()?.newest()
    }

    fn close(&mut self, game: &mut Game, _: Picture, image: Image, timer: Option<&GpuTimer>) {
        let Some((frame, view)) = self.frame.take() else { return };
        let since = Instant::now();
        self.ui.draw(self.paint, game.gpu(), &view, self.screen.size(), timer);
        game.journal.stage("Oberfläche", since.elapsed());
        let since = Instant::now();
        self.screen.present(game.gpu(), frame);
        game.journal.stage("Zeigen", since.elapsed());
        if let Some(age) = &mut self.age {
            age.handed(image);
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(el, &self.options) {
            Ok(s) => self.state = Some(s),
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        if let Some(s) = &mut self.state {
            s.rest.woke(Instant::now());
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => s.close(self.script.is_some()),
            WindowEvent::RedrawRequested => {
                s.follow_between();
                s.follow_screen();
                // Vor allem anderen: Was danach kommt, gehört zum nächsten Bild.
                let slept = s.rest.frame();
                let since = Instant::now();
                if let Some(twice) = &mut s.twice {
                    twice.wait(&mut s.game);
                } else if let Some(pace) = &mut s.game.pace {
                    pace.wait();
                }
                if s.game.pace.is_some() {
                    s.game.journal.stage("Takt", slept + since.elapsed());
                }
                let now = Instant::now();
                // Abläufe zählen echte Bilder.
                let starts = s.twice.as_ref().is_none_or(Twice::starts);
                if let Some(script) = self.script.as_mut().filter(|_| starts)
                    && let Step::Done = script.step(&mut s.game, s.screen.size(), now)
                {
                    el.exit();
                    return;
                }
                let scripted = now.elapsed();
                // Ein Ablauf ohne Eingaben setzt es selbst.
                if self.script.is_none() || self.options.input || self.options.pad {
                    s.game.watching = s.ui.hidden();
                }
                s.redraw(now, scripted);
                if let Some(age) = &mut s.age {
                    age.report(&mut s.game.journal, s.twice.is_some());
                }
            }
            _ => {
                if self.options.input {
                    // Die Prüfung holt das Fenster selbst nach vorn, ihr erster Klick gilt dem Gelände.
                    s.front = Front::default();
                }
                s.input(event, self.script.is_some() && !self.options.input)
            }
        }
        if s.quit {
            el.exit();
        }
    }

    /// Endet mit dem Programm, nicht mit `main`: Beim Beenden aus dem Dock und beim Abmelden kehrt
    /// `run_app` unter macOS nicht zurück, und ein eben gedrücktes F5 bliebe ungeschrieben.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &mut self.state {
            if self.options.memory {
                s.game.report_memory();
            }
            if let Some(age) = &mut s.age {
                age.close(&mut s.game.journal);
            }
            s.game.finish();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(s) = &mut self.state {
            let seen = s.presence.seen();
            // Was noch zu zeigen wäre, gehört gleich nicht mehr zur Welt.
            if !seen {
                s.break_off();
                // Auch sein Takt weckte die Schleife weiter.
                s.seat = None;
            }
            // Jede Eingabe weckt. Pakete holt im Warten trotzdem niemand ab, nur gleich nach dem Bild und das nächste
            // Bild selbst: Ein großes Paket verzögert so keinen Bildbeginn. Mit Zwischenbildern stehen auch danach noch
            // Bilder dieses Bodens aus, dort holt nur die Szene selbst ab.
            if !seen {
                s.game.receive();
            } else if s.rest.over() && s.twice.is_none() {
                s.game.receive_after_frame();
            }
            if !seen {
                // Auch ohne Bild: Sonst staut sich, was der Controller meldet.
                s.hand(Instant::now(), false);
            }
            let plays = s.hand.used.is_some_and(|t| t.elapsed() < Hand::WATCHES);
            // Gesperrt oder hinter einem anderen Fenster hielte das Spiel unter Windows sonst den Rechner wach.
            let front = !cfg!(windows) || s.window.has_focus();
            if s.presence.watch(seen && front && (plays || s.game.active())) {
                s.game.journal.event("Tätigkeit an- oder abgemeldet");
            }
            if seen {
                if s.hidden.take().is_some() {
                    s.game.hide(false);
                }
                let twice = &s.twice;
                let spare = |p: &mut renderer::pace::Pace| match twice {
                    Some(t) => t.spare(p),
                    None => p.spare(),
                };
                let spare = s.game.pace.as_mut().and_then(spare);
                el.set_control_flow(match s.rest.until(spare, Instant::now()) {
                    Some(at) => ControlFlow::WaitUntil(at),
                    None => {
                        s.window.request_redraw();
                        ControlFlow::Poll
                    }
                });
            } else {
                // Nicht im Leerlauf drehen; ein Ereignis weckt sofort.
                s.game.hide(true);
                if let Some(age) = &mut s.age {
                    age.pause();
                }
                let since = *s.hidden.get_or_insert_with(Instant::now);
                if self.script.is_some() && since.elapsed() > UNSEEN {
                    self.error = Some(anyhow::anyhow!(
                        "ungültig: Das Fenster ist nicht zu sehen (verdeckt, Schirm aus oder gesperrt)"
                    ));
                    el.exit();
                }
                // Ohne Bild fragt sonst niemand, ob „Beenden“ zu Ende gesichert hat.
                s.quit |= s.game.leave();
                if s.quit {
                    el.exit();
                }
                el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(100)));
            }
        }
    }
}

/// Kennung und Bildrate (Hz) des Schirms, auf dem das Fenster liegt.
fn display(window: &Window) -> (Option<u32>, f64) {
    let monitor = window.current_monitor();
    let hertz = monitor.as_ref().and_then(|m| m.refresh_rate_millihertz()).map_or(60.0, |h| h as f64 / 1e3);
    #[cfg(target_os = "macos")]
    let id = monitor.map(|m| winit::platform::macos::MonitorHandleExtMacOS::native_id(&m));
    #[cfg(not(target_os = "macos"))]
    let id = None;
    (id, hertz)
}

impl State {
    fn new(el: &ActiveEventLoop, options: &Options) -> anyhow::Result<State> {
        let source = options.source()?;
        let file = saves::file().with_file_name("vollbild.txt");
        let full = fullscreen::Full::open(file, options.fullscreen, options.script().is_some());
        let attributes = Window::default_attributes()
            .with_title("RiverSim")
            .with_maximized(true)
            .with_fullscreen(full.first().filter(|_| cfg!(target_os = "macos")))
            .with_min_inner_size(LogicalSize::<f32>::from(ui::SMALLEST));
        let window = Arc::new(el.create_window(attributes)?);
        // Erst jetzt: Öffnete winit es gleich im Vollbild, vergäße es unter Windows das maximierte Fenster und tippte
        // Alt, was als Griff zur Tastatur gälte. Unter macOS versucht es winit nur so ein zweites Mal, wenn es scheitert.
        if let Some(full) = full.first().filter(|_| !cfg!(target_os = "macos")) {
            window.set_fullscreen(Some(full));
        }
        let (gpu, screen) = Screen::new(window.clone(), window.inner_size().into(), options.vsync)?;
        let mut game = options.game(source, gpu, screen.format(), screen.size(), window.scale_factor() as f32);
        if options.vsync {
            let (id, hertz) = display(&window);
            let set = &options.switches;
            game.pace = Some(renderer::pace::Pace::new(id, hertz, set.on("dyn_scale"), set.get("dyn_min")));
        }
        let source = match options.script() {
            Some(_) if options.pad => Source::Played,
            Some(_) => Source::Nobody,
            None => Source::open().unwrap_or_else(|why| {
                game.journal.write(&format!("Keine Controller: {why}"));
                Source::Nobody
            }),
        };
        let age = options.switches.on("screen_age").then(|| Age::new(screen.watch(display(&window).1)));
        // Aus dem Terminal gestartet, kann das Fenster hinten liegen. Dann meldet das System keinen Verlust des Fokus.
        let front = Front { away: !window.has_focus(), back: None };
        Ok(State {
            presence: presence::Presence::new(&window),
            paint: ui::Paint::new(game.gpu(), screen.format()),
            ui: Ui::new(),
            window,
            full,
            screen,
            game,
            keys: HashSet::new(),
            control_click: ControlClick::default(),
            hand: Hand::new(source),
            modifiers: ModifiersState::empty(),
            wiped: 0.0,
            turning: false,
            front,
            hidden: None,
            rest: Rest::default(),
            counted: (0, Instant::now()),
            twice: None,
            seat: None,
            age,
            quit: false,
        })
    }

    /// Stellt auf den Ablauf mit oder ohne Zwischenbilder um, wenn der Schalter es verlangt.
    fn follow_between(&mut self) {
        let on = self.game.between() > 0.0;
        if on && self.twice.is_none() {
            match Twice::new(&self.game, self.screen.format()) {
                Ok(twice) => self.twice = Some(twice),
                Err(e) => self.game.refuse_between(format!("{e:#}")),
            }
        } else if !on && self.twice.is_some() {
            self.break_off();
            (self.twice, self.seat) = (None, None);
            if let Some(pace) = &mut self.game.pace {
                pace.between(0);
            }
        }
    }

    /// Was mit Zwischenbildern noch zu zeigen wäre, gilt nicht mehr.
    fn break_off(&mut self) {
        if let Some(twice) = &mut self.twice {
            twice.interrupt(&mut self.game);
        }
    }

    /// Mit Zwischenbildern muss der Takt der des Schirms sein, auf dem das Fenster gerade liegt, und der muss seine
    /// volle Rate halten. Nachgesehen wird vor einer Szene, zweimal je Sekunde: Wayland meldet keinen Umzug und nennt
    /// den Schirm erst nach dem ersten Bild.
    fn follow_screen(&mut self) {
        const ASK: Duration = Duration::from_millis(500);
        let due = self.seat.as_ref().is_none_or(|s| s.asked.elapsed() > ASK);
        if !due || !self.twice.as_ref().is_some_and(Twice::starts) {
            return;
        }
        let (display, asked) = (display(&self.window), Instant::now());
        match &mut self.seat {
            Some(seat) if seat.display == display => seat.asked = asked,
            seat => {
                // Erst geht die Ansage für den alten.
                *seat = None;
                *seat = Some(Seat { display, asked, _full: presence::FullRate::hold(&self.window, display.1) });
            }
        }
        if let Some(pace) = &mut self.game.pace {
            pace.screen(display.0, display.1);
        }
    }

    /// Der rote Knopf und Cmd+Q. Die Frage braucht ein Fenster, das zu sehen ist.
    fn close(&mut self, scripted: bool) {
        match if scripted { Some(Request::Quit) } else { self.ui.close(&self.game.hud()) } {
            Some(wanted) => self.request(wanted),
            None => {
                self.window.set_minimized(false);
                self.window.focus_window();
            }
        }
    }

    /// `scripted`: Ein Ablauf spielt, der Mensch darf nur schließen.
    fn input(&mut self, event: WindowEvent, scripted: bool) {
        use WindowEvent as E;
        if let WindowEvent::Resized(_) = event {
            self.break_off();
        }
        let by_hand = matches!(
            event,
            E::KeyboardInput { .. }
                | E::CursorMoved { .. }
                | E::MouseInput { .. }
                | E::MouseWheel { .. }
                | E::PinchGesture { .. }
        );
        if by_hand && !scripted {
            if let Some(age) = &mut self.age {
                age.input(shown::event_time());
            }
            let meant = self.hand.meant(&event, Instant::now());
            if self.hand.leads && !self.reclaims(&event, meant) {
                return;
            }
            self.hand.elsewhere |= meant;
        }
        let g = &mut self.game;
        match event {
            WindowEvent::Resized(size) => {
                if let Some(age) = &mut self.age {
                    age.resized();
                }
                self.screen.resize(g.gpu(), size.into());
                g.resize(size.into());
                self.hand.shifted();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => g.scale = scale_factor as f32,
            WindowEvent::Occluded(hidden) => self.presence.covered(hidden),
            WindowEvent::KeyboardInput { event, .. } if event.physical_key == PhysicalKey::Code(KeyCode::Escape) => {
                if event.state == ElementState::Pressed && !event.repeat {
                    let wanted = if scripted { Some(Request::Quit) } else { self.ui.escape(&g.hud()) };
                    wanted.into_iter().for_each(|w| self.request(w));
                }
            }
            _ if scripted => {}
            WindowEvent::KeyboardInput { event, .. } => self.key(event),
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                g.invert = self.modifiers.shift_key() || self.hand.inverts;
                self.ui.shift(g.invert);
            }
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                let to = Vec2::new(x as f32, y as f32);
                self.hand.mouse = Some(to);
                let from = g.cursor.replace(to);
                g.trail.add(shown::event_time(), to);
                if let Some(from) = from.filter(|_| self.turning) {
                    g.camera.turn((to - from) / g.scale);
                }
                if g.stroking() && self.ui.blocks(from, to, self.screen.size()) {
                    g.lift_stroke();
                }
                g.moved = Instant::now();
                self.hover();
            }
            WindowEvent::CursorLeft { .. } if self.hand.leads => self.hand.mouse = None,
            WindowEvent::CursorLeft { .. } if !self.turning => {
                self.hand.mouse = None;
                g.cursor = None;
                g.trail = Trail::default();
                g.lift_stroke();
                self.hover();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed {
                    self.settle();
                }
                let g = &mut self.game;
                let free = g.cursor.is_none_or(|c| !self.ui.over(c));
                if self.control_click.turns(button, state, self.modifiers.control_key(), free) {
                    self.turning = state == ElementState::Pressed && free;
                } else if button == MouseButton::Left {
                    let fetched = state == ElementState::Pressed && self.front.fetched();
                    // Auch wer blind klickt, sieht danach, wo.
                    g.moved = Instant::now();
                    match state {
                        // Er galt dem Fenster, nicht der Frage, die der Spieler vielleicht noch gar nicht sah.
                        ElementState::Pressed if fetched && self.ui.asking() => self.ui.swallow(),
                        ElementState::Pressed if !self.ui.press(g.cursor.unwrap_or_default()) => {
                            if !fetched {
                                g.press()
                            }
                        }
                        ElementState::Released if !self.ui.release(g.cursor) => g.end_stroke(),
                        _ => {}
                    }
                }
                self.hover();
            }
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => {
                g.camera.zoom(0.0, 1.0 / (1.0 + delta as f32).max(0.1))
            }
            WindowEvent::Focused(true) => {
                self.front.focus(true, Instant::now());
                // Der Controller kann sich schon davor gemeldet haben, s. `lead`.
                if self.hand.leads && !g.ready() {
                    self.full.greet(&self.window);
                }
            }
            WindowEvent::Focused(false) => {
                self.front.focus(false, Instant::now());
                // Loslassen außerhalb des Fensters kommt hier nicht an.
                g.end_stroke();
                self.ui.release(None);
                self.keys.clear();
                self.turning = false;
                self.control_click = ControlClick::default();
            }
            _ => {}
        }
    }

    /// Baut die Oberfläche und tut, was sie verlangt.
    fn build(&mut self) {
        self.ui.full(self.full.shown(&self.window));
        for wanted in self.ui.run(&self.game.hud(), self.screen.size(), self.game.scale) {
            self.request(wanted);
        }
        // Panels kommen und gehen auch unter einem ruhenden Zeiger.
        self.hover();
    }

    /// Holt vor einem Druck nach, was die Oberfläche seit dem letzten Bild nicht verarbeitet hat,
    /// ohne eines zu zeichnen. Bei langsamen Bildern träfe er sonst den Stand von davor.
    fn settle(&mut self) {
        // Drücken, Loslassen und ein neues Panel brauchen je einen Aufbau, mehr als eine Handvoll
        // sind es nie.
        for _ in 0..16 {
            if self.ui.settled() {
                break;
            }
            self.build();
        }
    }

    /// Liegt der Zeiger auf der Oberfläche oder hält sie ihn, ruht der Pinsel, auch mitten im
    /// Strich und beim Drehen. Umgekehrt sieht sie den Zeiger nicht, solange er malt oder dreht.
    fn hover(&mut self) {
        let g = &mut self.game;
        // Mit dem Controller steht der Zeiger still, und die Knöpfe haben ihre eigene Auswahl.
        let busy = self.turning || g.stroking() || self.hand.leads;
        g.covered = self.ui.holds() || g.cursor.is_some_and(|c| self.ui.blocks(Some(c), c, self.screen.size()));
        self.ui.pointer(g.cursor.filter(|_| !busy));
    }

    /// Rad und Wischen zoomen, mit Alt ändern sie den Radius.
    fn wheel(&mut self, delta: MouseScrollDelta) {
        let g = &mut self.game;
        if g.cursor.is_some_and(|c| self.ui.over(c)) {
            return;
        }
        let (rasters, points) = match delta {
            MouseScrollDelta::LineDelta(_, y) => (y, 0.0),
            MouseScrollDelta::PixelDelta(d) => (0.0, d.y as f32 / g.scale),
        };
        if !self.modifiers.alt_key() {
            return match delta {
                MouseScrollDelta::LineDelta(..) => g.camera.notch(-8.0 * rasters),
                MouseScrollDelta::PixelDelta(_) => g.camera.zoom(-0.18 * points, 1.0),
            };
        }
        const STEP: f32 = 30.0;
        self.wiped += rasters * STEP + points;
        while self.wiped.abs() >= STEP {
            g.change_radius(self.wiped > 0.0);
            self.wiped -= STEP * self.wiped.signum();
        }
    }

    fn request(&mut self, what: Request) {
        match what {
            Request::Act(action) => self.game.act(action),
            Request::Quit => self.quit = true,
            Request::Fullscreen => {
                // Der Ort unter dem Zeiger springt, der Strich zöge eine Kerbe bis dorthin.
                self.game.end_stroke();
                if let Err(why) = self.full.toggle(&self.window) {
                    self.game.tell(why, true);
                }
            }
        }
    }

    /// Einmal je Bild, und ohne Bild ab und zu: Was der Controller seit dem letzten Mal tat. Liefert, wohin er gerade bewegt.
    fn hand(&mut self, now: Instant, seen: bool) -> pad::Motion {
        for event in self.hand.source.mouse() {
            self.input(event, false);
        }
        for (why, blind) in self.hand.source.errors() {
            self.game.journal.write(&format!("FEHLER beim Lesen der Controller: {why}"));
            self.hand.blind |= blind;
        }
        // Erst wenn es jemand sieht und kein anderer Fehler dasteht.
        if self.hand.blind && seen && self.game.ready() && !self.game.hud().notice.is_some_and(|n| n.error) {
            self.hand.blind = false;
            self.game.tell(pad::source::barred("die Controller"), true);
        }
        let signals = self.hand.source.signals();
        let ours = self.hand.source.ours(&self.window);
        let mut control = std::mem::take(&mut self.hand.control);
        let motion = control.turn(signals, self, now, seen && ours);
        self.hand.control = control;
        // Auch bei dunklem Schirm: Ein Druck soll ihn wecken wie eine Taste.
        if ours && self.hand.leads && self.hand.control.busy() {
            self.hand.used = Some(now);
            self.presence.used(now);
            if let Some(age) = &mut self.age {
                age.input(shown::now());
            }
        }
        // Auch eine Drehung um null vergisst, was eine Raste des Rads an der Grenze übrig ließ.
        if motion.turn != Vec2::ZERO {
            self.game.camera.turn(motion.turn);
        }
        if motion.away != 0.0 {
            self.game.camera.zoom(0.0, motion.away.exp());
        }
        motion
    }

    /// Der Controller führt, und an Maus oder Tastatur geschieht etwas: Übernimmt die Maus? Tasten gelten neben ihm. Der
    /// Klick, der übernimmt, holt nur den Zeiger zurück: Vorher war er nicht zu sehen. `meant`: s. [`Hand::meant`].
    fn reclaims(&mut self, event: &WindowEvent, meant: bool) -> bool {
        match event {
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                if !self.hand.pushed(Vec2::new(*x as f32, *y as f32), Instant::now(), self.game.scale) {
                    return false;
                }
                pad::Desk::lead(self, false);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if *state == ElementState::Pressed {
                    pad::Desk::lead(self, false);
                    if *button == MouseButton::Left {
                        self.ui.swallow();
                    }
                }
                return false;
            }
            WindowEvent::MouseWheel { .. } if !meant => return false,
            WindowEvent::MouseWheel { .. } | WindowEvent::PinchGesture { .. } => pad::Desk::lead(self, false),
            _ => {}
        }
        true
    }

    fn key(&mut self, event: KeyEvent) {
        let g = &mut self.game;
        let pressed = event.state == ElementState::Pressed;
        // Das Loslassen eines Buchstabens kommt mit Cmd nicht an, er bliebe als gehaltene Richtung liegen.
        let command = commands(self.modifiers, self.control_click.0);
        if let PhysicalKey::Code(code) = event.physical_key {
            if pressed && !command {
                self.keys.insert(code)
            } else {
                self.keys.remove(&code)
            };
        }
        if !pressed || self.ui.asking() {
            return;
        }
        // Zeichen statt Lage: `[`, `+` und `,` liegen je Tastatur woanders. Auf der deutschen am
        // Mac sind `[` und `]` Option mit 5 und 6: Das wählt kein Werkzeug. Mit Cmd gelten nur die
        // Befehle unten: Cmd+, heißt auf dem Mac „Einstellungen“ und soll nicht das Tempo ändern.
        if let Key::Character(c) = &event.logical_key
            && !command
        {
            match c.as_str() {
                "+" | "=" => return g.camera.zoom(-12.0, 1.0),
                "-" => return g.camera.zoom(12.0, 1.0),
                "[" => return g.change_radius(false),
                "]" => return g.change_radius(true),
                "," if !event.repeat => return g.change_speed(-1),
                "." if !event.repeat => return g.change_speed(1),
                _ => {}
            }
        }
        let PhysicalKey::Code(code) = event.physical_key else { return };
        if event.repeat {
            return;
        }
        match code {
            KeyCode::KeyS if command => g.act(Action::Save),
            KeyCode::KeyO if command => g.act(Action::Load),
            _ if command => {}
            KeyCode::Digit1 | KeyCode::Numpad1 => g.act(Action::Tool(0)),
            KeyCode::Digit2 | KeyCode::Numpad2 => g.act(Action::Tool(1)),
            KeyCode::Digit3 | KeyCode::Numpad3 => g.act(Action::Tool(2)),
            KeyCode::Digit4 | KeyCode::Numpad4 => g.act(Action::Tool(3)),
            KeyCode::Digit5 | KeyCode::Numpad5 => g.act(Action::Tool(4)),
            KeyCode::Digit6 | KeyCode::Numpad6 => g.act(Action::Tool(5)),
            KeyCode::Space => g.toggle_running(),
            KeyCode::KeyF => g.act(Action::Fly),
            KeyCode::KeyM => g.report_memory(),
            KeyCode::KeyR => {
                // Die neuen Pässe kennen die Bewegung der wartenden Bilder nicht.
                self.break_off();
                self.game.reload_shaders();
            }
            KeyCode::KeyL => g.act(Action::Mood),
            KeyCode::KeyG => g.act(Action::Wind),
            KeyCode::KeyB => g.act(Action::Rim),
            KeyCode::KeyI => g.act(Action::Between),
            KeyCode::F1 => g.act(Action::View(0)),
            KeyCode::F2 => g.act(Action::View(1)),
            KeyCode::F3 => g.act(Action::View(2)),
            KeyCode::F4 if self.modifiers.alt_key() => {}
            KeyCode::F4 if self.modifiers.shift_key() => g.act(Action::Mark),
            KeyCode::F4 => g.act(Action::Recall),
            KeyCode::F5 => g.act(Action::Save),
            KeyCode::F9 => g.act(Action::Load),
            KeyCode::F11 => self.request(Request::Fullscreen),
            KeyCode::KeyH => self.ui.toggle_help(),
            KeyCode::Tab if !self.modifiers.alt_key() => self.ui.toggle_hidden(),
            _ => {}
        }
    }

    /// Ein Bild, begonnen bei `now`; davon ging `scripted` für den Prüfablauf drauf.
    fn redraw(&mut self, now: Instant, scripted: Duration) {
        self.front.frame(now);
        let hand = self.hand(now, true);
        // Unter einer Frage steht die Kamera, auch wenn die Taste schon vorher gedrückt war.
        let held = |code| f32::from(!self.ui.asking() && self.keys.contains(&code));
        let axis = |plus, minus| held(plus) - held(minus);
        self.game.drive = camera::Drive {
            right: axis(KeyCode::KeyD, KeyCode::KeyA) + hand.right,
            forward: axis(KeyCode::KeyW, KeyCode::KeyS) + hand.forward,
            up: axis(KeyCode::KeyE, KeyCode::KeyQ) + hand.up,
            fast: self.game.invert,
        };
        let since = Instant::now();
        self.build();
        self.game.sizing = self.ui.sizing();
        let built = since.elapsed();
        let since = Instant::now();
        self.quit |= self.game.leave();
        let left = since.elapsed();
        if let Some(twice) = &mut self.twice {
            let starts = twice.starts();
            let mut pane = Pane {
                screen: &self.screen,
                ui: &mut self.ui,
                paint: &mut self.paint,
                frame: None,
                age: self.age.as_mut(),
            };
            let shown = twice.turn(&mut self.game, now, &mut pane);
            self.game.journal.stage("Ablauf", scripted);
            self.game.journal.stage("Beenden", left);
            self.game.journal.stage("Oberfläche bauen", built);
            if shown && starts {
                self.count(now);
            }
            return;
        }
        let since = Instant::now();
        let Some((frame, view)) = self.screen.acquire(self.game.gpu()) else {
            // Verdeckt: nicht im Leerlauf drehen.
            self.game.suspend();
            std::thread::sleep(Duration::from_millis(20));
            return;
        };
        self.game.frame(now, since.elapsed(), &view, &|low, high| self.ui.touches(low, high));
        self.game.journal.stage("Ablauf", scripted);
        self.game.journal.stage("Beenden", left);
        let since = Instant::now();
        self.ui.draw(&mut self.paint, self.game.gpu(), &view, self.screen.size(), None);
        self.game.journal.stage("Oberfläche", built + since.elapsed());
        let since = Instant::now();
        self.screen.present(self.game.gpu(), frame);
        self.game.journal.stage("Zeigen", since.elapsed());
        if let Some(age) = &mut self.age {
            // Seit dem Beginn des Bilds nahm niemand ein Ereignis an.
            age.handed(Image { kind: Kind::Real, content: shown::host(now), input: age.newest() });
        }
        self.count(now);
    }

    /// Bildzeit für die Anzeige: Es zählen nur echte Bilder.
    fn count(&mut self, now: Instant) {
        self.counted.0 += 1;
        let since = self.counted.1.elapsed().as_secs_f32();
        if since > 0.5 {
            self.ui.frame_time(since * 1e3 / self.counted.0 as f32);
            self.counted = (0, now);
        }
    }
}

impl pad::Desk for State {
    fn hud(&self) -> game::Hud {
        self.game.hud()
    }

    fn ui(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn settle(&mut self) {
        State::settle(self);
    }

    fn request(&mut self, what: Request) {
        State::request(self, what);
    }

    fn tell(&mut self, text: String, error: bool) {
        self.game.tell(text, error);
    }

    fn leads(&self) -> bool {
        self.hand.leads
    }

    /// Was die andere Hand hielt, ist damit losgelassen.
    fn lead(&mut self, on: bool) {
        if std::mem::replace(&mut self.hand.leads, on) == on {
            return;
        }
        self.game.end_stroke();
        self.game.trail = Trail::default();
        self.ui.release(None);
        (self.turning, self.control_click) = (false, ControlClick::default());
        self.window.set_cursor_visible(!on);
        if on {
            (self.hand.elsewhere, self.hand.parked) = (false, self.hand.mouse);
            if !self.game.ready() && self.window.has_focus() {
                self.full.greet(&self.window);
            }
        } else {
            pad::Desk::invert(self, false);
            self.game.cursor = self.hand.mouse;
            self.ui.pad(None);
        }
        self.hover();
    }

    fn elsewhere(&self) -> bool {
        self.hand.elsewhere
    }

    fn aim(&mut self, at: Option<Vec2>) {
        let g = &mut self.game;
        let to = at.map(|at| at * Vec2::from(g.size().map(|s| s as f32)));
        self.ui.mark(to);
        if std::mem::replace(&mut g.cursor, to) != to {
            match to {
                Some(to) => g.trail.add(shown::now(), to),
                None => g.trail = Trail::default(),
            }
            g.moved = Instant::now();
        }
        self.hover();
    }

    fn invert(&mut self, on: bool) {
        self.hand.inverts = on;
        self.game.invert = on || self.modifiers.shift_key();
        self.ui.shift(self.game.invert);
    }

    fn shape(&mut self, on: bool) {
        if !on {
            self.game.end_stroke();
        } else {
            self.game.moved = Instant::now();
            self.game.press();
        }
    }
}

/// Macht Cmd (macOS) oder Strg aus dem Buchstaben einen Befehl? Solange ein Strg+Klick dreht, gehört Strg zur Maus: S
/// fährt dann rückwärts und überschreibt nicht den Spielstand. Beim Drehen mit der rechten Taste bleibt Strg+S ein Befehl.
fn commands(held: ModifiersState, control_click: bool) -> bool {
    held.super_key() || held.control_key() && !control_click
}

/// Strg+Klick ist auf dem Mac der Klick mit der rechten Taste. winit meldet ihn als linken, anders als Godot: Ohne das
/// hier formt, wer so drehen will. Auf anderen Systemen hat Strg im Spiel mit der Maus keine Bedeutung.
/// Wahr, solange so ein Klick dreht.
#[derive(Default)]
struct ControlClick(bool);

impl ControlClick {
    /// Gilt das der rechten Taste? Was mit Strg beginnt, dreht bis zum Loslassen, auch wenn Strg vorher hochgeht. Über der
    /// Oberfläche, also nicht `free`, bleibt es ein Klick.
    fn turns(&mut self, button: MouseButton, state: ElementState, control: bool, free: bool) -> bool {
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                self.0 = control && free;
                self.0
            }
            (MouseButton::Left, ElementState::Released) => std::mem::take(&mut self.0),
            _ => button == MouseButton::Right,
        }
    }
}

/// `None` ohne `RR_GPU_TESTS=1`. Sonst ist der Test an der Reihe, bis er es loslässt: Nebeneinander, jeder mit eigenem
/// Gerät, verlor der Metal-Treiber gelegentlich eines.
///
/// Das gilt nur hier, wo jeder Test ganze Weltstände nebenher baut. In `renderer/tests/gpu.rs` ging dabei noch kein Gerät
/// verloren, und nacheinander bräuchten die Tests dort 181 statt 46 s (M4 Max).
#[cfg(test)]
fn gpu_turn() -> Option<std::sync::MutexGuard<'static, ()>> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if std::env::var_os("RR_GPU_TESTS").is_none() {
        eprintln!("übersprungen: RR_GPU_TESTS=1 setzen, um GPU-Tests zu fahren");
        return None;
    }
    // Ein gescheiterter Test hält die übrigen nicht auf.
    Some(TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Controller führt. Die Maus übernimmt mit einer Bewegung, nicht mit vielen kleinen Stößen.
    #[test]
    fn only_a_real_move_of_the_mouse_takes_over() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let to = |x| Vec2::new(x, 0.0);
        let mut h = Hand::new(Source::Nobody);
        for k in 0..50 {
            assert!(!h.pushed(to(k as f32 * 2.0), at(k * 1000), 1.0), "Stoß {k}");
        }
        assert!(!h.pushed(to(101.0), at(100_000), 1.0));
        assert!(!h.pushed(to(103.0), at(100_020), 1.0));
        assert!(h.pushed(to(105.0), at(100_040), 1.0), "sieben Pixel in einem Zug");
        // Auf einem feinen Schirm sind es mehr Pixel.
        let mut h = Hand::new(Source::Nobody);
        h.pushed(to(0.0), at(0), 2.0);
        assert!(!h.pushed(to(10.0), at(10), 2.0) && h.pushed(to(12.0), at(20), 2.0));
    }

    /// Wo die Maus steht, wenn das Fenster aufgeht, ist kein Griff nach ihr, und der Nachlauf des Trackpads auch nicht.
    #[test]
    fn an_opening_window_and_a_coasting_wheel_mean_nothing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let device_id = winit::event::DeviceId::dummy();
        let moved = |x: f64| WindowEvent::CursorMoved { device_id, position: PhysicalPosition::new(x, 5.0) };
        let wheel = |y: f64| WindowEvent::MouseWheel {
            device_id,
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, y)),
            phase: winit::event::TouchPhase::Moved,
        };
        let mut h = Hand::new(Source::Nobody);
        assert!(!h.meant(&moved(3.0), at(0)));
        h.mouse = Some(Vec2::new(3.0, 5.0));
        assert!(!h.meant(&moved(3.0), at(1)) && h.meant(&moved(4.0), at(2)));
        assert!(!h.meant(&wheel(0.0), at(1000)), "zwei Finger liegen nur auf");
        assert!(h.meant(&wheel(4.0), at(2000)));
        for k in 1..100 {
            assert!(!h.meant(&wheel(4.0), at(2000 + 16 * k)), "derselbe Wisch");
        }
        assert!(h.meant(&wheel(4.0), at(5000)));
    }

    /// Ins Vollbild rückt das Fenster unter der ruhenden Maus: Das nimmt dem Controller die Führung nicht ab, ein Stoß danach
    /// schon.
    #[test]
    fn a_window_that_moves_is_not_a_hand_on_the_mouse() {
        let now = Instant::now();
        let device_id = winit::event::DeviceId::dummy();
        let moved = |y: f64| WindowEvent::CursorMoved { device_id, position: PhysicalPosition::new(0.0, y) };
        let mut h = Hand::new(Source::Nobody);
        assert!(!h.pushed(Vec2::new(0.0, 472.0), now, 1.0));
        h.shifted();
        assert!(!h.meant(&moved(506.0), now) && !h.pushed(Vec2::new(0.0, 506.0), now, 1.0));
        assert!(h.meant(&moved(520.0), now) && h.pushed(Vec2::new(0.0, 520.0), now, 1.0));
    }

    /// Der Klick, der das Fenster holt, formt nicht, jeder weitere schon.
    #[test]
    fn only_the_click_that_fetches_the_window_spares_the_ground() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let away = || Front { away: true, back: None };
        assert!(!Front::default().fetched(), "das Fenster war nie weg");

        // Erst der Druck, dann der Fokus.
        let mut f = away();
        assert!(f.fetched());
        f.focus(true, at(0));
        assert!(!f.fetched(), "der zweite Klick formt");

        // Erst der Fokus, dann der Druck, auch nach einem Bild, das noch in der Frist begann. Wie lange es dauerte, zählt
        // nicht: `fetched` fragt keine Uhr, die Frist läuft nur in `frame` ab.
        for frame in [None, Some(99)] {
            let mut f = away();
            f.focus(true, at(0));
            frame.into_iter().for_each(|t| f.frame(at(t)));
            assert!(f.fetched() && !f.fetched(), "{frame:?}");
        }

        // Mit der Tastatur gewechselt, dann geklickt.
        let mut f = away();
        f.focus(true, at(0));
        (0..13).for_each(|k| f.frame(at(k * 16)));
        assert!(!f.fetched());

        // Noch einmal weg.
        f.focus(false, at(500));
        assert!(f.fetched());
    }

    /// Eingaben wecken die Schleife zwischendurch: Sie schläft weiter bis zum selben Bild, und dessen „Takt“ zählt genau die
    /// verschlafene Zeit, ohne die Arbeit dazwischen und ohne die des vorigen Bilds.
    #[test]
    fn the_loop_sleeps_until_the_frame_and_counts_it_once() {
        let start = Instant::now();
        let (ms, at) = (Duration::from_millis, |ms| start + Duration::from_millis(ms));
        let mut rest = Rest::default();
        assert!(!rest.over(), "noch kein Bild");
        for frame in [0, 100] {
            for (asleep, woke) in [(0, 4), (5, 9), (9, 15)].map(|(a, w)| (frame + a, frame + w)) {
                assert_eq!(rest.until(Some(ms(frame + 15 - asleep)), at(asleep)), Some(at(frame + 15)));
                rest.woke(at(woke));
            }
            assert_eq!(rest.until(None, at(frame + 15)), None, "jetzt ist das Bild dran");
            rest.woke(at(frame + 16));
            assert_eq!(rest.frame(), ms(4 + 4 + 6));
            assert!(rest.over() && !rest.over(), "einmal je Bild");
        }
    }

    /// Sonst stünde an der Messung ein Tempo, das nicht lief.
    #[test]
    fn a_speed_the_game_does_not_know_is_refused() {
        let parse = |rate: &str| Options::parse(["--lapse", "--rate", rate].map(String::from).into_iter());
        for rate in game::SPEEDS {
            assert_eq!(parse(&rate.to_string()).unwrap().rate, Some(rate));
        }
        for rate in ["100", "45", "0", "NaN"] {
            let said = parse(rate).err().expect(rate).to_string();
            assert_eq!(said, format!("--rate {rate}: bekannt sind 10, 30, 60"));
        }
    }

    /// Bilder ohne Fenster führen ihr Protokoll neben sich, `--out` wie `--still` und `--between`.
    #[test]
    fn every_run_without_a_window_logs_next_to_its_pictures() {
        let own = |out: &str| renderer::resources::log_file(Some(std::path::Path::new(out)));
        for (text, log) in [
            ("--seed 7", renderer::resources::log_file(None)),
            ("--demo bilder", own("bilder")),
            ("--lapse 5 --out film", own("film")),
            ("szene --still einzeln", own("einzeln")),
            ("szene --between folge", own("folge")),
            ("szene --still einzeln --out film", own("einzeln")),
        ] {
            assert_eq!(Options::parse(text.split(' ').map(String::from)).unwrap().log(), log, "{text}");
        }
    }

    /// `--set` gilt über Stimmung und Güte, gleich was zuerst dasteht: `rr` macht es ebenso.
    #[test]
    fn single_switches_win_over_moods_in_any_order() {
        let parse = |text: &str| Options::parse(text.split(' ').map(String::from)).unwrap().switches;
        let first = parse("--set exposure=2 --mood abend --quality film");
        assert_eq!(first.values(), parse("--quality film --mood abend --set exposure=2").values());
        assert_eq!((first.get("exposure"), first.get("sun_elevation")), (2.0, 13.5));
        assert!(Options::parse(["--timings".to_string()].into_iter()).is_err(), "ohne --still wirkt es nicht");
        assert!(Options::parse(["-psn_0_1".to_string()].into_iter()).is_ok(), "so startet der Finder");
        let budget = |text: &str| parse(text).get("water_sim_budget");
        assert_eq!((budget("--still aus"), budget("--set water_sim_budget=9 --still aus")), (0.0, 9.0));
    }

    /// Im Fenster sind Zwischenbilder an, ohne dass jemand gefragt hat. Ein ausdrückliches Aus gilt, und was kein Fenster
    /// oder keinen Takt hat, baut nichts davon.
    #[test]
    fn pictures_between_are_on_in_the_window_only() {
        let parse = |text: &str| {
            let o = Options::parse(text.split_whitespace().map(String::from)).unwrap();
            (o.switches.get("between"), o.asked)
        };
        for text in ["", "--seed 42", "--check 60 --quality film --mood abend"] {
            assert_eq!(parse(text), (1.0, false), "{text}");
        }
        for (text, value) in [("--set between=0", 0.0), ("--set between=0 --check", 0.0), ("--set between=2", 2.0)] {
            assert_eq!(parse(text), (value, true), "{text}");
        }
        for text in
            ["welt --still ziel", "welt --between ziel", "--demo ziel", "--lapse --out ziel --clip", "--vsync 0"]
        {
            assert_eq!(parse(text), (0.0, false), "{text}");
        }
        assert_eq!(renderer::default_switches().get("between"), 0.0, "`rr` kennt keine");
    }

    /// Wer mit Strg+Klick dreht und dabei mit S rückwärts fährt, speichert nicht. Mit der rechten Taste und nach dem
    /// Loslassen speichert Strg+S wie sonst.
    #[test]
    fn a_letter_moves_while_a_control_click_turns() {
        use ElementState::{Pressed, Released};
        let control = ModifiersState::CONTROL;
        let mut c = ControlClick::default();
        let mut saves = |button, state| {
            assert!(c.turns(button, state, true, true));
            commands(control, c.0)
        };
        assert!(saves(MouseButton::Right, Pressed) && saves(MouseButton::Right, Released));
        assert!(!saves(MouseButton::Left, Pressed), "Strg+S überschreibt beim Drehen den Spielstand");
        assert!(saves(MouseButton::Left, Released) && saves(MouseButton::Right, Pressed));
        assert!(commands(ModifiersState::SUPER, true), "Cmd+S speichert immer");
        assert!(!commands(ModifiersState::empty(), false));
    }

    /// Wer mit Strg klickt, dreht vom Druck bis zum Loslassen, egal wann Strg hochgeht. Drücken und Loslassen
    /// gehören immer derselben Taste, sonst hinge ein Strich oder die Drehung. Knöpfe und Regler gehen auch mit Strg.
    #[test]
    fn a_control_click_turns_the_view_and_spares_the_ground() {
        use ElementState::{Pressed, Released};
        for (down, up, free) in (0..8).map(|k| (k & 1 > 0, k & 2 > 0, k & 4 > 0)) {
            let mut c = ControlClick::default();
            for _ in 0..2 {
                let turns = down && free;
                assert_eq!(c.turns(MouseButton::Left, Pressed, down, free), turns, "Strg {down}, frei {free}");
                // Der Zeiger ist inzwischen woanders, und die rechte Taste dazwischen bleibt sie selbst.
                for state in [Pressed, Released] {
                    assert!(
                        c.turns(MouseButton::Right, state, up, !free)
                            && !c.turns(MouseButton::Middle, state, up, !free)
                    );
                }
                assert_eq!(c.turns(MouseButton::Left, Released, up, !free), turns, "Strg {down}/{up}, frei {free}");
            }
        }
        let mut c = ControlClick::default();
        assert!(c.turns(MouseButton::Left, Pressed, true, true) && !c.turns(MouseButton::Left, Pressed, false, true));
    }
}
