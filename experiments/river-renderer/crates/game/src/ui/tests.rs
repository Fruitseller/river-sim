//! Die Oberfläche ohne Fenster und GPU: Sie bekommt dieselben Aufrufe wie im Spiel.

use renderer::between::Why;
use renderer::pace::Lack;

use super::panels::CHOICE_REST;
use super::*;
use crate::game::Leap;
use crate::notice::{Extra, Notice, lack};
use crate::tools::TOOLS;
use crate::worlds::{Ends, Entry, Way};

/// Fenster in logischen Pixeln (das kleinste, ein Notebook, ein großer Schirm) und Skalierung.
const WINDOWS: [([f32; 2], f32); 5] = [
    ([760.0, 520.0], 1.0),
    ([1280.0, 720.0], 1.0),
    ([1280.0, 720.0], 1.5),
    ([3008.0, 1630.0], 2.0),
    ([760.0, 520.0], 2.0),
];

/// Maus, Controller, Controller mit gehaltenem LT.
const PADS: [Option<bool>; 3] = [None, Some(false), Some(true)];

const PANELS: [&str; 11] = [
    "zeit",
    "werkzeuge",
    "leiste",
    "menü sprung",
    "menü welt",
    "menü kamera",
    "menü bild",
    "hilfe",
    "sprung",
    "tausch",
    "tasten",
];

/// Breiter wird die Zeile nicht.
const EXTRA: Extra = Extra { real: 60, shown: 240, later: 88 };

/// Weshalb es keine Zwischenbilder gibt, alles, was dastehen kann.
fn lacks() -> impl Iterator<Item = &'static str> {
    use Why::*;
    let room = [Lack::Free, Lack::Screen, Lack::Locked, Lack::Load].map(|pace| lack(Room, pace));
    let other = [Unsupported, Building, Still, Stroke, Gap, Loading, Start].map(|why| lack(why, Lack::Load));
    room.into_iter().chain(other)
}

struct Bench {
    ui: Ui,
    hud: Hud,
    size: [f32; 2],
    scale: f32,
}

pub(crate) fn hud() -> Hud {
    Hud {
        ready: true,
        year: 23_456.0,
        running: false,
        settling: false,
        until: None,
        speed: 1,
        tool: 0,
        effective: 0,
        radius: 10.0,
        capped: None,
        strength: 1.0,
        stroking: false,
        flying: false,
        view: 0,
        marked: false,
        rim: true,
        jump: None,
        rewind: Vec::new(),
        choice: None,
        change: None,
        seed: Some(1337),
        notice: None,
        gone: false,
        unguarded: false,
        failed: None,
        extra: None,
    }
}

fn leap(share: f32, years: f64) -> Leap {
    Leap { years, share, ending: false, bare: false, struck: false }
}

impl Bench {
    fn new(size: [f32; 2], scale: f32) -> Bench {
        let mut b = Bench { ui: Ui::new(), hud: hud(), size, scale };
        b.settle();
        b
    }

    fn usual() -> Bench {
        Bench::new([1280.0, 720.0], 1.0)
    }

    /// So viele Sekunden vergehen, wegen der Rundung etwas mehr. Sonst steht die Uhr der Oberfläche.
    fn wait(&mut self, seconds: f64) {
        self.ui.pass(seconds);
        self.settle();
    }

    /// Aufbau ohne Bild.
    fn build(&mut self) -> Vec<Request> {
        let size = self.size.map(|s| (s * self.scale) as u32);
        self.ui.run(&self.hud, size, self.scale)
    }

    fn frame(&mut self) -> Vec<Request> {
        let wanted = self.build();
        self.ui.picture();
        wanted
    }

    /// Drücken wie im Fenster (`State::settle`): Erst holt die Oberfläche alles nach. Liefert, was
    /// sie dabei verlangt, und ob sie den Druck nimmt.
    fn press(&mut self, at: Vec2) -> (Vec<Request>, bool) {
        let mut wanted = Vec::new();
        for left in (0..16).rev() {
            if self.ui.settled() {
                break;
            }
            wanted.extend(self.build());
            assert!(left > 0, "kommt nicht zur Ruhe");
        }
        (wanted, self.ui.press(at))
    }

    /// Kurzer Klick zwischen zwei Bildern: was die Klicks davor verlangt haben, und ob dieser das
    /// Gelände formt.
    fn tap(&mut self, at: Vec2) -> (Vec<Request>, bool) {
        self.ui.pointer(Some(at));
        let (wanted, taken) = self.press(at);
        assert_eq!(self.ui.release(Some(at)), taken);
        (wanted, !taken)
    }

    /// Neue Panels stehen ab dem zweiten Bild an ihrem Platz.
    fn settle(&mut self) {
        for _ in 0..3 {
            assert_eq!(self.frame(), []);
        }
    }

    /// Was das nächste Bild schreibt und wo, umbrochen wie in diesem Fenster.
    fn texts(&mut self) -> Vec<(String, Rect)> {
        self.written().into_iter().map(|(text, r, _)| (text, r)).collect()
    }

    /// Dazu die kleinste Schrift darin.
    fn written(&mut self) -> Vec<(String, Rect, f32)> {
        let mut input = RawInput { screen_rect: Some(self.screen()), ..Default::default() };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.ui.scale);
        let (hud, state) = (&self.hud, &mut self.ui.state);
        let output = self.ui.ctx.run_ui(input, |ui| panels::show(ui.ctx(), hud, state, &mut Vec::new()));
        let mut all = Vec::new();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut all));
        all.retain(|(text, ..)| !text.is_empty());
        all
    }

    /// Das Fenster in logischen Pixeln der Oberfläche: Mit dem Controller sind es weniger.
    fn screen(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(self.size[0], self.size[1]) * self.scale / self.ui.scale)
    }

    fn pixel(&self, at: Pos2) -> Vec2 {
        Vec2::new(at.x, at.y) * self.ui.scale
    }

    fn place(&self, name: &str) -> Rect {
        self.ui.ctx.read_response(id(name)).unwrap_or_else(|| panic!("kein Knopf {name}")).rect
    }

    /// Fläche eines Panels samt Rand.
    fn panel(&self, name: &str) -> Option<Rect> {
        let id = id(name);
        let shown = self.ui.ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == id));
        self.ui.ctx.memory(|m| m.area_rect(id)).filter(|_| shown)
    }

    /// Drücken und loslassen wie im Fenster, mit einem Bild dazwischen. `None`: Der Klick gehört
    /// dem Gelände.
    fn click_at(&mut self, at: Pos2) -> Option<Vec<Request>> {
        let p = self.pixel(at);
        self.ui.pointer(Some(p));
        assert_eq!(self.frame(), []);
        let (mut all, taken) = self.press(p);
        all.extend(self.frame());
        assert_eq!(self.ui.release(Some(p)), taken, "Drücken und Loslassen gehen an denselben Besitzer");
        all.extend(self.frame());
        all.extend(self.frame());
        taken.then_some(all)
    }

    fn click(&mut self, name: &str) -> Vec<Request> {
        let at = self.place(name).center();
        self.click_at(at).unwrap_or_else(|| panic!("{name} liegt nicht auf der Oberfläche"))
    }

    fn middle(&self) -> Pos2 {
        self.screen().center()
    }
}

fn act(a: Action) -> Vec<Request> {
    vec![Request::Act(a)]
}

/// egui baut jedes Bild nur einmal auf, sonst ginge der Klick mit dem ersten Aufbau verloren.
#[test]
fn a_click_survives_a_second_pass() {
    let mut b = Bench::usual();
    let at = b.pixel(tool_place(2));
    b.ui.pointer(Some(at));
    b.frame();
    b.ui.press(at);
    b.frame();
    b.ui.release(Some(at));
    b.ui.ctx.request_discard("Test");
    assert_eq!(b.frame(), act(Action::Tool(2)));
}

/// Der Ort, den `events.rs` anklickt, ist der echte; jeder Knopf wählt sein Werkzeug.
#[test]
fn every_tool_has_its_button_at_every_scale() {
    for (size, scale) in WINDOWS {
        let mut b = Bench::new(size, scale);
        for (k, spec) in TOOLS.iter().enumerate() {
            assert!(b.place(spec.name).center().distance(tool_place(k)) < 1.0, "{} bei {scale}", spec.name);
            assert_eq!(b.click_at(tool_place(k)), Some(act(Action::Tool(k))), "{}", spec.name);
        }
        assert!(b.place("Radius").center().distance(radius_place()) < 1.0);
    }
}

/// Was auf einem Panel beginnt, kommt nie im Gelände an, auch nicht gezogen; und umgekehrt.
#[test]
fn clicks_and_drags_stay_with_their_owner() {
    for (size, scale) in WINDOWS {
        let mut b = Bench::new(size, scale);
        for name in ["zeit", "werkzeuge", "leiste"] {
            let r = b.panel(name).unwrap().shrink(1.0);
            // Auch zwischen den Knöpfen und in den Ecken.
            for at in [r.center(), r.left_top(), r.right_bottom(), r.left_center(), r.right_top(), r.left_bottom()] {
                assert!(b.click_at(at).is_some(), "{name} bei {at} lässt durch");
            }
            b.ui.state.menu = None;
            b.ui.state.help = false;
        }
        b.settle();
        let middle = b.middle() + egui::vec2(60.0, 90.0);
        assert_eq!(b.click_at(middle), None, "die Mitte gehört der Landschaft");

        // Vom Regler ins Gelände.
        let (from, to) = (b.pixel(b.place("Radius").center()), b.pixel(middle));
        assert!(b.ui.press(from));
        b.frame();
        b.ui.pointer(Some(to));
        b.frame();
        assert!(b.ui.holds() && !b.ui.over(to));
        assert!(b.ui.release(Some(to)));
        assert!(!b.ui.holds());
        b.frame();

        // Vom Gelände auf ein Panel: Der Strich endet dort, der Knopf merkt nichts.
        assert!(!b.ui.press(to));
        b.ui.pointer(None);
        b.frame();
        let tool = b.pixel(tool_place(3));
        assert!(b.ui.over(tool) && !b.ui.holds());
        assert!(!b.ui.release(Some(tool)));
        assert_eq!(b.frame(), []);
    }
}

/// Ein Strich, der auf ein Panel gerät, formt darunter nichts, und die Spitzhacke zieht ihre Linie
/// nicht darunter durch, auch wenn der Zeiger es zwischen zwei Ereignissen ganz überquert.
#[test]
fn a_stroke_never_passes_below_a_panel() {
    for scale in [1.0, 2.0] {
        let b = Bench::new([900.0, 600.0], scale);
        let size = [900.0 * scale, 600.0 * scale].map(|s| s as u32);
        let blocks = |from: [f32; 2], to: [f32; 2]| b.ui.blocks(Some(b.pixel(from.into())), b.pixel(to.into()), size);
        let middle = [450.0, 300.0];
        // Links halten, rechts dazu, dann auf 30 % / 40 % des Fensters: Dort liegt die Werkzeugkarte.
        assert!(blocks(middle, [270.0, 240.0]) && blocks([270.0, 240.0], [270.0, 240.0]));
        assert!(blocks([270.0, 240.0], middle), "der Weg zurück beginnt auf der Karte");
        let tools = b.panel("werkzeuge").unwrap();
        let bar = b.panel("leiste").unwrap();
        assert!(blocks([tools.left() - 6.0, 200.0], [tools.right() + 6.0, 200.0]), "quer über die Karte");
        assert!(blocks([bar.center().x, bar.top() - 6.0], [bar.center().x, bar.bottom() + 6.0]), "über die Leiste");
        assert!(!blocks(middle, middle) && !blocks([tools.right() + 6.0, 200.0], [890.0, 590.0]), "freie Landschaft");
        for outside in [[-3.0, 300.0], [450.0, 600.0], [901.0, 10.0]] {
            assert!(blocks(middle, outside) && blocks(outside, middle), "{outside:?} liegt nicht im Fenster");
        }
        assert!(b.ui.blocks(None, b.pixel(middle.into()), size), "von draußen herein");
        // Eine Fläche trifft die schmale Leiste auch, wenn sie oben und unten übersteht.
        let touches = |r: Rect| b.ui.touches(b.pixel(r.min), b.pixel(r.max));
        assert!(touches(bar.expand2(egui::vec2(-20.0, 30.0))));
        assert!(!touches(Rect::from_center_size(middle.into(), egui::vec2(120.0, 80.0))));
    }
}

#[test]
fn sliders_follow_the_mouse_beyond_their_ends() {
    let mut b = Bench::usual();
    for (name, low, high) in [
        ("Radius", Action::Radius(0.6), Action::Radius(30.0)),
        ("Stärke", Action::Strength(0.25), Action::Strength(3.0)),
    ] {
        let at = b.pixel(b.place(name).center());
        assert!(b.ui.press(at));
        b.frame();
        assert_eq!(b.ui.sizing(), name == "Radius");
        b.ui.pointer(Some(at - Vec2::new(400.0, 0.0)));
        assert_eq!(b.frame(), act(low));
        b.ui.pointer(Some(at + Vec2::new(700.0, 200.0)));
        assert_eq!(b.frame(), act(high));
        b.ui.release(Some(at + Vec2::new(700.0, 200.0)));
        b.frame();
        b.frame();
        b.settle();
        assert!(!b.ui.sizing());
    }
    // Jede Stelle des Reglers liefert einen Wert im erlaubten Bereich, der Griff steht still.
    for radius in [0.6, 1.2, 3.0, 10.0, 17.0, 30.0] {
        b.hud.radius = radius;
        b.frame();
        let r = b.place("Radius").shrink2(egui::vec2(9.0, 0.0));
        let t = ((radius - 0.6) / 29.4f32).sqrt();
        let at = b.pixel(Pos2::new(r.left() + t * r.width(), r.center().y));
        assert!(b.ui.press(at));
        assert_eq!(b.frame(), [], "Anfassen bei {radius} verstellt nichts");
        b.ui.release(Some(at));
        b.frame();
    }
}

/// Ein ganzer Zug in einem einzigen langen Bild gilt trotzdem dem Regler, auf dem er begann, und
/// zählt bis dorthin, wo er endet.
#[test]
fn a_fast_drag_keeps_its_slider() {
    let mut b = Bench::usual();
    let (from, to) = (b.pixel(b.place("Radius").center()), b.pixel(b.place("Stärke").right_center()));
    b.ui.pointer(Some(from));
    assert!(b.ui.press(from));
    b.ui.pointer(Some(to));
    b.ui.release(Some(to));
    b.ui.pointer(Some(Vec2::splat(400.0)));
    let all: Vec<Request> = (0..4).flat_map(|_| b.frame()).collect();
    assert!(all.iter().all(|r| matches!(r, Request::Act(Action::Radius(_)))), "{all:?}");
    assert_eq!(all.last(), act(Action::Radius(30.0)).last());
}

/// Verliert das Fenster mitten im Zug den Fokus, kommt das Loslassen ohne Ort an.
#[test]
fn a_drag_cut_short_keeps_its_value() {
    let mut b = Bench::usual();
    let at = b.pixel(b.place("Radius").center());
    assert!(b.ui.press(at));
    b.frame();
    b.ui.pointer(Some(at + Vec2::new(700.0, 0.0)));
    assert_eq!(b.frame(), act(Action::Radius(30.0)));
    b.hud.radius = 30.0;
    b.ui.release(None);
    b.settle();
}

#[test]
fn time_controls_ask_for_what_they_show() {
    let mut b = Bench::usual();
    assert_eq!(b.click("lauf"), act(Action::Run(true)));
    b.hud.running = true;
    assert_eq!(b.click("lauf"), act(Action::Run(false)));
    for (change, gone) in [(Some("Spielstand lädt"), false), (None, true)] {
        (b.hud.change, b.hud.gone) = (change, gone);
        assert_eq!(b.click("lauf"), []);
    }
    (b.hud.change, b.hud.gone) = (None, false);
    for (k, speed) in ["tempo 10", "tempo 30", "tempo 60"].into_iter().enumerate() {
        assert_eq!(b.click(speed), act(Action::Speed(k)));
    }
}

#[test]
fn menus_open_act_and_close() {
    let cases = [
        ("Zeitsprung", "+10.000 Jahre", Action::Jump(10_000.0)),
        ("Welt", "Speichern", Action::Save),
        ("Welt", "Laden", Action::Load),
        ("Welt", "Neue Insel", Action::NewIsland),
        ("Kamera", "Tal", Action::View(1)),
        ("Zeitsprung", "Zurück ins Jahr 1.200", Action::Rewind(Way(3))),
        ("Zeitsprung", "Insel 42, Jahr 500", Action::Rewind(Way(1))),
        ("Kamera", "Gemerkter Blick", Action::Recall),
        ("Kamera", "Neu merken", Action::Mark),
        ("Bild", "Anderes Licht", Action::Mood),
        ("Bild", "Anderer Wind", Action::Wind),
        ("Bild", "Pinselring", Action::Rim),
        ("Bild", "Zwischenbilder", Action::Between),
    ];
    let way = |name: &str, action| if let Action::Rewind(way) = action { Some(entry(way, name)) } else { None };
    let ways: Vec<_> = cases.iter().filter_map(|&(_, name, action)| way(name, action)).collect();
    for (menu, entry, action) in cases {
        let entry = way(entry, action).map_or(entry.into(), |entry| panels::key(&entry.way));
        let mut b = Bench::usual();
        b.hud.rewind = ways.clone();
        b.hud.marked = true;
        assert_eq!(b.click(menu), []);
        b.settle();
        assert_eq!(b.click(&entry), act(action), "{entry}");
        // Licht und Wind probiert man durch.
        assert_eq!(b.ui.state.menu, (menu == "Bild").then_some(Menu::Picture), "{menu}, {entry}");
    }
    // Ohne gemerkten Blick merkt F4 einen, und neu zu merken gibt es nichts.
    let mut b = Bench::usual();
    b.click("Kamera");
    b.settle();
    assert_eq!(b.click("Neu merken"), []);
    assert_eq!(b.click("Blick merken"), act(Action::Recall));
    // Der freie Flug lässt sein Menü offen: Darin steht, wie er geht.
    let mut b = Bench::usual();
    b.click("Kamera");
    b.settle();
    assert_eq!(b.click("Freier Flug"), act(Action::Fly));
    assert_eq!(b.ui.state.menu, Some(Menu::Camera));
}

/// Zwei Welten heißen gleich, im Menü wie in der Frage: Jeder Klick führt in die, auf die er zeigt.
#[test]
fn rows_of_one_name_lead_to_their_own_worlds() {
    // Gleich viele Stunden alt, und bis zur nächsten Minute ist es weit.
    let ago =
        |minutes: f64| std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs_f64(60.0 * minutes));
    for at in [[ago(125.5), ago(140.5)], [None, None]] {
        let mut b = Bench::usual();
        let ways = [1, 2, 3, 4].map(Way);
        let name = "Insel 1337, Jahr 0";
        b.hud.rewind = ways.iter().zip(at.iter().cycle()).map(|(&way, &at)| Entry { at, ..entry(way, name) }).collect();
        // Die Frage lässt eine aus und nennt die übrigen wie das Menü.
        let choices = [2, 3, 4].map(|way| Yield::World(Way(way)));
        let rows: Vec<_> = choices.iter().map(|&to| (name.into(), to)).collect();
        let choice = Choice { title: "Welche?", text: "Eine davon.".into(), rows };
        // Nach den Orten auf dem Schirm, nicht nach der Kennung: Die Zeilen stehen in ihrer Reihenfolge.
        let rows = |b: &mut Bench| -> Vec<Pos2> {
            let all = b.texts().into_iter().filter(|(text, _)| text.starts_with(name));
            all.map(|(_, r)| r.center()).collect()
        };
        let says = |b: &mut Bench| -> Vec<String> {
            let all = b.texts().into_iter().map(|(text, _)| text);
            all.filter(|text| text.starts_with(name) || text.starts_with("vor ")).collect()
        };
        let mut menu = Vec::new();
        for (k, &way) in ways.iter().enumerate() {
            b.click("Zeitsprung");
            b.settle();
            let at = rows(&mut b)[k];
            menu = says(&mut b);
            assert_eq!(b.click_at(at), Some(act(Action::Rewind(way))), "Zeile {k}");
            b.settle();
        }
        for (k, &answer) in choices.iter().enumerate() {
            b.hud.choice = Some(Choice { rows: choice.rows.clone(), text: choice.text.clone(), ..choice });
            b.settle();
            let (at, asks) = (rows(&mut b)[k], says(&mut b));
            assert!(menu.ends_with(&asks) && asks.len() < menu.len(), "{asks:?} heißen im Menü {menu:?}");
            b.wait(CHOICE_REST);
            assert_eq!(b.click_at(at), Some(act(Action::Yield(answer))), "Antwort {k}");
            b.hud.choice = None;
            b.settle();
        }
    }
}

/// Die Frage kommt von selbst, während der Spieler formt: Der Klick, der noch dem Gelände galt, gibt keine Welt her und sagt
/// nicht ab. Auch nicht, wenn „Beenden?“ sie eine Weile verdeckte.
#[test]
fn a_click_meant_for_the_land_answers_no_question() {
    let rows = vec![("Insel 1337, Jahr 0".into(), Yield::World(Way(3))), ("Keine".into(), Yield::Shown)];
    let choice = Choice { title: "Welche?", text: "Eine davon.".into(), rows };
    let ids = [panels::key(&choice.rows[0]), panels::key(&choice.rows[1]), "Abbrechen".into()];
    for (k, id) in ids.iter().enumerate() {
        let mut b = Bench::usual();
        b.hud.choice = Some(choice.clone());
        b.settle();
        for _ in 0..2 {
            assert_eq!(b.click(id), [], "{id}: gleich nach dem Erscheinen");
            b.wait(0.8 * CHOICE_REST);
            assert_eq!(b.click(id), [], "{id}: zu früh");
            assert_eq!(b.ui.escape(&b.hud), None, "Esc zu früh");
            b.ui.state.leaving = true;
            b.wait(CHOICE_REST);
            b.settle();
            b.ui.state.leaving = false;
            b.settle();
        }
        b.wait(CHOICE_REST);
        let answer = [Yield::World(Way(3)), Yield::Shown, Yield::Nothing][k];
        assert_eq!(b.click(id), act(Action::Yield(answer)), "{id}");
    }
}

/// Doppelt gedrückt gilt eine Antwort einmal, mit Esc wie mit der Maus: Der zweite Druck beantwortet nicht die nächste Frage
/// und formt kein Land. Und wer mit einem Klick das Fenster holt, hat noch nichts gelesen.
#[test]
fn one_answer_is_for_one_question() {
    let ask = |name: &str| {
        let rows = vec![(name.into(), Yield::World(Way(3))), ("Keine".into(), Yield::Shown)];
        Some(Choice { title: "Welche?", text: "Eine davon.".into(), rows })
    };
    for next in [ask("Insel 1337, Jahr 0"), ask("Insel 4, Jahr 9"), None] {
        let mut b = Bench::usual();
        b.hud.choice = ask("Insel 1337, Jahr 0");
        b.settle();
        b.wait(CHOICE_REST);
        assert_eq!(b.ui.escape(&b.hud), act(Action::Yield(Yield::Nothing)).pop());
        b.hud.choice = next.clone();
        if next.is_some() {
            assert_eq!(b.ui.escape(&b.hud), None, "Esc noch vor dem nächsten Bild");
            b.settle();
            assert_eq!(b.ui.escape(&b.hud), None, "{next:?}");
            b.wait(CHOICE_REST);
            assert!(b.ui.escape(&b.hud).is_some());
        }

        let mut b = Bench::usual();
        b.hud.choice = ask("Insel 1337, Jahr 0");
        b.settle();
        b.wait(CHOICE_REST);
        let at = b.place(&panels::key(&b.hud.choice.as_ref().unwrap().rows[1])).center();
        assert_eq!(b.click_at(at), Some(act(Action::Yield(Yield::Shown))));
        b.hud.choice = next.clone();
        b.settle();
        assert_eq!(b.click_at(at), Some(vec![]), "{next:?}");
        b.wait(CHOICE_REST);
        assert_eq!(b.click_at(at), next.map(|_| act(Action::Yield(Yield::Shown))));
    }

    let mut b = Bench::usual();
    b.hud.choice = ask("Insel 1337, Jahr 0");
    b.settle();
    b.wait(CHOICE_REST);
    b.ui.swallow();
    assert!(b.ui.release(Some(b.pixel(b.middle()))));
    assert_eq!(b.frame(), []);
    assert_eq!(b.click("Abbrechen"), act(Action::Yield(Yield::Nothing)));
}

/// Nach einem langen Bild kommen beide Klicks, bevor das Menü steht. Der zweite trifft seinen
/// Eintrag, statt als Strich ins Gelände zu gehen oder das Menü zu schließen.
#[test]
fn a_click_ahead_of_its_menu_waits_for_it() {
    let mut open = Bench::usual();
    open.click("Zeitsprung");
    open.settle();
    let entry = open.pixel(open.place("+10.000 Jahre").center());
    for frames in 0..3 {
        let mut b = Bench::usual();
        let menu = b.pixel(b.place("Zeitsprung").center());
        b.ui.pointer(Some(menu));
        assert_eq!(b.tap(menu), (vec![], false));
        for _ in 0..frames {
            assert_eq!(b.frame(), []);
        }
        assert_eq!(b.tap(entry), (vec![], false), "nach {frames} Bildern formt der Klick das Gelände");
        let all: Vec<Request> = (0..6).flat_map(|_| b.frame()).collect();
        assert_eq!(all, act(Action::Jump(10_000.0)), "nach {frames} Bildern");
    }
    // Steht alles, gehört das Gelände wieder sofort dem Strich.
    let mut b = Bench::usual();
    b.click("lauf");
    let middle = b.pixel(b.middle());
    assert!(!b.ui.press(middle));
}

/// Kein Strich geht verloren, nur weil die Oberfläche sich eben geändert hat oder die Bilder langsam
/// sind: Neben den Panels wirkt der erste Klick, gleich nach Tab, nach einem Menüeintrag, nach dem
/// Schließen der Hilfe und bei jeder Folge von Klicks.
#[test]
fn a_click_on_free_ground_always_counts() {
    for (size, scale) in WINDOWS {
        for frames in 0..4 {
            let ready = |prepare: &dyn Fn(&mut Bench)| {
                let mut b = Bench::new(size, scale);
                prepare(&mut b);
                (0..frames).for_each(|_| drop(b.frame()));
                b
            };
            let mut b = ready(&|b| b.ui.toggle_hidden());
            // Unten links steht nie etwas.
            let ground = b.pixel(Pos2::new(30.0, size[1] - 20.0));
            assert_eq!(b.tap(ground), (vec![], true), "{frames} Bilder nach Tab");
            let mut b = ready(&|b| (0..2).for_each(|_| b.ui.toggle_hidden()));
            assert_eq!(b.tap(ground), (vec![], true), "{frames} Bilder nach Tab, Tab");

            for (menu, entry, action) in
                [("Kamera", "Tal", Action::View(1)), ("Zeitsprung", "+100 Jahre", Action::Jump(100.0))]
            {
                let mut b = Bench::new(size, scale);
                b.click(menu);
                b.settle();
                let entry = b.pixel(b.place(entry).center());
                assert_eq!(b.tap(entry), (vec![], false));
                let mut wanted: Vec<Request> = (0..frames).flat_map(|_| b.frame()).collect();
                let (late, ground) = b.tap(ground);
                wanted.extend(late);
                assert!(ground, "{frames} Bilder nach dem Eintrag");
                wanted.extend((0..4).flat_map(|_| b.frame()));
                assert_eq!(wanted, act(action), "der Eintrag wirkt genau einmal");
            }

            let mut b = ready(&|b| {
                b.click("Hilfe");
                b.settle();
                let close = b.pixel(b.place("hilfe zu").center());
                b.tap(close);
            });
            assert_eq!(b.tap(ground), (vec![], true), "{frames} Bilder nach der Hilfe");

            // Klicks im Takt der Bilder, auch mehrere je Bild, halten sich nicht gegenseitig auf.
            let mut b = ready(&|b| b.ui.toggle_hidden());
            for _ in 0..20 {
                assert_eq!(b.tap(ground), (vec![], true), "Klicks alle {frames} Bilder");
                (0..frames).for_each(|_| assert_eq!(b.frame(), []));
            }
            assert!(b.ui.settled());
        }
    }
}

/// Die Gegenprobe: Was im Bild noch oder in Wahrheit schon ein Panel ist, bleibt der Oberfläche.
/// Sobald das Bild dort Gelände zeigt, gehört es dem Strich.
#[test]
fn no_click_falls_through_a_panel() {
    for (size, scale) in WINDOWS {
        // Tab blendet aus: Bis zum nächsten Bild steht die Karte noch da.
        let mut b = Bench::new(size, scale);
        let tool = b.pixel(tool_place(2));
        b.ui.toggle_hidden();
        assert_eq!(b.tap(tool), (vec![], false), "das Bild zeigt den Knopf noch");
        assert_eq!(b.frame(), [], "und er drückt sich nicht mehr");
        assert_eq!(b.tap(tool), (vec![], true), "das Bild zeigt Gelände");
        // Tab blendet ein: Das Panel gilt sofort.
        b.ui.toggle_hidden();
        assert_eq!(b.tap(tool), (vec![], false));
        assert_eq!((0..3).flat_map(|_| b.frame()).collect::<Vec<_>>(), act(Action::Tool(2)));

        // Doppelklick auf einen Eintrag, der sein Menü schließt.
        let mut b = Bench::new(size, scale);
        b.click("Kamera");
        b.settle();
        let entry = b.pixel(b.place("Tal").center());
        assert_eq!(b.tap(entry), (vec![], false));
        assert_eq!(b.tap(entry), (act(Action::View(1)), false), "der zweite Klick geht durch das Menü");
        assert_eq!((0..4).flat_map(|_| b.frame()).collect::<Vec<_>>(), [], "der Eintrag wirkt nur einmal");
        assert_eq!(b.tap(entry), (vec![], true));

        // Doppelklick auf einen Knopf, der „Beenden?" schließt: Das Bild, das den ersten verarbeitet,
        // zeigt die Frage noch.
        for (name, wanted) in [("Zurück", vec![]), ("Speichern und beenden", act(Action::Leave(true)))] {
            let mut b = Bench::new(size, scale);
            b.ui.escape(&b.hud);
            b.settle();
            let button = b.pixel(b.place(name).center());
            assert_eq!(b.tap(button), (vec![], false));
            assert_eq!((0..2).flat_map(|_| b.frame()).collect::<Vec<_>>(), wanted);
            assert!(!b.ui.asking());
            assert_eq!(b.tap(button), (vec![], false), "der zweite Klick auf {name} geht durch die Frage");
            assert_eq!((0..4).flat_map(|_| b.frame()).collect::<Vec<_>>(), [], "{name} wirkt nur einmal");
            b.wait(CHOICE_REST);
            assert_eq!(b.tap(button), (vec![], true), "das Bild zeigt Gelände");
        }

        // Der Zeitsprung bringt sein eigenes Panel mit: Der Klick gilt schon ihm.
        let mut b = Bench::new(size, scale);
        b.hud.jump = Some(leap(0.4, 100.0));
        b.settle();
        let cancel = b.pixel(b.place("Abbrechen").center());
        let mut b = Bench::new(size, scale);
        b.click("Zeitsprung");
        b.settle();
        let entry = b.pixel(b.place("+100 Jahre").center());
        b.tap(entry);
        let asked = (0..16).find_map(|_| b.build().pop());
        assert_eq!(asked, Some(Request::Act(Action::Jump(100.0))));
        b.hud.jump = Some(leap(0.0, 100.0));
        assert_eq!(b.tap(cancel), (vec![], false));
        assert_eq!((0..3).flat_map(|_| b.frame()).collect::<Vec<_>>(), act(Action::CancelJump));
    }
}

/// Der Klick neben ein offenes Menü schließt es und formt nichts, erst der nächste.
#[test]
fn a_click_beside_a_menu_only_closes_it() {
    let mut b = Bench::usual();
    b.click("Welt");
    b.settle();
    let middle = b.middle();
    assert_eq!(b.click_at(middle), Some(vec![]));
    assert!(b.ui.state.menu.is_none());
    assert_eq!(b.click_at(middle), None);
}

#[test]
fn nothing_else_starts_during_a_jump() {
    let mut b = Bench::usual();
    b.hud.jump = Some(leap(0.4, 10_000.0));
    b.settle();
    b.click("Zeitsprung");
    b.settle();
    assert_eq!(b.click("+100 Jahre"), []);
    b.click("Welt");
    b.settle();
    assert_eq!(b.click("Neue Insel"), []);
    assert_eq!(b.click("Abbrechen"), act(Action::CancelJump));
    b.hud.jump = Some(Leap { ending: true, ..leap(0.4, 10_000.0) });
    assert_eq!(b.click("Abbrechen"), []);
}

#[test]
fn closing_the_window_asks_first() {
    let mut b = Bench::usual();
    // Hilfe, ein Zeitsprung und die ausgeblendete Oberfläche halten die Frage nicht auf.
    b.click("Hilfe");
    b.hud.jump = Some(leap(0.4, 100.0));
    assert_eq!(b.ui.close(&b.hud), None);
    assert!(b.ui.asking() && !b.ui.state.help);
    b.settle();
    assert_eq!(b.click("Zurück"), []);
    assert!(!b.ui.asking());
    b.hud.jump = None;
    b.ui.toggle_hidden();
    assert_eq!(b.ui.close(&b.hud), None);
    b.settle();
    // Noch einmal schließen ist keine Antwort.
    assert_eq!(b.ui.close(&b.hud), None);
    assert!(b.ui.asking());
    b.settle();
    assert_eq!(b.click("Speichern und beenden"), act(Action::Leave(true)));
    // Ohne Welt gibt es nichts zu verlieren.
    b.hud.ready = false;
    assert_eq!(b.ui.close(&b.hud), Some(Request::Quit));
}

/// Die Frage verspricht die Welt im Menü Zeitsprung nur, wenn das Spiel sie sichert.
#[test]
fn the_question_promises_only_what_is_kept() {
    for (unguarded, jumps) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut b = Bench::usual();
        b.hud.unguarded = unguarded;
        b.hud.jump = jumps.then(|| leap(0.4, 100.0));
        b.ui.close(&b.hud);
        b.settle();
        let says = b.texts().into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" ");
        assert_eq!(says.contains("im Menü"), !unguarded, "{says}");
        assert_eq!(says.contains("ist verloren"), unguarded, "{says}");
        assert_eq!(says.contains("bricht den Zeitsprung ab"), jumps, "{says}");
    }
}

#[test]
fn escape_leads_back_step_by_step() {
    let mut b = Bench::usual();
    b.click("Hilfe");
    assert!(b.ui.state.help);
    b.hud.jump = Some(leap(0.4, 100.0));
    assert_eq!(b.ui.escape(&b.hud), None);
    assert!(!b.ui.state.help);
    assert_eq!(b.ui.escape(&b.hud), Some(Request::Act(Action::CancelJump)));
    b.hud.jump = None;
    assert_eq!(b.ui.escape(&b.hud), None);
    assert!(b.ui.asking());
    b.settle();
    // Die Frage hält jeden Klick auf, auch den daneben.
    for at in [Pos2::new(700.0, 650.0), tool_place(2)] {
        assert_eq!(b.click_at(at), Some(vec![]));
        assert!(b.ui.asking());
    }
    assert_eq!(b.click("Zurück"), []);
    assert!(!b.ui.asking());
    for (name, saves) in [("Beenden", false), ("Speichern und beenden", true)] {
        b.ui.escape(&b.hud);
        b.settle();
        assert_eq!(b.click(name), act(Action::Leave(saves)));
    }
    // Während die Welt getauscht wird, lässt sie sich nicht speichern.
    b.hud.change = Some("Neue Insel entsteht");
    b.ui.escape(&b.hud);
    b.settle();
    assert_eq!(b.click("Speichern und beenden"), []);
    assert!(b.ui.asking());
    assert_eq!(b.click("Beenden"), act(Action::Leave(false)));
    b.hud.change = None;
    b.hud.gone = true;
    b.ui.escape(&b.hud);
    b.settle();
    assert_eq!(b.click("Speichern und beenden"), []);
    assert_eq!(b.click("Beenden"), act(Action::Leave(false)));
    b.hud.gone = false;
    // Ohne Welt gibt es nichts zu verlieren.
    b.hud.ready = false;
    assert_eq!(b.ui.escape(&b.hud), Some(Request::Quit));
}

/// Die Frage nach dem Beenden droht nur mit Verlust, wo es einen gibt, und ihr Text läuft nicht in die Knöpfe.
#[test]
fn the_last_question_tells_where_the_world_goes() {
    for (what, menu, lost, says) in [
        ("Ruhe", true, false, "beim nächsten Start im Menü Zeitsprung."),
        ("nach einem Sprung", true, false, "bleibt nur, wenn er im Spielstand steht und du nicht speicherst."),
        (
            "Sprung",
            true,
            false,
            "die Welt davor ist dann fort. Ohne Speichern liegt sie beim nächsten Start im Menü Zeitsprung",
        ),
        ("Strich darin", true, false, "die Welt mitten daraus im Menü Zeitsprung"),
        ("Sprung ohne Weg zurück", false, false, "Die Welt davor gibt es nicht mehr."),
        ("Tausch", false, false, "wenn die andere Welt da ist"),
        ("aus", false, true, "ausgefallen"),
    ] {
        let mut b = Bench::usual();
        b.hud.rewind = vec![entry(Way(u32::from(what == "nach einem Sprung")), "Zurück ins Jahr 0")];
        let (bare, struck) = (what == "Sprung ohne Weg zurück", what == "Strich darin");
        b.hud.jump = (what == "Sprung" || bare || struck).then(|| Leap { bare, struck, ..leap(0.4, 1000.0) });
        b.hud.change = (what == "Tausch").then_some("Spielstand lädt");
        b.hud.gone = what == "aus";
        b.ui.state.leaving = true;
        b.settle();
        let card = b.panel("beenden").unwrap();
        let mut all = b.texts();
        all.retain(|(_, r)| card.contains_rect(*r));
        for name in ["Spiel beenden?", "Speichern und beenden", "Beenden", "Zurück"] {
            assert!(all.iter().any(|(text, _)| text == name), "{what}: „{name}“ fehlt in {all:?}");
        }
        assert!(all.iter().any(|(text, _)| text.contains(says)), "{what}: {all:?}");
        assert_eq!(all.iter().any(|(text, _)| text.contains("im Menü Zeitsprung")), menu, "{what}: {all:?}");
        assert_eq!(all.iter().any(|(text, _)| text.contains("verloren")), lost, "{what}: {all:?}");
        for (k, (text, r)) in all.iter().enumerate() {
            let below = all[k + 1..].iter().find(|(_, o)| r.shrink(1.5).intersects(*o));
            assert!(below.is_none(), "{what}: „{text}“ auf {below:?}");
        }
    }
}

/// Tab räumt das Bild leer; Fehler und laufende Vorgänge bleiben stehen.
#[test]
fn hidden_means_the_whole_picture_is_ground() {
    let mut b = Bench::usual();
    b.ui.toggle_hidden();
    assert!(b.ui.hidden());
    b.hud.notice = Some(Notice { text: "Gespeichert".into(), error: false });
    b.settle();
    assert_eq!(b.click_at(tool_place(0)), None);
    assert!(["zeit", "werkzeuge", "leiste", "meldung"].iter().all(|p| b.panel(p).is_none()));
    b.hud.notice = Some(Notice { text: "Platte voll".into(), error: true });
    b.settle();
    assert!(b.panel("meldung").is_some());
    // H holt die Oberfläche zurück.
    b.ui.toggle_help();
    b.settle();
    assert!(!b.ui.hidden() && b.ui.state.help && b.panel("werkzeuge").is_some());
}

/// Nichts ragt aus dem Fenster, nichts verdeckt etwas anderes.
#[test]
fn panels_fit_side_by_side() {
    for (size, scale) in WINDOWS {
        let menus = [None, Some(Menu::Jump), Some(Menu::World), Some(Menu::Camera), Some(Menu::Picture)];
        let cases = menus.into_iter().flat_map(|m| [(m, false), (m, true)]);
        for ((open, changing), pad) in cases.flat_map(|c| PADS.map(|pad| (c, pad))) {
            let mut b = Bench::new(size, scale);
            b.ui.pad(pad);
            b.hud.year = 1_234_567.0;
            // Beides zugleich gibt es nicht (`Worlds::go`).
            if changing {
                b.hud.change = Some("Neue Insel entsteht");
            } else {
                b.hud.jump = Some(leap(0.5, 100_000.0));
            }
            b.hud.flying = true;
            b.ui.full(Some(true));
            (b.ui.state.menu, b.ui.state.help) = (open, open.is_none());
            b.settle();
            let screen = b.screen();
            let all: Vec<(&str, Rect)> = PANELS.iter().filter_map(|n| Some((*n, b.panel(n)?))).collect();
            assert_eq!(all.len(), 5 + usize::from(pad.is_some() && open.is_some()), "{size:?} {open:?}: {all:?}");
            for (k, (name, r)) in all.iter().enumerate() {
                assert!(screen.contains_rect(*r), "{name} ragt hinaus: {r} in {screen}");
                for (other, o) in &all[k + 1..] {
                    assert!(!r.intersects(*o), "{size:?}: {name} {r} verdeckt {other} {o}");
                }
            }
        }
    }
}

fn collect(shape: &egui::Shape, out: &mut String) {
    match shape {
        egui::Shape::Text(t) => out.push_str(t.galley.text()),
        egui::Shape::Vec(all) => all.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

/// Ein Jahr steht erst da, wenn es feststeht, und „angehalten“ erst, wenn das Bild fertig ist.
#[test]
fn the_time_card_names_only_a_certain_year() {
    let ctx = Context::default();
    panels::style(&ctx);
    for (settling, until, want) in
        [(true, None, "läuft aus"), (true, Some(23_796.0), "läuft bis Jahr 23.796"), (false, None, "angehalten")]
    {
        let hud = Hud { settling, until, ..hud() };
        let mut state = State { used: true, frame_ms: 16.7, ..State::default() };
        let mut seen = String::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                panels::show(ui.ctx(), &hud, &mut state, &mut Vec::new());
            });
            seen.clear();
            output.shapes.iter().for_each(|s| collect(&s.shape, &mut seen));
            output.textures_delta.clear();
        }
        let all = ["läuft aus", "läuft bis Jahr", "angehalten"];
        let shown: Vec<_> = all.into_iter().filter(|w| seen.contains(w)).collect();
        assert!(seen.contains(want) && shown.len() == 1, "{want}: {shown:?}");
    }
}

/// Die eingebettete Schrift ist gekürzt: Was sie nicht kennt, stünde als Kästchen da.
#[test]
fn the_font_knows_every_letter() {
    let ctx = Context::default();
    panels::style(&ctx);
    let mut seen = String::new();
    let menus = [None, Some(Menu::Jump), Some(Menu::World), Some(Menu::Camera), Some(Menu::Picture)];
    for ((k, menu), pad) in menus.into_iter().enumerate().flat_map(|m| PADS.map(|pad| (m, pad))) {
        let leaving = k == 0;
        let mut state = State { menu, help: k == 0, leaving, used: k == 1, frame_ms: 16.7, pad, ..State::default() };
        let mut hud = hud();
        (hud.flying, hud.running, hud.settling) = (true, k == 0, k == 1);
        hud.until = (k == 1).then_some(23_796.0);
        hud.jump = (k > 1).then(|| Leap { ending: k == 3, ..leap(0.5, 100_000.0) });
        hud.capped = (k == 1).then_some(0.5);
        hud.extra = Some(Ok(EXTRA));
        hud.change = (k == 1).then_some("Neue Insel entsteht");
        hud.failed = (k == 2).then(|| "Größe 64×64 … „Übernahme“ −5 °C".into());
        (hud.tool, hud.effective) = (k, k);
        for _ in 0..3 {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                panels::show(ui.ctx(), &hud, &mut state, &mut Vec::new());
            });
            output.shapes.iter().for_each(|s| collect(&s.shape, &mut seen));
            output.textures_delta.clear();
        }
    }
    seen.extend(TOOLS.iter().map(|t| t.about));
    seen += &EXTRA.text();
    seen.extend(lacks());
    assert!(
        ["Anheben", "Bedienung rund 88 ms später", "Zeitsprung", "Spiel beenden?", "bricht ab"]
            .iter()
            .all(|w| seen.contains(w))
    );
    let font = egui::FontId::proportional(13.0);
    let missing: std::collections::BTreeSet<char> =
        ctx.fonts_mut(|f| seen.chars().filter(|c| *c != '\n' && !f.has_glyph(&font, *c)).collect());
    assert!(missing.is_empty(), "fehlt in der Schrift: {missing:?}");
}

/// Nennt der Text etwas, das es am Controller nicht gibt?
fn names_a_key(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|word| {
        // Auch „F{}“, wo die Zahl erst eingesetzt wird.
        let number = word.strip_prefix('F').is_some_and(|n| n.is_empty() || n.parse::<u8>().is_ok());
        number || ["Esc", "Tab", "Shift", "Strg", "Leertaste", "Klick", "Mausrad", "Maustaste"].contains(&word)
    })
}

/// Meldungen und Fragen schreibt das Spiel für die Tastatur. Mit dem Controller nennen sie, was es dort gibt.
#[test]
fn messages_name_what_the_controller_has() {
    let source = [include_str!("../game.rs"), include_str!("../worlds.rs"), include_str!("../journal.rs")];
    let mut seen = 0;
    for line in source.iter().flat_map(|s| s.split("\n#[cfg(test)]").next().unwrap().lines()) {
        // Nur Texte: Ein Kommentar darf jede Taste nennen.
        let text = line.split_once("//").map_or(line, |(code, _)| code);
        if text.contains('"') && names_a_key(text) {
            seen += 1;
            assert!(!names_a_key(&pad::reword(text)), "{text}");
        }
    }
    assert!(seen > 5, "{seen}");
}

/// A drückt den Knopf, der gewählt war, auch wenn er inzwischen anders heißt oder woanders steht. Ist er fort, drückt es
/// keinen: Der oberste wäre ein Zeitsprung.
#[test]
fn a_choice_stays_with_its_entry() {
    let mut b = Bench::usual();
    b.ui.pad(Some(false));
    b.hud.rewind = [entry(Way(7), "Zurück ins Jahr 10"), entry(Way(3), "Vor ins Jahr 900")].into();
    b.ui.open_menu();
    b.ui.turn_menu(-1);
    b.settle();
    b.ui.step(Dir::Up);
    let confirm = |b: &mut Bench| {
        b.ui.confirm();
        b.build()
    };
    b.hud.rewind = vec![entry(Way(3), "Zurück ins Jahr 900")];
    b.settle();
    assert_eq!(confirm(&mut b), act(Action::Rewind(Way(3))));
    b.ui.open_menu();
    b.ui.turn_menu(-1);
    b.settle();
    b.ui.step(Dir::Up);
    b.hud.rewind.clear();
    b.settle();
    assert_eq!(confirm(&mut b), []);
    b.settle();
    b.ui.step(Dir::Down);
    assert_eq!(confirm(&mut b), act(Action::Jump(crate::game::JUMPS[0])));
}

/// Die Tasten stehen da, solange der Controller führt, und bei allem zuerst, wie es weitergeht.
#[test]
fn the_bar_tells_what_the_buttons_do_now() {
    for (size, scale) in WINDOWS {
        let mut b = Bench::new(size, scale);
        assert!(b.panel("tasten").is_none(), "neben der Maus stört sie");
        let shown = |b: &mut Bench, want: &str| {
            b.settle();
            let bar = b.panel("tasten").unwrap();
            let all: Vec<_> = b.texts().into_iter().filter(|(_, r)| bar.contains_rect(*r)).map(|(t, _)| t).collect();
            assert!(all.iter().any(|t| t == want), "{size:?} mal {scale}: {want} fehlt in {all:?}");
        };
        b.ui.pad(Some(false));
        shown(&mut b, "Anheben");
        shown(&mut b, "Menü");
        shown(&mut b, "Fein zielen, mehr");
        b.hud.jump = Some(leap(0.5, 100.0));
        shown(&mut b, "Sprung abbrechen");
        b.hud.jump = None;
        b.hud.flying = true;
        shown(&mut b, "Flug beenden");
        b.ui.pad(Some(true));
        shown(&mut b, "Zielen");
        // Unter den Karten links sieht er es nicht.
        b.ui.mark(Some(Vec2::splat(60.0 * scale)));
        shown(&mut b, "Ziel in die Mitte");
        b.ui.pad(Some(false));
        shown(&mut b, "Ziel in die Mitte");
        b.ui.mark(None);
        b.ui.open_menu();
        shown(&mut b, "Schließen");
        b.ui.state = State { leaving: true, pad: Some(false), ..State::default() };
        shown(&mut b, "Zurück");
        // Zuschauen heißt das ganze Bild, eine Frage braucht trotzdem ihre Tasten.
        b.ui.toggle_hidden();
        shown(&mut b, "Zurück");
        b.ui.state.leaving = false;
        b.settle();
        assert!(b.panel("tasten").is_none());
    }
}

/// Auf dem Schirm eines Handhelds (7 Zoll, 1080p mit 150 %) hat mit dem Controller jeder Text mindestens 18 Pixel, und die
/// Leiste zeigt alle Tasten, den Zoom gleich hinter dem Werkzeug. Mit der Maus und im kleinsten Fenster wird nichts größer.
#[test]
fn a_handheld_can_be_read() {
    let size = |[w, h]: [f32; 2], scale: f32| [(w * scale) as u32, (h * scale) as u32];
    let handheld = [1280.0, 720.0];
    assert_eq!(enlarged(size(handheld, 1.5), 1.5, true), 1.5 * LARGER);
    assert_eq!(enlarged(size(handheld, 1.5), 1.5, false), 1.5);
    assert_eq!(enlarged(size(SMALLEST, 2.0), 2.0, true), 2.0);

    let mut b = Bench::new(handheld, 1.5);
    b.ui.full(Some(true));
    b.hud.extra = Some(Ok(EXTRA));
    b.ui.pad(Some(false));
    b.settle();
    let bar = b.panel("tasten").unwrap();
    let says = |b: &mut Bench| b.texts().into_iter().filter(|(_, r)| bar.contains_rect(*r)).map(|(t, _)| t);
    let says: Vec<_> = says(&mut b).filter(|t| !["RT", "LT", "LB", "RB", "Y"].contains(&t.as_str())).collect();
    assert_eq!(says, ["Anheben", "Zoom", "Menü", "Fein zielen, mehr", "Werkzeug", "Radius", "Zeitraffer"]);

    let menus = [None, Some(Menu::Jump), Some(Menu::World), Some(Menu::Camera), Some(Menu::Picture)];
    let opens = menus.into_iter().map(|m| (m, false, false)).chain([(None, true, false), (None, false, true)]);
    for (menu, help, leaving) in opens {
        (b.ui.state.menu, b.ui.state.help, b.ui.state.leaving) = (menu, help, leaving);
        b.settle();
        for (text, _, size) in b.written() {
            let pixels = size * b.ui.scale;
            assert!(pixels > 17.99, "{menu:?}, Hilfe {help}: „{text}“ hat {pixels} Pixel");
        }
    }
}

/// Die Maus übernimmt, und alles wird wieder kleiner: Der nächste Klick trifft, was er dann zeigt.
#[test]
fn a_click_after_the_controller_hits_its_button() {
    let mut b = Bench::new([1280.0, 720.0], 1.5);
    let at = b.pixel(b.place("Zeitsprung").center());
    b.ui.pad(Some(false));
    b.settle();
    assert!(!b.place("Zeitsprung").contains(b.ui.logical(at)), "sonst prüft das nichts");
    b.ui.pad(None);
    assert_eq!(b.tap(at), (vec![], false));
    b.settle();
    assert_eq!(b.ui.state.menu, Some(Menu::Jump));
}

/// Den Eintrag gibt es nur, wo das Spiel Vollbild anbietet.
#[test]
fn the_picture_menu_offers_the_whole_screen() {
    let mut b = Bench::usual();
    b.click("Bild");
    b.settle();
    assert!(!b.texts().iter().any(|(text, _)| text == "Vollbild"));
    b.ui.full(Some(false));
    b.settle();
    assert_eq!(b.click("Vollbild"), [Request::Fullscreen]);
    assert_eq!(b.click("Nur zuschauen"), []);
    assert!(b.ui.hidden());
}

/// Wer mit dem Controller ein Werkzeug wählt, liest eine Weile, was es tut. Mit der Maus steht das am Knopf.
#[test]
fn a_picked_tool_explains_itself() {
    let mut b = Bench::usual();
    let mut pick = |pad, tool: usize| {
        b.ui.pad(pad);
        b.hud.tool = tool;
        b.settle();
        b.build();
        let told = |b: &mut Bench| b.texts().iter().any(|(t, _)| t == TOOLS[tool].about);
        let first = told(&mut b);
        b.ui.pass(5.0);
        b.build();
        [first, told(&mut b)]
    };
    assert_eq!(pick(Some(false), 2), [true, false]);
    assert_eq!(pick(Some(false), 2), [false, false], "nichts gewählt");
    assert_eq!(pick(None, 3), [false, false]);
}

/// Die Panels lassen das Bild frei.
#[test]
fn the_landscape_keeps_most_of_the_window() {
    let b = Bench::new([1440.0, 860.0], 2.0);
    let covered: f32 = ["zeit", "werkzeuge", "leiste"].iter().map(|n| b.panel(n).unwrap().area()).sum();
    let share = covered / (1440.0 * 860.0);
    assert!(share < 0.08, "{:.1} % verdeckt", share * 100.0);
}

fn entry(way: Way, name: &str) -> Entry {
    Entry { way, name: name.into(), at: None, ends: if way == Way(1) { Ends::Quitting } else { Ends::Never } }
}

/// So lang wird das Menü Zeitsprung höchstens.
fn longest_ways() -> Vec<Entry> {
    let at = std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs(1234 * 86_400));
    let long = |way| Entry { at, ..entry(way, "Insel 4294967295, Jahr 1.000.000") };
    (0..crate::saves::PLACES as u32).map(|way| long(Way(way))).collect()
}

/// Die längsten Meldungen aus `Game::tell`, dazu ein Fehler mit langem Pfad.
fn longest_messages() -> Vec<Notice> {
    let path = "/Users/ein.langer.name/Library/Application Support/io.github.fruitseller.riversim/zurueck-a.rsworld";
    let why = format!("„{path}“ nicht schreibbar: Auf dem Volume ist nicht genug Platz");
    let told = [
        "Zeitsprung zu Ende: Jahr 1.000.000. Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung, Wechsel oder \
         Beenden",
        "Gespeichert: Jahr 1.000.000, 100 MB. Das Bild zeigte noch Jahr 999.400. Der Spielstand davor ist aufgehoben, \
         im Menü Zeitsprung",
        &format!("Zeitsprung zu Ende: Jahr 1.000.000. Davor geht es nicht zurück: {why}"),
        &format!("{why}. Dieses Spiel sichert nichts von selbst, also vor dem Beenden speichern (F5)"),
    ]
    .map(|text| Notice { text: text.into(), error: false });
    let stays = format!("{why}. Diese Welt bleibt, erst anhalten und speichern (F5)");
    told.into_iter().chain([Notice { text: stays, error: true }]).collect()
}

fn texts(shape: &egui::Shape, out: &mut Vec<(String, Rect, f32)>) {
    match shape {
        egui::Shape::Text(t) => {
            let least = t.galley.job.sections.iter().map(|s| s.format.font_id.size).fold(f32::MAX, f32::min);
            out.push((t.galley.text().into(), t.galley.rect.translate(t.pos.to_vec2()), least));
        }
        egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
        _ => {}
    }
}

/// Die Frage mit allen Plätzen und den längsten Namen passt in jedes Fenster, und keine zwei Zeilen lesen sich gleich.
#[test]
fn the_longest_question_can_be_read() {
    for ((size, scale), pad) in WINDOWS.into_iter().flat_map(|w| PADS.map(|pad| (w, pad))) {
        let mut b = Bench::new(size, scale);
        b.ui.pad(pad);
        b.hud.rewind = longest_ways();
        let worlds = b.hud.rewind.iter().map(|entry| (entry.name.clone(), Yield::World(entry.way)));
        let rows = worlds.chain([("Keine, der Spielstand davor ist dann fort".into(), Yield::Shown)]).collect();
        let text = "Die 6 Plätze für Sicherungen reichen nicht, für davor und danach braucht es je einen. Für den Weg zurück \
                    vor den Sprung fehlt einer. Was hier weicht, ist fort.";
        let title = "Welche Welt darf weichen?";
        b.hud.choice = Some(Choice { title, text: text.into(), rows });
        b.settle();
        let screen = b.screen().shrink(8.0);
        // Die Frage liegt über allem anderen, ihre Texte kommen also zuletzt.
        let all: Vec<_> = b.texts().into_iter().skip_while(|(text, _)| text != title).collect();
        assert!(all.len() > 2 * crate::saves::SLOTS, "{size:?}: {all:?}");
        for (k, (text, r)) in all.iter().enumerate() {
            assert!(screen.contains_rect(*r), "{size:?} mal {scale}: „{text}“ {r} ragt hinaus");
            for (other, o) in &all[k + 1..] {
                assert!(!r.shrink(1.5).intersects(*o), "{size:?} mal {scale}: „{text}“ {r} auf „{other}“ {o}");
            }
        }
        let names: Vec<_> = all.iter().filter(|(text, _)| text.starts_with("Insel")).map(|(text, _)| text).collect();
        assert_eq!(names.len(), crate::saves::PLACES);
        assert!(names.iter().enumerate().all(|(k, name)| !names[k + 1..].contains(name)), "{names:?}");
    }
}

/// Jeder Text steht ganz im Fenster, und keiner auf einem anderen: Meldungen neben allem, was offen sein kann, und die
/// Zeilen der Menüs und der Hilfe.
#[test]
fn every_text_can_be_read() {
    for (size, scale) in WINDOWS {
        let opens = [(None, false), (None, true)]
            .into_iter()
            .chain([Menu::Jump, Menu::World, Menu::Camera, Menu::Picture].map(|m| (Some(m), false)));
        for ((menu, help), pad) in opens.flat_map(|o| PADS.map(|pad| (o, pad))) {
            for (flying, busy) in [(false, 0), (true, 0), (true, 1), (true, 2)] {
                let mut b = Bench::new(size, scale);
                b.hud.flying = flying;
                b.ui.full(Some(flying));
                b.hud.rewind = longest_ways();
                (b.hud.year, b.hud.settling, b.hud.until) = (1_000_000.0, true, Some(1_000_000.0));
                b.hud.jump = (busy == 1).then(|| leap(1.0, 100_000.0));
                b.hud.change = (busy == 2).then_some("Die andere Welt lädt");
                b.hud.extra =
                    Some(if flying { Err(lacks().max_by_key(|why| why.chars().count()).unwrap()) } else { Ok(EXTRA) });
                (b.ui.state.menu, b.ui.state.help) = (menu, help);
                b.ui.pad(pad);
                for message in longest_messages() {
                    b.hud.notice = Some(message);
                    b.settle();
                    let what =
                        format!("{size:?} mal {scale}, {menu:?}, Hilfe {help}, Vorgang {busy}, Controller {pad:?}");
                    let screen = b.screen();
                    let card = b.panel("meldung").unwrap();
                    assert!(screen.contains_rect(card), "{what}: {card} ragt hinaus");
                    let panels: Vec<(&str, Rect)> = PANELS.into_iter().filter_map(|n| Some((n, b.panel(n)?))).collect();
                    let below = panels.iter().find(|(_, r)| r.intersects(card));
                    assert!(below.is_none(), "{what}: Meldung {card} liegt auf {below:?}");
                    let all = b.texts();
                    for (k, (text, r)) in all.iter().enumerate() {
                        assert!(pad.is_none() || !names_a_key(text), "{what}: „{text}“ nennt eine Taste der Tastatur");
                        // Die Hilfe ist eng: Ihre Zeilen dürfen auch nicht in den Innenrand laufen.
                        let room = |(name, p): &(&str, Rect)| {
                            if *name == "hilfe" { p.shrink2(egui::vec2(11.0, 0.0)) } else { *p }
                        };
                        let inside = panels.iter().any(|p| room(p).contains_rect(*r)) || card.contains_rect(*r);
                        assert!(inside, "{what}: „{text}“ {r} ragt aus seiner Karte");
                        for (other, o) in &all[k + 1..] {
                            assert!(!r.shrink(1.5).intersects(*o), "{what}: „{text}“ {r} auf „{other}“ {o}");
                        }
                    }
                }
            }
        }
    }
}
