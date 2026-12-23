//! Oberfläche des Spiels: links oben Zeit und Werkzeuge, rechts oben die Menüs, unten kurze
//! Meldungen; die Mitte gehört der Landschaft. Die Panels sind eine Funktion des [`Hud`] und
//! liefern [`Request`]s, sie ändern das Spiel nie selbst. Wem ein Mausklick gehört,
//! entscheidet allein [`Ui::press`]: entweder der Oberfläche oder dem Gelände, bis die Taste
//! wieder losgelassen ist.

pub mod format;
mod icons;
mod paint;
mod panels;

use std::time::Instant;

use egui::epaint::ClippedPrimitive;
use egui::{Context, Event, Id, Modifiers, PointerButton, Pos2, RawInput, Rect, TexturesDelta, ViewportId};
use glam::Vec2;
use renderer::Gpu;

use crate::game::{Action, Hud};

pub use paint::Paint;
#[cfg(any(test, target_os = "macos"))]
pub use panels::{radius_place, tool_place};

/// Was ein Klick oder eine Taste verlangt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Act(Action),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    Jump,
    World,
    Camera,
}

/// Losgelassen an unbekanntem Ort (Zeiger außerhalb, Fokus verloren): Dort liegt kein Knopf, es
/// zählt nicht als Klick, und ein Regler behält seinen Wert.
const NOWHERE: Pos2 = Pos2::new(-1e6, -1e6);

/// Wem die gedrückte linke Maustaste gehört.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Nobody,
    Panel,
    /// Dieser Klick hat nur ein Menü geschlossen.
    Nothing,
}

/// Fenster und offene Teile, wie sie die Panels sehen und ändern.
struct State {
    menu: Option<Menu>,
    help: bool,
    /// „Beenden?" ist offen.
    leaving: bool,
    /// Der Regler für den Radius ist gefasst.
    sizing: bool,
    /// Hat der Mensch schon etwas getan? Bis dahin steht unten ein Hinweis.
    used: bool,
    /// Mittlere Bildzeit (ms), für die Hilfe.
    frame_ms: f32,
}

/// Menü, Hilfe, „Beenden?", ausgeblendet.
type Open = (Option<Menu>, bool, bool, bool);

pub struct Ui {
    ctx: Context,
    events: Vec<Event>,
    /// Was im letzten Bild offen war, und ob es sich darin geändert hat.
    built: Open,
    fresh: bool,
    started: Instant,
    /// Logische Pixel.
    cursor: Option<Pos2>,
    held: Held,
    shift: bool,
    /// Ganz ausgeblendet (Tab); Fehler und laufende Vorgänge bleiben.
    hidden: bool,
    state: State,
    scale: f32,
    parts: Vec<ClippedPrimitive>,
    textures: TexturesDelta,
}

impl Ui {
    pub fn new() -> Ui {
        let ctx = Context::default();
        // egui dürfte ein Bild zweimal aufbauen. Klicks sieht nur der erste Aufbau, es zählte der
        // zweite: Der Knopf bliebe stumm. Alle Panels haben feste Maße und kommen mit einem aus.
        ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::MIN);
        panels::style(&ctx);
        Ui {
            ctx,
            events: Vec::new(),
            built: Open::default(),
            fresh: false,
            started: Instant::now(),
            cursor: None,
            held: Held::Nobody,
            shift: false,
            hidden: false,
            state: State { menu: None, help: false, leaving: false, sizing: false, used: false, frame_ms: 0.0 },
            scale: 1.0,
            parts: Vec::new(),
            textures: TexturesDelta::default(),
        }
    }

    /// Baut die Oberfläche für ein Bild und liefert, was seit dem letzten verlangt wurde.
    pub fn run(&mut self, hud: &Hud, size: [u32; 2], scale: f32) -> Vec<Request> {
        self.scale = scale;
        // egui sucht den Knopf dort, wo der Zeiger am Ende des Bilds steht. Was nach einem Druck
        // oder Loslassen kommt, wartet deshalb aufs nächste: Ein schneller Zug fasste sonst den
        // Regler daneben. Steht ein Panel noch nicht, wartet auch der Knopf selbst.
        let button = self.events.iter().position(|e| matches!(e, Event::PointerButton { .. }));
        let own = usize::from(self.steady());
        let events = self.events.drain(..button.map_or(self.events.len(), |k| k + own)).collect();
        let screen = egui::vec2(size[0] as f32, size[1] as f32) / scale;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            time: Some(self.started.elapsed().as_secs_f64()),
            events,
            ..Default::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        let (mut wanted, hidden, state) = (Vec::new(), self.hidden, &mut self.state);
        state.sizing = false;
        let output = self.ctx.run_ui(input, |ui| {
            panels::show(ui.ctx(), hud, state, hidden, &mut wanted);
        });
        self.textures.append(output.textures_delta);
        self.parts = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.state.used |= !wanted.is_empty();
        let open = self.open();
        self.fresh = std::mem::replace(&mut self.built, open) != open;
        wanted
    }

    fn open(&self) -> Open {
        (self.state.menu, self.state.help, self.state.leaving, self.hidden)
    }

    /// Steht alles, was offen ist, an seinem Platz? Neue Panels tun das ab dem zweiten Bild.
    fn steady(&self) -> bool {
        !self.fresh && self.built == self.open()
    }

    pub fn draw(&mut self, paint: &mut Paint, gpu: &Gpu, view: &wgpu::TextureView, size: [u32; 2]) {
        paint.update(gpu, &mut self.textures);
        paint.draw(gpu, view, size, self.scale, &self.parts);
    }

    pub fn frame_time(&mut self, ms: f32) {
        self.state.frame_ms = ms;
    }

    /// Zieht jemand am Radius? Dann zeigt das Spiel den Pinsel in der Bildmitte.
    pub fn sizing(&self) -> bool {
        self.state.sizing
    }

    /// Liegt dieser Ort (Bildschirm-Pixel) auf der Oberfläche?
    pub fn over(&self, at: Vec2) -> bool {
        // „Beenden?" liegt über allem.
        self.state.leaving || self.ctx.layer_id_at(self.logical(at)).is_some_and(|l| l.order != egui::Order::Background)
    }

    /// Berührt der Weg des Zeigers (Bildschirm-Pixel) die Oberfläche oder den Bereich außerhalb
    /// des Fensters? Zwischen zwei Ereignissen kann er ein Panel ganz überqueren. `None` = er kommt
    /// von draußen.
    pub fn blocks(&self, from: Option<Vec2>, to: Vec2, size: [u32; 2]) -> bool {
        let Some(from) = from else { return true };
        let size = Vec2::new(size[0] as f32, size[1] as f32);
        // Kein Panel ist schmaler als acht logische Pixel.
        let steps = (from.distance(to) / (8.0 * self.scale)).ceil().max(1.0);
        (0..=steps as usize).map(|k| from.lerp(to, k as f32 / steps)).any(|p| {
            let inside = p.cmpge(Vec2::ZERO).all() && p.cmplt(size).all();
            !inside || self.over(p)
        })
    }

    /// Hält die Oberfläche die linke Maustaste?
    pub fn holds(&self) -> bool {
        self.held != Held::Nobody
    }

    fn logical(&self, at: Vec2) -> Pos2 {
        Pos2::new(at.x / self.scale, at.y / self.scale)
    }

    pub fn shift(&mut self, on: bool) {
        self.shift = on;
    }

    /// Der Zeiger steht hier, `None` = außerhalb des Fensters oder das Gelände hält ihn (Strich,
    /// Drehen): Darüber gleitend soll kein Knopf aufleuchten.
    pub fn pointer(&mut self, at: Option<Vec2>) {
        let to = at.map(|p| self.logical(p));
        if to != self.cursor {
            self.cursor = to;
            self.events.push(to.map_or(Event::PointerGone, Event::PointerMoved));
        }
    }

    /// Linke Maustaste gedrückt. `true`: Die Oberfläche nimmt sie, das Gelände darf nichts merken.
    /// Ist der Klick davor noch nicht verarbeitet, weiß niemand, was gleich unter dem Zeiger liegt:
    /// Dann gehört auch dieser der Oberfläche.
    pub fn press(&mut self, at: Vec2) -> bool {
        let early = !self.steady() || self.events.iter().any(|e| matches!(e, Event::PointerButton { .. }));
        if early || self.over(at) {
            self.pointer(Some(at));
            self.button(self.logical(at), true);
            self.held = Held::Panel;
        } else if self.state.menu.take().is_some() {
            // Der Klick neben ein Menü schließt es und formt nichts.
            self.held = Held::Nothing;
        } else {
            self.state.used = true;
            return false;
        }
        true
    }

    /// Losgelassen. `true`: Der Klick gehörte der Oberfläche.
    pub fn release(&mut self, at: Option<Vec2>) -> bool {
        let held = std::mem::replace(&mut self.held, Held::Nobody);
        if held == Held::Panel {
            self.button(at.map_or(NOWHERE, |p| self.logical(p)), false);
        }
        held != Held::Nobody
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let modifiers = Modifiers { shift: self.shift, ..Default::default() };
        self.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers });
    }

    pub fn toggle_help(&mut self) {
        (self.state.help, self.state.menu, self.hidden) = (!self.state.help || self.hidden, None, false);
    }

    pub fn toggle_hidden(&mut self) {
        self.hidden = !self.hidden;
        (self.state.menu, self.state.used) = (None, true);
    }

    /// Esc schließt, was offen ist, dann bricht es den Zeitsprung ab, erst dann fragt es, ob
    /// das Spiel enden soll. Ohne Welt endet es sofort.
    pub fn escape(&mut self, hud: &Hud) -> Option<Request> {
        let s = &mut self.state;
        if !hud.ready {
            return Some(Request::Quit);
        }
        if s.leaving || s.help || s.menu.is_some() {
            (s.leaving, s.help, s.menu) = (false, false, None);
        } else if hud.jump.is_some() {
            return Some(Request::Act(Action::CancelJump));
        } else {
            (s.leaving, self.hidden) = (true, false);
        }
        None
    }

    /// Fragt „Beenden?" gerade? Dann gelten keine anderen Tasten.
    pub fn asking(&self) -> bool {
        self.state.leaving
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        // egui besteht darauf, dass niemand Texturen vergisst; hier endet das Programm.
        self.textures.clear();
    }
}

/// Kennung eines Knopfs, in Tests auch sein Ort.
fn id(name: &str) -> Id {
    Id::unique(("riversim", name))
}

#[cfg(test)]
mod tests;
