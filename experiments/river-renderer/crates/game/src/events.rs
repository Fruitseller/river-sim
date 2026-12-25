//! Eingabe-Prüfung `--input`: echte `NSEvent`s in die Warteschlange der EIGENEN App, damit
//! Maus, Tasten und Trackpad den ganzen Weg über AppKit und winit gehen. Braucht keine
//! Bedienungshilfen-Rechte und bewegt den Mauszeiger des Nutzers nicht. Kneifen lässt
//! sich so nicht erzeugen.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use glam::Vec2;
use objc2::rc::Retained;
use objc2::{ClassType, class, msg_send, msg_send_id};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags as Flags, NSEventType as T, NSWindow};
use objc2_foundation::{MainThreadMarker, NSPoint, NSString};

use crate::game::{Game, SPEEDS};
use crate::tools::TOOLS;
use crate::ui;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *mut c_void);
}

type Check = fn(&Game, &Before) -> Result<String, String>;

pub struct Case {
    pub name: &'static str,
    pub seconds: f32,
    send: fn(&Input),
    check: Check,
}

/// Zustand vor dem Ereignis.
struct Before {
    orbit: renderer::orbit::Orbit,
    radius: f32,
    /// Platz in `SPEEDS`.
    speed: usize,
    height: f32,
    at: Vec2,
    heights: Vec<f32>,
}

impl Before {
    /// Größte Höhenänderung irgendwo in der Welt seither.
    fn shaped(&self, game: &Game) -> f32 {
        self.heights.iter().zip(game.heights()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }
}

thread_local! {
    static BEFORE: RefCell<Option<Before>> = const { RefCell::new(None) };
    /// Ort des Zeigers in Punkten, Ursprung unten links.
    static AT: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
}

impl Case {
    pub fn start(&self, game: &Game) {
        let at = game.pointer().map_or(Vec2::ZERO, |p| Vec2::new(p.x, p.z));
        let before = Before {
            orbit: game.camera.orbit,
            radius: game.hud().radius,
            speed: game.hud().speed,
            height: game.height_at(at),
            at,
            heights: game.heights(),
        };
        BEFORE.with_borrow_mut(|b| *b = Some(before));
        match Input::new() {
            Some(input) => (self.send)(&input),
            None => game.journal.say("kein Fenster für Ereignisse"),
        }
    }

    pub fn check(&self, game: &Game) -> Result<String, String> {
        BEFORE.with_borrow(|b| (self.check)(game, b.as_ref().expect("`start` lief")))
    }
}

fn verdict(ok: bool, seen: String) -> Result<String, String> {
    if ok { Ok(seen) } else { Err(seen) }
}

/// Ablauf. Der Zeiger steht nach dem ersten Fall in der Fenstermitte.
pub const CASES: &[Case] = &[
    Case {
        name: "Maus bewegen",
        seconds: 0.5,
        send: |i| i.move_to(0.5, 0.45),
        check: |g, _| {
            let (c, s) = (g.cursor.unwrap_or_default(), g.size());
            let p = Vec2::new(c.x / s[0] as f32, c.y / s[1] as f32);
            let near = (p - Vec2::new(0.5, 0.55)).abs().max_element() < 0.01;
            verdict(near && g.pointer().is_some(), format!("Zeiger bei {p:.3}, Gelände {:?}", g.pointer()))
        },
    },
    Case {
        name: "rechts ziehen",
        seconds: 0.5,
        send: |i| i.drag_right((120.0, 40.0)),
        check: |g, b| {
            let (yaw, pitch) = (g.camera.orbit.yaw - b.orbit.yaw, g.camera.orbit.pitch - b.orbit.pitch);
            // 120 und −40 Punkte mal 0,005; im Fenster zählt y nach unten.
            let ok = (yaw + 0.6).abs() < 0.02 && (pitch + 0.2).abs() < 0.02;
            verdict(ok, format!("Gier {yaw:+.2}, Neigung {pitch:+.2}"))
        },
    },
    Case {
        name: "Mausrad",
        seconds: 0.5,
        send: |i| i.scroll(true, -2),
        check: |g, b| {
            let d = g.camera.orbit.dist - b.orbit.dist;
            verdict(d > 4.0, format!("Abstand {d:+.1}"))
        },
    },
    Case {
        name: "Trackpad wischen",
        seconds: 0.5,
        send: |i| i.scroll(false, 40),
        check: |g, b| {
            let d = g.camera.orbit.dist - b.orbit.dist;
            verdict(d < -4.0, format!("Abstand {d:+.1}"))
        },
    },
    Case {
        name: "Taste ]",
        seconds: 0.3,
        send: |i| i.key(30, "]"),
        check: |g, b| verdict(g.hud().radius == b.radius + 2.0, format!("Radius {} → {}", b.radius, g.hud().radius)),
    },
    Case {
        name: "Taste [",
        seconds: 0.3,
        send: |i| i.key(33, "["),
        check: |g, b| verdict(g.hud().radius == b.radius - 2.0, format!("Radius {} → {}", b.radius, g.hud().radius)),
    },
    Case {
        name: "Taste .",
        seconds: 0.3,
        send: |i| i.key(47, "."),
        check: |g, b| {
            verdict(g.hud().speed > b.speed, format!("Tempo {} → {}", SPEEDS[b.speed], SPEEDS[g.hud().speed]))
        },
    },
    Case {
        name: "Taste D halten",
        seconds: 0.5,
        send: |i| i.press(T::KeyDown, 2, "d"),
        check: |g, b| {
            let d = g.camera.orbit.target.distance(b.orbit.target);
            verdict(d > 2.0, format!("Blickpunkt um {d:.1} verschoben"))
        },
    },
    Case {
        name: "Taste D loslassen",
        seconds: 0.3,
        send: |i| i.press(T::KeyUp, 2, "d"),
        check: |g, _| verdict(g.drive.right == 0.0, format!("Richtung {}", g.drive.right)),
    },
    Case {
        name: "F1",
        seconds: 1.0,
        send: |i| i.key(122, "\u{f704}"),
        check: |g, b| {
            let d = g.camera.orbit.dist;
            verdict(d > 40.0 && d != b.orbit.dist, format!("Abstand {d:.0}"))
        },
    },
    Case {
        name: "F3",
        seconds: 1.0,
        send: |i| i.key(99, "\u{f706}"),
        check: |g, _| verdict((g.camera.orbit.dist - 22.0).abs() < 0.1, format!("Abstand {:.0}", g.camera.orbit.dist)),
    },
    Case {
        name: "F Flug",
        seconds: 0.3,
        send: |i| i.key(3, "f"),
        check: |g, _| verdict(g.camera.flying(), format!("Flug {}", g.camera.flying())),
    },
    Case {
        name: "F Orbit",
        seconds: 0.3,
        send: |i| i.key(3, "f"),
        check: |g, _| verdict(!g.camera.flying(), format!("Flug {}", g.camera.flying())),
    },
    Case {
        // Rollen und rechtes Ziehen haben den Zeiger versetzt.
        name: "Maus zurück",
        seconds: 0.5,
        send: |i| i.move_to(0.5, 0.45),
        check: |g, _| verdict(g.pointer().is_some(), format!("Gelände {:?}", g.pointer())),
    },
    Case {
        name: "links klicken",
        // Bis der Feld-Worker den neuen Stand gebaut hat.
        seconds: 9.0,
        send: |i| i.click(),
        check: |g, b| {
            let d = g.height_at(b.at) - b.height;
            verdict(d > 0.01 && g.settled(), format!("Gelände am Zeiger {d:+.3}"))
        },
    },
    Case {
        name: "Leertaste an",
        seconds: 1.5,
        send: |i| i.key(49, " "),
        check: |g, _| verdict(g.hud().running, format!("Zeitraffer {}, Jahr {:.0}", g.hud().running, g.shown_year())),
    },
    Case {
        name: "Leertaste aus",
        seconds: 0.5,
        send: |i| i.key(49, " "),
        check: |g, _| verdict(!g.hud().running, format!("Zeitraffer {}, Jahr {:.0}", g.hud().running, g.shown_year())),
    },
    Case {
        name: "Bild ausrollen",
        seconds: 9.0,
        send: |_| (),
        check: |g, _| verdict(g.settled(), format!("ruht: {}", g.settled())),
    },
    Case { name: "Taste 4", seconds: 0.3, send: |i| i.key(21, "4"), check: |g, _| tool_is(g, 3) },
    Case {
        name: "Maus auf Spitzhacke",
        seconds: 0.5,
        send: |i| i.move_onto(ui::tool_place(5)),
        check: |g, _| {
            let ok = g.covered && g.pointer().is_none();
            verdict(ok, format!("auf der Oberfläche {}, Pinsel {:?}", g.covered, g.pointer()))
        },
    },
    Case {
        name: "Spitzhacke klicken",
        seconds: 2.0,
        send: |i| i.click(),
        check: |g, b| {
            let d = b.shaped(g);
            tool_is(g, 5).and_then(|seen| verdict(d == 0.0, format!("{seen}, Gelände {d:+.4}")))
        },
    },
    Case {
        name: "Regler ins Gelände",
        seconds: 2.0,
        send: |i| {
            i.move_onto(ui::radius_place());
            i.drag_left((420.0, -160.0));
        },
        check: |g, b| {
            let d = b.shaped(g);
            let ok = g.hud().radius == 30.0 && d == 0.0;
            verdict(ok, format!("Radius {} → {}, Gelände {d:+.4}", b.radius, g.hud().radius))
        },
    },
    Case { name: "Taste 1", seconds: 0.3, send: |i| i.key(18, "1"), check: |g, _| tool_is(g, 0) },
];

fn tool_is(game: &Game, k: usize) -> Result<String, String> {
    let tool = game.hud().tool;
    verdict(tool == k, format!("Werkzeug {}", TOOLS[tool].name))
}

struct Input {
    app: Retained<NSApplication>,
    window: Retained<NSWindow>,
}

impl Input {
    fn new() -> Option<Input> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        // Auch ohne Fokus: das erste Fenster der App.
        let window = app.keyWindow().or_else(|| app.windows().iter().next().map(|w| w.retain()))?;
        window.makeKeyAndOrderFront(None);
        Some(Input { app, window })
    }

    fn mouse(&self, kind: T, x: f64, y: f64) {
        AT.set((x, y));
        // SAFETY: gewöhnlicher AppKit-Aufruf auf dem Hauptthread, ohne Kontext.
        let event = unsafe {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                NSPoint::new(x, y),
                Flags::empty(),
                0.0,
                self.window.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
        };
        if let Some(e) = event {
            self.app.postEvent_atStart(&e, false);
        }
    }

    /// Anteil der Fensterfläche, y nach oben.
    fn move_to(&self, x: f64, y: f64) {
        let size = self.window.contentView().map(|v| v.frame().size).unwrap_or_default();
        self.mouse(T::MouseMoved, size.width * x, size.height * y);
    }

    /// Ort auf der Oberfläche: logische Pixel, y nach unten.
    fn move_onto(&self, at: egui::Pos2) {
        let height = self.window.contentView().map_or(0.0, |v| v.frame().size.height);
        self.mouse(T::MouseMoved, at.x.into(), height - f64::from(at.y));
    }

    /// Links drücken, in zehn Schritten ziehen (Punkte, y nach oben), loslassen.
    fn drag_left(&self, by: (f64, f64)) {
        let (x, y) = AT.get();
        self.mouse(T::LeftMouseDown, x, y);
        for k in 1..=10 {
            let t = k as f64 / 10.0;
            self.mouse(T::LeftMouseDragged, x + by.0 * t, y + by.1 * t);
        }
        self.mouse(T::LeftMouseUp, x + by.0, y + by.1);
    }

    fn click(&self) {
        let (x, y) = AT.get();
        self.mouse(T::LeftMouseDown, x, y);
        self.mouse(T::LeftMouseUp, x, y);
    }

    /// Rechts drücken, in zehn Schritten ziehen (Punkte), loslassen. Über `CGEvent`, weil
    /// `NSEvent` keine Tastennummer annimmt, und wie `scroll` direkt an die Ansicht; der
    /// Ort steht dann in Bildschirmkoordinaten, hier so gewählt, dass er im Fenster stimmt.
    fn drag_right(&self, by: (f64, f64)) {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: NSPoint, button: u32) -> *mut c_void;
        }
        let height = self.window.screen().map_or(0.0, |s| s.frame().size.height);
        let (x, y) = AT.get();
        let send = |kind: T, x: f64, y: f64| {
            // SAFETY: wie bei `scroll`.
            unsafe {
                let raw = CGEventCreateMouseEvent(std::ptr::null(), kind.0 as u32, NSPoint::new(x, height - y), 1);
                let event: Option<Retained<NSEvent>> = msg_send_id![class!(NSEvent), eventWithCGEvent: raw];
                CFRelease(raw);
                let (Some(e), Some(view)) = (event, self.window.contentView()) else { return };
                let () = match kind {
                    T::RightMouseDown => msg_send![&view, rightMouseDown: &*e],
                    T::RightMouseUp => msg_send![&view, rightMouseUp: &*e],
                    _ => msg_send![&view, rightMouseDragged: &*e],
                };
            }
        };
        send(T::RightMouseDown, x, y);
        for k in 1..=10 {
            let t = k as f64 / 10.0;
            send(T::RightMouseDragged, x + by.0 * t, y + by.1 * t);
        }
        send(T::RightMouseUp, x + by.0, y + by.1);
    }

    fn press(&self, kind: T, code: u16, text: &str) {
        let text = NSString::from_str(text);
        // SAFETY: wie bei `mouse`.
        let event = unsafe {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                Flags::empty(),
                0.0,
                self.window.windowNumber(),
                None,
                &text,
                &text,
                false,
                code,
            )
        };
        if let Some(e) = event {
            self.app.postEvent_atStart(&e, false);
        }
    }

    fn key(&self, code: u16, text: &str) {
        self.press(T::KeyDown, code, text);
        self.press(T::KeyUp, code, text);
    }

    /// Rollen um `by` Rasten (`lines`) oder Punkte. Geht direkt an die Ansicht: Ein so
    /// erzeugtes Ereignis kennt sein Fenster nicht.
    fn scroll(&self, lines: bool, by: i32) {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreateScrollWheelEvent(
                source: *const c_void,
                units: u32,
                count: u32,
                wheel: i32,
                ...
            ) -> *mut c_void;
        }
        // SAFETY: Das CGEvent gehört uns bis `CFRelease`, das NSEvent hält es selbst.
        unsafe {
            let raw = CGEventCreateScrollWheelEvent(std::ptr::null(), lines as u32, 1, by);
            if raw.is_null() {
                return;
            }
            let event: Option<Retained<NSEvent>> = msg_send_id![class!(NSEvent), eventWithCGEvent: raw];
            CFRelease(raw);
            if let (Some(e), Some(view)) = (event, self.window.contentView()) {
                let () = msg_send![&view, scrollWheel: &*e];
            }
        }
    }
}
