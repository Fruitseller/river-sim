//! Die Controller am Rechner, gelesen mit `gilrs`: Windows.Gaming.Input, unter macOS IOKit, unter Linux evdev. Dort braucht
//! der Bau `libudev-dev`, deshalb nur mit dem Feature `gamepad`.
//!
//! Von `gilrs` kommen Gerät und Belegung (die Liste von SDL, eigene Zeilen in `SDL_GAMECONTROLLERCONFIG`). Seine Filter für
//! Ruhe und Zittern bleiben aus: Die Ruhe in der Mitte rechnet `pad.rs` selbst, zweimal wäre sie zu groß. Vier Lücken von
//! `gilrs` 0.11.2 gleicht dieses Modul aus, s. `Reader::read`, `Reader::reopen`, `here` und `UPSIDE_DOWN`.

use winit::event::WindowEvent;
use winit::window::Window;

use super::{Signal, check};

/// Meldung für den Spieler, wenn macOS `what` nicht lesen lässt. Den Grund gibt `gilrs` nicht weiter.
pub fn barred(what: &str) -> String {
    format!(
        "macOS lässt das Spiel {what} nicht lesen. Meist fehlt die Freigabe: Systemeinstellungen, Datenschutz & \
         Sicherheit, Eingabeüberwachung, dann neu starten. Sonst hält ein anderes Programm ein Gerät fest."
    )
}

pub enum Source {
    /// Für Abläufe ohne Menschen, und wo sich keine lesen lassen.
    Nobody,
    /// Die Prüfung `--pad` spielt einen, s. `check.rs`.
    Played,
    Real(Box<Reader>),
}

impl Source {
    pub fn open() -> Result<Source, String> {
        Reader::open().map(|reader| Source::Real(Box::new(reader)))
    }

    /// Was seit dem letzten Mal geschah. Auch ohne Fokus abzuholen, sonst staut es sich.
    pub fn signals(&mut self) -> Vec<Signal> {
        match self {
            Source::Nobody => Vec::new(),
            Source::Played => check::sent(),
            Source::Real(reader) => reader.signals(),
        }
    }

    /// Was beim Lesen schiefging, jedes nur einmal. `true`: Damit liest bis zum Neustart nichts mehr.
    pub fn errors(&mut self) -> Vec<(String, bool)> {
        if let Source::Real(reader) = self { reader.errors() } else { Vec::new() }
    }

    /// Gilt es dem Spiel?
    pub fn ours(&self, window: &Window) -> bool {
        if let Source::Played = self { check::focused() } else { window.has_focus() }
    }

    /// Die Maus, die `--pad` mitspielt. Die echte bleibt dabei außen vor.
    pub fn mouse(&self) -> Vec<WindowEvent> {
        if let Source::Played = self { check::moved() } else { Vec::new() }
    }
}

#[cfg(not(any(target_os = "macos", windows, feature = "gamepad")))]
pub struct Reader;

#[cfg(not(any(target_os = "macos", windows, feature = "gamepad")))]
impl Reader {
    fn open() -> Result<Reader, String> {
        Err("ohne Feature `gamepad` gebaut".into())
    }

    fn signals(&mut self) -> Vec<Signal> {
        Vec::new()
    }

    fn errors(&mut self) -> Vec<(String, bool)> {
        Vec::new()
    }
}

#[cfg(any(target_os = "macos", windows, feature = "gamepad"))]
pub use real::Reader;

#[cfg(any(target_os = "macos", windows, feature = "gamepad"))]
mod real {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, Once, PoisonError};
    use std::time::{Duration, Instant};

    use gilrs::ev::filter::{Filter, axis_dpad_to_button};
    use gilrs::{Axis, EventType, Gamepad, Gilrs, GilrsBuilder, MappingSource};

    use super::barred;
    use crate::pad::{Button, Signal, Stick, What};

    pub struct Reader {
        gilrs: Gilrs,
        /// Beim Start schon da.
        first: Vec<Signal>,
        /// So viele aus `ERRORS` sind abgeholt.
        told: usize,
        /// `gilrs` brach ab. Bis es neu anfängt, liest niemand.
        broken: bool,
        /// Wann es zuletzt anfing oder das versuchte, und wie lange es danach mindestens wartet.
        opened: Instant,
        pause: Duration,
    }

    /// So lange liegt zwischen zwei Anfängen. Bricht `gilrs` immer wieder ab, verdoppelt es sich bis `RARELY`.
    const AGAIN: Duration = Duration::from_secs(1);
    const RARELY: Duration = Duration::from_secs(60);

    /// Der Lesefaden von `gilrs` starb an einer Panik. Von sich aus sagt es das nicht.
    static DEAD: AtomicBool = AtomicBool::new(false);

    /// Hängt vor den Haken, der Paniken ins Protokoll schreibt (`takeover::watch_panics`).
    fn watch_reader() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if std::thread::current().name() == Some("gilrs") {
                    DEAD.store(true, Ordering::Relaxed);
                }
                before(info);
            }));
        });
    }

    fn build() -> Result<Gilrs, String> {
        // Verschwindet ein Gerät im falschen Moment, bricht `gilrs` dabei mit einer Panik ab.
        let built = || {
            let built = GilrsBuilder::new().with_default_filters(false).with_force_feedback(false).build();
            built.map_err(|e| e.to_string())
        };
        catch_unwind(built).unwrap_or_else(|_| Err("gilrs brach beim Start ab".into()))
    }

    /// Was `gilrs` als Fehler meldet, nur über `log` und oft aus seinem Lesefaden. Verweigert macOS ihm ein Gerät, weil
    /// auch eine Tastatur darin steckt, endet der Faden mit so einer Zeile, und kein Controller geht mehr.
    static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    struct Listener;

    impl log::Log for Listener {
        fn enabled(&self, about: &log::Metadata) -> bool {
            about.level() == log::Level::Error && about.target().starts_with("gilrs")
        }

        /// Jede Zeile einmal, und nicht beliebig viele: Manche kommen bei jedem Lesen wieder.
        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                let line = record.args().to_string();
                let mut all = ERRORS.lock().unwrap_or_else(PoisonError::into_inner);
                if all.len() < 32 && !all.contains(&line) {
                    all.push(line);
                }
            }
        }

        fn flush(&self) {}
    }

    /// Was in `all` hinter den ersten `told` steht.
    fn fresh(all: &[String], told: &mut usize) -> Vec<(String, bool)> {
        let new = &all[std::mem::replace(told, all.len())..];
        new.iter().map(|line| (line.clone(), line.contains("IOHIDManager"))).collect()
    }

    impl Reader {
        pub fn open() -> Result<Reader, String> {
            if log::set_logger(&Listener).is_ok() {
                log::set_max_level(log::LevelFilter::Error);
            }
            watch_reader();
            let gilrs = build()?;
            let first = everyone(&gilrs).collect();
            Ok(Reader { gilrs, first, told: 0, broken: false, opened: Instant::now(), pause: AGAIN })
        }

        /// Unter Windows kann die erste Eingabe eines Geräts vor der Meldung ankommen, dass es da ist. Dann greift `gilrs`
        /// ins Leere, und bleibt die Meldung aus, bei jeder weiteren. Oder sein Lesefaden stirbt, weil sich ein Gerät im
        /// falschen Moment nicht lesen lässt. Nach beidem fängt es neu an.
        pub fn signals(&mut self) -> Vec<Signal> {
            let mut all = std::mem::take(&mut self.first);
            if !self.broken {
                let read = catch_unwind(AssertUnwindSafe(|| self.read(&mut all)));
                self.broken = cfg!(windows) && (read.is_err() || DEAD.load(Ordering::Relaxed));
                if self.broken {
                    // Bis zum neuen Anfang kommt kein Loslassen mehr: Wer noch da ist, hält ab jetzt nichts.
                    all.extend(everyone(&self.gilrs));
                }
            }
            if self.broken && self.opened.elapsed() > self.pause {
                self.reopen(&mut all);
            }
            all
        }

        /// Wer noch da ist, fängt neu an, damit nichts gedrückt bleibt. Scheitert es, folgt nach `pause` der nächste Versuch.
        fn reopen(&mut self, all: &mut Vec<Signal>) {
            self.pause = if self.opened.elapsed() > self.pause + RARELY { AGAIN } else { (self.pause * 2).min(RARELY) };
            self.opened = Instant::now();
            // Vor dem Bau: Auch der neue Faden kann sofort sterben.
            let dead = DEAD.swap(false, Ordering::Relaxed);
            let Ok(new) = build() else {
                DEAD.fetch_or(dead, Ordering::Relaxed);
                return;
            };
            let old = std::mem::replace(&mut self.gilrs, new);
            let now: Vec<Signal> = everyone(&self.gilrs).collect();
            let gone = old.gamepads().map(|(id, _)| id.into()).filter(|id| now.iter().all(|(on, _)| on != id));
            all.extend(gone.map(|id| (id, What::Gone)));
            all.extend(now);
            self.broken = false;
            // Auch, wenn erst während des Baus einer starb: Womöglich war es der alte.
            if dead || DEAD.load(Ordering::Relaxed) {
                // Was Windows beim An- und Abstecken ruft, meldet nur der Faden selbst ab. Ohne Empfänger bräche es mit
                // einer Panik ab, die das ganze Spiel beendet: Der alte Empfänger bleibt deshalb bestehen.
                std::mem::forget(old);
            }
        }

        pub fn errors(&mut self) -> Vec<(String, bool)> {
            fresh(&ERRORS.lock().unwrap_or_else(PoisonError::into_inner), &mut self.told)
        }

        fn read(&mut self, all: &mut Vec<Signal>) {
            while let Some(event) = self.gilrs.next_event() {
                // Manche melden das Steuerkreuz als zwei Achsen.
                let Some(event) = Some(event).filter_ev(&axis_dpad_to_button, &mut self.gilrs) else { continue };
                self.gilrs.update(&event);
                let pad = self.gilrs.gamepad(event.id);
                let what = match event.event {
                    EventType::Connected => Some(here(&pad)),
                    EventType::Disconnected => {
                        // Gehen mehrere auf einmal, etwa mit ihrem Hub, meldet `gilrs` nicht immer jeden. Wer noch da
                        // ist, fängt deshalb neu an, sonst hinge fest, was auf einem der anderen gedrückt war.
                        all.push((event.id.into(), What::Gone));
                        all.extend(everyone(&self.gilrs));
                        None
                    }
                    // Kommt zu jedem Druck und jedem Loslassen, bei Triggern auch dazwischen.
                    EventType::ButtonChanged(button, value, _) => named(button).map(|b| What::Button(b, value)),
                    EventType::AxisChanged(axis, value, _) => stick(axis).map(|(s, k)| {
                        let turned = k == 1 && upside_down(pad.uuid(), s);
                        What::Stick(s, k, if turned { -value } else { value })
                    }),
                    _ => None,
                };
                all.extend(what.map(|what| (event.id.into(), what)));
            }
        }
    }

    /// Alle, die jetzt da sind.
    fn everyone(gilrs: &Gilrs) -> impl Iterator<Item = Signal> {
        gilrs.gamepads().map(|(id, pad)| (id.into(), here(&pad)))
    }

    /// Steht ein Gerät nicht in der Liste, nimmt `gilrs` eine Belegung an, ohne es zu sagen. Sie stimmt, wo das System die
    /// Tasten benennt: unter Linux, unter Windows bei allem, was es selbst als Gamepad führt (ohne UUID), und unter macOS
    /// bei denen von Microsoft, nach denen sie gemacht ist.
    fn here(pad: &Gamepad) -> What {
        let named = match std::env::consts::OS {
            "windows" => pad.uuid() == [0; 16],
            "macos" => pad.vendor_id() == Some(0x045e),
            _ => true,
        };
        let [button, axis] =
            [pad.button_code(gilrs::Button::South).is_some(), pad.axis_code(Axis::LeftStickX).is_some()];
        let known = (named || pad.mapping_source() == MappingSource::SdlMappings) && button && axis;
        What::Here(if known {
            Ok(())
        } else if cfg!(target_os = "macos") && !button && !axis {
            // Später verbunden und ohne Freigabe, kommt ein Gerät unter macOS ohne eine einzige Taste an.
            Err(barred(&format!("„{}“", pad.name())))
        } else {
            Err(format!("Die Belegung dieses Controllers ist nicht bekannt: {}", pad.name()))
        })
    }

    /// Bei diesen steht in der Liste von SDL ein `~` an der senkrechten Achse: Sie zählt andersherum als bei allen anderen.
    /// `gilrs` liest das Zeichen und vergisst es. Erst die für beide Sticks, dann die nur für den rechten.
    const UPSIDE_DOWN: [&[u128]; 2] = [
        &[
            // macOS: Backbone One.
            0x030000008a3500000102000000010000,
            0x030000008a3500000202000000010000,
            0x030000008a3500000302000000010000,
            // Logitech RumblePad 2, mit und ohne Kabel.
            0x030000006d04000018c2000000010000,
            0x030000006d04000019c2000000020000,
            // Switch 2 Pro und der GameCube-Controller dazu, auch unter Linux.
            0x030000007e0500006920000001010000,
            0x030000007e0500007320000001010000,
            0x030000007e0500006920000011010000,
            0x030000007e0500007320000011010000,
            // SteelSeries Nimbus, Nimbus Plus, Stratus XL.
            0x03000000110100002014000000000000,
            0x03000000110100002014000001000000,
            0x03000000381000002014000001000000,
            0x05000000484944204465766963650000,
            0x050000004e696d6275732b0000000000,
            0x03000000110100001714000000000000,
            0x03000000110100001714000020010000,
            // Xbox 360.
            0x030000005e0400008e02000010010000,
        ],
        &[
            // Cyber Gadget für GameCube, Microsoft Dual Strike, GameCube-Adapter; je unter macOS und Linux.
            0x03000000260900008888000088020000,
            0x03000000260900008888000000010000,
            0x030000005e0400002800000002010000,
            0x030000005e0400002800000000010000,
            0x03000000790000004618000010010000,
        ],
    ];

    fn upside_down(uuid: [u8; 16], stick: Stick) -> bool {
        let uuid = u128::from_be_bytes(uuid);
        let [both, right] = UPSIDE_DOWN.map(|all| all.contains(&uuid));
        both || right && stick == Stick::Right
    }

    fn named(button: gilrs::Button) -> Option<Button> {
        use gilrs::Button as G;
        Some(match button {
            G::South => Button::A,
            G::East => Button::B,
            G::West => Button::X,
            G::North => Button::Y,
            G::LeftTrigger => Button::Lb,
            G::RightTrigger => Button::Rb,
            G::LeftTrigger2 => Button::Lt,
            G::RightTrigger2 => Button::Rt,
            G::RightThumb => Button::R3,
            G::Select => Button::View,
            G::Start => Button::Menu,
            G::DPadUp => Button::Up,
            G::DPadDown => Button::Down,
            G::DPadLeft => Button::Left,
            G::DPadRight => Button::Right,
            _ => return None,
        })
    }

    fn stick(axis: Axis) -> Option<(Stick, usize)> {
        Some(match axis {
            Axis::LeftStickX => (Stick::Left, 0),
            Axis::LeftStickY => (Stick::Left, 1),
            Axis::RightStickX => (Stick::Right, 0),
            Axis::RightStickY => (Stick::Right, 1),
            _ => return None,
        })
    }

    /// Jede Taste liegt, wo ein Xbox-Controller sie hat, und keine fehlt.
    #[test]
    fn every_button_and_stick_is_read_as_itself() {
        use Button::*;
        use gilrs::Button as G;
        let buttons = [(G::South, A), (G::East, B), (G::West, X), (G::North, Y), (G::Select, View), (G::Start, Menu)];
        let cross = [(G::DPadUp, Up), (G::DPadDown, Down), (G::DPadLeft, Left), (G::DPadRight, Right)];
        let shoulders = [(G::LeftTrigger, Lb), (G::RightTrigger, Rb), (G::LeftTrigger2, Lt), (G::RightTrigger2, Rt)];
        let all = [&buttons[..], &cross, &shoulders, &[(G::RightThumb, R3)]].concat();
        assert!(all.len() == crate::pad::ALL.len() && all.iter().all(|&(g, b)| named(g) == Some(b)));
        assert!([G::C, G::Z, G::Mode, G::LeftThumb, G::Unknown].iter().all(|&g| named(g).is_none()));
        let sticks = [Axis::LeftStickX, Axis::LeftStickY, Axis::RightStickX, Axis::RightStickY].map(stick);
        let want = [(Stick::Left, 0), (Stick::Left, 1), (Stick::Right, 0), (Stick::Right, 1)];
        assert_eq!(sticks, want.map(Some));
    }

    /// Fehler von `gilrs` kommen einmal an, fremde und bloße Warnungen nicht.
    #[test]
    fn errors_of_the_library_are_heard_once() {
        use log::{Level, Log};
        let say = |level, target: &str, text: &str| {
            Listener.log(&log::Record::builder().level(level).target(target).args(format_args!("{text}")).build());
        };
        for _ in 0..3 {
            say(Level::Error, "gilrs_core::platform::macos::gamepad", "Failed to create IOHIDManager object");
        }
        say(Level::Warn, "gilrs_core::gamepad", "nur eine Warnung");
        say(Level::Error, "wgpu_core::device", "nicht vom Controller");
        let (all, mut told) = (ERRORS.lock().unwrap(), 0);
        assert_eq!(fresh(&all, &mut told), [("Failed to create IOHIDManager object".into(), true)]);
        assert_eq!(fresh(&all, &mut told), []);
        assert_eq!(fresh(&[all[0].clone(), "etwas anderes".into()], &mut told), [("etwas anderes".into(), false)]);
    }

    /// Backbone One zählt beide senkrechten Achsen andersherum, der von Cyber Gadget nur die rechte.
    #[test]
    fn sticks_listed_upside_down_are_known() {
        let turned = |uuid: u128| [Stick::Left, Stick::Right].map(|s| upside_down(uuid.to_be_bytes(), s));
        assert_eq!(turned(0x030000008a3500000102000000010000), [true, true]);
        assert_eq!(turned(0x03000000260900008888000088020000), [false, true]);
        assert_eq!(turned(0x030000005e040000130b000001050000), [false, false]);
    }
}
