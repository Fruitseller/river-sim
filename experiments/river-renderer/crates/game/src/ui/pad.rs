//! Oberfläche für den Controller: welcher Knopf gewählt ist, die Tastenhinweise unten im Bild und die Zeichen dafür.
//!
//! Die Auswahl geht nicht über den Mauszeiger. Jeder Knopf meldet sich beim Aufbau ([`offer`]), und A drückt den gewählten
//! an seiner Kennung: Er trifft auch dann den richtigen, wenn sich die Zeilen darüber gerade verschieben.

use egui::response::Flags;
use egui::{
    Align2, Area, Context, CornerRadius, Id, Order, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

use super::panels::{ACCENT, DIM, EDGE, GAP, TEXT, bold, glass, plain, shown, text};
use super::{Panels, State, Surface, id};
use crate::game::Hud;
use crate::tools::TOOLS;

/// Kennung eines Knopfs: sein Panel und er selbst.
pub type Place = (Id, Id);

/// Ein Knopf, wie er im letzten Aufbau stand.
#[derive(Clone, Debug)]
pub struct Spot {
    pub place: Place,
    pub rect: Rect,
    /// Lässt er sich drücken?
    pub free: bool,
}

/// Der gewählte Knopf, und ob A ihn eben drückte.
#[derive(Clone, Copy, Default)]
pub struct Focus {
    pub on: Option<Place>,
    pub click: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Hier sammelt ein Aufbau seine Knöpfe, und dort steht, welcher gewählt ist.
pub fn spots() -> Id {
    id("knöpfe")
}

pub fn focus() -> Id {
    id("auswahl")
}

/// Meldet einen Knopf. Ist er gewählt, bekommt er einen Rahmen und den Druck von A.
pub fn offer(ui: &Ui, mut r: Response, free: bool) -> Response {
    let place = (ui.layer_id().id, r.id);
    let focus = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<Spot>>(spots()).push(Spot { place, rect: r.rect, free });
        d.get_temp::<Focus>(focus()).unwrap_or_default()
    });
    if free && focus.on == Some(place) {
        // Mit Abstand und heller als alles, was sonst einen Rand oder eine Füllung hat.
        ui.painter().rect_stroke(r.rect.expand(2.0), 9, Stroke::new(2.0, TEXT), StrokeKind::Outside);
        r.flags.set(Flags::FAKE_PRIMARY_CLICKED, focus.click);
    }
    r
}

/// Der nächste freie Knopf in dieser Richtung. `around`: Am Ende geht es vorn weiter.
pub fn next(spots: &[Spot], from: Place, dir: Dir, around: bool) -> Option<Place> {
    let here = spots.iter().find(|s| s.place == from)?.rect.center();
    let way = match dir {
        Dir::Up => vec2(0.0, -1.0),
        Dir::Down => vec2(0.0, 1.0),
        Dir::Left => vec2(-1.0, 0.0),
        Dir::Right => vec2(1.0, 0.0),
    };
    // Voraus, und seitlich daneben.
    let off = |s: &Spot| {
        let d = s.rect.center() - here;
        (d.dot(way), d.dot(way.rot90()).abs())
    };
    let free = || spots.iter().filter(|s| s.free).map(|s| (off(s), s.place));
    let nearest = |ahead: &((f32, f32), Place)| ahead.0.0 + 2.0 * ahead.0.1;
    let ahead = free().filter(|((far, _), _)| *far > 1.0).min_by(|a, b| nearest(a).total_cmp(&nearest(b)));
    let back = || free().filter(|((far, _), _)| *far < -1.0).min_by(|a, b| a.0.0.total_cmp(&b.0.0));
    ahead.or_else(|| back().filter(|_| around)).map(|(_, place)| place)
}

// --- Zeichen ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    R3,
    LeftStick,
    RightStick,
    /// Steuerkreuz auf und ab, hin und her.
    Upright,
    Sideways,
    View,
    Menu,
    /// Beides zusammen.
    With,
}

impl Key {
    fn width(self) -> f32 {
        match self {
            Key::Lb | Key::Rb | Key::Lt | Key::Rt | Key::R3 => 26.0,
            Key::With => 9.0,
            _ => 19.0,
        }
    }

    fn draw(self, p: &Painter, rect: Rect) {
        let (at, line) = (rect.center(), Stroke::new(1.25, ACCENT));
        let say = |what: &str| _ = text(p, at, Align2::CENTER_CENTER, what, bold(11.5), ACCENT);
        let ring = |r: f32| _ = p.circle_stroke(at, r, line);
        let plate = |top: u8| {
            let corners = CornerRadius { nw: top, ne: top, sw: 4, se: 4 };
            p.rect_stroke(rect.shrink2(vec2(0.0, 1.0)), corners, line, StrokeKind::Inside);
        };
        let round = |what: &str| {
            ring(9.0);
            say(what);
        };
        match self {
            Key::A => round("A"),
            Key::B => round("B"),
            Key::X => round("X"),
            Key::Y => round("Y"),
            Key::Lb | Key::Rb => {
                plate(4);
                say(if self == Key::Lb { "LB" } else { "RB" });
            }
            // Oben rund wie der Trigger.
            Key::Lt | Key::Rt => {
                plate(8);
                say(if self == Key::Lt { "LT" } else { "RT" });
            }
            Key::R3 => {
                plate(8);
                say("R3");
            }
            Key::LeftStick | Key::RightStick => {
                ring(9.0);
                ring(6.5);
                text(p, at, Align2::CENTER_CENTER, if self == Key::LeftStick { "L" } else { "R" }, bold(10.0), ACCENT);
            }
            Key::Upright | Key::Sideways => {
                let arm = |size: Vec2, color| _ = p.rect_filled(Rect::from_center_size(at, size), 1.5, color);
                let (tall, wide) = (vec2(5.5, 17.0), vec2(17.0, 5.5));
                let (on, off) = if self == Key::Upright { (tall, wide) } else { (wide, tall) };
                arm(off, DIM.gamma_multiply(0.45));
                arm(on, ACCENT);
            }
            Key::View => {
                ring(9.0);
                for off in [vec2(-1.7, -1.5), vec2(1.7, 1.5)] {
                    let page = Rect::from_center_size(at + off, vec2(6.0, 5.0));
                    p.rect_stroke(page, 0, Stroke::new(1.0, ACCENT), StrokeKind::Middle);
                }
            }
            Key::Menu => {
                ring(9.0);
                for y in [-3.0, 0.0, 3.0] {
                    p.line_segment([at + vec2(-4.0, y), at + vec2(4.0, y)], Stroke::new(1.25, ACCENT));
                }
            }
            Key::With => say("+"),
        }
    }
}

const TALL: f32 = 20.0;
/// Schrift der Hinweise. Auf dem kleinen Schirm eines Handhelds ist sie sonst kaum zu lesen.
const HINT: f32 = 13.5;
const NEAR: f32 = 3.0;

fn width(keys: &[Key]) -> f32 {
    keys.iter().map(|k| k.width() + NEAR).sum::<f32>() - NEAR
}

/// Zeichnet die Zeichen nebeneinander, `at` = links in der Mitte.
fn draw(p: &Painter, at: Pos2, keys: &[Key]) {
    let mut x = at.x;
    for key in keys {
        key.draw(p, Rect::from_min_size(pos2(x, at.y - 0.5 * TALL), vec2(key.width(), TALL)));
        x += key.width() + NEAR;
    }
}

// --- Hilfe -----------------------------------------------------------------------------

/// Die Hilfe, solange der Controller führt.
pub const HELP: [(&[Key], &str); 16] = {
    use Key::*;
    [
        (&[LeftStick], "bewegen"),
        (&[RightStick], "drehen, neigen"),
        (&[Upright], "Abstand, im Flug die Höhe"),
        (&[Rt], "formen (auch A)"),
        (&[X], "halten: absenken, im Flug schnell"),
        (&[Sideways], "Werkzeug, mit LT das Tempo"),
        (&[Lb, Rb], "Radius, mit LT die Stärke"),
        (&[Y], "Zeitraffer an, aus"),
        (&[Lt, With, LeftStick], "fein zielen"),
        (&[R3], "Ziel wieder in die Mitte"),
        (&[Lt, With, Y], "freier Flug"),
        (&[View], "Diorama, Tal, Nah"),
        (&[Lt, With, View], "gemerkter Blick"),
        (&[Menu], "Menüs: speichern, laden, beenden"),
        (&[Lb, Rb], "darin das nächste Menü"),
        (&[B], "zurück, abbrechen"),
    ]
};

/// Eine Zeile der Hilfe.
pub fn help_row(p: &Painter, at: Pos2, wide: f32, (keys, what): (&[Key], &str)) {
    draw(p, at, keys);
    text(p, at + vec2(wide, 0.0), Align2::LEFT_CENTER, what, plain(12.5), TEXT);
}

// --- Hinweise --------------------------------------------------------------------------

type Hint = (&'static [Key], String);

/// Was die Tasten gerade tun, das Wichtigste zuerst. `lost`: Das Ziel liegt unter einem Panel.
fn hints(hud: &Hud, surface: Surface, fine: bool, lost: bool) -> Vec<Hint> {
    use Key::*;
    fn words(keys: &'static [Key], what: &str) -> Hint {
        (keys, what.into())
    }
    let (tool, back) = (TOOLS[hud.effective].name, |what| words(&[B], what));
    let middle = lost.then(|| words(&[R3], "Ziel in die Mitte"));
    match surface {
        Surface::Question => vec![words(&[A], "Wählen"), back("Zurück")],
        Surface::Menu => vec![words(&[A], "Wählen"), back("Schließen"), words(&[Lb, Rb], "Anderes Menü")],
        Surface::World if fine => middle
            .into_iter()
            .chain([
                words(&[LeftStick], "Zielen"),
                words(&[Rt], tool),
                words(&[Lb, Rb], "Stärke"),
                words(&[Sideways], "Tempo"),
                words(&[Y], if hud.flying { "Flug beenden" } else { "Freier Flug" }),
                words(&[View], if hud.marked { "Gemerkter Blick" } else { "Blick merken" }),
            ])
            .collect(),
        Surface::World => {
            let leave = match (&hud.jump, hud.flying) {
                (Some(_), _) => Some(back("Sprung abbrechen")),
                (None, flying) => flying.then(|| back("Flug beenden")),
            };
            let all = [
                words(&[Rt], tool),
                words(&[Menu], "Menü"),
                words(&[Lt], "Fein zielen, mehr"),
                words(&[Sideways], "Werkzeug"),
                words(&[Lb, Rb], "Radius"),
                words(&[Y], if hud.running { "Anhalten" } else { "Zeitraffer" }),
                words(&[Upright], if hud.flying { "Höhe" } else { "Abstand" }),
            ];
            let fast = hud.flying.then(|| words(&[X], "Schnell"));
            middle.into_iter().chain(leave).chain(all).chain(fast).collect()
        }
    }
}

/// Die Hinweise unten in der Mitte. Liefert, wie hoch sie über den Rand reichen.
pub fn bar(ctx: &Context, hud: &Hud, state: &State) -> f32 {
    const APART: f32 = 16.0;
    let Some(fine) = state.pad else { return 0.0 };
    // Die Hilfe nennt sie alle selbst, und im kleinsten Fenster braucht sie den Platz.
    if state.surface() == Surface::Menu && state.help {
        return 0.0;
    }
    let screen = ctx.content_rect();
    let wide = |(keys, what): &Hint| {
        let words = ctx.fonts_mut(|f| f.layout_no_wrap(what.clone(), plain(HINT), TEXT).size().x);
        width(keys) + 6.0 + words
    };
    let panels = ctx.data(|d| d.get_temp::<Panels>(shown())).unwrap_or_default();
    let lost = state.mark.is_some_and(|at| panels.places.iter().any(|p| p.contains(at)));
    let all = hints(hud, state.surface(), fine, lost);
    let all: Vec<(f32, Hint)> = all.into_iter().map(|h| (wide(&h), h)).collect();
    let tall = TALL + 12.0;
    // Mittig links von `right`, und nur so viele, wie dort Platz haben.
    let fit = |right: f32| {
        let room = right - screen.left() - 2.0 * EDGE - 24.0;
        let (mut count, mut sum) = (0, -APART);
        while count < all.len() && sum + APART + all[count].0 <= room {
            sum += APART + all[count].0;
            count += 1;
        }
        let foot = pos2(0.5 * (screen.left() + right), screen.bottom() - EDGE);
        (count, Align2::CENTER_BOTTOM.anchor_size(foot, vec2(sum + 24.0, tall)))
    };
    let (mut count, mut place) = fit(screen.right());
    // Eine Frage liegt über allem und lässt unten Platz.
    if state.surface() != Surface::Question
        && let Some(panel) = panels.places.iter().find(|p| p.intersects(place))
    {
        (count, place) = fit(panel.left());
    }
    // Auch über dem Schatten einer Frage.
    let area = Area::new(id("tasten")).order(Order::Tooltip).interactable(false).fixed_pos(place.min);
    area.show(ctx, |ui| {
        glass().inner_margin(0.0).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(place.size() - Vec2::splat(2.0), Sense::hover());
            let mut x = rect.left() + 11.0;
            for (wide, (keys, what)) in &all[..count] {
                let (p, y) = (ui.painter(), rect.center().y);
                draw(p, pos2(x, y), keys);
                text(p, pos2(x + width(keys) + 6.0, y), Align2::LEFT_CENTER, what, plain(HINT), TEXT);
                x += wide + APART;
            }
        });
    });
    tall + GAP
}

/// Wohin der Pinsel zielt. Der Ring zeigt es nur über Land.
pub fn mark(ctx: &Context, at: Pos2) {
    let p = ctx.layer_painter(egui::LayerId::background());
    p.circle_filled(at, 3.6, egui::Color32::from_black_alpha(120));
    p.circle_filled(at, 2.2, TEXT);
}

/// Diesen Text, wie er zu lesen sein soll: ohne Tasten, solange der Controller führt.
pub fn words(state: &State, what: &str) -> String {
    if state.pad.is_some() { reword(what) } else { what.to_owned() }
}

/// Meldungen nennen Tasten. Wer mit dem Controller spielt, liest stattdessen, wo er dasselbe findet.
pub fn reword(what: &str) -> String {
    [
        ("(F5)", "(Menü Welt)"),
        ("F5", "„Speichern“"),
        ("F9", "„Laden“"),
        ("F4", "LT mit Ansicht"),
        ("B oder ein Klick", "RT"),
        ("Esc", "B"),
    ]
    .iter()
    .fold(what.to_owned(), |text, (key, says)| text.replace(key, says))
}
