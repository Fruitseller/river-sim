//! `riversim`: das Spiel (LIVE_PLAN.md § 5, Meilenstein M1). Fenster, Eingabe,
//! Hauptschleife; alles Übrige steht in `game.rs`.
//!
//! Die Welt kommt vorerst aus der Attrappe (`mock.rs`), die einen Szenen-Export
//! verformt. Der Hauptthread wartet nie auf sie: `Game::frame` holt nur ab, was
//! fertig ist.

mod brush;
mod camera;
mod game;
mod journal;
mod mock;
mod script;
mod source;
mod takeover;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use glam::Vec2;
use renderer::{Gpu, Offscreen, Screen};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use game::Game;
use journal::Journal;
use script::{Script, Step};

const USAGE: &str = "riversim [<export>] [--check [sekunden] | --demo [ordner]] [--set name=wert]... [--shaders ordner]
  <export>          Szenen-Export als Welt der Attrappe, oder ein Ordner mit mehreren Ständen
                    derselben Welt als Folge; ohne Angabe eine kleine Testszene
  --check [s]       Echtzeit-Prüfung im Fenster (Vorgabe 20 s): Fehler, wenn ein Bild über 100 ms
                    dauert oder p95 über 33,3 ms liegt; die ersten 2 s stehen getrennt
  --demo [ordner]   Strich und Zeitraffer vorspielen; mit Ordner ohne Fenster, Bilder dorthin
Tasten
  linke Maustaste   Anheben (mit Shift Absenken)      Leertaste  Zeitraffer an/aus
  rechte Maustaste  drehen und neigen                 , .        langsamer / schneller
  Mausrad, + -      Abstand                           [ ]        Pinselradius
  W A S D           schwenken                         F1 F2 F3   Diorama, Tal, Nah
  F                 freier Flug (dazu Q E, Shift)     R          Shader neu laden
Protokoll der Bildzeiten: ~/Library/Logs/RiverSim/frames.log (RR_LOG)";

struct Options {
    world: Option<PathBuf>,
    switches: renderer::Switches,
    shaders: PathBuf,
    check: Option<f32>,
    demo: bool,
    /// Bilder der Vorführung hierhin, ohne Fenster.
    out: Option<PathBuf>,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Options> {
        let mut o = Options {
            world: None,
            switches: renderer::default_switches(),
            shaders: renderer::resources::shaders(),
            check: None,
            demo: false,
            out: None,
        };
        let mut args = args.peekable();
        while let Some(a) = args.next() {
            let mut value = || args.next_if(|v| !v.starts_with("--"));
            match a.as_str() {
                "--check" => {
                    // Eine Zahl gehört zur Prüfung, alles andere ist die Welt.
                    let seconds = args.next_if(|v| v.parse::<f32>().is_ok()).map(|v| v.parse());
                    o.check = Some(seconds.transpose()?.unwrap_or(20.0));
                }
                "--demo" => (o.demo, o.out) = (true, value().map(PathBuf::from)),
                "--set" => o.switches.set_from_arg(&value().context("--set name=wert")?).map_err(anyhow::Error::msg)?,
                "--shaders" => o.shaders = value().context("--shaders ordner")?.into(),
                "--help" | "-h" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                // Ältere macOS-Versionen hängen beim Start aus dem Finder -psn_… an.
                _ if a.starts_with("-psn_") => {}
                _ if a.starts_with('-') || o.world.is_some() => bail!("unbekannte Angabe `{a}`\n{USAGE}"),
                _ => o.world = Some(a.into()),
            }
        }
        Ok(o)
    }

    fn script(&self) -> Option<Script> {
        self.check.map(Script::check).or_else(|| self.demo.then(Script::demo))
    }

    fn game(&self, gpu: Gpu, format: wgpu::TextureFormat, size: [u32; 2], scale: f32) -> Game {
        let mut journal = Journal::open(renderer::resources::log_file());
        journal.write(&format!(
            "START {} | Fenster {}×{} | {}",
            gpu.describe(),
            size[0],
            size[1],
            self.switches.describe()
        ));
        let gpu = Arc::new(gpu);
        let worker = takeover::Worker::start(gpu.clone(), self.switches.clone(), self.shaders.clone(), format);
        let world = self.world.clone();
        let source = mock::Mock::start(move || {
            let dir = match world {
                Some(dir) => dir,
                None => {
                    let dir = std::env::temp_dir().join("rr-synth");
                    scene::synth::write(&dir, 256)?;
                    dir
                }
            };
            mock::load(&dir)
        });
        Game::new(gpu, Box::new(source), worker, format, size, scale, journal)
    }
}

fn main() -> anyhow::Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;
    if let Some(out) = options.out.clone() {
        demo_offscreen(&options, &out)?;
    } else {
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        let mut app = App { script: options.script(), options, state: None, error: None };
        event_loop.run_app(&mut app)?;
        if let Some(s) = &mut app.state {
            s.game.finish();
        }
        if let Some(e) = app.error {
            return Err(e);
        }
        app.script.map_or(Ok(()), Script::result)?;
    }
    renderer::gpu::check_errors()?;
    // Nicht auf Welt und Worker warten, die beim Schließen noch rechnen.
    std::process::exit(0)
}

/// Vorführung ohne Fenster mit Wanduhr, höchstens 30 Bilder/s, damit sie den Rechner
/// nicht unnötig heizt.
fn demo_offscreen(options: &Options, out: &std::path::Path) -> anyhow::Result<()> {
    const SIZE: [u32; 2] = [1728, 1052];
    std::fs::create_dir_all(out)?;
    let gpu = Gpu::headless()?;
    let offscreen = Offscreen::new(&gpu.device, SIZE);
    let mut game = options.game(gpu, Offscreen::FORMAT, SIZE, 1.0);
    let mut script = Script::demo();
    loop {
        let now = Instant::now();
        let step = script.step(&mut game, SIZE, now);
        if let Step::Done = step {
            break;
        }
        game.frame(now, Duration::ZERO, &offscreen.view);
        if let Step::Shot(name) = step {
            let file = out.join(format!("{name}.jpg"));
            let image =
                image::RgbaImage::from_raw(SIZE[0], SIZE[1], offscreen.read(game.gpu())).context("Bildgröße")?;
            image::DynamicImage::from(image).to_rgb8().save(&file)?;
            eprintln!("{}", file.display());
            game.suspend();
        }
        game.gpu().device.poll(wgpu::PollType::wait_indefinitely())?;
        std::thread::sleep(Duration::from_millis(33).saturating_sub(now.elapsed()));
    }
    game.finish();
    script.result()
}

struct App {
    options: Options,
    script: Option<Script>,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

struct State {
    window: Arc<Window>,
    screen: Screen,
    game: Game,
    keys: HashSet<KeyCode>,
    /// Rechte Maustaste gedrückt, letzter Ort des Zeigers.
    turning: bool,
    /// Bilder und Zeit seit dem letzten Titel.
    titled: (u32, Instant),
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

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                if let Some(script) = &mut self.script
                    && let Step::Done = script.step(&mut s.game, s.screen.size(), now)
                {
                    el.exit();
                    return;
                }
                s.redraw(now);
            }
            _ => s.input(event, self.script.is_some(), el),
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(s) = &self.state {
            s.window.request_redraw();
        }
    }
}

impl State {
    fn new(el: &ActiveEventLoop, options: &Options) -> anyhow::Result<State> {
        let attributes = Window::default_attributes().with_title("RiverSim").with_maximized(true);
        let window = Arc::new(el.create_window(attributes)?);
        let (gpu, screen) = Screen::new(window.clone(), window.inner_size().into(), true)?;
        let game = options.game(gpu, screen.format(), screen.size(), window.scale_factor() as f32);
        Ok(State { window, screen, game, keys: HashSet::new(), turning: false, titled: (0, Instant::now()) })
    }

    /// `scripted`: Ein Ablauf spielt, der Mensch darf nur schließen.
    fn input(&mut self, event: WindowEvent, scripted: bool, el: &ActiveEventLoop) {
        let g = &mut self.game;
        match event {
            WindowEvent::Resized(size) => {
                self.screen.resize(g.gpu(), size.into());
                g.resize(size.into());
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => g.scale = scale_factor as f32,
            WindowEvent::KeyboardInput { event, .. } if event.physical_key == PhysicalKey::Code(KeyCode::Escape) => {
                el.exit()
            }
            _ if scripted => {}
            WindowEvent::KeyboardInput { event, .. } => self.key(event),
            WindowEvent::ModifiersChanged(m) => g.invert = m.state().shift_key(),
            WindowEvent::CursorMoved { position: PhysicalPosition { x, y }, .. } => {
                let to = Vec2::new(x as f32, y as f32);
                if let Some(from) = g.cursor.replace(to).filter(|_| self.turning) {
                    g.camera.turn((to - from) / g.scale);
                }
            }
            WindowEvent::CursorLeft { .. } if !self.turning => g.cursor = None,
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.turning = state == ElementState::Pressed
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Pressed => g.begin_stroke(),
                ElementState::Released => g.end_stroke(),
            },
            // Schrittweiten wie Main.gd: Raste 8, Wischen 6 je Einheit von Godot (0,03 je Punkt).
            WindowEvent::MouseWheel { delta: MouseScrollDelta::LineDelta(_, y), .. } => g.camera.zoom(-8.0 * y, 1.0),
            WindowEvent::MouseWheel { delta: MouseScrollDelta::PixelDelta(d), .. } => {
                g.camera.zoom(-0.18 * d.y as f32 / g.scale, 1.0)
            }
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => {
                g.camera.zoom(0.0, 1.0 / (1.0 + delta as f32).max(0.1))
            }
            WindowEvent::Focused(false) => {
                // Loslassen außerhalb des Fensters kommt hier nicht an.
                g.end_stroke();
                self.keys.clear();
                self.turning = false;
            }
            _ => {}
        }
    }

    fn key(&mut self, event: KeyEvent) {
        let g = &mut self.game;
        let pressed = event.state == ElementState::Pressed;
        if let PhysicalKey::Code(code) = event.physical_key {
            if pressed {
                self.keys.insert(code)
            } else {
                self.keys.remove(&code)
            };
            if pressed && !event.repeat {
                match code {
                    KeyCode::Space => g.toggle_running(),
                    KeyCode::KeyF => g.toggle_fly(),
                    KeyCode::KeyR => g.reload_shaders(),
                    KeyCode::F1 => g.preset(0, false),
                    KeyCode::F2 => g.preset(1, false),
                    KeyCode::F3 => g.preset(2, false),
                    _ => {}
                }
            }
        }
        // Zeichen statt Lage: `[`, `+` und `,` liegen je Tastatur woanders.
        if let (true, Key::Character(c)) = (pressed, &event.logical_key) {
            match c.as_str() {
                "+" | "=" => g.camera.zoom(-12.0, 1.0),
                "-" => g.camera.zoom(12.0, 1.0),
                "[" => g.change_radius(-2.0),
                "]" => g.change_radius(2.0),
                "," => g.change_speed(-1),
                "." => g.change_speed(1),
                _ => {}
            }
        }
    }

    fn redraw(&mut self, now: Instant) {
        let axis = |plus, minus| self.keys.contains(&plus) as i32 as f32 - self.keys.contains(&minus) as i32 as f32;
        self.game.drive = camera::Drive {
            right: axis(KeyCode::KeyD, KeyCode::KeyA),
            forward: axis(KeyCode::KeyW, KeyCode::KeyS),
            up: axis(KeyCode::KeyE, KeyCode::KeyQ),
            fast: self.game.invert,
        };
        let Some((frame, view)) = self.screen.acquire(self.game.gpu()) else {
            // Verdeckt: nicht im Leerlauf drehen.
            self.game.suspend();
            std::thread::sleep(Duration::from_millis(20));
            return;
        };
        self.game.frame(now, now.elapsed(), &view);
        let since = Instant::now();
        self.game.gpu().queue.present(frame);
        self.game.journal.stage("Zeigen", since.elapsed());

        self.titled.0 += 1;
        let since = self.titled.1.elapsed().as_secs_f32();
        if since > 0.5 {
            self.window.set_title(&self.game.title(since * 1e3 / self.titled.0 as f32));
            self.titled = (0, now);
        }
    }
}
