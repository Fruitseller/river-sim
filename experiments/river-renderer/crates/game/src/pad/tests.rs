//! Gespielte Controller an der echten Oberfläche, ohne Fenster und GPU. Das Spiel dahinter ist ein [`Hud`], das auf jede
//! `Action` so antwortet wie `Game::act`.

use super::*;
use crate::game::{JUMPS, Leap, SPEEDS};
use crate::worlds::{Choice, Yield};

const SIZE: [u32; 2] = [1280, 720];
const FRAME: Duration = Duration::from_millis(10);

/// Ein Tisch mit einem Controller.
struct Table {
    ui: Ui,
    hud: Hud,
    leads: bool,
    elsewhere: bool,
    inverts: bool,
    aim: Option<Vec2>,
    /// Alles, was verlangt wurde, der Reihe nach.
    asked: Vec<Request>,
    /// So oft begann ein Strich.
    strokes: usize,
    told: Vec<String>,
}

impl Desk for Table {
    fn hud(&self) -> Hud {
        self.hud.clone()
    }

    fn ui(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn settle(&mut self) {
        for left in (0..16).rev() {
            if self.ui.settled() {
                return;
            }
            self.build();
            assert!(left > 0, "kommt nicht zur Ruhe");
        }
    }

    fn request(&mut self, what: Request) {
        self.asked.push(what);
        let Request::Act(action) = what else { return };
        let h = &mut self.hud;
        match action {
            Action::Tool(k) => (h.tool, h.effective) = (k, k),
            Action::Radius(r) => h.radius = r,
            Action::Strength(s) => h.strength = s,
            Action::Run(on) => h.running = on,
            Action::Speed(k) => h.speed = k.min(SPEEDS.len() - 1),
            Action::Jump(years) => h.jump = Some(Leap { years, share: 0.0, ending: false, bare: false, struck: false }),
            Action::CancelJump => h.jump = None,
            Action::Fly => (h.flying, h.stroking) = (!h.flying, false),
            Action::View(k) => (h.view, h.stroking) = (k, false),
            Action::Recall => h.stroking = false,
            Action::Yield(_) => h.choice = None,
            _ => {}
        }
    }

    fn tell(&mut self, text: String, _: bool) {
        self.told.push(text);
    }

    fn leads(&self) -> bool {
        self.leads
    }

    fn lead(&mut self, on: bool) {
        if std::mem::replace(&mut self.leads, on) != on {
            self.hud.stroking = false;
            if on {
                self.elsewhere = false
            } else {
                (self.aim, self.inverts) = (None, false)
            }
            if !on {
                self.ui.pad(None);
            }
        }
    }

    fn elsewhere(&self) -> bool {
        self.elsewhere
    }

    fn aim(&mut self, at: Option<Vec2>) {
        self.aim = at;
    }

    fn invert(&mut self, on: bool) {
        self.inverts = on;
    }

    fn shape(&mut self, on: bool) {
        assert!(!on || self.aim.is_some(), "formt ohne Ziel");
        self.strokes += usize::from(on);
        self.hud.stroking = on;
    }
}

impl Table {
    fn build(&mut self) {
        for what in self.ui.run(&self.hud, SIZE, 1.0) {
            self.request(what);
        }
    }
}

/// Controller, Tisch und Uhr.
struct Play {
    control: Control,
    table: Table,
    now: Instant,
    live: bool,
}

impl Play {
    /// Der Controller steckt, und niemand griff zur Maus.
    fn new() -> Play {
        let mut play = Play::bare();
        play.send([(0, What::Here(Ok(())))]);
        assert!(play.table.leads);
        play
    }

    fn bare() -> Play {
        let table = Table {
            ui: Ui::new(),
            hud: crate::ui::tests::hud(),
            leads: false,
            elsewhere: false,
            inverts: false,
            aim: None,
            asked: Vec::new(),
            strokes: 0,
            told: Vec::new(),
        };
        let mut play = Play { control: Control::default(), table, now: Instant::now(), live: true };
        play.table.settle();
        play
    }

    /// Ein Bild mit diesen Meldungen.
    fn send(&mut self, signals: impl IntoIterator<Item = Signal>) -> Motion {
        self.now += FRAME;
        self.table.ui.pass(FRAME.as_secs_f64());
        let motion = self.control.turn(signals.into_iter().collect(), &mut self.table, self.now, self.live);
        self.table.build();
        motion
    }

    fn set(&mut self, button: Button, value: f32) {
        self.send([(0, What::Button(button, value))]);
    }

    fn down(&mut self, button: Button) {
        self.set(button, 1.0);
    }

    fn up(&mut self, button: Button) {
        self.set(button, 0.0);
    }

    fn tap(&mut self, button: Button) {
        self.down(button);
        self.up(button);
    }

    fn tilt(&mut self, stick: Stick, to: [f32; 2]) -> Motion {
        self.send([(0, What::Stick(stick, 0, to[0])), (0, What::Stick(stick, 1, to[1]))])
    }

    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds / FRAME.as_secs_f32()).round() as usize {
            self.send([]);
        }
    }

    /// Was seit dem letzten Mal verlangt wurde.
    fn asked(&mut self) -> Vec<Action> {
        let all = std::mem::take(&mut self.table.asked);
        all.into_iter().map(|r| if let Request::Act(a) = r { a } else { panic!("{r:?}") }).collect()
    }

    fn surface(&self) -> Surface {
        self.table.ui.surface()
    }

    /// Eine Welt muss weichen: Die Frage kommt von selbst.
    fn ask(&mut self) {
        let rows = vec![("Insel 7, Jahr 0".into(), Yield::Shown)];
        self.table.hud.choice = Some(Choice { title: "Welche Welt darf weichen?", text: "Eine.".into(), rows });
        self.send([]);
    }
}

/// Um die Mitte ruht ein Stick, am Rand ist er ganz gekippt, dazwischen wächst er ohne Sprung und behält die Richtung.
#[test]
fn a_stick_rests_in_the_middle_and_grows_to_the_edge() {
    for turn in 0..32 {
        let way = Vec2::from_angle(turn as f32 * std::f32::consts::TAU / 32.0);
        assert_eq!(bent(way * 0.999 * REST), Vec2::ZERO);
        let mut last = 0.0;
        for k in 0..=100 {
            let far = bent(way * k as f32 / 100.0);
            assert!((-1e-5..0.04).contains(&(far.length() - last)), "Sprung bei {k} %");
            assert!(far == Vec2::ZERO || far.normalize().dot(way) > 0.9999, "andere Richtung");
            last = far.length();
        }
        assert!((last - 1.0).abs() < 1e-5 && (bent(way * 0.97).length() - 1.0).abs() < 1e-5);
    }
    assert!((bent(Vec2::ONE).length() - 1.0).abs() < 1e-5, "auch in den Ecken nicht schneller");
}

/// Alles, was `Drive`, Drehen und Abstand brauchen, und in die richtige Richtung.
#[test]
fn sticks_and_cross_move_the_view() {
    let mut p = Play::new();
    p.tilt(Stick::Left, [0.0, 0.0]);
    let m = p.tilt(Stick::Left, [1.0, 0.0]);
    assert!(m.right == 1.0 && m.forward == 0.0);
    let m = p.tilt(Stick::Left, [0.0, -1.0]);
    assert!(m.right == 0.0 && m.forward == -1.0, "nach unten geht es zurück");
    let half = p.tilt(Stick::Left, [0.0, 0.5]).forward;
    assert!(half > 0.0 && half < 0.5, "halb gekippt fährt langsam");
    p.tilt(Stick::Left, [0.0, 0.0]);
    let m = p.tilt(Stick::Right, [1.0, 1.0]);
    assert!(m.turn.x > 0.0 && m.turn.y < 0.0, "nach rechts oben blickt er nach rechts oben: {m:?}");
    // Eine volle Sekunde, gleich in wie vielen Bildern.
    p.tilt(Stick::Right, [1.0, 0.0]);
    let sum: f32 = (0..100).map(|_| p.send([]).turn.x).sum();
    assert!((sum - TURN.x).abs() < 1.0, "{sum}");
    p.tilt(Stick::Right, [0.0, 0.0]);
    p.down(Button::Up);
    let m = p.send([]);
    assert!(m.away < 0.0 && m.up == 0.0, "auf dem Steuerkreuz näher");
    p.up(Button::Up);
    p.table.hud.flying = true;
    p.down(Button::Up);
    let m = p.send([]);
    assert!(m.away == 0.0 && m.up == 1.0, "im Flug höher");
    p.up(Button::Up);
    assert_eq!(p.send([]), Motion::default());
}

/// Beim Feinzielen steht die Kamera, das Ziel wandert langsam und bleibt im Bild. R3 holt es zurück.
#[test]
fn the_left_trigger_aims_within_the_picture() {
    let mut p = Play::new();
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.down(Button::Lt);
    let m = p.tilt(Stick::Left, [1.0, 1.0]);
    assert!((m.right, m.forward) == (0.0, 0.0), "die Kamera fährt mit");
    p.wait(0.5);
    let at = p.table.aim.unwrap();
    assert!(at.x > 0.55 && at.y < 0.4, "{at}");
    // Gleich schnell in beide Richtungen, auch wenn das Bild breiter ist als hoch.
    let way = (at - 0.5) * Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
    assert!((way.x + way.y).abs() < 1.0, "{way}");
    p.wait(5.0);
    assert_eq!(p.table.aim, Some(Vec2::new(1.0 - MARGIN, MARGIN)));
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.up(Button::Lt);
    p.wait(0.1);
    assert_eq!(p.table.aim, Some(Vec2::new(1.0 - MARGIN, MARGIN)), "das Ziel bleibt, wo es eingestellt ist");
    p.tap(Button::R3);
    assert_eq!(p.table.aim, Some(Vec2::splat(0.5)));
}

/// Jede Taste tut, was die Hilfe sagt.
#[test]
fn every_button_does_what_the_help_says() {
    let mut p = Play::new();
    for k in (1..TOOLS.len()).chain([0]) {
        p.tap(Button::Right);
        assert_eq!(p.asked(), [Action::Tool(k)]);
    }
    p.tap(Button::Left);
    assert_eq!(p.asked(), [Action::Tool(TOOLS.len() - 1)], "rückwärts herum");
    p.tap(Button::Rb);
    p.tap(Button::Lb);
    assert_eq!(p.asked(), [Action::Radius(12.0), Action::Radius(10.0)]);
    p.tap(Button::Y);
    p.tap(Button::Y);
    assert_eq!(p.asked(), [Action::Run(true), Action::Run(false)]);
    // Es begann mit dem Diorama. Weiter geht es nach der, die zuletzt jemand wählte, gleich womit.
    for k in [1, 2, 0, 1] {
        p.tap(Button::View);
        assert_eq!(p.asked(), [Action::View(k)]);
    }
    p.table.hud.view = 2;
    p.tap(Button::View);
    assert_eq!(p.asked(), [Action::View(0)]);
    p.down(Button::Lt);
    for (button, action) in [
        (Button::Rb, Action::Strength(1.25)),
        (Button::Lb, Action::Strength(1.0)),
        (Button::Right, Action::Speed(2)),
        (Button::Left, Action::Speed(1)),
        (Button::View, Action::Recall),
        (Button::Y, Action::Fly),
    ] {
        p.tap(button);
        assert_eq!(p.asked(), [action], "LT mit {button:?}");
    }
    p.up(Button::Lt);
    // B führt zurück, sonst tut es nichts.
    p.table.hud.jump = Some(Leap { years: 100.0, share: 0.5, ending: false, bare: false, struck: false });
    p.tap(Button::B);
    p.tap(Button::B);
    p.tap(Button::B);
    assert_eq!(p.asked(), [Action::CancelJump, Action::Fly]);
    p.down(Button::X);
    assert!(p.table.inverts);
    p.up(Button::X);
    assert!(!p.table.inverts);
}

/// Radius und Stärke laufen gehalten weiter, bis ans Ende und nicht darüber hinaus.
#[test]
fn held_bumpers_repeat_up_to_the_limit() {
    let mut p = Play::new();
    p.down(Button::Rb);
    p.wait(0.3);
    assert_eq!(p.asked().len(), 1, "ein kurzer Druck ist eine Stufe");
    p.wait(3.0);
    assert_eq!(p.table.hud.radius, 30.0);
    p.up(Button::Rb);
    p.asked();
    p.wait(1.0);
    assert_eq!(p.asked(), [], "losgelassen");
    p.down(Button::Lt);
    p.down(Button::Lb);
    p.wait(3.0);
    assert_eq!(p.table.hud.strength, 0.25);
}

/// Ein Strich dauert, solange RT oder A gedrückt ist. Ein langsam gezogener Trigger beginnt nur einen.
#[test]
fn a_stroke_lasts_as_long_as_the_trigger() {
    let mut p = Play::new();
    for button in [Button::Rt, Button::A] {
        p.down(button);
        p.wait(0.2);
        assert!(p.table.hud.stroking);
        p.up(button);
        assert!(!p.table.hud.stroking);
    }
    assert_eq!(p.table.strokes, 2);
    // Zittern um die Schwelle.
    for value in [0.1, 0.3, 0.36, 0.33, 0.37, 0.25, 0.4, 0.21] {
        p.set(Button::Rt, value);
    }
    assert!(p.table.hud.stroking && p.table.strokes == 3);
    p.set(Button::Rt, 0.19);
    assert!(!p.table.hud.stroking);
    // Beide zugleich sind einer, bis der letzte los ist.
    p.down(Button::A);
    p.down(Button::Rt);
    p.up(Button::A);
    assert!(p.table.hud.stroking && p.table.strokes == 4);
    p.up(Button::Rt);
    assert!(!p.table.hud.stroking);
    // Kürzer als ein Bild wirkt auch.
    p.send([(0, What::Button(Button::Rt, 1.0)), (0, What::Button(Button::Rt, 0.0))]);
    assert!(!p.table.hud.stroking && p.table.strokes == 5);
}

/// Was einen Strich, ein X oder eine Bewegung unterbricht, lässt nichts hängen. Danach wirkt die noch gehaltene Taste
/// nicht, erst ein neuer Druck.
#[test]
fn nothing_hangs_after_an_interruption() {
    type Break = (&'static str, fn(&mut Play), fn(&mut Play));
    let breaks: [Break; 5] = [
        ("Fokus verloren", |p| p.live = false, |p| p.live = true),
        ("Menü", |p| p.tap(Button::Menu), |p| p.tap(Button::B)),
        (
            "Frage von selbst",
            |p| p.ask(),
            |p| {
                p.table.hud.choice = None;
                p.table.settle();
            },
        ),
        (
            "Maus",
            |p| {
                p.table.lead(false);
                p.table.elsewhere = true;
            },
            |p| p.tap(Button::R3),
        ),
        ("abgezogen", |p| _ = p.send([(0, What::Gone)]), |p| _ = p.send([(0, What::Here(Ok(())))])),
    ];
    for (what, interrupt, resume) in breaks {
        let mut p = Play::new();
        p.send([]);
        p.tilt(Stick::Left, [0.0, 1.0]);
        for button in [Button::X, Button::Rt, Button::Rb, Button::Up] {
            p.down(button);
        }
        assert!(p.table.hud.stroking && p.table.inverts && p.send([]).forward > 0.0, "{what}");
        interrupt(&mut p);
        let motion = p.send([]);
        assert!(!p.table.hud.stroking && !p.table.inverts, "{what}: hängt");
        assert_eq!(motion, Motion::default(), "{what}: bewegt weiter");
        p.asked();
        p.wait(1.0);
        assert_eq!(p.asked(), [], "{what}: LB wiederholt sich");
        resume(&mut p);
        p.wait(1.0);
        assert!(p.table.leads && p.surface() == Surface::World, "{what}");
        assert_eq!((p.send([]), p.asked()), (Motion::default(), vec![]), "{what}: Gehaltenes wirkt danach");
        assert!(!p.table.hud.stroking && !p.table.inverts && p.table.strokes == 1, "{what}");
        // Losgelassen und neu gedrückt wirkt alles wieder.
        for button in [Button::X, Button::Rt, Button::Rb, Button::Up] {
            p.up(button);
            p.down(button);
        }
        p.tilt(Stick::Left, [0.0, 0.0]);
        assert!(p.tilt(Stick::Left, [0.0, 1.0]).forward > 0.0, "{what}");
        assert!(p.table.hud.stroking && p.table.inverts && p.table.strokes == 2, "{what}");
        assert_eq!(p.asked().len(), 1, "{what}");
    }
}

/// Ohne Fokus gilt nichts dem Spiel, auch das nicht, was noch gedrückt ist, wenn er kommt.
#[test]
fn another_window_keeps_its_presses() {
    let mut p = Play::new();
    p.live = false;
    p.tap(Button::Y);
    p.tap(Button::Menu);
    p.down(Button::Rt);
    p.tilt(Stick::Left, [1.0, 0.0]);
    p.live = true;
    p.wait(0.2);
    assert_eq!((p.asked(), p.surface(), p.table.strokes), (vec![], Surface::World, 0));
    assert_eq!(p.send([]), Motion::default());
}

/// Der Druck, der die Führung holt, formt nicht und wählt nichts: Bis dahin war weder Ring noch Auswahl zu sehen. Ein
/// ausgeleierter Stick holt sie nicht.
#[test]
fn taking_over_from_the_mouse_shapes_nothing() {
    let mut p = Play::bare();
    p.table.elsewhere = true;
    p.send([(0, What::Here(Ok(())))]);
    assert!(!p.table.leads, "Anstecken nimmt der Maus nichts weg");
    p.send([]);
    p.tilt(Stick::Left, [0.35, 0.0]);
    p.wait(1.0);
    assert!(!p.table.leads, "ein ausgeleierter Stick stört die Maus");
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.down(Button::Rt);
    assert!(p.table.leads && p.table.strokes == 0 && p.table.aim.is_some());
    p.up(Button::Rt);
    p.down(Button::Rt);
    assert_eq!(p.table.strokes, 1);
    // Jede andere Taste wirkt gleich.
    p.up(Button::Rt);
    p.table.lead(false);
    p.tap(Button::Y);
    assert_eq!(p.asked(), [Action::Run(true)]);
    // Ein offenes Menü der Maus: A zeigt erst die Auswahl.
    p.table.ui.open_menu();
    p.table.lead(false);
    p.tap(Button::A);
    assert_eq!((p.asked(), p.surface()), (vec![], Surface::Menu));
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::Save]);
    // Ein Stick ebenso, sobald er deutlich gekippt ist.
    p.table.lead(false);
    p.send([]);
    assert!(p.tilt(Stick::Left, [1.0, 0.0]).right > 0.0 && p.table.leads);
}

/// Kommt der Fokus zurück, zeigt Windows erst danach, was im anderen Fenster gedrückt wurde und noch ist.
#[test]
fn a_press_right_after_the_focus_belongs_to_the_other_window() {
    let mut p = Play::new();
    p.live = false;
    p.wait(0.1);
    p.live = true;
    p.down(Button::A);
    p.wait(1.0);
    assert_eq!(p.table.strokes, 0);
    p.up(Button::A);
    p.down(Button::A);
    assert_eq!(p.table.strokes, 1);
}

/// Ein Stick, der knapp neben der Mitte stehen bleibt, sperrt weder sich noch den eines anderen, und niemand hält ihn.
#[test]
fn a_worn_stick_does_not_block() {
    let mut p = Play::new();
    p.send([(1, What::Here(Ok(())))]);
    p.send([(1, What::Stick(Stick::Left, 0, 0.3))]);
    p.wait(0.1);
    assert!(!p.control.busy());
    p.tap(Button::Menu);
    p.tap(Button::B);
    p.send([]);
    assert!(p.tilt(Stick::Left, [0.0, 1.0]).forward == 1.0 && p.control.busy());
}

/// LT loslassen heißt nicht, dass jetzt etwas anderes wirkt: weder der Radius statt der Stärke noch die Kamera statt des
/// Ziels.
#[test]
fn letting_go_of_the_left_trigger_changes_nothing_else() {
    let mut p = Play::new();
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.down(Button::Lt);
    p.down(Button::Rt);
    p.tilt(Stick::Left, [1.0, 0.0]);
    p.down(Button::Rb);
    p.asked();
    p.up(Button::Lt);
    for _ in 0..100 {
        assert_eq!(p.send([]), Motion::default());
    }
    assert_eq!(p.asked(), []);
    assert!(p.table.hud.stroking, "der Strich geht weiter");
    p.tilt(Stick::Left, [0.0, 0.0]);
    assert_eq!(p.tilt(Stick::Left, [1.0, 0.0]).right, 1.0);
}

/// R3 mitten im Strich beendet ihn: Der Pinsel zöge sonst vom alten Ziel bis zur Mitte.
#[test]
fn the_middle_is_not_reached_by_a_stroke() {
    let mut p = Play::new();
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.down(Button::Lt);
    p.tilt(Stick::Left, [1.0, 0.0]);
    p.wait(0.5);
    p.down(Button::Rt);
    assert!(p.table.hud.stroking);
    p.down(Button::R3);
    p.wait(0.1);
    assert!(!p.table.hud.stroking);
    p.up(Button::Rt);
    p.down(Button::Rt);
    assert!(p.table.hud.stroking && p.table.strokes == 2);
    p.up(Button::R3);
    p.down(Button::R3);
    assert!(!p.table.hud.stroking);
    p.down(Button::A);
    assert!(p.table.hud.stroking && p.table.strokes == 3, "A ist neu gedrückt, auch wenn RT noch gehalten wird");
}

/// Dasselbe Gerät unter zwei Nummern (nachgebildet und echt) drückt einmal, und einer von zweien darf gehen.
#[test]
fn a_device_seen_twice_presses_once() {
    let mut p = Play::new();
    p.send([(1, What::Here(Ok(())))]);
    for button in [Button::Y, Button::Right] {
        p.send([(0, What::Button(button, 1.0))]);
        p.send([(1, What::Button(button, 1.0))]);
        p.send([(0, What::Button(button, 0.0))]);
        p.send([(1, What::Button(button, 0.0))]);
    }
    assert_eq!(p.asked(), [Action::Run(true), Action::Tool(1)]);
    p.send([(1, What::Button(Button::Rt, 1.0))]);
    p.send([(0, What::Gone)]);
    assert!(p.table.leads && p.table.hud.stroking, "der andere formt weiter");
    p.send([(1, What::Gone)]);
    assert!(!p.table.leads && !p.table.hud.stroking);
    // Kommt er wieder, führt er wieder, denn niemand griff zur Maus.
    p.send([(0, What::Here(Ok(())))]);
    assert!(p.table.leads);
    p.send([(3, What::Here(Err("Bastelpult".into())))]);
    assert!(p.table.told.last().unwrap().contains("Bastelpult"), "{:?}", p.table.told);
    // Noch einmal gemeldet fängt einer von vorn an, ohne ein Wort.
    let told = p.table.told.len();
    p.down(Button::Rt);
    p.send([(0, What::Here(Ok(()))), (3, What::Here(Err("Bastelpult".into())))]);
    assert!(!p.table.hud.stroking && p.table.leads && p.table.told.len() == told);
    // Was ein abgezogener nachschickt, macht ihn nicht wieder da.
    p.send([(0, What::Gone), (0, What::Button(Button::Rt, 1.0)), (3, What::Gone)]);
    assert!(!p.table.hud.stroking && !p.table.leads);
}

/// Einen Fehler, den noch niemand las, verdrängt das Anstecken nicht.
#[test]
fn news_of_a_device_leaves_an_error_standing() {
    let mut p = Play::bare();
    p.table.hud.notice = Some(crate::notice::Notice { text: "Speichern misslang".into(), error: true });
    p.send([(0, What::Here(Ok(())))]);
    p.send([(0, What::Gone)]);
    assert!(p.table.told.is_empty(), "{:?}", p.table.told);
    p.table.hud.notice = None;
    p.send([(0, What::Here(Ok(())))]);
    assert_eq!(p.table.told, ["Controller verbunden"]);
}

/// Menü für Menü, Zeile für Zeile, nur mit dem Controller: jede Wahl kommt an.
#[test]
fn every_menu_entry_is_within_reach() {
    use Button::*;
    let years = |k: usize| Action::Jump(JUMPS[k]);
    let cases: [(&[Button], Action); 15] = [
        (&[], Action::Save),
        (&[Down], Action::Load),
        (&[Down, Down], Action::NewIsland),
        (&[Lb], years(0)),
        (&[Lb, Down], years(1)),
        (&[Lb, Down, Down, Down], years(3)),
        (&[Rb], Action::View(0)),
        (&[Rb, Down, Down], Action::View(2)),
        (&[Rb, Down, Down, Down], Action::Recall),
        (&[Rb, Up], Action::Fly),
        (&[Rb, Up, Down, Down], Action::View(1)),
        (&[Rb, Rb], Action::Mood),
        (&[Rb, Rb, Down], Action::Wind),
        (&[Rb, Rb, Down, Down], Action::Rim),
        (&[Rb, Rb, Down, Down, Down], Action::Between),
    ];
    for (way, action) in cases {
        let mut p = Play::new();
        // In einem einzigen langen Bild, und Bild für Bild.
        for at_once in [true, false] {
            let all = [Menu].iter().chain(way).chain(&[A]);
            let taps = all.flat_map(|b| [1.0, 0.0].map(|v| (0, What::Button(*b, v))));
            if at_once {
                _ = p.send(taps)
            } else {
                taps.for_each(|t| _ = p.send([t]))
            }
            assert_eq!(p.asked(), [action], "{way:?}, auf einmal: {at_once}");
            assert_eq!(p.table.strokes, 0, "A formt durch das Menü hindurch");
            (p.table.hud.jump, p.table.hud.flying) = (None, false);
            if p.surface() == Surface::Menu {
                p.tap(B);
            }
            assert_eq!(p.surface(), Surface::World);
        }
    }
}

/// Auch das Vollbild, wo es eins gibt.
#[test]
fn the_whole_screen_is_within_reach() {
    use Button::*;
    let mut p = Play::new();
    p.table.ui.full(Some(true));
    for button in [Menu, Rb, Rb, Up, Up, A] {
        p.tap(button);
    }
    assert_eq!(p.table.asked, [Request::Fullscreen]);
}

/// Mit dem linken Stick geht es in Menüs wie mit dem Steuerkreuz: ein Ausschlag, eine Zeile, gehalten weiter. Wer mit
/// gekipptem Stick ein Menü öffnet, springt darin nicht.
#[test]
fn the_left_stick_walks_through_menus() {
    let mut p = Play::new();
    p.send([]);
    p.tilt(Stick::Left, [0.0, -1.0]);
    p.tap(Button::Menu);
    p.wait(1.5);
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::Save], "der gekippte Stick wählte schon weiter");
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.tap(Button::Menu);
    p.tilt(Stick::Left, [0.1, -0.9]);
    p.wait(0.2);
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::Load]);
    // Gehalten: erst nach einer Pause, dann stetig, und unten geht es oben weiter.
    p.tap(Button::Menu);
    p.tilt(Stick::Left, [0.0, -1.0]);
    p.wait(0.45);
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::NewIsland]);
}

/// Zwei Richtungen zugleich, oder ein Stick, der um die Diagonale zittert: ein Druck, eine Zeile.
#[test]
fn a_second_direction_does_not_skip_a_row() {
    let mut p = Play::new();
    p.send([]);
    p.tap(Button::Menu);
    p.down(Button::Down);
    p.down(Button::Right);
    p.wait(0.1);
    p.up(Button::Right);
    p.up(Button::Down);
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::Load]);
    p.tap(Button::Menu);
    for k in 0..20 {
        let off = if k % 2 == 0 { 0.02 } else { -0.02 };
        p.tilt(Stick::Left, [0.6 + off, -0.6 + off]);
    }
    p.tilt(Stick::Left, [0.0, 0.0]);
    p.tap(Button::A);
    assert!(matches!(p.asked()[..], [Action::Save | Action::Load]));
}

/// Beenden und jede Frage gehen ohne Maus. Vorgewählt ist, was nichts ändert.
#[test]
fn questions_are_answered_safely() {
    use Button::*;
    let mut p = Play::new();
    let quit = |p: &mut Play| {
        for button in [Menu, Up, A] {
            p.tap(button);
        }
        assert_eq!(p.surface(), Surface::Question);
    };
    quit(&mut p);
    p.tap(A);
    assert_eq!((p.asked(), p.surface()), (vec![], Surface::World), "zweimal A kostet keine Welt");
    p.tap(A);
    assert_eq!(p.table.strokes, 0, "der dritte formt");
    p.tap(Rt);
    assert_eq!(p.table.strokes, 1, "RT gehört zu keinem Doppeldruck");
    p.table.ui.pass(1.0);
    for (way, save) in [(&[Right][..], false), (&[Right, Right], true)] {
        quit(&mut p);
        way.iter().for_each(|b| p.tap(*b));
        p.tap(A);
        assert_eq!(p.asked(), [Action::Leave(save)]);
    }
    quit(&mut p);
    p.tap(B);
    assert_eq!((p.asked(), p.surface()), (vec![], Surface::World));

    // Eine Frage, die von selbst kommt, nimmt nicht den Druck, der noch dem Gelände galt.
    p.ask();
    p.tap(A);
    p.tap(B);
    assert_eq!((p.asked(), p.surface()), (vec![], Surface::Question));
    p.table.ui.pass(crate::ui::CHOICE_REST);
    p.send([]);
    p.tap(Up);
    p.tap(A);
    assert_eq!(p.asked(), [Action::Yield(Yield::Shown)]);
    p.table.ui.pass(5.0);
    p.ask();
    p.table.ui.pass(crate::ui::CHOICE_REST);
    p.send([]);
    p.tap(A);
    assert_eq!(p.asked(), [Action::Yield(Yield::Nothing)], "vorgewählt ist Abbrechen");

    // Kommt sie über einem Menü, liegt nach der Antwort keins mehr da: Darin stünde „Speichern“ oben.
    p.tap(Menu);
    p.ask();
    p.table.ui.pass(crate::ui::CHOICE_REST);
    p.send([]);
    p.tap(A);
    p.tap(A);
    assert_eq!((p.asked(), p.surface()), (vec![Action::Yield(Yield::Nothing)], Surface::World));
    assert_eq!(p.table.strokes, 1);
}

/// Wechselt eine Frage ihre Zeilen, während eine gewählt ist, gibt A nicht die Welt her, die jetzt dort steht.
#[test]
fn a_question_that_changes_starts_over() {
    let mut p = Play::new();
    p.ask();
    p.wait(1.0);
    p.tap(Button::Up);
    p.table.hud.choice.as_mut().unwrap().rows =
        vec![("Insel 8, Jahr 5".into(), Yield::World(crate::worlds::Way(4))), ("Insel 7, Jahr 0".into(), Yield::Shown)];
    p.send([]);
    p.tap(Button::A);
    assert_eq!(p.asked(), []);
    p.wait(1.0);
    p.tap(Button::A);
    assert_eq!(p.asked(), [Action::Yield(Yield::Nothing)]);
}

/// Wer eine Zeile doppelt drückt, formt nicht mit dem zweiten A, das Menü war mit dem ersten schon zu.
#[test]
fn a_double_press_on_a_menu_entry_shapes_nothing() {
    let mut p = Play::new();
    p.tap(Button::Menu);
    p.tap(Button::A);
    p.down(Button::A);
    p.wait(1.0);
    p.up(Button::A);
    assert_eq!((p.asked(), p.table.strokes), (vec![Action::Save], 0));
    p.table.ui.pass(1.0);
    p.tap(Button::A);
    assert_eq!(p.table.strokes, 1);
}

/// „Nur zuschauen“ nimmt die Oberfläche weg, B und das Menü holen sie zurück.
#[test]
fn watching_ends_with_the_controller_too() {
    use Button::*;
    let mut p = Play::new();
    for back in [B, Menu] {
        for button in [Menu, Rb, Rb, Up, A] {
            p.tap(button);
        }
        assert!(p.table.ui.hidden() && p.surface() == Surface::World);
        p.tap(back);
        assert!(!p.table.ui.hidden());
        assert_eq!(p.surface(), if back == B { Surface::World } else { Surface::Menu });
        p.tap(B);
    }
    // Tab der Tastatur, während die Hilfe offen ist: Der Controller spielt weiter.
    p.table.ui.toggle_help();
    assert_eq!(p.surface(), Surface::Menu);
    p.table.ui.toggle_hidden();
    p.tap(Y);
    assert_eq!(p.asked(), [Action::Run(true)]);
}

/// Solange die Insel entsteht, tut nichts etwas. Kommt keine, beendet B das Spiel.
#[test]
fn without_a_world_only_the_end_is_left() {
    let mut p = Play::new();
    p.table.hud.ready = false;
    p.tilt(Stick::Left, [1.0, 0.0]);
    for button in ALL {
        p.tap(button);
    }
    assert_eq!((p.asked(), p.table.strokes, p.send([])), (vec![], 0, Motion::default()));
    p.table.hud.failed = Some("keine GPU".into());
    p.tap(Button::B);
    assert_eq!(p.table.asked, [Request::Quit]);
}

/// Beliebige Eingaben, Unterbrechungen und Geräte: Am Ende, wenn alles losgelassen ist, hängt nichts, und geformt wird
/// nur mit einem Ziel im Gelände (`Table::shape`).
#[test]
fn any_sequence_leaves_nothing_pressed() {
    let mut seed = 7u32;
    let mut roll = move |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % n
    };
    let (mut strokes, mut cut) = (0, 0);
    for _ in 0..60 {
        let mut p = Play::new();
        for _ in 0..200 {
            // Unterbrechungen dauern nur ein paar Meldungen, sonst käme es selten bis ins Gelände.
            if !p.live && roll(4) == 0 {
                p.live = true;
                p.wait(0.2);
            }
            if roll(4) == 0 {
                p.table.hud.choice = None;
            }
            let (id, value) = (roll(2) as usize, roll(11) as f32 / 10.0);
            let shaped = p.table.hud.stroking;
            let what = roll(60);
            match what {
                0 => p.live = false,
                1 => p.table.lead(false),
                2 => _ = p.send([(id, What::Gone)]),
                3..=5 => _ = p.send([(id, What::Here(Ok(())))]),
                6 => p.table.ui.pass(1.0),
                7 if p.table.hud.choice.is_none() => p.ask(),
                8..=19 => {
                    let stick = if roll(2) == 0 { Stick::Left } else { Stick::Right };
                    p.send([(id, What::Stick(stick, roll(2) as usize, 2.0 * value - 1.0))]);
                }
                _ => _ = p.send([(id, What::Button(ALL[roll(ALL.len() as u32) as usize], value))]),
            }
            // Eine Frage, die in diesem Bild aufging, wirkt ab dem nächsten.
            p.send([]);
            assert!(!p.table.hud.stroking || p.surface() == Surface::World && p.table.leads, "formt unter einem Menü");
            assert!(p.live || !p.table.hud.stroking, "formt ohne Fokus");
            cut += usize::from(shaped && what < 8 && !p.table.hud.stroking);
        }
        strokes += p.table.strokes;
        (p.live, p.table.hud.choice) = (true, None);
        for id in 0..2 {
            let loose = ALL.map(|b| (id, What::Button(b, 0.0)));
            let sticks = [Stick::Left, Stick::Right].into_iter().flat_map(|s| [(s, 0), (s, 1)]);
            p.send(loose.into_iter().chain(sticks.map(|(s, axis)| (id, What::Stick(s, axis, 0.0)))));
        }
        p.asked();
        assert_eq!(p.send([]), Motion::default());
        assert!(!p.table.hud.stroking && !p.table.inverts);
        p.wait(1.0);
        assert_eq!(p.asked(), []);
    }
    assert!(strokes > 100 && cut > 50, "{strokes} Striche, {cut} unterbrochen: Das prüft zu wenig");
}
