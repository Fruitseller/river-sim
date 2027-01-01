//! Die Panels. Feste Maße in logischen Pixeln; gezeichnet wird von Hand, damit die
//! Bedienung überall gleich aussieht.

use egui::text::{FontData, FontDefinitions};
use egui::{
    Align2, Area, Color32, Context, CornerRadius, FontFamily, FontId, Frame, Margin, Order, Painter, Pos2, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use sim::Tool;

use super::format::{decimal, radius, worlds, years};
use super::icons::{self, Icon};
use super::{Menu, NOWHERE, Request, State, id, pad};
use crate::game::{Action, Hud, JUMPS, RADIUS, SPEEDS, STRENGTH};
use crate::notice::until;
use crate::outlook;
use crate::tools::TOOLS;
use crate::worlds::{Choice, Ends, Yield};

/// Abstand der Panels zum Fensterrand und voneinander.
pub const EDGE: f32 = 14.0;
pub const GAP: f32 = 8.0;
const PAD: f32 = 12.0;
/// Inhalt der linken Karten.
const WIDTH: f32 = 258.0;
const TIME_HEIGHT: f32 = 84.0;
const TOOLS_HEIGHT: f32 = 128.0;
const TOOL: Vec2 = vec2(38.0, 44.0);
const TOOL_GAP: f32 = 6.0;
const BAR_HEIGHT: f32 = 28.0;
const MENU_WIDTH: f32 = 226.0;
const WORLDS_WIDTH: f32 = 400.0;
/// So lange (s) steht eine Frage, bevor sie Klicks und Esc nimmt. Sie kommt auch von selbst, mitten ins Bild, und der Klick
/// galt dann noch dem Gelände.
pub const CHOICE_REST: f64 = 0.7;
/// So lange (s) steht nach einer Wahl mit dem Controller da, was das Werkzeug tut.
const ABOUT: f64 = 4.0;
const ROW: f32 = 32.0;

pub const TEXT: Color32 = Color32::from_rgb(236, 242, 247);
pub const DIM: Color32 = Color32::from_rgb(152, 166, 180);
pub const ACCENT: Color32 = Color32::from_rgb(199, 237, 255);
const WARM: Color32 = Color32::from_rgb(255, 206, 130);
const ALARM: Color32 = Color32::from_rgb(255, 150, 130);
/// Vormultipliziert: (13, 18, 25) mit 86 % Deckkraft.
const GLASS: Color32 = Color32::from_rgba_premultiplied(11, 15, 21, 219);
const RIM: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
const HOVER: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
const TRACK: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);
/// Gewählt: (140, 204, 255) mit 24 %.
const CHOSEN: Color32 = Color32::from_rgba_premultiplied(34, 49, 61, 61);

fn strong() -> FontFamily {
    FontFamily::Name("stark".into())
}

pub fn plain(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, strong())
}

/// Schrift und Aussehen der Teile, die egui selbst zeichnet (Hinweise an Knöpfen).
pub fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    let medium: &[u8] = include_bytes!("../../assets/Inter-Medium.otf");
    let semi: &[u8] = include_bytes!("../../assets/Inter-SemiBold.otf");
    for (name, data) in [("Inter Medium", medium), ("Inter SemiBold", semi)] {
        fonts.font_data.insert(name.into(), FontData::from_static(data).into());
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["Inter Medium".into()]);
    }
    fonts.families.insert(strong(), vec!["Inter SemiBold".into(), "Inter Medium".into()]);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles.values_mut().for_each(|f| *f = plain(12.5));
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.window_fill = GLASS;
        s.visuals.window_stroke = Stroke::new(1.0, RIM);
        s.visuals.menu_corner_radius = CornerRadius::same(8);
        s.visuals.popup_shadow = Shadow::NONE;
        s.spacing.menu_margin = Margin::symmetric(9, 6);
        s.interaction.tooltip_delay = 0.35;
        s.interaction.selectable_labels = false;
    });
}

/// Mitte des Knopfs für Werkzeug `k`, für Prüfungen von außen.
#[cfg(any(test, target_os = "macos"))]
pub fn tool_place(k: usize) -> Pos2 {
    let top = EDGE + 2.0 * PAD + TIME_HEIGHT + GAP + PAD;
    pos2(EDGE + PAD + k as f32 * (TOOL.x + TOOL_GAP), top) + 0.5 * TOOL
}

/// Mitte des Reglers für den Radius.
#[cfg(any(test, target_os = "macos"))]
pub fn radius_place() -> Pos2 {
    let bottom = EDGE + 3.0 * PAD + TIME_HEIGHT + GAP + TOOLS_HEIGHT;
    pos2(EDGE + PAD + 0.5 * (60.0 + WIDTH - 64.0), bottom - 24.0 - 11.0)
}

pub fn show(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    if !hud.ready {
        loading(ctx, hud, state);
        return;
    }
    if !state.hidden {
        if let Some(at) = state.mark.filter(|_| state.pad.is_some()) {
            pad::mark(ctx, at);
        }
        time(ctx, hud, out);
        tools(ctx, hud, state, out);
        bar(ctx, state);
        match state.menu {
            Some(Menu::Jump) => jump_menu(ctx, hud, state, out),
            Some(Menu::World) => world_menu(ctx, hud, state, out),
            Some(Menu::Camera) => camera_menu(ctx, hud, state, out),
            Some(Menu::Picture) => picture_menu(ctx, hud, state, out),
            None => {}
        }
        if state.help {
            help(ctx, hud, state);
        }
    }
    messages(ctx, hud, state, out);
    let (now, choice) = (ctx.input(|i| i.time), hud.choice.as_ref().filter(|_| !state.leaving));
    // Eine andere Frage, oder dieselbe mit anderen Zeilen, wartet wieder, bis der Spieler sie gelesen haben kann.
    let since = choice.map(|new| match state.chosen_from.take() {
        Some((since, old)) if old == *new => (since, old),
        _ => (now, new.clone()),
    });
    state.chosen_from = since;
    let before = out.len();
    if state.leaving {
        leave(ctx, hud, state, out);
    } else if let (Some(choice), Some((since, _))) = (choice, &state.chosen_from) {
        choose(ctx, hud, state, choice, now - since >= CHOICE_REST, out);
    } else {
        return;
    }
    // Die nächste Frage beginnt von vorn, auch wenn sie gleich lautet.
    if out.len() > before || !state.leaving && state.chosen_from.is_none() {
        (state.chosen_from, state.clicked_away) = (None, Some(now));
    }
}

// --- Bausteine -------------------------------------------------------------------------

/// Hier sammelt ein Aufbau, welche Panels er zeigt ([`super::Panels`]).
pub fn shown() -> egui::Id {
    id("gezeigt")
}

/// Zeigt ein Panel, das Klicks nimmt.
fn show_panel(ctx: &Context, area: Area, content: impl FnOnce(&mut Ui)) {
    let panel = area.show(ctx, |ui| {
        content(ui);
        ui.is_sizing_pass()
    });
    ctx.data_mut(|d| {
        let panels = d.get_temp_mut_or_default::<super::Panels>(shown());
        if panel.inner { panels.placing = true } else { panels.places.push(panel.response.rect) }
    });
}

/// Glaskarte fester Größe, an einer Ecke verankert. `content` malt in das Rechteck.
fn card(ctx: &Context, name: &str, anchor: Align2, offset: Vec2, size: Vec2, content: impl FnOnce(&mut Ui, Rect)) {
    let order = if name.starts_with("menü") { Order::Foreground } else { Order::Middle };
    show_panel(ctx, Area::new(id(name)).order(order).anchor(anchor, offset), |ui| {
        glass().show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            content(ui, rect);
        });
    });
}

pub fn glass() -> Frame {
    let shadow = Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(70) };
    Frame::new().fill(GLASS).stroke(Stroke::new(1.0, RIM)).corner_radius(12).inner_margin(PAD - 1.0).shadow(shadow)
}

pub fn text(p: &Painter, at: Pos2, align: Align2, what: impl ToString, font: FontId, color: Color32) -> Rect {
    p.text(at, align, what, font, color)
}

/// Fläche eines Knopfs, hell unter dem Zeiger, `chosen` = gewählt.
fn plate(ui: &Ui, rect: Rect, r: &Response, chosen: bool) {
    let p = ui.painter();
    if chosen {
        p.rect(rect, 7, CHOSEN, Stroke::new(1.25, ACCENT.gamma_multiply(0.75)), StrokeKind::Inside);
    } else if r.hovered() && r.enabled() {
        p.rect_filled(rect, 7, if r.is_pointer_button_down_on() { TRACK } else { HOVER });
    }
}

fn press(ui: &Ui, rect: Rect, name: &str, enabled: bool) -> Response {
    pad::offer(ui, ui.interact(rect, id(name), if enabled { Sense::click() } else { Sense::hover() }), enabled)
}

/// Tasten stehen nur da, solange niemand mit dem Controller spielt.
fn key_name<'a>(state: &State, key: &'a str) -> &'a str {
    if state.pad.is_some() { "" } else { key }
}

/// Zeile eines Menüs: links der Name, rechts die Taste.
fn row(ui: &Ui, rect: Rect, name: &str, key: &str, enabled: bool, chosen: bool) -> bool {
    line(ui, rect, name, [name, key], enabled, chosen)
}

/// Zeile für eine Welt, rechts steht ihr Alter. Zwei können gleich heißen: `what` sagt, wohin ein Klick führt, sonst ginge der
/// auf die eine in die andere.
fn world_row(ui: &Ui, rect: Rect, what: &impl std::fmt::Debug, [name, age]: &[String; 2], enabled: bool) -> bool {
    line(ui, rect, &key(what), [name, age], enabled, false)
}

/// Kennung dieser Zeile.
pub fn key(what: &impl std::fmt::Debug) -> String {
    format!("{what:?}")
}

fn line(ui: &Ui, rect: Rect, id: &str, [name, key]: [&str; 2], enabled: bool, chosen: bool) -> bool {
    let r = press(ui, rect, id, enabled);
    if enabled {
        plate(ui, rect, &r, chosen);
    }
    let color = if enabled { TEXT } else { DIM.gamma_multiply(0.6) };
    text(ui.painter(), rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, plain(13.0), color);
    text(ui.painter(), rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, key, plain(11.5), DIM);
    r.clicked()
}

/// Regler über `t` von 0 bis 1; liefert den neuen Wert, solange er gefasst ist.
fn slider(ui: &Ui, rect: Rect, name: &str, t: f32, value: &str) -> Option<f32> {
    let p = ui.painter();
    text(p, rect.left_center(), Align2::LEFT_CENTER, name, plain(12.5), DIM);
    text(p, rect.right_center(), Align2::RIGHT_CENTER, value, bold(13.0), TEXT);
    let track = Rect::from_x_y_ranges(rect.left() + 60.0..=rect.right() - 64.0, rect.center().y..=rect.center().y);
    let r = ui.interact(track.expand2(vec2(9.0, 0.5 * rect.height())), id(name), Sense::drag());
    let grabbed = r.is_pointer_button_down_on();
    // Im Bild des Loslassens gilt noch, wohin der Zug zuletzt ging.
    let moved = r.interact_pointer_pos().filter(|&at| grabbed || r.drag_stopped() && at != NOWHERE);
    let t = moved.map_or(t, |at| ((at.x - track.left()) / track.width()).clamp(0.0, 1.0));
    let knob = pos2(track.left() + t * track.width(), track.center().y);
    let bar = |from: f32, to: f32| Rect::from_min_max(pos2(from, knob.y - 2.0), pos2(to, knob.y + 2.0));
    p.rect_filled(bar(track.left(), track.right()), 2, TRACK);
    p.rect_filled(bar(track.left(), knob.x), 2, ACCENT.gamma_multiply(0.75));
    p.circle_filled(knob, if grabbed || r.hovered() { 7.5 } else { 6.5 }, if grabbed { ACCENT } else { TEXT });
    moved.map(|_| t)
}

// --- Links: Zeit und Werkzeuge ---------------------------------------------------------

fn time(ctx: &Context, hud: &Hud, out: &mut Vec<Request>) {
    card(ctx, "zeit", Align2::LEFT_TOP, vec2(EDGE, EDGE), vec2(WIDTH, TIME_HEIGHT), |ui, rect| {
        let p = ui.painter().clone();
        let (state, color) = match (&hud.jump, hud.running, hud.settling) {
            (Some(_), _, _) => ("Zeitsprung".into(), ACCENT),
            (_, true, _) => ("Zeitraffer".into(), ACCENT),
            (_, _, true) => {
                (hud.until.map_or("läuft aus".into(), |year| format!("läuft bis Jahr {}", years(year))), WARM)
            }
            _ => ("angehalten".into(), WARM),
        };
        let caption = text(&p, rect.min, Align2::LEFT_TOP, "Jahr", plain(12.0), DIM);
        let dot = caption.right_center() + vec2(10.0, 0.5);
        p.circle_filled(dot, 3.0, color);
        text(&p, dot + vec2(8.0, -0.5), Align2::LEFT_CENTER, state, plain(12.0), color);
        text(&p, rect.min + vec2(-1.0, 14.0), Align2::LEFT_TOP, years(hud.year), bold(27.0), TEXT);

        let knob = Rect::from_min_size(rect.right_top() + vec2(-46.0, 0.0), vec2(46.0, 46.0));
        let r = press(ui, knob, "lauf", open(hud));
        let fill = if hud.running { CHOSEN } else { ACCENT };
        p.circle_filled(knob.center(), 22.0, if r.hovered() { fill.gamma_multiply(0.85) } else { fill });
        let (icon, color) =
            if hud.running { (Icon::Pause, ACCENT) } else { (Icon::Play, Color32::from_rgb(14, 22, 30)) };
        icons::draw(&p, knob.shrink(12.0), icon, color);
        if r.clicked() {
            out.push(Request::Act(Action::Run(!hud.running)));
        }
        r.on_hover_text(if hud.running { "Anhalten (Leertaste)" } else { "Zeitraffer starten (Leertaste)" });

        let each = (WIDTH - 2.0 * TOOL_GAP) / SPEEDS.len() as f32;
        for (k, speed) in SPEEDS.iter().enumerate() {
            let at = rect.left_bottom() + vec2(k as f32 * (each + TOOL_GAP), -BAR_HEIGHT);
            let place = Rect::from_min_size(at, vec2(each, BAR_HEIGHT));
            let r = press(ui, place, &format!("tempo {speed}"), true);
            let chosen = k == hud.speed;
            plate(ui, place, &r, chosen);
            let color = if chosen { ACCENT } else { DIM };
            text(&p, place.center(), Align2::CENTER_CENTER, format!("{speed} J./s"), plain(12.5), color);
            if r.clicked() {
                out.push(Request::Act(Action::Speed(k)));
            }
            r.on_hover_text(format!("{speed} Jahre je Sekunde (, langsamer · . schneller)"));
        }
    });
}

/// Regler ↔ Radius: unten fein, denn dort zählt jeder Schritt.
fn radius_at(t: f32) -> f32 {
    let r = RADIUS.start() + (RADIUS.end() - RADIUS.start()) * t * t;
    if r < 2.95 { (r * 10.0).round() / 10.0 } else { r.round() }
}

fn radius_t(r: f32) -> f32 {
    ((r - RADIUS.start()) / (RADIUS.end() - RADIUS.start())).max(0.0).sqrt()
}

fn tools(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let offset = vec2(EDGE, EDGE + TIME_HEIGHT + 2.0 * PAD + GAP);
    card(ctx, "werkzeuge", Align2::LEFT_TOP, offset, vec2(WIDTH, TOOLS_HEIGHT), |ui, rect| {
        let p = ui.painter().clone();
        for (k, spec) in TOOLS.iter().enumerate() {
            let place = Rect::from_min_size(rect.min + vec2(k as f32 * (TOOL.x + TOOL_GAP), 0.0), TOOL);
            let r = press(ui, place, spec.name, true);
            // Shift zeigt gleich das Werkzeug, das jetzt wirkt.
            let chosen = k == hud.effective;
            plate(ui, place, &r, chosen);
            let color = if chosen { ACCENT } else { TEXT.gamma_multiply(0.82) };
            icons::draw(
                &p,
                Rect::from_center_size(place.center_top() + vec2(0.0, 17.0), Vec2::splat(22.0)),
                Icon::Tool(spec.tool),
                color,
            );
            let key = place.center_bottom() - vec2(0.0, 7.5);
            let number = (k + 1).to_string();
            text(
                &p,
                key,
                Align2::CENTER_CENTER,
                key_name(state, &number),
                plain(9.5),
                if chosen { ACCENT } else { DIM },
            );
            if r.clicked() {
                out.push(Request::Act(Action::Tool(k)));
            }
            r.on_hover_ui(|ui| {
                ui.set_max_width(230.0);
                ui.label(egui::RichText::new(format!("{} ({})", spec.name, k + 1)).font(bold(12.5)));
                ui.label(egui::RichText::new(spec.about).color(DIM));
            });
        }
        let spec = &TOOLS[hud.effective];
        let line = rect.top() + TOOL.y + 16.0;
        text(&p, pos2(rect.left(), line), Align2::LEFT_CENTER, spec.name, bold(14.0), TEXT);
        let key = if state.pad.is_some() { "X" } else { "Shift" };
        let hint = match spec.shift {
            Some(_) if hud.effective != hud.tool => format!("{key} gedrückt"),
            // Im Flug ist Shift das Tempo.
            Some(_) if hud.flying && state.pad.is_some() => String::new(),
            Some(other) if hud.flying => format!("{}: {}", other + 1, TOOLS[other].name),
            Some(other) => format!("{key}: {}", TOOLS[other].name),
            None => String::new(),
        };
        text(&p, pos2(rect.right(), line), Align2::RIGHT_CENTER, hint, plain(11.5), DIM);
        // Was die Farben des Ausblicks heißen.
        let legend: &[_] = match spec.tool {
            Tool::Flatten => &[("Eis bleibt", outlook::ICE), ("Auffüllen", outlook::FILL), ("Abtragen", outlook::CUT)],
            Tool::Pickaxe => &[("Eis bleibt", outlook::ICE), ("Abtragen", outlook::CUT)],
            _ => &[],
        };
        let mut right = rect.right();
        for (what, c) in legend {
            let color = egui::Rgba::from_rgb(c.x, c.y, c.z).into();
            right = text(&p, pos2(right, line), Align2::RIGHT_CENTER, what, plain(11.5), color).left() - 10.0;
        }

        let slot = |k: f32| {
            let y = rect.bottom() - 24.0 * k;
            Rect::from_min_max(pos2(rect.left(), y - 22.0), pos2(rect.right(), y))
        };
        let shown = match hud.capped {
            // Die Spitzhacke schlägt schmaler, als der Regler sagt.
            Some(real) => format!("max. {}", decimal(real, 1)),
            None => radius(hud.radius),
        };
        if let Some(t) = slider(ui, slot(1.0), "Radius", radius_t(hud.radius), &shown) {
            state.sizing = true;
            if radius_at(t) != hud.radius {
                out.push(Request::Act(Action::Radius(radius_at(t))));
            }
        }
        let (low, high) = (*STRENGTH.start(), *STRENGTH.end());
        let t = (hud.strength - low) / (high - low);
        if let Some(t) = slider(ui, slot(0.0), "Stärke", t, &decimal(hud.strength, 2)) {
            let strength = ((low + t * (high - low)) * 20.0).round() / 20.0;
            if strength != hud.strength {
                out.push(Request::Act(Action::Strength(strength)));
            }
        }
    });
}

// --- Rechts: Menüs ---------------------------------------------------------------------

/// Die Leiste. Ohne Menü ist es die Hilfe.
pub const BAR: [(&str, Option<Menu>); 5] = [
    ("Zeitsprung", Some(Menu::Jump)),
    ("Welt", Some(Menu::World)),
    ("Kamera", Some(Menu::Camera)),
    ("Bild", Some(Menu::Picture)),
    ("Hilfe", None),
];

fn bar(ctx: &Context, state: &mut State) {
    let widths =
        BAR.map(|(name, _)| ctx.fonts_mut(|f| f.layout_no_wrap(name.into(), plain(13.0), TEXT).size().x) + 22.0);
    let width = widths.iter().sum::<f32>() + 4.0 * (BAR.len() - 1) as f32;
    let area = Area::new(id("leiste")).order(Order::Middle).anchor(Align2::RIGHT_TOP, vec2(-EDGE, EDGE));
    show_panel(ctx, area, |ui| {
        glass().inner_margin(5.0).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, BAR_HEIGHT), Sense::hover());
            let mut x = rect.left();
            for ((name, menu), width) in BAR.into_iter().zip(widths) {
                let place = Rect::from_min_size(pos2(x, rect.top()), vec2(width, BAR_HEIGHT));
                x += width + 4.0;
                let r = press(ui, place, name, true);
                let open = if menu.is_some() { state.menu == menu } else { state.help };
                plate(ui, place, &r, open);
                let color = if open { ACCENT } else { TEXT };
                text(ui.painter(), place.center(), Align2::CENTER_CENTER, name, plain(13.0), color);
                if r.clicked() {
                    match menu {
                        Some(_) => (state.menu, state.help) = (menu.filter(|_| !open), false),
                        None => (state.menu, state.help) = (None, !open),
                    }
                }
            }
        });
    });
}

/// Aufgeklapptes Menü mit `rows` Zeilen; `head` und `foot` stehen darüber und darunter.
fn menu(
    ctx: &Context,
    name: &str,
    width: f32,
    head: &str,
    foot: &str,
    rows: usize,
    content: impl FnOnce(&Ui, &dyn Fn(usize) -> Rect),
) {
    let note = ctx.fonts_mut(|f| f.layout(foot.into(), plain(11.5), DIM, width - 20.0));
    let below = if foot.is_empty() { 0.0 } else { note.size().y + 12.0 };
    let size = vec2(width, 26.0 + rows as f32 * ROW + below);
    let offset = vec2(-EDGE, EDGE + BAR_HEIGHT + 10.0 + GAP);
    card(ctx, name, Align2::RIGHT_TOP, offset, size, |ui, rect| {
        text(ui.painter(), rect.min + vec2(10.0, 2.0), Align2::LEFT_TOP, head, plain(11.5), DIM);
        content(ui, &|k| Rect::from_min_size(rect.min + vec2(0.0, 24.0 + k as f32 * ROW), vec2(width, ROW - 2.0)));
        ui.painter().galley(rect.left_bottom() + vec2(10.0, -note.size().y - 1.0), note, DIM);
    });
}

/// Lässt sich die Welt gerade speichern, tauschen, überspringen?
fn free(hud: &Hud) -> bool {
    hud.jump.is_none() && open(hud)
}

/// Nimmt die Welt etwas an (`Worlds::closed`)?
fn open(hud: &Hud) -> bool {
    hud.change.is_none() && !hud.gone
}

fn jump_menu(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let free = free(hud);
    let mut foot = pad::words(state, "So schnell der Rechner kann. Esc bricht ab, was bis dahin geschah, bleibt.");
    // Während eines Sprungs führt keine Zeile irgendwohin, und im kleinen Fenster steht unten schon sein Fortschritt.
    let ways = if hud.jump.is_none() { &hud.rewind[..] } else { &[] };
    let names = worlds(ways);
    if let Some(k) = ways.iter().position(|entry| entry.ends != Ends::Never) {
        let [name, age] = &names[k];
        let twin = names.iter().filter(|[other, _]| other == name).count() > 1;
        let age = if twin && !age.is_empty() { format!(" ({age})") } else { String::new() };
        foot += &format!(" „{name}“{age} gilt{}.", until(ways[k].ends).trim_start_matches(','));
    }
    let rows = JUMPS.len() + ways.len().max(1);
    // Mit Welten darin steht rechts noch, wie alt sie sind.
    let width = if ways.is_empty() { MENU_WIDTH } else { WORLDS_WIDTH };
    menu(ctx, "menü sprung", width, "Die Insel altern lassen", &foot, rows, |ui, place| {
        if ways.is_empty() {
            row(ui, place(JUMPS.len()), "Zurück vor den Sprung", "", false, false);
        }
        for (k, entry) in ways.iter().enumerate() {
            if world_row(ui, place(JUMPS.len() + k), &entry.way, &names[k], free) {
                out.push(Request::Act(Action::Rewind(entry.way)));
                state.menu = None;
            }
        }
        for (k, jump) in JUMPS.iter().enumerate() {
            if row(ui, place(k), &format!("+{} Jahre", years(*jump)), "", free, false) {
                out.push(Request::Act(Action::Jump(*jump)));
                state.menu = None;
            }
        }
    });
}

fn world_menu(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let head = hud.seed.map_or("Geladener Spielstand".into(), |s| format!("Insel {s}"));
    let free = free(hud);
    let foot = "Es gibt einen Spielstand; Speichern ersetzt ihn.";
    menu(ctx, "menü welt", MENU_WIDTH, &head, foot, 4, |ui, place| {
        let entries =
            [("Speichern", "F5", Action::Save), ("Laden", "F9", Action::Load), ("Neue Insel", "", Action::NewIsland)];
        for (k, (name, key, action)) in entries.into_iter().enumerate() {
            if row(ui, place(k), name, key_name(state, key), free, false) {
                out.push(Request::Act(action));
                state.menu = None;
            }
        }
        if row(ui, place(3), "Spiel beenden", key_name(state, "Esc"), true, false) {
            (state.menu, state.leaving) = (None, true);
        }
    });
}

fn camera_menu(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let foot = match (hud.flying, state.pad) {
        (false, _) => "",
        (true, None) => "W A S D fliegen, Q E tiefer und höher, Shift schnell.",
        (true, Some(_)) => "Linker Stick fliegt, Steuerkreuz tiefer und höher, X schnell.",
    };
    menu(ctx, "menü kamera", MENU_WIDTH, "Ansichten", foot, 6, |ui, place| {
        for (k, name) in crate::camera::NAMES.into_iter().enumerate() {
            if row(ui, place(k), name, key_name(state, &format!("F{}", k + 1)), true, false) {
                out.push(Request::Act(Action::View(k)));
                state.menu = None;
            }
        }
        let marks = [
            (if hud.marked { "Gemerkter Blick" } else { "Blick merken" }, "F4", Action::Recall, true),
            ("Neu merken", "Shift F4", Action::Mark, hud.marked),
        ];
        for (k, (name, key, action, enabled)) in marks.into_iter().enumerate() {
            if row(ui, place(3 + k), name, key_name(state, key), enabled, false) {
                out.push(Request::Act(action));
                state.menu = None;
            }
        }
        if row(ui, place(5), "Freier Flug", key_name(state, "F"), true, hud.flying) {
            out.push(Request::Act(Action::Fly));
        }
    });
}

fn picture_menu(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let rows = 5 + usize::from(state.full.is_some());
    menu(ctx, "menü bild", MENU_WIDTH, "Was zu sehen ist", "", rows, |ui, place| {
        let entries = [
            ("Anderes Licht", "L", Action::Mood, false),
            ("Anderer Wind", "G", Action::Wind, false),
            ("Pinselring", "B", Action::Rim, hud.rim),
            ("Zwischenbilder", "I", Action::Between, hud.extra.is_some()),
        ];
        for (k, (name, key, action, on)) in entries.into_iter().enumerate() {
            if row(ui, place(k), name, key_name(state, key), true, on) {
                out.push(Request::Act(action));
            }
        }
        if let Some(on) = state.full
            && row(ui, place(4), "Vollbild", key_name(state, "F11"), true, on)
        {
            out.push(Request::Fullscreen);
        }
        let back = if state.pad.is_some() { "zurück mit B" } else { "Tab" };
        if row(ui, place(rows - 1), "Nur zuschauen", back, true, false) {
            state.hide(true);
        }
    });
}

const KEYS: [(&str, &str); 16] = [
    ("Linke Maustaste", "formen"),
    ("Shift", "Anheben wird Absenken"),
    ("1 bis 6", "Werkzeug"),
    ("[  ]  Alt+Mausrad", "Radius"),
    ("Leertaste", "Zeitraffer an, aus"),
    (",  .", "langsamer, schneller"),
    ("Rechte Maustaste", "drehen (auch Strg+Klick)"),
    ("Mausrad  +  −", "Zoom"),
    ("W A S D", "bewegen"),
    ("F1  F2  F3  F4", "Diorama, Tal, Nah, gemerkt"),
    ("F", "freier Flug (Q E Höhe)"),
    ("F5  F9", "speichern, laden"),
    if cfg!(target_os = "macos") { ("Tab", "zuschauen") } else { ("Tab  F11", "zuschauen, Vollbild") },
    ("L  G  B  I", "Licht, Wind, Ring, Zwischenbild"),
    ("H", "diese Hilfe"),
    ("Esc", "zurück, abbrechen, beenden"),
];

fn help(ctx: &Context, hud: &Hud, state: &mut State) {
    let foot = if hud.extra.is_some() { 36.0 } else { 22.0 };
    let rows = if state.pad.is_some() { pad::HELP.len() } else { KEYS.len() };
    let size = vec2(330.0, 30.0 + rows as f32 * 19.5 + foot);
    let offset = vec2(-EDGE, EDGE + BAR_HEIGHT + 10.0 + GAP);
    card(ctx, "hilfe", Align2::RIGHT_TOP, offset, size, |ui, rect| {
        let p = ui.painter().clone();
        text(&p, rect.min, Align2::LEFT_TOP, "Bedienung", bold(14.0), TEXT);
        let close = Rect::from_min_size(rect.right_top() + vec2(-24.0, -4.0), Vec2::splat(24.0));
        let r = press(ui, close, "hilfe zu", true);
        plate(ui, close, &r, false);
        text(&p, close.center(), Align2::CENTER_CENTER, "×", plain(17.0), DIM);
        state.help = !r.clicked();
        let line = |k: usize| rect.top() + 38.0 + k as f32 * 19.5;
        for (k, row) in pad::HELP.into_iter().enumerate().filter(|_| state.pad.is_some()) {
            pad::help_row(&p, pos2(rect.left(), line(k)), 112.0, row);
        }
        for (k, (key, what)) in KEYS.iter().enumerate().filter(|_| state.pad.is_none()) {
            let y = line(k);
            text(&p, pos2(rect.left(), y), Align2::LEFT_CENTER, key, plain(12.5), ACCENT);
            text(&p, pos2(rect.left() + 142.0, y), Align2::LEFT_CENTER, what, plain(12.5), TEXT);
        }
        let foot = |rise: f32, what| {
            let at = rect.left_bottom() - vec2(0.0, rise);
            text(&p, at, Align2::LEFT_BOTTOM, what, plain(11.0), DIM);
        };
        let pictures = hud.extra.map(|extra| match extra {
            Ok(e) => format!("Zwischenbilder: gezeigt {}/s, Bedienung rund {} ms später", e.shown, e.later),
            Err(why) => format!("Keine Zwischenbilder: {why}"),
        });
        foot(if pictures.is_some() { 14.0 } else { 0.0 }, format!("{} ms je Bild", decimal(state.frame_ms, 1)));
        if let Some(what) = pictures {
            foot(0.0, what);
        }
    });
}

// --- Unten: Meldungen ------------------------------------------------------------------

/// Text in einer flachen Karte unten in der Mitte, `rise` über dem Rand. Fängt keine Maus.
fn banner(ctx: &Context, name: &str, rise: f32, what: &str, color: Color32) {
    let screen = ctx.content_rect();
    // Mittig links von `right`: der Text und die Fläche samt Rand.
    let fit = |right: f32| {
        let margin = vec2(15.0, 9.0);
        let room = right - screen.left() - 2.0 * (EDGE + margin.x);
        let galley = ctx.fonts_mut(|f| f.layout(what.into(), plain(13.0), color, room.min(520.0)));
        let size = galley.size() + 2.0 * margin;
        let place =
            Align2::CENTER_BOTTOM.anchor_size(pos2(0.5 * (screen.left() + right), screen.bottom() - rise), size);
        (galley, place)
    };
    let (mut galley, mut place) = fit(screen.right());
    // Im kleinsten Fenster reichen Hilfe und Menüs bis hierher: Dann steht sie links daneben.
    let panels = ctx.data(|d| d.get_temp::<super::Panels>(shown())).unwrap_or_default();
    if let Some(panel) = panels.places.iter().find(|p| p.intersects(place)) {
        (galley, place) = fit(panel.left());
    }
    let area = Area::new(id(name)).order(Order::Middle).interactable(false);
    area.anchor(Align2::CENTER_BOTTOM, vec2(place.center().x - screen.center().x, -rise)).show(ctx, |ui| {
        glass().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min, galley, color);
        });
    });
}

fn messages(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    // Eine Frage steht auch da, wenn die Oberfläche aus ist.
    let shown = !state.hidden || state.surface() == super::Surface::Question;
    let mut rise = EDGE + if shown { pad::bar(ctx, hud, state) } else { 0.0 };
    if let Some(jump) = hud.jump {
        card(ctx, "sprung", Align2::CENTER_BOTTOM, vec2(0.0, -rise), vec2(390.0, 28.0), |ui, rect| {
            let p = ui.painter().clone();
            let what = format!("+{} Jahre", years(jump.years));
            text(&p, rect.left_center(), Align2::LEFT_CENTER, what, bold(13.0), TEXT);
            let y = rect.center().y;
            let (from, to) = (rect.left() + 118.0, rect.right() - 142.0);
            let bar = |to: f32| Rect::from_min_max(pos2(from, y - 2.5), pos2(to, y + 2.5));
            p.rect_filled(bar(to), 2, TRACK);
            p.rect_filled(bar(from + jump.share * (to - from)), 2, ACCENT);
            let percent = format!("{:.0} %", jump.share * 100.0);
            text(&p, pos2(to + 44.0, y), Align2::RIGHT_CENTER, percent, plain(12.5), DIM);
            let stop = Rect::from_min_max(pos2(rect.right() - 90.0, rect.top()), rect.max);
            let r = press(ui, stop, "Abbrechen", !jump.ending);
            let (what, color) = if jump.ending { ("bricht ab …", DIM) } else { ("Abbrechen", TEXT) };
            p.rect_filled(stop, 7, if r.hovered() && !jump.ending { TRACK } else { HOVER });
            text(&p, stop.center(), Align2::CENTER_CENTER, what, plain(12.5), color);
            if r.clicked() {
                out.push(Request::Act(Action::CancelJump));
            }
        });
        rise += 28.0 + 2.0 * PAD + GAP;
    }
    if let Some(what) = hud.change {
        banner(ctx, "tausch", rise, &format!("{what} …"), ACCENT);
        rise += 33.0 + GAP;
    }
    if let Some(e) = &hud.failed {
        banner(ctx, "ausfall", rise, &format!("Es entsteht kein neuer Stand mehr: {e}"), ALARM);
        rise += 33.0 + GAP;
    }
    // Auch danach will er lesen, ob F5 gelang.
    let now = ctx.input(|i| i.time);
    if std::mem::replace(&mut state.tool, hud.tool) != hud.tool {
        state.picked = Some(now);
    }
    if let Some(n) = hud.notice.as_ref().filter(|n| n.error || !state.hidden) {
        banner(ctx, "meldung", rise, &pad::words(state, &n.text), if n.error { ALARM } else { TEXT });
    } else if state.pad.is_some() {
        // Den Satz am Knopf liest nur, wer mit der Maus darauf zeigt.
        if state.surface() == super::Surface::World && !state.hidden && state.picked.is_some_and(|t| now - t < ABOUT) {
            banner(ctx, "werkzeug", rise, TOOLS[hud.tool].about, DIM);
        }
    } else if !state.used && !state.hidden && hud.change.is_none() && hud.jump.is_none() && hud.failed.is_none() {
        let hint = "Links formen · rechts drehen · Leertaste Zeitraffer · H Hilfe";
        banner(ctx, "hinweis", rise, hint, DIM);
    }
}

fn loading(ctx: &Context, hud: &Hud, state: &State) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let at = ctx.content_rect().center() + vec2(0.0, 56.0);
    match &hud.failed {
        None => _ = text(&p, at, Align2::CENTER_TOP, "Die Insel entsteht …", plain(14.0), DIM),
        Some(e) => {
            let end = pad::words(state, "Esc beendet das Spiel.");
            let galley = p.layout(format!("Fehler: {e}\n\n{end}"), plain(14.0), ALARM, 560.0);
            p.galley(at - vec2(0.5 * galley.size().x, 0.0), galley, ALARM);
        }
    }
}

fn leave(ctx: &Context, hud: &Hud, state: &mut State, out: &mut Vec<Request>) {
    let frame = glass().inner_margin(18.0);
    egui::Modal::new(id("beenden")).frame(frame).backdrop_color(Color32::from_black_alpha(90)).show(ctx, |ui| {
        // Wer nicht speichert, verliert trotzdem nichts (`Worlds::exit`). Klänge es anders, ersetzte er mit einer Insel,
        // an der ihm nichts liegt, seinen Spielstand.
        let what = match (hud.change, hud.jump) {
            _ if hud.gone => "Die Simulation ist ausgefallen. Was seit der letzten Sicherung geschah, ist verloren.",
            (Some(_), _) => "Speichern geht erst wieder, wenn die andere Welt da ist.",
            (_, Some(_)) if hud.unguarded => {
                "Speichern bricht den Zeitsprung ab. Ohne Speichern ist verloren, was seit dem letzten gelungenen Speichern geschah."
            }
            (_, Some(jump)) if jump.bare => {
                "Beides bricht den Zeitsprung ab und sichert die Welt mitten daraus. Die Welt davor gibt es nicht mehr."
            }
            (_, Some(jump)) if jump.struck => {
                "Beides bricht den Zeitsprung ab. Ohne Speichern liegt beim nächsten Start die Welt mitten daraus im Menü \
                 Zeitsprung. Die davor bleibt nur, wenn sie im Spielstand steht und du nicht speicherst."
            }
            _ if hud.unguarded => "Ohne Speichern ist verloren, was seit dem letzten gelungenen Speichern geschah.",
            (_, Some(_)) => {
                "Speichern bricht den Zeitsprung ab, die Welt davor ist dann fort. Ohne Speichern liegt sie beim nächsten \
                 Start im Menü Zeitsprung, falls sie verändert war und nicht im Spielstand steht."
            }
            _ if hud.rewind.iter().any(|entry| entry.ends == Ends::Quitting) => {
                "Ohne Speichern liegt eine veränderte Welt beim nächsten Start im Menü Zeitsprung. Der Stand vor dem letzten \
                 Sprung bleibt nur, wenn er im Spielstand steht und du nicht speicherst."
            }
            _ => "Ohne Speichern liegt eine veränderte Welt beim nächsten Start im Menü Zeitsprung.",
        };
        let p = ui.painter().clone();
        let galley = p.layout(what.into(), plain(13.0), DIM, 330.0);
        let (rect, _) = ui.allocate_exact_size(vec2(330.0, galley.size().y + 72.0), Sense::hover());
        text(&p, rect.min, Align2::LEFT_TOP, "Spiel beenden?", bold(17.0), TEXT);
        p.galley(rect.min + vec2(0.0, 28.0), galley, DIM);
        let mut x = rect.right();
        let buttons = [("Speichern und beenden", 164.0, true), ("Beenden", 78.0, false), ("Zurück", 72.0, false)];
        for (k, (name, width, main)) in buttons.into_iter().enumerate() {
            let place = Rect::from_min_max(pos2(x - width, rect.bottom() - 32.0), pos2(x, rect.bottom()));
            x -= width + GAP;
            let free = !main || open(hud);
            let r = press(ui, place, name, free);
            let (fill, ink) = match (main, free) {
                (true, true) => (ACCENT, Color32::from_rgb(14, 22, 30)),
                (true, false) => (HOVER, DIM),
                _ => (HOVER, TEXT),
            };
            p.rect_filled(
                place,
                7,
                if r.hovered() && free { fill.gamma_multiply(if main { 0.85 } else { 1.8 }) } else { fill },
            );
            text(&p, place.center(), Align2::CENTER_CENTER, name, plain(13.0), ink);
            if r.clicked() {
                state.leaving = false;
                out.extend([Some(true), Some(false), None][k].map(|save| Request::Act(Action::Leave(save))));
            }
        }
    });
    take_all(ctx);
}

/// Eine Frage verdunkelt alles und nimmt jeden Klick, auch noch in dem Bild, das sie schließt.
fn take_all(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<super::Panels>(shown()).places.push(Rect::EVERYTHING));
}

/// Eine Welt ginge verloren: Der Spieler sagt, ob und welche. Vorher (`ready`) nimmt sie keine Antwort.
fn choose(ctx: &Context, hud: &Hud, state: &State, choice: &Choice, ready: bool, out: &mut Vec<Request>) {
    let frame = glass().inner_margin(18.0);
    egui::Modal::new(id("wahl")).frame(frame).backdrop_color(Color32::from_black_alpha(90)).show(ctx, |ui| {
        let p = ui.painter().clone();
        let galley = p.layout(pad::words(state, &choice.text), plain(13.0), DIM, WORLDS_WIDTH);
        let top = 28.0 + galley.size().y + 12.0;
        let size = vec2(WORLDS_WIDTH, top + choice.rows.len() as f32 * ROW + 40.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        text(&p, rect.min, Align2::LEFT_TOP, choice.title, bold(17.0), TEXT);
        p.galley(rect.min + vec2(0.0, 28.0), galley, DIM);
        // Die Nummern gleicher Namen sind die im Menü, sonst gäbe er die falsche her.
        let names = worlds(&hud.rewind);
        for (k, line) in choice.rows.iter().enumerate() {
            let on = hud.rewind.iter().position(|entry| Yield::World(entry.way) == line.1);
            let name = on.map_or([pad::words(state, &line.0), String::new()], |on| names[on].clone());
            let place = Rect::from_min_size(rect.min + vec2(0.0, top + k as f32 * ROW), vec2(WORLDS_WIDTH, ROW - 2.0));
            p.rect_filled(place, 7, HOVER);
            if world_row(ui, place, line, &name, ready) {
                out.push(Request::Act(Action::Yield(line.1)));
            }
        }
        let place = Rect::from_min_max(rect.max - vec2(92.0, 32.0), rect.max);
        p.rect_filled(place, 7, ACCENT);
        if press(ui, place, "Abbrechen", ready).clicked() {
            out.push(Request::Act(Action::Yield(Yield::Nothing)));
        }
        text(&p, place.center(), Align2::CENTER_CENTER, "Abbrechen", plain(13.0), Color32::from_rgb(14, 22, 30));
    });
    take_all(ctx);
}
