//! Oberfläche des Spiels: links oben Zeit und Werkzeuge, rechts oben die Menüs, unten kurze
//! Meldungen; die Mitte gehört der Landschaft. Die Panels sind eine Funktion des [`Hud`] und
//! liefern [`Request`]s, sie ändern das Spiel nie selbst. Wem ein Mausklick gehört,
//! entscheidet allein [`Ui::press`]: entweder der Oberfläche oder dem Gelände, bis die Taste
//! wieder losgelassen ist. Auch bei langsamen Bildern gilt der Klick dem, was nach allem davor an
//! seinem Ort liegt: Das Fenster baut die Oberfläche vorher ohne Bild fertig ([`Ui::settled`]). Mit dem Controller wählt
//! der Spieler einen Knopf und drückt ihn mit A, s. `pad.rs` hier und in `crate::pad`.

pub mod format;
mod icons;
mod pad;
mod paint;
mod panels;

use egui::epaint::ClippedPrimitive;
use egui::{Context, Event, Id, Modifiers, PointerButton, Pos2, RawInput, Rect, TexturesDelta, ViewportId};
use glam::Vec2;
use renderer::Gpu;
use renderer::timer::GpuTimer;

use crate::game::{Action, Hud};
use crate::worlds::{Choice, Yield};

pub use pad::Dir;
pub use paint::Paint;
#[cfg(test)]
pub use panels::CHOICE_REST;
#[cfg(any(test, target_os = "macos"))]
pub use panels::{radius_place, tool_place};

/// Was ein Klick oder eine Taste verlangt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Act(Action),
    Quit,
    /// Vollbild an, aus.
    Fullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    Jump,
    World,
    Camera,
    Picture,
}

/// Wem Tasten und Sticks des Controllers gelten: dem Gelände, einem Menü oder der Hilfe, einer Frage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    World,
    Menu,
    Question,
}

/// Losgelassen an unbekanntem Ort (Zeiger außerhalb, Fokus verloren): Dort liegt kein Knopf, es
/// zählt nicht als Klick, und ein Regler behält seinen Wert.
const NOWHERE: Pos2 = Pos2::new(-1e6, -1e6);

/// Das kleinste Fenster (logische Pixel). Alles steht darin ganz da.
pub const SMALLEST: [f32; 2] = [760.0, 520.0];

/// So viel größer ist die Oberfläche, solange der Controller führt: Wer ihn hält, sitzt weiter weg oder vor 7 Zoll. Mit
/// 1080p und 150 % hat dort auch die kleinste Schrift 18 Pixel, das verlangt Microsoft für Handhelds.
const LARGER: f32 = 1.2;

/// Pixel je logischem der Oberfläche, `scale` = je logischem des Fensters. Vergrößert wird nur, soweit dem Bild
/// [`SMALLEST`] bleibt.
fn enlarged(size: [u32; 2], scale: f32, pad: bool) -> f32 {
    let room = (size[0] as f32 / SMALLEST[0]).min(size[1] as f32 / SMALLEST[1]) / scale;
    if pad { scale * room.clamp(1.0, LARGER) } else { scale }
}

/// Wem die gedrückte linke Maustaste gehört.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Nobody,
    Panel,
    /// Dieser Klick formt nichts und drückt keinen Knopf.
    Nothing,
}

/// Fenster und offene Teile, wie sie die Panels sehen und ändern.
#[derive(Default)]
struct State {
    menu: Option<Menu>,
    help: bool,
    /// „Beenden?" ist offen.
    leaving: bool,
    /// Eine andere Frage ist offen ([`Hud::choice`]).
    choosing: bool,
    /// Seit wann (s) genau diese im Bild steht.
    chosen_from: Option<(f64, Choice)>,
    /// Wann (s) der letzte Klick eine Frage schloss, oder A ein Menü. Er war vielleicht der erste eines Doppelklicks.
    clicked_away: Option<f64>,
    /// Der Regler für den Radius ist gefasst.
    sizing: bool,
    /// Hat der Mensch schon etwas getan? Bis dahin steht unten ein Hinweis.
    used: bool,
    /// Mittlere Bildzeit (ms), für die Hilfe.
    frame_ms: f32,
    /// Der Controller führt; `true` = LT hält seine zweite Ebene.
    pad: Option<bool>,
    /// Dorthin zielt er.
    mark: Option<Pos2>,
    /// Das Werkzeug im letzten Aufbau, und wann (s) der Spieler es wählte.
    tool: usize,
    picked: Option<f64>,
    /// Vollbild an, aus, `None` = das Spiel bietet keins an.
    full: Option<bool>,
    /// Ganz ausgeblendet (Tab); Fehler und laufende Vorgänge bleiben.
    hidden: bool,
}

impl State {
    fn surface(&self) -> Surface {
        if self.leaving || self.choosing {
            Surface::Question
        } else if !self.hidden && (self.help || self.menu.is_some()) {
            // Eine offene Hilfe kommt mit der Oberfläche zurück.
            Surface::Menu
        } else {
            Surface::World
        }
    }

    fn hide(&mut self, on: bool) {
        (self.hidden, self.menu, self.used) = (on, None, true);
    }

    /// Das Panel, dessen Knöpfe der Controller erreicht.
    fn group(&self) -> Option<Id> {
        let name = match self.menu {
            _ if self.leaving => "beenden",
            _ if self.choosing => "wahl",
            _ if self.help => "hilfe",
            Some(Menu::Jump) => "menü sprung",
            Some(Menu::World) => "menü welt",
            Some(Menu::Camera) => "menü kamera",
            Some(Menu::Picture) => "menü bild",
            None => return None,
        };
        Some(id(name))
    }
}

/// Menü, Hilfe, „Beenden?", eine andere Frage, ausgeblendet, und führt der Controller? Dann ist alles größer.
type Open = (Option<Menu>, bool, bool, bool, bool, bool);

/// Die Panels eines Aufbaus, die Klicks nehmen (logische Pixel).
#[derive(Clone, Default)]
struct Panels {
    places: Vec<Rect>,
    /// Eines erscheint zum ersten Mal: Es misst sich erst und steht ab dem nächsten Aufbau.
    placing: bool,
}

pub struct Ui {
    ctx: Context,
    events: Vec<Event>,
    /// Was im letzten Aufbau offen war, ob sich das darin geändert hat und ob er etwas verlangt hat.
    built: Open,
    changed: bool,
    asked: bool,
    /// Dorthin zielt der Controller, in Pixeln: Übernimmt er, wächst danach erst die Oberfläche.
    mark: Option<Vec2>,
    /// Die Panels des letzten Aufbaus und ihre Orte im letzten gezeichneten Bild (Pixel).
    panels: Panels,
    pictured: Vec<Rect>,
    #[cfg(not(test))]
    started: std::time::Instant,
    /// Statt ihrer in den Tests.
    #[cfg(test)]
    clock: f64,
    /// Logische Pixel.
    cursor: Option<Pos2>,
    held: Held,
    shift: bool,
    state: State,
    /// Knöpfe, die der Controller im letzten Aufbau erreichte, der gewählte, und ob A ihn gerade drückt.
    spots: Vec<pad::Spot>,
    focus: pad::Focus,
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
            changed: false,
            asked: false,
            panels: Panels::default(),
            mark: None,
            pictured: Vec::new(),
            #[cfg(not(test))]
            started: std::time::Instant::now(),
            #[cfg(test)]
            clock: 0.0,
            cursor: None,
            held: Held::Nobody,
            shift: false,
            state: State::default(),
            spots: Vec::new(),
            focus: pad::Focus::default(),
            scale: 1.0,
            parts: Vec::new(),
            textures: TexturesDelta::default(),
        }
    }

    /// Baut die Oberfläche für ein Bild und liefert, was seit dem letzten verlangt wurde.
    /// `scale` = Pixel je logischem des Fensters.
    pub fn run(&mut self, hud: &Hud, size: [u32; 2], scale: f32) -> Vec<Request> {
        let scale = enlarged(size, scale, self.state.pad.is_some());
        self.scale = scale;
        self.state.mark = self.mark.map(|p| self.logical(p));
        // egui sucht den Knopf dort, wo der Zeiger am Ende des Bilds steht. Was nach einem Druck
        // oder Loslassen kommt, wartet deshalb aufs nächste: Ein schneller Zug fasste sonst den
        // Regler daneben. Steht ein Panel noch nicht, wartet auch der Knopf selbst.
        let button = self.events.iter().position(|e| matches!(e, Event::PointerButton { .. }));
        let own = usize::from(self.steady());
        let events = self.events.drain(..button.map_or(self.events.len(), |k| k + own)).collect();
        let screen = egui::vec2(size[0] as f32, size[1] as f32) / scale;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            time: Some(self.time()),
            events,
            ..Default::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        let (mut wanted, now, state) = (Vec::new(), self.time(), &mut self.state);
        (state.sizing, state.choosing) = (false, hud.choice.is_some());
        if state.choosing && state.pad.is_some() {
            // Sonst träfe ein doppeltes A nach der Antwort das Menü dahinter, und darin steht „Speichern“ oben.
            (state.menu, state.help) = (None, false);
        }
        let menu = state.surface() == Surface::Menu;
        self.ctx.data_mut(|d| d.insert_temp(pad::focus(), self.focus));
        let output = self.ctx.run_ui(input, |ui| {
            panels::show(ui.ctx(), hud, state, &mut wanted);
        });
        self.textures.append(output.textures_delta);
        self.parts = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.state.used |= !wanted.is_empty();
        if std::mem::take(&mut self.focus.click) && menu && self.surface() == Surface::World {
            self.state.clicked_away = Some(now);
        }
        self.choose();
        let open = self.open();
        self.changed = std::mem::replace(&mut self.built, open) != open;
        self.asked = !wanted.is_empty();
        self.panels = self.ctx.data_mut(|d| d.remove_temp(panels::shown())).unwrap_or_default();
        wanted
    }

    fn open(&self) -> Open {
        let s = &self.state;
        (s.menu, s.help, s.leaving, s.choosing, s.hidden, s.pad.is_some())
    }

    /// Steht alles, was offen ist, an seinem Platz?
    fn steady(&self) -> bool {
        !self.changed && !self.panels.placing && self.built == self.open()
    }

    /// Ist jeder Klick verarbeitet, und zeigen die Panels, was daraus folgt? Vor einem Druck baut
    /// das Fenster die Oberfläche, bis es so ist, sonst ginge er ins Leere.
    pub fn settled(&self) -> bool {
        self.steady()
            && !self.asked
            && !self.focus.click
            && !self.events.iter().any(|e| matches!(e, Event::PointerButton { .. }))
    }

    pub fn draw(
        &mut self,
        paint: &mut Paint,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        size: [u32; 2],
        timer: Option<&GpuTimer>,
    ) {
        self.picture();
        paint.update(gpu, &mut self.textures);
        paint.draw(gpu, view, size, self.scale, &self.parts, timer);
    }

    /// Der letzte Aufbau kommt ins Bild.
    fn picture(&mut self) {
        self.pictured = self.panels.places.iter().map(|r| *r * self.scale).collect();
    }

    pub fn frame_time(&mut self, ms: f32) {
        self.state.frame_ms = ms;
    }

    /// Zieht jemand am Radius? Dann zeigt das Spiel den Pinsel in der Bildmitte.
    pub fn sizing(&self) -> bool {
        self.state.sizing
    }

    /// Ist die Oberfläche aus? Dann schaut der Spieler nur zu.
    pub fn hidden(&self) -> bool {
        self.state.hidden
    }

    /// Liegt dieser Ort (Bildschirm-Pixel) auf der Oberfläche?
    pub fn over(&self, at: Vec2) -> bool {
        // Eine Frage liegt über allem.
        self.asking() || self.panels.places.iter().any(|r| r.contains(self.logical(at)))
    }

    /// Liegt zwischen diesen Ecken (Bildschirm-Pixel, links oben und rechts unten) Oberfläche?
    pub fn touches(&self, low: Vec2, high: Vec2) -> bool {
        let area = Rect::from_min_max(self.logical(low), self.logical(high));
        self.asking() || self.panels.places.iter().any(|r| r.intersects(area))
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

    /// Linke Maustaste gedrückt, die Oberfläche ist [`Ui::settled`]. `true`: Sie nimmt den Druck, das
    /// Gelände darf nichts merken.
    pub fn press(&mut self, at: Vec2) -> bool {
        debug_assert!(self.settled());
        if self.over(at) {
            self.pointer(Some(at));
            self.button(self.logical(at), true);
            self.held = Held::Panel;
        } else if self.state.menu.take().is_some()
            || self.pictured.iter().any(|r| r.contains(Pos2::new(at.x, at.y)))
            || self.doubles()
        {
            // Der Klick neben ein Menü schließt es und formt nichts. Und wer auf ein Panel zielt, das
            // nur noch im Bild steht oder eben noch stand, meint nicht das Gelände darunter.
            self.held = Held::Nothing;
        } else {
            self.state.used = true;
            return false;
        }
        true
    }

    /// Folgt dieser Druck so schnell auf einen, der eine Frage (mit A auch ein Menü) schloss, dass er zu ihm gehört?
    pub fn doubles(&self) -> bool {
        self.state.clicked_away.is_some_and(|at| self.time() - at < panels::CHOICE_REST)
    }

    /// Dieser Druck holte nur das Fenster nach vorn: Er beantwortet keine Frage.
    pub fn swallow(&mut self) {
        self.held = Held::Nothing;
    }

    /// Sekunden seit dem Start.
    fn time(&self) -> f64 {
        #[cfg(test)]
        return self.clock;
        #[cfg(not(test))]
        self.started.elapsed().as_secs_f64()
    }

    /// So viele Sekunden vergehen, sonst steht in den Tests die Uhr.
    #[cfg(test)]
    pub fn pass(&mut self, seconds: f64) {
        self.clock += seconds + 1e-6;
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
        let s = &mut self.state;
        (s.help, s.menu, s.hidden) = (!s.help || s.hidden, None, false);
    }

    pub fn toggle_hidden(&mut self) {
        self.state.hide(!self.state.hidden);
    }

    /// Führt der Controller, `Some(true)` = in seiner zweiten Ebene?
    pub fn pad(&mut self, leads: Option<bool>) {
        self.state.pad = leads;
    }

    pub fn full(&mut self, on: Option<bool>) {
        self.state.full = on;
    }

    /// Dorthin zielt der Controller (Bildschirm-Pixel).
    pub fn mark(&mut self, at: Option<Vec2>) {
        self.mark = at;
    }

    pub fn surface(&self) -> Surface {
        self.state.surface()
    }

    /// Höhe durch Breite des Fensters.
    pub fn aspect(&self) -> f32 {
        let screen = self.ctx.content_rect();
        screen.height() / screen.width()
    }

    /// Hält fest, welche Knöpfe der Controller jetzt erreicht. Ein Menü beginnt auf dem obersten, eine Frage auf dem letzten,
    /// denn der ändert nichts. Verschwindet der gewählte, fängt eine Frage wieder dort an. Im Menü ist dann keiner gewählt:
    /// Ein A, das ihm noch galt, träfe sonst einen anderen.
    fn choose(&mut self) {
        let all = self.ctx.data_mut(|d| d.remove_temp::<Vec<pad::Spot>>(pad::spots())).unwrap_or_default();
        let group = self.state.group().filter(|_| self.state.pad.is_some());
        self.spots = all.into_iter().filter(|s| Some(s.place.0) == group).collect();
        let mut free = self.spots.iter().filter(|s| s.free);
        if self.surface() == Surface::Question {
            if !free.clone().any(|s| Some(s.place) == self.focus.on) {
                self.focus.on = free.next_back().map(|s| s.place);
            }
        } else if self.focus.on.map(|on| on.0) != group {
            self.focus.on = self.first();
        }
    }

    /// Der oberste freie Knopf.
    fn first(&self) -> Option<pad::Place> {
        let free = self.spots.iter().filter(|s| s.free);
        free.min_by(|a, b| a.rect.top().total_cmp(&b.rect.top())).map(|s| s.place)
    }

    /// Wählt den nächsten Knopf in dieser Richtung.
    pub fn step(&mut self, dir: Dir) {
        let around = self.surface() == Surface::Menu;
        self.focus.on = match self.focus.on.filter(|on| self.spots.iter().any(|s| s.place == *on)) {
            Some(from) => pad::next(&self.spots, from, dir, around).or(Some(from)),
            None => self.first(),
        };
    }

    /// Drückt den gewählten Knopf, im nächsten Aufbau.
    pub fn confirm(&mut self) {
        self.focus.click = self.focus.on.is_some();
    }

    /// Öffnet das Menü, in dem Speichern oben steht.
    pub fn open_menu(&mut self) {
        (self.state.menu, self.state.help) = (Some(Menu::World), false);
        (self.state.used, self.state.hidden) = (true, false);
    }

    /// Das Menü daneben, in der Reihenfolge der Leiste. Zuletzt kommt die Hilfe.
    pub fn turn_menu(&mut self, by: isize) {
        let all = panels::BAR.map(|(_, menu)| menu);
        let now = all.iter().position(|m| *m == self.state.menu).unwrap_or(0) as isize;
        self.state.menu = all[(now + by).rem_euclid(all.len() as isize) as usize];
        self.state.help = self.state.menu.is_none();
    }

    /// Esc schließt, was offen ist, und sagt ab, wonach gefragt ist, dann bricht es den Zeitsprung ab, erst dann fragt es, ob
    /// das Spiel enden soll. Ohne Welt endet es sofort.
    pub fn escape(&mut self, hud: &Hud) -> Option<Request> {
        let (now, s) = (self.time(), &mut self.state);
        if !hud.ready {
            return Some(Request::Quit);
        }
        if s.leaving || s.help || s.menu.is_some() {
            (s.leaving, s.help, s.menu) = (false, false, None);
        } else if hud.choice.is_some() {
            // Wie ein Klick: Vielleicht galt es noch dem Zeitsprung, der eben endete.
            let rested = s.chosen_from.take_if(|(since, _)| now - *since >= panels::CHOICE_REST);
            return rested.map(|_| Request::Act(Action::Yield(Yield::Nothing)));
        } else if hud.jump.is_some() {
            return Some(Request::Act(Action::CancelJump));
        } else {
            (s.leaving, s.hidden) = (true, false);
        }
        None
    }

    /// Der rote Knopf und Cmd+Q fragen sofort, was auch offen ist und läuft. Steht die Frage
    /// schon, bleibt sie stehen: Ein Doppelklick auf den Knopf kostet keine Welt.
    pub fn close(&mut self, hud: &Hud) -> Option<Request> {
        if !hud.ready {
            return Some(Request::Quit);
        }
        let s = &mut self.state;
        (s.leaving, s.help, s.menu, s.hidden) = (true, false, None, false);
        None
    }

    /// Steht gerade eine Frage da? Dann gelten keine anderen Tasten.
    pub fn asking(&self) -> bool {
        self.state.leaving || self.state.choosing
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
pub(crate) mod tests;
