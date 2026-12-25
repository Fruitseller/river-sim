//! Spielen mit dem Controller, ganz ohne Maus und Tastatur. Hier steht, was Sticks und Tasten bewirken; die Geräte liest
//! `pad/source.rs`, Auswahl und Tastenhinweise zeichnet `ui/pad.rs`.
//!
//! - **Alle angeschlossenen Controller zählen als einer.** Eine Taste ist gedrückt, solange sie es auf einem davon ist.
//!   Manche Systeme melden ein Gerät doppelt, einmal selbst und einmal als nachgebildetes; so bleibt das ein Druck.
//! - **Nichts bleibt hängen.** Im Gelände wirkt nur, was dort gedrückt wurde. Geht ein Menü oder eine Frage auf, verliert
//!   das Fenster den Fokus, greift jemand zur Maus oder reißt die Verbindung ab, gilt alles als losgelassen und zählt
//!   erst nach dem nächsten Druck wieder, ein Stick erst, wenn er in der Mitte war.
//! - **Niemand formt blind.** Der Druck, mit dem der Controller der Maus die Führung abnimmt, holt nur Ring und Hinweise.

pub mod check;
pub mod source;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use glam::Vec2;

use crate::game::{Action, Hud, MAX_DT, STRENGTH, radius_step};
use crate::tools::TOOLS;
use crate::ui::{Dir, Request, Surface, Ui};

/// Benannt wie auf einem Xbox-Controller; bei anderen zählt dieselbe Lage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    /// Druck auf den rechten Stick.
    R3,
    View,
    Menu,
    Up,
    Down,
    Left,
    Right,
}

impl Button {
    const fn bit(self) -> u32 {
        1 << self as u32
    }
}

const ALL: [Button; 15] = {
    use Button::*;
    [A, B, X, Y, Lb, Rb, Lt, Rt, R3, View, Menu, Up, Down, Left, Right]
};
const SHAPING: u32 = Button::A.bit() | Button::Rt.bit();

/// Links bewegt, rechts dreht. Der Wert ist der Platz in `Device::sticks`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stick {
    Left,
    Right,
}

/// Was ein Gerät meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Angeschlossen. Lässt er sich nicht richtig lesen, steht da, was dem Spieler zu sagen ist.
    Here(Result<(), String>),
    Gone,
    /// Wie weit gedrückt, 0 bis 1.
    Button(Button, f32),
    /// Achse (0 = x nach rechts, 1 = y nach oben), −1 bis 1.
    Stick(Stick, usize, f32),
}

/// Meldung und Nummer des Geräts.
pub type Signal = (usize, What);

/// Näher an der Mitte ruht ein Stick, am Rand gilt er schon vorher als ganz gekippt: Kaum einer steht genau still oder
/// erreicht überall 1. Gemessen wird rund, sonst rastete er auf den Achsen ein. Die Ruhe ist die größere von Microsoft
/// (`XINPUT_GAMEPAD_RIGHT_THUMB_DEADZONE`): 0,2 ließ einen ausgeleierten driften.
const REST: f32 = 0.27;
const FULL: f32 = 0.95;
/// Krümmung dazwischen: Kleine Ausschläge zielen, große fahren.
const BEND: f32 = 1.7;
/// So wenig Ausschlag (nach der Krümmung) heißt losgelassen: Ein Stick, der knapp neben der Ruhe stehen bleibt, soll weder
/// die Bewegung sperren noch den Schirm wach halten.
const SETTLED: f32 = 0.05;
/// Ein Trigger ist ab hier gedrückt und erst hier wieder los, sonst zerfiele ein Strich beim langsamen Ziehen in viele.
const PULLED: f32 = 0.35;
const LOOSE: f32 = 0.2;
/// So weit muss ein Stick gekippt sein (nach der Krümmung), um der Maus die Führung zu nehmen: Ein ausgeleierter auf dem
/// Tisch soll das nicht. Und so weit, um in einem Menü zu springen, dazu ab wo er dort noch gilt.
const TAKES: f32 = 0.25;
const STEPS: [f32; 2] = [0.35, 0.2];
/// Gehaltene Tasten wiederholen sich: das erste Mal danach, dann in diesem Abstand.
const FIRST: Duration = Duration::from_millis(400);
const NEXT: Duration = Duration::from_millis(110);
/// Drehen bei vollem Ausschlag, waagerecht und senkrecht: logische Pixel einer ziehenden Maus je Sekunde.
const TURN: Vec2 = Vec2::new(400.0, 260.0);
/// Abstand je Sekunde, als Exponent: rund dreimal so nah oder so fern.
const ZOOM: f32 = 1.1;
/// Beim Feinzielen: Bildhöhen je Sekunde bei vollem Ausschlag, so viel langsamer dreht der Blick, und so nah darf das Ziel
/// an den Rand (Anteil des Bilds).
const AIM: f32 = 0.45;
const CALM: f32 = 0.3;
const MARGIN: f32 = 0.03;
/// Eine Stufe der Stärke.
const STRONGER: f32 = 0.25;
/// So lange nach der Rückkehr des Fokus gelten Drücke noch dem anderen Fenster: Windows zeigt sie dem Spiel erst danach.
const BACK: Duration = Duration::from_millis(150);

#[derive(Default)]
struct Device {
    sticks: [Vec2; 2],
    down: u32,
}

impl Device {
    fn take(&mut self, what: &What) {
        match *what {
            // Eine Achse, deren Anfang und Ende das Gerät gleich angibt, ergibt 0 durch 0.
            What::Stick(stick, axis, v) if v.is_finite() => self.sticks[stick as usize][axis] = v,
            What::Button(button, v) => {
                let trigger = matches!(button, Button::Lt | Button::Rt);
                let limit = match self.down & button.bit() {
                    _ if !trigger => 0.5,
                    0 => PULLED,
                    _ => LOOSE,
                };
                if v > limit { self.down |= button.bit() } else { self.down &= !button.bit() }
            }
            _ => {}
        }
    }
}

/// Ausschlag eines Sticks ohne die Ruhe in der Mitte, Länge 0 bis 1.
fn bent(stick: Vec2) -> Vec2 {
    let far = stick.length();
    if far <= REST {
        return Vec2::ZERO;
    }
    stick / far * ((far - REST) / (FULL - REST)).min(1.0).powf(BEND)
}

/// Bewegung bis zum nächsten Bild.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// Wie [`crate::camera::Drive`].
    pub right: f32,
    pub forward: f32,
    pub up: f32,
    /// Weg einer Maus, die dreht (logische Pixel).
    pub turn: Vec2,
    /// Der Abstand wächst um e hoch das.
    pub away: f32,
}

/// Spiel und Oberfläche, wie der Controller sie braucht.
pub trait Desk {
    fn hud(&self) -> Hud;
    fn ui(&mut self) -> &mut Ui;
    /// Die Oberfläche verarbeitet alles bis hierher ([`Ui::settled`]), und das Spiel tut, was sie verlangt.
    fn settle(&mut self);
    fn request(&mut self, what: Request);
    fn tell(&mut self, text: String, error: bool);
    /// Führt der Controller? Sonst die Maus.
    fn leads(&self) -> bool;
    fn lead(&mut self, on: bool);
    /// Griff jemand zu Maus oder Tastatur, seit der Controller zuletzt führte?
    fn elsewhere(&self) -> bool;
    /// Dorthin zielt der Pinsel (Anteile des Bilds), `None` = nirgends.
    fn aim(&mut self, at: Option<Vec2>);
    /// Wie Shift.
    fn invert(&mut self, on: bool);
    /// Drücken und Loslassen des Pinsels.
    fn shape(&mut self, on: bool);
}

pub struct Control {
    devices: BTreeMap<usize, Device>,
    /// Im Gelände gedrückt und seitdem gehalten.
    held: u32,
    /// Dieser Stick wirkt im Gelände erst, wenn er in der Mitte war.
    idle: [bool; 2],
    /// LB oder RB, und wann sie wieder zählt.
    again: Option<(Button, Instant)>,
    /// Richtung in Menüs und Fragen, und wann sie wieder zählt. `None` = erst nach dem Loslassen.
    nav: Option<(Dir, Option<Instant>)>,
    /// Ziel im Bild (Anteile).
    at: Vec2,
    surface: Surface,
    /// Führte er zuletzt?
    led: bool,
    last: Option<Instant>,
    /// Bis dahin merkt er sich Drücke nur.
    deaf: Option<Instant>,
}

impl Default for Control {
    fn default() -> Control {
        Control {
            devices: BTreeMap::new(),
            held: 0,
            idle: [true; 2],
            again: None,
            nav: None,
            at: Vec2::splat(0.5),
            surface: Surface::World,
            led: false,
            last: None,
            deaf: None,
        }
    }
}

impl Control {
    /// Einmal je Bild. `live`: Das Spiel ist zu sehen und hat den Fokus. Sonst merkt es sich nur, was gedrückt ist: Manche
    /// Systeme melden auch, was einem anderen Programm gilt.
    pub fn turn(&mut self, signals: Vec<Signal>, desk: &mut impl Desk, now: Instant, live: bool) -> Motion {
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(MAX_DT));
        if !live {
            self.deaf = Some(now + BACK);
        }
        let live = self.deaf.is_none_or(|end| now >= end);
        if self.led && !desk.leads() {
            // Die Maus hat übernommen.
            self.led = false;
            self.forget();
        }
        for (id, what) in signals {
            self.take(id, what, desk, now, live);
        }
        if !live {
            self.let_go(desk);
            return Motion::default();
        }
        let tilted = [0, 1].map(|side| self.stick(side));
        for (idle, stick) in self.idle.iter_mut().zip(tilted) {
            *idle &= stick.length() > SETTLED;
        }
        if !desk.leads() {
            if !(0..2).any(|k| !self.idle[k] && tilted[k].length() > TAKES) {
                return Motion::default();
            }
            self.lead(desk);
        }
        let hud = desk.hud();
        let motion = match self.follow(desk) {
            _ if !hud.ready => Motion::default(),
            Surface::World => self.travel(tilted, &hud, desk, now, dt),
            _ => {
                self.idle = [true; 2];
                self.wander(desk, now);
                Motion::default()
            }
        };
        self.show(desk);
        motion
    }

    fn take(&mut self, id: usize, what: What, desk: &mut impl Desk, now: Instant, live: bool) {
        let before = self.down();
        match &what {
            What::Here(known) => {
                match (self.devices.insert(id, Device::default()), known) {
                    (Some(_), _) => {}
                    (None, Err(why)) => desk.tell(why.clone(), true),
                    (None, Ok(())) => {
                        news(desk, "Controller verbunden");
                        // Wer noch nichts angefasst hat, spielt damit. Einem mit der Maus nimmt das Anstecken sie nicht weg.
                        if !desk.elsewhere() {
                            self.lead(desk);
                        }
                    }
                }
            }
            What::Gone => {
                if self.devices.remove(&id).is_some() {
                    news(desk, "Controller getrennt");
                }
            }
            // Ein abgezogener kann noch etwas nachschicken.
            _ => {
                if let Some(device) = self.devices.get_mut(&id) {
                    device.take(&what);
                }
            }
        }
        let after = self.down();
        let changed = |bits: u32| ALL.into_iter().filter(move |b| bits & b.bit() != 0);
        changed(before & !after).for_each(|b| self.release(b, desk));
        if live {
            changed(after & !before).for_each(|b| self.press(b, desk, now));
        }
        if self.devices.is_empty() && desk.leads() {
            self.let_go(desk);
            self.led = false;
            desk.lead(false);
        }
    }

    fn lead(&mut self, desk: &mut impl Desk) {
        self.led = true;
        desk.lead(true);
    }

    /// Hält gerade jemand etwas fest? Auch ein langer Strich ohne jede Meldung zählt.
    pub fn busy(&self) -> bool {
        self.down() != 0 || (0..2).any(|side| self.stick(side).length() > SETTLED)
    }

    fn down(&self) -> u32 {
        self.devices.values().fold(0, |all, d| all | d.down)
    }

    fn stick(&self, side: usize) -> Vec2 {
        let all = self.devices.values().map(|d| bent(d.sticks[side]));
        all.max_by(|a, b| a.length_squared().total_cmp(&b.length_squared())).unwrap_or_default()
    }

    fn holds(&self, button: Button) -> bool {
        self.held & button.bit() != 0
    }

    /// LT hält die zweite Ebene: feiner zielen, und LB, RB, Steuerkreuz, Y und Ansicht bedeuten anderes.
    fn fine(&self) -> bool {
        self.holds(Button::Lt)
    }

    fn forget(&mut self) {
        (self.held, self.again, self.idle) = (0, None, [true; 2]);
        self.nav = self.direction().map(|dir| (dir, None));
    }

    fn let_go(&mut self, desk: &mut impl Desk) {
        if self.held & SHAPING != 0 {
            desk.shape(false);
        }
        if self.holds(Button::X) {
            desk.invert(false);
        }
        self.forget();
    }

    /// Wem Tasten und Sticks jetzt gelten. Wechselt das, wirkt nichts mehr, was vorher gedrückt war.
    fn follow(&mut self, desk: &mut impl Desk) -> Surface {
        let surface = desk.ui().surface();
        if std::mem::replace(&mut self.surface, surface) != surface {
            self.let_go(desk);
        }
        surface
    }

    /// Zielmarke und Hinweise nach dem jetzigen Stand.
    fn show(&self, desk: &mut impl Desk) {
        let world = self.surface == Surface::World && desk.hud().ready;
        desk.aim(world.then_some(self.at));
        let fine = self.fine();
        desk.ui().pad(Some(fine));
    }

    fn press(&mut self, button: Button, desk: &mut impl Desk, now: Instant) {
        let fetched = !desk.leads();
        if fetched {
            self.lead(desk);
        }
        // Erst was davor kam: In einem langen Bild folgt A auf das Menü, das es noch nicht gibt.
        desk.settle();
        let surface = self.follow(desk);
        self.show(desk);
        let hud = desk.hud();
        if !hud.ready {
            // Ohne Welt bleibt nur das Ende. Solange sie entsteht, soll ein Druck es nicht auslösen.
            if hud.failed.is_some() && matches!(button, Button::B | Button::Menu) {
                desk.request(Request::Quit);
            }
            return;
        }
        // Er sah weder Ring noch Auswahl.
        if fetched && SHAPING & button.bit() != 0 {
            return;
        }
        match surface {
            Surface::World => self.in_world(button, &hud, desk, now),
            _ => self.in_panel(button, &hud, desk, now),
        }
        desk.settle();
        self.follow(desk);
        self.show(desk);
    }

    fn release(&mut self, button: Button, desk: &mut impl Desk) {
        let shaped = self.held & SHAPING != 0;
        if self.holds(button) && button == Button::X {
            desk.invert(false);
        }
        if self.holds(button) && button == Button::Lt {
            // Was LB, RB und der linke Stick bis hierher taten, hieß etwas anderes.
            (self.again, self.idle[Stick::Left as usize]) = (None, true);
        }
        self.held &= !button.bit();
        if shaped && self.held & SHAPING == 0 {
            desk.shape(false);
        }
        self.again.take_if(|(b, _)| *b == button);
    }

    fn in_world(&mut self, button: Button, hud: &Hud, desk: &mut impl Desk, now: Instant) {
        // Der zweite Druck eines doppelten A gilt noch dem Knopf, dessen Menü oder Frage der erste schloss.
        if button == Button::A && desk.ui().doubles() {
            return;
        }
        let (fine, shaped) = (self.fine(), self.held & SHAPING != 0);
        self.held |= button.bit();
        let side = if matches!(button, Button::Right | Button::Rb) { 1 } else { -1 };
        let action = match button {
            Button::A | Button::Rt => {
                if !shaped {
                    desk.shape(true);
                }
                return;
            }
            Button::X => return desk.invert(true),
            Button::Menu => return desk.ui().open_menu(),
            Button::R3 => {
                // Mitten im Strich zöge der Pinsel quer durchs Bild mit.
                desk.shape(false);
                self.held &= !SHAPING;
                return self.at = Vec2::splat(0.5);
            }
            Button::Lt => return self.again = None,
            Button::Up | Button::Down => return,
            Button::B if desk.ui().hidden() => return desk.ui().toggle_hidden(),
            Button::B if hud.jump.is_some() => Action::CancelJump,
            Button::B if hud.flying => Action::Fly,
            Button::B => return,
            Button::Lb | Button::Rb => {
                self.again = Some((button, now + FIRST));
                self.size(side > 0, hud)
            }
            Button::Left | Button::Right if fine => Action::Speed(hud.speed.saturating_add_signed(side)),
            Button::Left | Button::Right => {
                Action::Tool((hud.tool as isize + side).rem_euclid(TOOLS.len() as isize) as usize)
            }
            Button::Y if fine => Action::Fly,
            Button::Y => Action::Run(!hud.running),
            Button::View if fine => Action::Recall,
            Button::View => Action::View((hud.view + 1) % crate::camera::PRESETS.len()),
        };
        desk.request(Request::Act(action));
    }

    /// Eine Stufe Radius oder, mit LT, Stärke.
    fn size(&self, larger: bool, hud: &Hud) -> Action {
        if !self.fine() {
            return Action::Radius(radius_step(hud.radius, larger));
        }
        let step = (hud.strength / STRONGER).round() + if larger { 1.0 } else { -1.0 };
        Action::Strength((step * STRONGER).clamp(*STRENGTH.start(), *STRENGTH.end()))
    }

    fn in_panel(&mut self, button: Button, hud: &Hud, desk: &mut impl Desk, now: Instant) {
        match button {
            Button::A => desk.ui().confirm(),
            Button::B | Button::Menu => {
                let wanted = desk.ui().escape(hud);
                wanted.into_iter().for_each(|w| desk.request(w));
            }
            Button::Lb | Button::Rb if self.surface == Surface::Menu => {
                desk.ui().turn_menu(if button == Button::Rb { 1 } else { -1 });
            }
            _ => {
                if let Some((_, dir)) = CROSS.into_iter().find(|(b, _)| *b == button) {
                    desk.ui().step(dir);
                    self.nav = Some((dir, Some(now + FIRST)));
                }
            }
        }
    }

    /// Gehaltene Richtung in Menüs und Fragen.
    fn wander(&mut self, desk: &mut impl Desk, now: Instant) {
        let Some(dir) = self.direction() else { return self.nav = None };
        let (due, steps) = match self.nav {
            None => (Some(now + FIRST), true),
            // Zwei Richtungen zugleich, oder ein Stick nahe der Diagonale: Sonst spränge jeder Wechsel zwischen ihnen.
            Some((old, due)) if old != dir => (due.map(|_| now + FIRST), false),
            Some((_, Some(due))) if now >= due => (Some((due + NEXT).max(now)), true),
            Some((_, due)) => (due, false),
        };
        self.nav = Some((dir, due));
        if steps {
            desk.ui().step(dir);
        }
    }

    /// Wohin Steuerkreuz oder linker Stick zeigen.
    fn direction(&self) -> Option<Dir> {
        let down = self.down();
        if let Some((_, dir)) = CROSS.into_iter().find(|(b, _)| down & b.bit() != 0) {
            return Some(dir);
        }
        let v = self.stick(Stick::Left as usize);
        let far = v.abs().max_element() > STEPS[usize::from(self.nav.is_some())];
        far.then(|| match v.x.abs() > v.y.abs() {
            true if v.x > 0.0 => Dir::Right,
            true => Dir::Left,
            false if v.y > 0.0 => Dir::Up,
            false => Dir::Down,
        })
    }

    /// Bewegen, drehen, zielen, und LB, RB wiederholen sich.
    fn travel(&mut self, tilted: [Vec2; 2], hud: &Hud, desk: &mut impl Desk, now: Instant, dt: f32) -> Motion {
        self.nav = self.direction().map(|dir| (dir, None));
        if let Some((button, due)) = self.again
            && now >= due
        {
            desk.request(Request::Act(self.size(button == Button::Rb, hud)));
            self.again = Some((button, (due + NEXT).max(now)));
        }
        let [left, right] = [0, 1].map(|side| if self.idle[side] { Vec2::ZERO } else { tilted[side] });
        // Der Stick zeigt nach oben, das Bild zählt nach unten.
        let down = Vec2::new(1.0, -1.0);
        let turn = right * down * TURN * dt * if self.fine() { CALM } else { 1.0 };
        let lift = f32::from(self.holds(Button::Up)) - f32::from(self.holds(Button::Down));
        let (up, away) = if hud.flying { (lift, 0.0) } else { (0.0, -lift * ZOOM * dt) };
        let mut motion = Motion { turn, up, away, ..Motion::default() };
        if self.fine() {
            let to = self.at + left * down * AIM * dt * Vec2::new(desk.ui().aspect(), 1.0);
            self.at = to.clamp(Vec2::splat(MARGIN), Vec2::splat(1.0 - MARGIN));
        } else {
            (motion.right, motion.forward) = (left.x, left.y);
        }
        motion
    }
}

/// Was nur zu wissen gut ist, verdrängt keinen Fehler, den noch niemand las.
fn news(desk: &mut impl Desk, text: &str) {
    if !desk.hud().notice.is_some_and(|n| n.error) {
        desk.tell(text.into(), false);
    }
}

const CROSS: [(Button, Dir); 4] =
    [(Button::Up, Dir::Up), (Button::Down, Dir::Down), (Button::Left, Dir::Left), (Button::Right, Dir::Right)];

#[cfg(test)]
mod tests;
