//! Controller-Prüfung `--pad`: Gespielte Meldungen gehen ab `source.rs` denselben Weg wie die eines echten Geräts, durch
//! Fenster, Oberfläche, Spiel und Simulation. Was `gilrs` aus einem Gerät liest, prüft das nicht.

use std::cell::{Cell, RefCell};

use glam::Vec2;
use renderer::orbit::Orbit;
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, WindowEvent};

use super::{Button, Signal, Stick, What};
use crate::game::{Game, Hud};
use crate::tools::TOOLS;

pub struct Case {
    pub name: &'static str,
    pub seconds: f32,
    send: fn() -> Vec<What>,
    check: fn(&Game, &Before) -> (bool, String),
    /// Hat das Fenster den Fokus?
    focus: bool,
    /// So weit (Pixel) fährt die Maus dabei von der Mitte nach rechts.
    mouse: Option<f32>,
}

/// Zustand vor den Meldungen.
struct Before {
    orbit: Orbit,
    hud: Hud,
    heights: Vec<f32>,
}

thread_local! {
    static SENT: RefCell<Vec<Signal>> = const { RefCell::new(Vec::new()) };
    static BEFORE: RefCell<Option<Before>> = const { RefCell::new(None) };
    static FOCUS: Cell<bool> = const { Cell::new(true) };
    static MOUSE: RefCell<Vec<Vec2>> = const { RefCell::new(Vec::new()) };
}

/// Für [`super::source::Source::Played`].
pub fn sent() -> Vec<Signal> {
    SENT.take()
}

pub fn focused() -> bool {
    FOCUS.get()
}

pub fn moved() -> Vec<WindowEvent> {
    let moved = |to: Vec2| WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(to.x.into(), to.y.into()),
    };
    MOUSE.take().into_iter().map(moved).collect()
}

impl Case {
    pub fn start(&self, game: &Game) {
        BEFORE.set(Some(Before { orbit: game.camera.orbit, hud: game.hud(), heights: game.heights() }));
        SENT.with_borrow_mut(|sent| sent.extend((self.send)().into_iter().map(|what| (0, what))));
        FOCUS.set(self.focus);
        MOUSE.set(self.mouse.map_or(Vec::new(), |far| [0.0, far].map(|x| middle(game) + x * Vec2::X).into()));
    }

    pub fn check(&self, game: &Game) -> Result<String, String> {
        let (ok, seen) = BEFORE.with_borrow(|b| (self.check)(game, b.as_ref().expect("`start` lief")));
        if ok { Ok(seen) } else { Err(seen) }
    }
}

fn down(button: Button) -> What {
    What::Button(button, 1.0)
}

fn up(button: Button) -> What {
    What::Button(button, 0.0)
}

fn taps<const N: usize>(buttons: [Button; N]) -> Vec<What> {
    buttons.into_iter().flat_map(|b| [down(b), up(b)]).collect()
}

/// `taps`, während LT gehalten ist.
fn fine<const N: usize>(buttons: [Button; N]) -> Vec<What> {
    [vec![down(Button::Lt)], taps(buttons), vec![up(Button::Lt)]].concat()
}

fn tilt(stick: Stick, x: f32, y: f32) -> Vec<What> {
    vec![What::Stick(stick, 0, x), What::Stick(stick, 1, y)]
}

fn middle(g: &Game) -> Vec2 {
    Vec2::from(g.size().map(|s| s as f32)) * 0.5
}

/// Größte Höhenänderung seither.
fn shaped(g: &Game, b: &Before) -> f32 {
    b.heights.iter().zip(g.heights()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

const fn case(
    name: &'static str,
    seconds: f32,
    send: fn() -> Vec<What>,
    check: fn(&Game, &Before) -> (bool, String),
) -> Case {
    Case { name, seconds, send, check, focus: true, mouse: None }
}

pub const CASES: &[Case] = &[
    case(
        "anstecken, rechter Stick",
        0.5,
        || [vec![What::Here(Ok(()))], tilt(Stick::Right, 1.0, 1.0)].concat(),
        |g, b| {
            let (yaw, pitch) = (g.camera.orbit.yaw - b.orbit.yaw, g.camera.orbit.pitch - b.orbit.pitch);
            (yaw < -0.2 && pitch < -0.05, format!("Gier {yaw:+.2}, Neigung {pitch:+.2}"))
        },
    ),
    case(
        "linker Stick",
        0.5,
        || [tilt(Stick::Right, 0.0, 0.0), tilt(Stick::Left, 0.0, 1.0)].concat(),
        |g, b| {
            let d = g.camera.orbit.target.distance(b.orbit.target);
            (d > 1.0, format!("Blickpunkt um {d:.1} verschoben"))
        },
    ),
    case(
        "Sticks los",
        0.3,
        || tilt(Stick::Left, 0.0, 0.0),
        |g, _| (g.drive.right == 0.0 && g.drive.forward == 0.0, format!("Richtung {}", g.drive.forward)),
    ),
    case(
        "Steuerkreuz ab",
        0.5,
        || vec![down(Button::Down)],
        |g, b| {
            let d = g.camera.orbit.dist - b.orbit.dist;
            (d > 1.0, format!("Abstand {d:+.1}"))
        },
    ),
    case(
        "Radius",
        0.3,
        || [vec![up(Button::Down)], taps([Button::Rb])].concat(),
        |g, b| (g.hud().radius > b.hud.radius, format!("{} → {}", b.hud.radius, g.hud().radius)),
    ),
    case(
        "Stärke",
        0.3,
        || fine([Button::Rb]),
        |g, b| (g.hud().strength > b.hud.strength, format!("{} → {}", b.hud.strength, g.hud().strength)),
    ),
    case(
        "Tempo",
        0.3,
        || fine([Button::Right]),
        |g, b| (g.hud().speed == b.hud.speed + 1, format!("Stufe {} → {}", b.hud.speed, g.hud().speed)),
    ),
    case(
        "bis zum letzten Werkzeug",
        0.3,
        || taps([Button::Right; TOOLS.len() - 1]),
        |g, _| (g.hud().tool == TOOLS.len() - 1, TOOLS[g.hud().tool].name.into()),
    ),
    case(
        "wieder das erste",
        0.3,
        || taps([Button::Right]),
        |g, _| (g.hud().tool == 0, TOOLS[g.hud().tool].name.into()),
    ),
    case(
        "fein zielen",
        0.7,
        || [vec![down(Button::Lt)], tilt(Stick::Left, 1.0, 0.0)].concat(),
        |g, b| {
            let off = g.cursor.unwrap_or_default() - middle(g);
            let still = g.camera.orbit.target == b.orbit.target;
            (off.x > 20.0 && still, format!("Ziel um {off:.0} versetzt, Kamera steht: {still}"))
        },
    ),
    case(
        "R3",
        0.3,
        || [tilt(Stick::Left, 0.0, 0.0), taps([Button::R3])].concat(),
        |g, _| (g.cursor == Some(middle(g)), format!("Ziel {:?}", g.cursor)),
    ),
    case(
        "RT halten",
        0.6,
        || vec![up(Button::Lt), down(Button::Rt)],
        |g, _| (g.stroking(), format!("Strich {}", g.stroking())),
    ),
    // Bis der neue Stand gebaut ist.
    case(
        "RT los",
        9.0,
        || vec![up(Button::Rt)],
        |g, b| (!g.stroking() && shaped(g, b) > 0.01, format!("Gelände {:+.3}", shaped(g, b))),
    ),
    case(
        "Menü beim Formen",
        0.4,
        || vec![down(Button::Rt), down(Button::Menu), up(Button::Menu)],
        |g, _| (!g.stroking() && g.cursor.is_none(), format!("Strich {}, Ziel {:?}", g.stroking(), g.cursor)),
    ),
    case(
        "Menü zu, RT noch gehalten",
        0.4,
        || taps([Button::B]),
        |g, _| (!g.stroking() && g.cursor.is_some(), format!("Strich {}, Ziel {:?}", g.stroking(), g.cursor)),
    ),
    case(
        "Menü Kamera, Nah",
        2.5,
        || [vec![up(Button::Rt)], taps([Button::Menu, Button::Rb, Button::Down, Button::Down, Button::A])].concat(),
        |g, _| ((g.camera.orbit.dist - 22.0).abs() < 0.1, format!("Abstand {:.0}", g.camera.orbit.dist)),
    ),
    case("LT und Y: Flug", 0.3, || fine([Button::Y]), |g, _| (g.camera.flying(), format!("{}", g.camera.flying()))),
    case("B: Flug beenden", 1.5, || taps([Button::B]), |g, _| (!g.camera.flying(), format!("{}", g.camera.flying()))),
    case(
        "Y: Zeitraffer an",
        1.5,
        || taps([Button::Y]),
        |g, _| (g.hud().running, format!("Jahr {:.0}", g.shown_year())),
    ),
    case(
        "Y: Zeitraffer aus",
        9.0,
        || taps([Button::Y]),
        |g, _| (!g.hud().running && g.settled(), format!("Jahr {:.0}, ruht: {}", g.shown_year(), g.settled())),
    ),
    case(
        "Menü Zeitsprung, +100 Jahre",
        20.0,
        || taps([Button::Menu, Button::Lb, Button::A]),
        |g, b| {
            let years = g.hud().year - b.hud.year;
            (years >= 100.0, format!("{years:+.0} Jahre"))
        },
    ),
    // Der Sprung kann noch auslaufen und nimmt erst danach Striche.
    case("Sprung läuft aus", 9.0, Vec::new, |g, _| (g.settled(), format!("ruht: {}", g.settled()))),
    case("und formen", 0.6, || vec![down(Button::Rt)], |g, _| (g.stroking(), format!("Strich {}", g.stroking()))),
    Case {
        focus: false,
        ..case("Fokus verloren", 0.4, Vec::new, |g, _| (!g.stroking(), format!("Strich {}", g.stroking())))
    },
    Case {
        focus: false,
        ..case(
            "RT ohne Fokus",
            0.4,
            || vec![up(Button::Rt), down(Button::Rt)],
            |g, _| (!g.stroking(), format!("Strich {}", g.stroking())),
        )
    },
    case("Fokus zurück, RT noch gehalten", 0.5, Vec::new, |g, _| {
        (!g.stroking() && g.cursor.is_some(), format!("Strich {}, Ziel {:?}", g.stroking(), g.cursor))
    }),
    case(
        "RT neu gedrückt",
        0.6,
        || vec![up(Button::Rt), down(Button::Rt)],
        |g, _| (g.stroking(), format!("Strich {}", g.stroking())),
    ),
    Case {
        mouse: Some(100.0),
        ..case("Maus beim Formen", 0.4, Vec::new, |g, _| {
            let there = g.cursor == Some(middle(g) + 100.0 * Vec2::X);
            (!g.stroking() && there, format!("Strich {}, Zeiger {:?}", g.stroking(), g.cursor))
        })
    },
    case(
        "Controller führt wieder",
        0.4,
        || [vec![up(Button::Rt)], taps([Button::R3]), vec![down(Button::Rt)]].concat(),
        |g, _| (g.stroking() && g.cursor == Some(middle(g)), format!("Strich {}, Ziel {:?}", g.stroking(), g.cursor)),
    ),
    case("abgezogen beim Formen", 0.5, || vec![What::Gone], |g, _| (!g.stroking(), format!("Strich {}", g.stroking()))),
];
