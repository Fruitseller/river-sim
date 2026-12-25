use super::model::{Files, Memory, Step, Walk};
use super::*;
use crate::saves::{Folder, tests::Dir};

/// Erzeugt immer dieselben Zahlen (SplitMix64).
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 8) as usize
    }
}

/// Was am Anfang daliegt: Sicherungen vom letzten Mal, ein Spielstand, und ob ein anderes Spiel läuft.
#[derive(Clone, Copy, Debug)]
struct Start(&'static [(usize, bool)], bool, bool);

impl Start {
    fn walk(self) -> Walk<Memory> {
        Walk::begin(if self.2 { Memory::shared() } else { Memory::default() }, self.0, self.1)
    }
}

const STARTS: [Start; 8] = [
    Start(&[], false, false),
    Start(&[], true, false),
    Start(&[(0, true), (2, false)], true, false),
    Start(&[(0, true), (2, true), (1, true), (3, false)], false, false),
    Start(&[(3, true), (0, true), (2, true), (1, true), (4, true)], true, false),
    Start(&[(3, true), (0, true), (2, true), (1, true), (5, true), (4, true)], true, false),
    Start(&[(6, true), (3, true), (0, true), (2, true), (1, true), (5, true), (4, true)], true, false),
    Start(&[(0, true), (2, false)], true, true),
];

type Steps = Vec<(Step, usize)>;

/// `Stroke Jump Answer:2`: So stehen Folgen in den Tests und in ihren Meldungen. Die Zahl wählt, s. [`Walk::step`].
fn steps(text: &str) -> Steps {
    let step = |word: &str| {
        let (name, pick) = word.split_once(':').unwrap_or((word, "0"));
        (Step::named(name), pick.parse().unwrap())
    };
    text.split_whitespace().map(step).collect()
}

fn text(steps: &Steps) -> String {
    steps.iter().map(|(step, pick)| format!("{step:?}:{pick}")).collect::<Vec<_>>().join(" ")
}

fn replay(start: Start, steps: &[(Step, usize)]) -> Result<(), String> {
    let mut walk = start.walk();
    for &(step, pick) in steps {
        walk.step(step, pick)?;
    }
    walk.rests()
}

/// Lässt weg, was der Fehler nicht braucht.
fn shortest(start: Start, mut steps: Steps) -> (Steps, String) {
    let mut k = steps.len();
    while k > 0 {
        k -= 1;
        let mut less = steps.clone();
        less.remove(k);
        if replay(start, &less).is_err() {
            (steps, k) = (less, k.min(steps.len() - 1));
        }
    }
    let why = replay(start, &steps).unwrap_err();
    (steps, why)
}

/// Eine zufällige Folge. `Ok`: So viele Schritte taten etwas.
fn walk(start: Start, seed: u64, long: usize) -> Result<usize, (Steps, String)> {
    let mut dice = Dice(seed);
    let mut walk = start.walk();
    let mut steps = Steps::new();
    for _ in 0..20 * long {
        if steps.len() == long {
            break;
        }
        let (step, pick) = (Step::any(dice.roll()), dice.roll() % 24);
        let step = if walk.answers().is_some() && !dice.roll().is_multiple_of(3) { Step::Answer } else { step };
        let done = walk.step(step, pick);
        if done != Ok(false) {
            steps.push((step, pick));
        }
        if done.is_err() {
            return Err(shortest(start, steps));
        }
    }
    let count = steps.len();
    walk.rests().map(|()| count).map_err(|_| shortest(start, steps))
}

/// Der Ordner im Speicher tut, was der echte tut. Sonst bewiese der Test unten nichts über das Spiel.
#[test]
fn both_folders_do_the_same() {
    for (k, start) in STARTS.into_iter().filter(|start| !start.2).enumerate() {
        for seed in 0..12 {
            let dir = Dir::new();
            std::fs::create_dir(&dir.0).unwrap();
            let mut dice = Dice(seed ^ (k as u64) << 40);
            let (mut memory, mut disk) = (start.walk(), Walk::begin(Folder::closed(dir.file()), start.0, start.1));
            let mut steps = Steps::new();
            for _ in 0..80 {
                let step = if memory.answers().is_some() { Step::Answer } else { Step::any(dice.roll()) };
                steps.push((step, dice.roll() % 24));
                let (step, pick) = steps[steps.len() - 1];
                let done = memory.step(step, pick);
                assert!(done.is_ok(), "{done:?} {start:?} {steps:?}");
                assert_eq!(done, disk.step(step, pick), "{start:?} {steps:?}");
                assert_eq!(memory.seen(), disk.seen(), "{start:?} {steps:?}");
            }
        }
    }
}

/// Keine geformte Welt geht verloren, die der Spieler nicht hergab, in keiner Folge von Schritten, auch wenn die Simulation
/// spät, gar nicht oder mit einem Fehler antwortet und das Spiel an jeder Stelle enden kann.
#[test]
fn every_way_out_has_a_way_back() {
    let runs: u64 = std::env::var("RR_WALKS").map_or(1, |n| n.parse().unwrap());
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for (k, start) in STARTS.into_iter().enumerate() {
            let found = &found;
            s.spawn(move || {
                let mut steps = 0;
                for long in [3, 4, 6, 8, 12, 20, 40] {
                    for n in 0..runs * 2_000 {
                        match walk(start, n ^ (k as u64) << 40 ^ (long as u64) << 50, long) {
                            Ok(count) => steps += count,
                            Err((steps, why)) => {
                                let what = format!("STARTS[{k}], {:?}\n  {why}", text(&steps));
                                found.lock().unwrap().push((steps.len(), what));
                                return;
                            }
                        }
                    }
                }
                println!("{start:?}: {steps} Schritte");
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort();
    let found: Vec<_> = found.into_iter().map(|(_, what)| what).collect();
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}

/// Spielt die Folge, jeder Schritt tut etwas, und nach jedem stimmt alles.
fn play(start: usize, all: &str) -> Walk<Memory> {
    let mut walk = STARTS[start].walk();
    more(&mut walk, all);
    walk
}

fn more(walk: &mut Walk<Memory>, all: &str) {
    for (step, pick) in steps(all) {
        assert_eq!(walk.step(step, pick), Ok(true), "{step:?} in {all}");
    }
}

/// Auf diesen Folgen ging in früheren Fassungen eine Welt verloren. Das Modell sieht nach jedem Schritt nach, ob der Spieler
/// jede noch findet, auch nach dem Ende.
#[test]
fn losses_once_found_stay_fixed() {
    let mut lost = Vec::new();
    for (what, start, all) in [
        ("das erste F5 einer zweiten Sitzung", 0, "Stroke F5 Calm Crash Stroke F5 Calm Crash"),
        (
            "drei Sitzungen, jede formt und speichert",
            0,
            "Stroke F5 Calm Crash Stroke F5 Calm Crash Stroke F5 Calm Crash",
        ),
        ("F5 auf zwei Inseln", 1, "Stroke F5 Calm Island Calm Stroke F5 Calm Island Calm Stroke F5 Calm Crash"),
        ("F5 vor und nach einem Sprung", 1, "Stroke F5 Calm Jump Calm Stroke F5 Calm Crash"),
        (
            "F5, nachdem nur F9 vor den Sprung führte",
            5,
            "Stroke F5 Answer Calm Jump Calm Stroke F5 Answer:6 Calm Crash",
        ),
        ("ein anderer ersetzt den Spielstand", 1, "Stroke F5 Calm Foreign Jump Calm F9 Calm Crash"),
        ("jemand löscht den Spielstand", 1, "Stroke F5 Calm Delete Jump Calm Dock:1"),
        ("er verschwindet im Sprung", 1, "Stroke F5 Calm Jump Sim Sim Delete Dock:1"),
        ("er verschwindet, während die andere Insel kommt", 1, "Stroke F5 Calm Island Sim Sim Delete Dock:1"),
        ("F9 auf eine kaputte Datei", 1, "Stroke F5 Calm Jump Calm Stroke F9 Sim Fails Crash"),
        ("hergegeben vor dem ersten Strich, dann Beenden", 6, "Calm Answer Stroke Sim Quit:1"),
        (
            "„Die im Bild“, und F5 auf der nächsten Insel",
            5,
            "Stroke F5 Answer:6 Calm Stroke Island Answer:6 Calm Stroke F5 Calm",
        ),
        (
            "nach F9 auf der Welt von vor dem Sprung weitergebaut",
            5,
            "Stroke F5 Answer:6 Calm Stroke Jump Answer Calm F9 Answer:5 Calm Stroke Dock:1",
        ),
        ("zurück vor den Sprung, und das Dock", 0, "Stroke Jump Calm Rewind Dock:1"),
        ("eine hergegeben, und die Sicherung scheitert", 5, "Stroke Sim Answer Fails Dock:1"),
        ("eine hergegeben, und das Beenden scheitert", 5, "Stroke Sim Answer Dock:4"),
        ("eine hergegeben, und dann doch nicht", 4, "Stroke Jump Answer Cancel Calm Stroke Calm Dock:1"),
        ("Esc auf die Frage, und das Dock", 5, "Stroke Sim Answer:7 Dock:1"),
        ("Verzicht auf die Frage, und das Dock", 5, "Stroke Sim Answer:6 Dock:1"),
        ("Verzicht ganz ohne freien Platz", 6, "Stroke Sim Answer:7 Wait F5 Answer Calm Dock:1"),
        ("die Sicherung vor dem Sprung scheitert", 1, "Stroke Calm Jump Fails Answer:1 Calm Dock:1"),
        ("ein F5 schreibt noch, der Sprung wartet", 5, "Stroke F5 Answer:6 Jump Sim Sim Calm Dock:1"),
        ("ein F5 scheitert, und der Sprung davor auch", 5, "Stroke F5 Answer:6 Jump Sim Fails Calm Dock:1"),
        ("ein F5 gelingt, die Sicherung scheitert", 1, "Stroke F5 Stroke Jump Sim Sim Sim Fails Answer:1 Dock:1"),
        ("ein Strich nach F5, und das Dock", 1, "Stroke F5 Stroke Sim Sim Dock:1"),
        ("ein Strich im Sprung, und das Dock", 0, "Stroke Jump Sim Sim Stroke Dock:1"),
        ("das Dock mitten im Wechsel", 3, "Stroke Jump Calm Island Sim Sim Dock:1"),
        ("die Simulation fällt im Sprung aus", 1, "Stroke Calm Jump Sim Sim Dies Quit"),
        ("und während eine Sicherung schreibt", 5, "Stroke Sim Answer Dies Dock:1"),
        (
            "eine Sicherung scheitert, jemand ersetzt die andere Kopie, und dann erst wird ihr Platz überschrieben",
            5,
            "F5 Dock:5 Stroke Sim Answer F5 Island Calm Island Fails Foreign Jump Calm",
        ),
        ("das Bild fällt aus, dann Beenden", 1, "Stroke Calm Island Sim Sim Blind Quit"),
        ("eine für das F5 hergegeben, ein Strich, und Beenden", 6, "Stroke F5 Answer Stroke Quit:1"),
        ("eine hergegeben, ein Sprung, ein Strich, und Beenden", 6, "Calm Answer Jump Stroke Quit:1"),
        (
            "F5 auf der nächsten Insel, und die Sicherungen sind älter als der Spielstand",
            0,
            "Stroke Jump Calm F5 Calm Rewind Calm Stroke Island Calm Stroke F5 Calm",
        ),
        (
            "ebenso, und kein Platz ist frei",
            5,
            "Delete Stroke Jump Answer Calm Stroke Sim Answer:6 F5 Calm Stroke Island Answer:5 Calm Stroke Sim Answer:6 F5 Calm",
        ),
        ("nirgends Platz, Esc, F9 und ein Sprung", 6, "Calm Answer:8 F9 Calm Jump Calm Dock:1"),
        ("„Keine“, F9 und ein Sprung", 6, "Calm Answer:7 F9 Calm Jump Calm Dock:1"),
        ("nirgends Platz, Esc, und die nächste Insel", 6, "Calm Answer:8 Island Calm Stroke Dock:1"),
        ("und ein Strich gleich nach F9", 6, "Calm Answer:8 F9 Calm Stroke Dock:1"),
        ("eine hergegeben, F5, und ein Sprung wird abgebrochen", 6, "Calm Answer F5 Jump Stroke Cancel Dock:1"),
        ("eine hergegeben, und das erste von zwei F5 scheitert", 6, "Calm Answer F5 F5 Fails Stroke Dock:1"),
        (
            "eine für den Sprung hergegeben, der abbricht, und nur sie ging aus dem Spielstand hervor",
            5,
            "Dock:5 Stroke Island Answer Calm Stroke Jump Answer:5 Cancel F5 Calm",
        ),
        ("„Speichern und beenden“ scheitert, eine war hergegeben", 5, "Stroke Sim SaveAndQuit Answer Fails Wait Calm"),
    ] {
        let mut walk = STARTS[start].walk();
        let played = steps(all).into_iter().try_for_each(|(step, pick)| match walk.step(step, pick) {
            Ok(true) => Ok(()),
            other => Err(format!("{step:?}: {other:?}")),
        });
        lost.extend(played.and_then(|()| walk.rests()).err().map(|e| format!("{what}, {all}\n  {e}")));
    }
    assert!(lost.is_empty(), "\n{}", lost.join("\n"));
}

/// „Zurück“ hielt den Zeitraffer an, um zu sichern. Kommt „Beenden“ dazwischen und scheitert, läuft er weiter.
#[test]
fn time_runs_on_after_a_change_that_never_came() {
    let walk = play(1, "Stroke Jump Calm Lapse Rewind Quit Fails");
    assert!(!walk.worlds.leaving() && walk.view().running);
}

/// Weggelegt wird, was sonst nirgends mehr steht. Was bei jedem Spiel geschieht, verdrängte dort, was jemand noch sucht.
#[test]
fn only_what_no_file_has_is_laid_by() {
    for (what, start, all, laid) in [
        (
            "springen, sichern und speichern",
            0,
            "Stroke Wait Calm Jump Calm Stroke Jump Calm Stroke Jump Calm F5 Calm Dock:1",
            0,
        ),
        ("F5, F9 und ein neuer Versuch", 1, "Stroke F5 Calm Stroke F9 Calm Stroke F5 Calm Dock:1", 0),
        ("zweimal F5 auf derselben Insel", 0, "Stroke F5 Calm Stroke F5 Calm", 0),
        ("dieselbe Fassung im Spielstand und auf einem Platz", 0, "Stroke Calm F5 Calm Island Calm Dock:1", 0),
        ("Inseln, auf denen nur Zeit verging", 0, "Lapse Island Calm Lapse Island Calm Dock:1", 0),
        (
            "ein F5 machte sie geformt, und jemand nahm den Spielstand",
            4,
            "Delete Lapse Wait Calm F5 Calm Island Calm Foreign Stroke Wait Calm",
            1,
        ),
        ("eine hergegeben", 5, "Stroke Sim Answer Calm", 1),
        ("und noch eine", 5, "Stroke Sim Answer Calm Island Answer Calm Stroke Calm Wait Calm", 2),
        (
            "vier hergegeben",
            5,
            "Island Calm Stroke Sim Answer Calm Island Answer:1 Calm Stroke Calm Wait Calm Island Answer:2 Calm Stroke Calm Wait Calm Island Answer:3 Calm Stroke Calm Wait Calm",
            3,
        ),
        ("auf den Spielstand davor verzichtet", 5, "Stroke F5 Answer:6 Calm", 1),
    ] {
        let walk = play(start, all);
        assert_eq!(walk.worlds.disk.laid().len(), laid, "{what}");
    }
}

/// Das Netz verlässt sich nicht auf die Regeln: Hier halten sie den Spielstand fälschlich für entbehrlich.
#[test]
fn a_wrong_rule_loses_no_save() {
    let mut walk = play(5, "Stroke F5 Answer:6 Calm Island Calm");
    let save = walk.worlds.disk.holds().0.unwrap();
    walk.worlds.doubt = false;
    walk.worlds.all[0].heir = true;
    walk.worlds.all[0].line = walk.worlds.save_line.unwrap();
    more(&mut walk, "F5");
    assert_eq!(walk.worlds.disk.laid()[0], save);
}

/// Nach einem Absturz kennt das Spiel die Fassungen nicht mehr. Der Spielstand zählt nur, solange ihn nichts ersetzt.
#[test]
fn a_copy_of_the_save_pushes_nothing_out() {
    for (writes, laid) in [(false, 0), (true, 1)] {
        let mut worlds = play(0, "Stroke Calm F5 Calm Island Calm Crash").worlds;
        let (save, places, _) = worlds.disk.holds();
        let slot = places.iter().position(|place| place.is_some() && *place == save).unwrap();
        assert!(worlds.versions[slot].is_some() && worlds.versions[slot] != worlds.versions[PLACES]);
        if writes {
            worlds.saving.push_back(Saving::Game { seen: 0.0, at: worlds.moment() });
        }
        worlds.catch(Spot::Place(slot));
        assert_eq!(worlds.disk.laid().len(), laid);
    }
}

/// Die letzte Meldung nach jeder Folge, und ob sie ein Fehler ist.
#[test]
fn the_player_reads_what_happened() {
    const BACK: &str = "Im Menü Zeitsprung geht es zurück";
    const ENDS: &str = "Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung oder Wechsel";
    const QUITS: &str = "Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung, Wechsel oder Beenden";
    for (start, all, says, error) in [
        (0, "Stroke Jump Calm", format!("Zeitsprung zu Ende: Jahr 100. {QUITS}"), false),
        (0, "Stroke Island Calm", format!("Neue Insel 1001. {BACK}"), false),
        (0, "Stroke Jump Calm Rewind Calm", format!("Wieder im Jahr 0, angehalten. {BACK}"), false),
        (0, "Island Calm", format!("Neue Insel 1001. {ENDS}"), false),
        (1, "Stroke Calm F9 Calm", format!("Geladen: Jahr 0, angehalten. {BACK}"), false),
        (0, "F9", "Noch kein Spielstand. Erst speichern (F5)".into(), false),
        (0, "F5 Calm", "Gespeichert: Jahr 0, 100 MB".into(), false),
        (0, "F5 Lapse Calm", "Gespeichert: Jahr 1, 100 MB. Das Bild zeigte noch Jahr 0".into(), false),
        (
            1,
            "F5 Calm",
            "Gespeichert: Jahr 0, 100 MB. Der Spielstand davor ist aufgehoben, im Menü Zeitsprung".into(),
            false,
        ),
        // Den Spielstand von nach dem Sprung hat sonst nichts: Die Insel im Menü ist älter.
        (
            0,
            "Stroke Jump Calm F5 Calm Rewind Calm Stroke Island Calm Stroke F5 Calm",
            "Gespeichert: Jahr 0, 100 MB. Der Spielstand davor ist aufgehoben, im Menü Zeitsprung".into(),
            false,
        ),
        // Die hier ging aus ihm hervor.
        (0, "Stroke F5 Calm Stroke Island Calm Stroke F5 Calm", "Gespeichert: Jahr 0, 100 MB".into(), false),
        (7, "F5 Calm", "Gespeichert: Jahr 0, 100 MB. Der davor liegt daneben, als 0".into(), false),
        (0, "F5 Fails", "Platte voll".into(), true),
        // Ohne Sicherung, weil er es so wollte: kein Wort mehr davon.
        (5, "Stroke Jump Answer:6 Calm", "Zeitsprung zu Ende: Jahr 100".into(), false),
        (5, "Stroke F5 Answer:6 Calm Jump Calm", "Zeitsprung zu Ende: Jahr 100. F9 führt davor zurück".into(), false),
        (
            7,
            "Stroke F5 Calm Jump Calm",
            "Zeitsprung zu Ende: Jahr 100. Die Welt davor steht im Spielstand".into(),
            false,
        ),
        (
            7,
            "Jump Calm",
            "Zeitsprung zu Ende: Jahr 100. Davor geht es nicht zurück: Ein anderes RiverSim läuft schon".into(),
            true,
        ),
        (
            0,
            "Lapse Jump Fails Calm",
            "Zeitsprung zu Ende: Jahr 101. Davor geht es nicht zurück: Platte voll".into(),
            true,
        ),
        (
            7,
            "Stroke Calm Island",
            "Ein anderes RiverSim läuft schon. Diese Welt bleibt, erst anhalten und speichern (F5)".into(),
            true,
        ),
        (7, "Stroke Calm F9", "Ein anderes RiverSim läuft schon. Diese Welt bleibt".into(), true),
        (0, "Stroke Calm Island Fails", "Platte voll. Diese Welt bleibt".into(), true),
        (1, "F9 Sim Fails", "kaputt. Diese Welt bleibt".into(), true),
        (0, "Stroke F5 Jump Sim Fails", "Platte voll. Diese Welt bleibt".into(), true),
        (0, "Stroke Calm Wait Fails", "Automatische Sicherung gescheitert: Platte voll".into(), true),
        (
            0,
            "Stroke Calm Quit Fails",
            "Die Welt lässt sich nicht sichern: Platte voll. Das Spiel bleibt offen".into(),
            true,
        ),
        (0, "Stroke Calm SaveAndQuit Fails", "Platte voll".into(), true),
        (0, "Stroke Jump F5", "Der Zeitsprung läuft noch".into(), false),
        (0, "Island F5", "Die neue Insel entsteht noch".into(), false),
        (1, "F9 F5", "Der Spielstand lädt noch".into(), false),
        (2, "Rewind F5", "Die andere Welt lädt noch".into(), false),
        (0, "Dies F5", "Die Simulation ist ausgefallen, das geht nicht mehr".into(), false),
        (5, "Stroke Sim Answer", "„Insel 100, Jahr 0“ weicht, sobald die andere Welt gesichert ist".into(), false),
        (
            5,
            "Stroke Sim Answer:6",
            "Von selbst sichert das Spiel diese Welt erst beim Beenden. Bis dahin hält sie nur F5 fest".into(),
            true,
        ),
        (
            5,
            "Stroke Sim Answer:7",
            "Von selbst sichert das Spiel diese Welt erst beim Beenden. Bis dahin hält sie nur F5 fest".into(),
            true,
        ),
        (
            6,
            "Stroke Sim Answer:8",
            "Diese Welt bekommt keinen Platz, auch beim Beenden nicht. Fest hält sie nur F5".into(),
            true,
        ),
    ] {
        assert_eq!(play(start, all).said.pop(), Some((says, error)), "{all}");
    }
}

/// Jede Frage sagt, wofür ein Platz fehlt und was die letzte Zeile bedeutet. Zeilen: so viele Welten, und diese eine.
#[test]
fn a_question_says_what_it_is_about() {
    let full = "Alle 6 Plätze für Sicherungen sind belegt";
    let short = "Die 6 Plätze für Sicherungen reichen nicht, für davor und danach braucht es je einen";
    for (start, all, text, rows, last) in [
        (
            5,
            "Stroke Sim",
            format!("{full}. Für die Welt im Bild fehlt einer"),
            7,
            "Keine, die im Bild hält nur F5 fest",
        ),
        (
            5,
            "Stroke Jump",
            format!("{full}. Für den Weg zurück vor den Sprung fehlt einer"),
            7,
            "Keine, ohne Weg zurück springen",
        ),
        (5, "Stroke Island", format!("{full}. Für diesen Wechsel fehlt einer"), 7, "Die im Bild"),
        (
            5,
            "Stroke F5",
            format!("{full}. Für den Spielstand davor fehlt einer"),
            7,
            "Keine, der Spielstand davor ist dann fort",
        ),
        (
            4,
            "Stroke Jump",
            format!("{short}. Für den Weg zurück vor den Sprung fehlt einer"),
            6,
            "Keine, ohne Weg zurück springen",
        ),
        // Auch der siebte ist belegt: Es fragt, bevor ein Strich die Insel formt.
        (
            6,
            "Calm",
            "Alle 7 Plätze für Sicherungen sind belegt. Für die Welt im Bild fehlt einer".into(),
            8,
            "Keine, die im Bild hält nur F5 fest",
        ),
        // Wohin es geht, steht nicht zur Wahl.
        (5, "Stroke Rewind", format!("{full}. Für diesen Wechsel fehlt einer"), 6, "Die im Bild"),
    ] {
        let choice = play(start, all).worlds.choice().unwrap_or_else(|| panic!("{all} fragt nicht"));
        assert_eq!(choice.text, format!("{text}. Was hier weicht, ist fort."), "{all}");
        assert_eq!((choice.rows.len(), choice.rows.last().unwrap().0.as_str()), (rows, last), "{all}");
    }
    for (all, why) in [("Stroke Jump", "Ein anderes RiverSim läuft schon"), ("Stroke Calm Jump Fails", "Platte voll")]
    {
        let choice = play(if why == "Platte voll" { 0 } else { 7 }, all).worlds.choice().unwrap();
        assert_eq!(choice.title, "Ohne Weg zurück springen?");
        assert!(choice.text.starts_with(why) && choice.text.contains("erst anhältst"), "{}", choice.text);
        assert_eq!(choice.rows, [("Springen".to_string(), Yield::Shown)]);
    }
}

/// Was im Menü steht. Ein Stern: Dieser Weg endet mit dem nächsten Sprung oder Wechsel. Zwei: und mit dem Beenden.
#[test]
fn a_way_says_where_it_leads() {
    for (start, all, ways) in [
        (0, "Stroke Jump Calm", &["Zurück ins Jahr 0**"][..]),
        (0, "Stroke Jump Calm Jump Calm", &["Zurück ins Jahr 100**"]),
        // F9 auf genau den Stand im Bild ändert nichts.
        (0, "Stroke Jump Calm F5 Calm F9 Calm", &["Zurück ins Jahr 0**"]),
        // Wer nach dem Weg zurück nur schaut, behält den Versuch. Der erste Strich entscheidet sich gegen ihn.
        (0, "Stroke Jump Calm Rewind Calm", &["Vor ins Jahr 100"]),
        (0, "Stroke Jump Calm Rewind Calm Stroke Calm", &["Vor ins Jahr 100*"]),
        (0, "Stroke Island Calm", &["Insel 1337, Jahr 0"]),
        // Auf der neuen Insel springt die Zeit: Der Weg nach Hause bleibt.
        (0, "Stroke Island Calm Jump Calm Jump Calm", &["Insel 1337, Jahr 0", "Zurück ins Jahr 100**"]),
        // Nur Zeit verging: Den Platz bekommt die nächste.
        (0, "Lapse Island Calm", &["Insel 1337, Jahr 1*"]),
        (0, "Lapse Island Calm Lapse Island Calm", &["Insel 1002, Jahr 1*"]),
        (0, "Stroke Island Calm Lapse Island Calm Lapse Island Calm", &["Insel 1004, Jahr 1*", "Insel 1337, Jahr 0"]),
        // Auch eine unberührte. Den nächsten Platz bekommt aber jede andere.
        (0, "Island Calm", &["Insel 1337, Jahr 0*"]),
        (2, "", &["Insel 100, Jahr 0", "Insel 101, Jahr 1"]),
        (2, "Island Calm F9 Calm", &["Insel 100, Jahr 0", "Insel 1004, Jahr 0*", "Insel 101, Jahr 1"]),
        // Vier verworfene Versuche zählen als einer.
        (0, "Stroke F5 Calm Stroke F9 Calm Stroke F9 Calm Lapse Stroke F9 Calm", &["Vor ins Jahr 1"]),
        // Wer nach F9 nur schaut, behält den letzten auch.
        (0, "Stroke F5 Calm Stroke F9 Calm Island Calm", &["Insel 1337, Jahr 0", "Insel 1337, Jahr 0"]),
    ] {
        let mut walk = play(start, all);
        let mut says: Vec<_> =
            walk.worlds.ways().into_iter().map(|e| e.name + ["", "*", "**"][e.ends as usize]).collect();
        says.sort();
        assert_eq!(says, ways, "{all}");
        walk.rests().unwrap();
    }
}

/// Was der Spieler hergab, liegt noch da und steht im Menü, bis das Neue geschrieben ist.
#[test]
fn a_world_given_up_stays_until_the_new_one_lies() {
    let there = |walk: &Walk<Memory>| walk.worlds.disk.holds().1.contains(&Some(0));
    let mut walk = play(5, "Stroke Sim Answer");
    assert!(there(&walk) && walk.worlds.ways().len() == 6);
    more(&mut walk, "Fails");
    assert!(there(&walk) && walk.worlds.choice().is_none(), "fragt gleich wieder");
    more(&mut walk, "Wait");
    assert!(there(&walk) && walk.worlds.choice().is_none(), "sie bleibt hergegeben");
    more(&mut walk, "Sim");
    assert!(!there(&walk) && walk.worlds.ways().len() == 5);
    // Für einen Wechsel hergegeben, der dann ausfällt, oder für „Speichern und beenden“: Für die Welt im Bild fragt es neu.
    for all in [
        "Stroke Island Answer Sim Fails Wait",
        "Stroke Jump Answer Quit Sim Fails Wait",
        "Stroke Sim SaveAndQuit Answer Fails Wait",
    ] {
        let walk = play(5, all);
        assert!(there(&walk) && walk.worlds.choice().is_some() && walk.worlds.saving.is_empty(), "{all}");
    }
    // Und für einen Sprung, der endet, bevor er begann. Die Welt im Bild hat ihren eigenen Platz.
    let mut walk = play(4, "Stroke Sim Wait Calm Stroke Jump Answer");
    assert!(walk.worlds.given.is_some());
    more(&mut walk, "Sim Sim Cancel Calm");
    assert!(there(&walk) && walk.worlds.free() && walk.worlds.given.is_none());
}

/// Esc stellt nur das Fragen ab, bis zum nächsten Strich. „Keine“ gilt für diese Welt.
#[test]
fn no_answer_only_ends_the_asking() {
    for (pick, again) in [(7, true), (6, false)] {
        let mut walk = play(5, "Stroke Sim");
        walk.step(Step::Answer, pick).unwrap();
        more(&mut walk, "Wait Wait");
        assert!(walk.worlds.choice().is_none() && walk.worlds.saving.is_empty());
        more(&mut walk, "Stroke Sim");
        assert_eq!(walk.worlds.choice().is_some(), again);
        walk.worlds.answer(Yield::Nothing, &View { island: 0, seen: 0.0, running: false, now: Instant::now() });
        assert!(!walk.worlds.unguarded(), "beim Beenden ist noch ein Platz da");
    }
    // Wo auch der siebte Platz belegt ist, fragt es vor dem ersten Strich. Esc gilt auch auf der nächsten Insel.
    let mut walk = play(6, "Calm Answer:8 Island Calm Wait");
    assert_eq!(walk.worlds.choice(), None);
    more(&mut walk, "Stroke Sim");
    assert!(walk.worlds.choice().is_some());
}

/// Hat eine Welt auch beim Beenden keinen Platz, liest er das in ihrem ersten Bild, und nur einmal: Das Dock fragt nicht.
#[test]
fn a_world_without_any_place_says_so_before_it_is_shaped() {
    let warns = |walk: &Walk<Memory>| {
        let what = "Diese Welt bekommt keinen Platz, auch beim Beenden nicht. Fest hält sie nur F5";
        walk.said.iter().filter(|(text, error)| *error && text == what).count()
    };
    for (all, count) in [
        // Hier sagt es die Frage, und nach Esc oder „Keine“ die Antwort darauf.
        ("Calm", 0),
        ("Calm Answer:8 Wait Lapse", 1),
        ("Calm Answer:8 Island Calm Wait", 2),
        ("Calm Answer:8 F9 Calm Wait", 2),
        ("Calm Answer:7 F9 Calm Jump Calm", 2),
        ("Calm Answer:8 Island Calm F9 Calm", 3),
        // Steht die Welt im Bild im Spielstand, ist noch nichts zu fragen.
        ("Crash:3 Calm Wait", 1),
        // Er gab eine her.
        ("Calm Answer Calm Stroke Sim", 0),
    ] {
        let walk = play(6, all);
        assert_eq!((warns(&walk), walk.worlds.choice().is_some()), (count, all == "Calm"), "{all}");
    }
    assert_eq!(warns(&play(5, "Stroke Sim Answer:7 Island Calm")), 0, "beim Beenden ist noch ein Platz da");
}

/// Zwischen Frage und Antwort begann etwas anderes: Das geht vor.
#[test]
fn an_answer_does_not_start_a_second_change() {
    let mut walk = play(5, "Stroke Island");
    let (asked, view) = (walk.worlds.asked.clone(), View { island: 0, seen: 0.0, running: false, now: Instant::now() });
    walk.worlds.answer(Yield::Shown, &view);
    walk.worlds.asked = asked;
    let going = walk.worlds.going.clone();
    walk.worlds.todo.clear();
    walk.worlds.answer(Yield::Shown, &view);
    assert_eq!(walk.worlds.going, going);
    let says = Do::Tell("Die neue Insel entsteht noch".into(), false, About::Event);
    assert_eq!((&walk.worlds.todo[..], walk.worlds.choice()), (&[says][..], None));
}

/// Jemand nahm die Datei der gewählten Welt, und das Spiel merkte es erst zwischen Bild und Klick: Es weicht keine, und der
/// Spieler erfährt es.
#[test]
fn an_answer_whose_world_is_gone_says_so() {
    for all in ["Stroke Sim", "Stroke Jump", "Stroke Island", "Stroke F5"] {
        let mut walk = play(5, all);
        let left = walk.worlds.all[0];
        assert_eq!(walk.step(Step::Take, left.slot), Ok(true), "{all}");
        let shown = walk.worlds.choice().unwrap_or_else(|| panic!("{all}: keine Frage"));
        assert!(shown.rows.iter().any(|(_, what)| *what == Yield::World(left.way)), "{all}");
        walk.worlds.look();
        walk.worlds.todo.clear();
        walk.worlds.answer(Yield::World(left.way), &View { island: 0, seen: 0.0, running: false, now: Instant::now() });
        let says = "Zu dieser Welt führt kein Weg mehr. Bitte noch einmal";
        assert_eq!(walk.worlds.todo[..], [Do::Tell(says.into(), true, About::Event)], "{all}");
        assert!(walk.worlds.free() && walk.worlds.saving.is_empty() && walk.worlds.given.is_none(), "{all}");
    }
}

/// Was der Dialog zum Beenden mitten in einem Sprung weiß, und was der nächste Start danach wirklich anbietet. „Beenden“:
/// ohne einen Strich die Welt davor, wenn eine Datei sie hat, sonst die mitten daraus. Nach „Speichern und beenden“ steht
/// die mitten daraus im Spielstand, und die davor ist fort.
#[test]
fn a_jump_says_what_quitting_leaves() {
    for (start, all, bare, struck, lies) in [
        (0, "Stroke Jump Sim Sim Sim", false, false, &["Jahr 0"][..]),
        (0, "Stroke Jump Sim Sim Sim Stroke", false, true, &["Jahr 50"]),
        (5, "Stroke Jump Answer:6 Sim Sim", true, false, &["Jahr 50"]),
        (5, "Stroke Jump Answer:6 Sim Sim Stroke", true, true, &["Jahr 50"]),
        // Die davor steht im Spielstand.
        (0, "Stroke F5 Calm Jump Sim Sim", false, false, &[]),
        (5, "Stroke F5 Answer:6 Calm Jump Sim", false, false, &[]),
        (5, "Stroke F5 Answer:6 Calm Jump Sim Stroke", false, true, &["Jahr 50"]),
        (7, "Stroke Jump Answer Sim", true, false, &[]),
    ] {
        for (how, lies) in [(Step::Quit, lies), (Step::SaveAndQuit, &[])] {
            let mut walk = play(start, all);
            let jump = walk.worlds.jump().unwrap();
            assert_eq!((jump.bare, jump.struck), (bare, struck), "{all}");
            assert_eq!(walk.step(how, 0), Ok(true), "{all}");
            walk.rests().unwrap();
            if let Some(answers) = walk.answers() {
                // Für den Spielstand davor fehlt ein Platz: „Keine“.
                walk.step(Step::Answer, answers.len() - 2).unwrap();
                walk.rests().unwrap();
            }
            assert_eq!(walk.sessions, 2, "{how:?} nach {all}");
            let mut names: Vec<_> = walk.worlds.ways().into_iter().map(|entry| entry.name).collect();
            names.retain(|name| name.starts_with("Insel 1337"));
            let lies: Vec<_> = lies.iter().map(|year| format!("Insel 1337, {year}")).collect();
            assert_eq!(names, lies, "{how:?} nach {all}");
        }
    }
}

/// Gibt es mehrere Welten eines Namens, sagt erst das Alter, welche weicht.
#[test]
fn what_gives_way_is_named_with_its_age() {
    let mut walk = play(5, "Stroke Sim");
    let left = &mut walk.worlds.all[0];
    left.world.as_mut().unwrap().at = SystemTime::now().checked_sub(std::time::Duration::from_secs(185));
    let way = left.way;
    walk.worlds.answer(Yield::World(way), &View { island: 0, seen: 0.0, running: false, now: Instant::now() });
    let says = "„Insel 100, Jahr 0 (vor 3 Min.)“ weicht, sobald die andere Welt gesichert ist";
    assert!(walk.worlds.todo.contains(&Do::Tell(says.into(), false, About::Event)), "{:?}", walk.worlds.todo);
}

/// Ging am Ende etwas schief, räumt das Spiel nichts weg.
#[test]
fn an_end_with_an_error_keeps_every_file() {
    for (done, left) in [(true, 1), (false, 2)] {
        let mut walk = play(0, "Stroke Jump Calm Wait Calm");
        walk.worlds.ended(done);
        assert_eq!(walk.worlds.disk.holds().1.into_iter().flatten().count(), left);
    }
}

/// Steht die Welt im Bild im Spielstand, bleibt das Jahr vor ihrem letzten Sprung nicht liegen. Sonst sammelte jede Sitzung
/// eins an, und bald fragte jedes F5 nach einem Platz.
#[test]
fn a_saved_world_leaves_no_year_behind() {
    let mut walk = play(0, "Stroke Calm Jump Calm F5 Calm");
    assert_eq!(walk.worlds.ways().len(), 1);
    more(&mut walk, "Quit");
    let (save, places, _) = walk.worlds.disk.holds();
    assert!(save.is_some() && places == [None; PLACES], "{places:?}");
}

/// Eine unberührte Insel macht ihr Seed jederzeit wieder: Auch der Weg vor ihren Sprung hält keinen Platz.
#[test]
fn an_untouched_island_never_holds_a_place() {
    let mut walk = play(4, "Jump Calm");
    assert_eq!(walk.worlds.disk.holds().1.into_iter().flatten().count(), 6);
    more(&mut walk, "Stroke Sim");
    assert_eq!(walk.worlds.choice(), None);
    more(&mut walk, "Wait Calm");
    assert!(walk.worlds.own.is_some());
}

/// Die automatische Sicherung nimmt nie den Weg vor den letzten Sprung, auch wenn dort nur Zeit verging.
#[test]
fn a_backup_never_takes_the_way_back() {
    let walk = play(4, "Lapse Jump Calm Wait Calm");
    assert!(walk.worlds.own.is_none() && walk.worlds.ways().iter().any(|entry| entry.name == "Zurück ins Jahr 1"));
}

/// „Speichern und beenden“, und für den Spielstand davor gab er eine Welt her: Er bekommt ihren Platz noch jetzt.
#[test]
fn the_save_before_gets_its_place_while_quitting() {
    let mut walk = play(6, "Calm Answer:8 Stroke SaveAndQuit Answer");
    walk.rests().unwrap();
    assert_eq!((walk.worlds.disk.holds().2.len(), walk.worlds.ways().len()), (0, 7));
}

/// Der Weg zurück schreibt nicht auf den Platz, von dem er lädt, auch wenn dort die unwichtigste Welt liegt.
#[test]
fn going_back_never_writes_over_the_goal() {
    const FULL: &[(usize, bool)] = &[(0, true), (1, true), (2, true), (3, true), (4, true), (5, false)];
    let mut walk = Start(FULL, false, false).walk();
    more(&mut walk, "Lapse Rewind:5 Calm");
    assert!(walk.said.pop().unwrap().0.starts_with("Wieder im Jahr 5, angehalten"));
}

/// Scheitert das Schreiben, bleibt das Spiel offen. Wer dann noch einmal „Beenden“ wählt, hat es gelesen und darf gehen.
#[test]
fn quitting_waits_for_the_file() {
    let mut walk = play(0, "Stroke Calm Quit Fails");
    assert!(!walk.worlds.leaving() && walk.worlds.unguarded());
    let sessions = walk.sessions;
    more(&mut walk, "Quit");
    assert_eq!(walk.sessions, sessions + 1);
    let mut walk = play(0, "Stroke Calm SaveAndQuit");
    assert!(walk.worlds.leaving() && walk.sessions == 1, "geht, bevor die Datei steht");
    more(&mut walk, "Sim");
    assert_eq!((walk.sessions, walk.worlds.disk.head(Spot::Save).is_some()), (2, true));
}

/// Gesprungen und gleich abgebrochen, bevor Zeit verging: Es ist derselbe Stand, und das Menü führt, wohin es führte.
#[test]
fn a_jump_that_went_nowhere_changes_nothing() {
    let walk = play(0, "Jump Cancel Calm");
    assert_eq!((walk.worlds.worth(), walk.worlds.unsaved()), (Worth::Fresh, false));
    for (all, saved) in [("Stroke F5 Calm", true), ("Stroke Jump Calm", false), ("Stroke Jump Calm Wait Calm", true)] {
        let mut walk = play(0, all);
        let ways = walk.worlds.ways();
        more(&mut walk, "Jump Sim Cancel Calm");
        assert_eq!((walk.worlds.ways(), walk.worlds.unsaved()), (ways, false), "{all}, {saved}");
    }
}

/// Von selbst sichert das Spiel nur, was in keiner Datei steht, frühestens nach [`AUTOSAVE`], nie neben etwas anderem, und
/// nach einem Fehler erst nach derselben Zeit wieder.
#[test]
fn the_world_saves_itself_when_it_changed_and_time_passed() {
    let saves = |walk: &Walk<Memory>| !walk.worlds.saving.is_empty();
    let wait = |walk: &mut Walk<Memory>, parts: f64| {
        walk.now += AUTOSAVE.mul_f64(parts);
        let view = walk.view();
        walk.worlds.tick(true, &view);
        walk.carry_out().unwrap();
        saves(walk)
    };
    assert!(!wait(&mut play(0, ""), 9.0), "eine frische Insel");
    let mut walk = play(0, "Lapse");
    assert!(!wait(&mut walk, 0.9) && wait(&mut walk, 0.2));
    more(&mut walk, "Fails");
    assert!(!wait(&mut walk, 0.9) && wait(&mut walk, 0.2), "nach einem Fehler");
    more(&mut walk, "Sim");
    assert!(!wait(&mut walk, 9.0), "steht schon da");
    more(&mut walk, "Lapse");
    assert!(wait(&mut walk, 1.0));
    more(&mut walk, "Sim F5 Calm");
    assert!(!wait(&mut walk, 9.0), "steht im Spielstand");
    for busy in ["Lapse Jump Sim", "Lapse Island Sim", "Lapse F5", "Lapse SaveAndQuit", "Lapse Dies"] {
        let mut walk = play(0, busy);
        let before = walk.worlds.saving.clone();
        wait(&mut walk, 9.0);
        assert_eq!(walk.worlds.saving, before, "{busy}");
    }
    let mut walk = play(0, "Lapse");
    walk.now += AUTOSAVE;
    let view = walk.view();
    walk.worlds.tick(false, &view);
    assert!(!saves(&walk), "der Pinsel malt noch");
}

/// Dass sie scheitert, sagt das Spiel einmal. Gab der Spieler inzwischen eine Welt dafür her, soll er es wieder wissen.
#[test]
fn a_failing_autosave_stays_quiet() {
    let mut walk = play(0, "Stroke Calm Wait Fails Wait Fails Wait Fails");
    assert_eq!(walk.said.len(), 1, "{:?}", walk.said);
    assert!(walk.worlds.unguarded());
    more(&mut walk, "Wait Sim");
    assert!(!walk.worlds.unguarded());
    // Gelang dazwischen eine, ist es eine neue Störung.
    more(&mut walk, "Stroke Sim Wait Fails");
    assert_eq!(walk.said.len(), 2, "{:?}", walk.said);
    let walk = play(5, "Stroke Sim Answer Fails");
    assert_eq!(walk.said.len(), 2, "{:?}", walk.said);
}

/// Der Spieler sah nicht mehr, dass sein F5 scheiterte: „Beenden“ wartete schon darauf.
#[test]
fn an_f5_that_fails_after_quit_keeps_the_game_open() {
    let mut walk = play(0, "Stroke Sim F5 Quit Fails");
    assert!(!walk.worlds.leaving() && !walk.ended);
    assert_eq!(walk.said.pop(), Some(("Platte voll. Das Spiel bleibt offen".into(), true)));
    // Beim zweiten Mal hat er es gelesen.
    more(&mut walk, "Quit");
    assert!(walk.ended);
    // Ein F5 dahinter kann es noch gutmachen, auch nach einer Sicherung.
    for all in ["Stroke Sim F5 Lapse F5 Quit Fails", "Stroke Sim Wait F5 Quit Fails"] {
        let mut walk = play(0, all);
        assert!(walk.worlds.leaving(), "{all}");
        more(&mut walk, "Calm");
        assert!(walk.ended && walk.worlds.disk.holds().0.is_some(), "{all}");
    }
}

/// Dass vorher etwas scheiterte, heißt nicht, dass er ohne diese Welt gehen will.
#[test]
fn quitting_tries_again_after_a_failure() {
    for before in ["Stroke Sim Wait Fails", "Stroke Sim F5 Fails", "Stroke Sim Quit Fails Stroke Sim"] {
        let mut walk = play(0, before);
        more(&mut walk, "Quit Fails");
        assert!(!walk.worlds.leaving() && !walk.ended, "{before}");
        let says = "Die Welt lässt sich nicht sichern: Platte voll. Das Spiel bleibt offen";
        assert_eq!(walk.said.pop(), Some((says.into(), true)), "{before}");
        more(&mut walk, "Quit");
        assert!(walk.ended, "{before}");
    }
}

/// Hergegeben ist eine Welt nur für diesen einen Versuch.
#[test]
fn what_was_given_for_nothing_stays() {
    let mut worlds = play(5, "Stroke Sim Answer:7 F9").worlds;
    let way = worlds.all[0].way;
    worlds.disk.delete(Spot::Save);
    let view = View { island: 1, seen: 0.0, running: false, now: Instant::now() };
    worlds.answer(Yield::World(way), &view);
    assert_eq!(worlds.given, None);
}

/// Ein Ablauf (`--demo`, `--lapse`) lässt nichts zurück und rührt nichts an, was da liegt.
#[test]
fn a_script_leaves_the_folder_alone() {
    let lies = STARTS[7].walk().worlds.disk;
    let mut worlds = Worlds::new(lies.clone());
    let view = View { island: 1, seen: 0.0, running: false, now: Instant::now() + AUTOSAVE * 9 };
    let stamp = |state| Stamp { world: 1, state, year: state as f64 };
    worlds.begin(1, None, true, &[]);
    worlds.meet(stamp(1), Instant::now());
    worlds.touch();
    worlds.meet(stamp(2), Instant::now());
    worlds.tick(true, &view);
    worlds.go(Wish::Jump(9.0), &view);
    assert_eq!(std::mem::take(&mut worlds.todo), [Do::Jump(9.0)]);
    worlds.meet(stamp(3), Instant::now());
    worlds.jump_ended(&view);
    worlds.todo.clear();
    worlds.finish(&view);
    worlds.ended(true);
    assert_eq!((&worlds.todo[..], worlds.unguarded(), &worlds.disk), (&[][..], false, &lies));
}

/// Wer mit einer weggelegten Welt beginnt, sucht sie. Ihre Datei weicht vielleicht bald, also bekommt sie einen Platz.
#[test]
fn a_laid_world_that_is_opened_gets_a_place() {
    for (from_laid, saves) in [(false, &[][..]), (true, &[Do::Save(Spot::Place(0))])] {
        let mut worlds = Worlds::new(STARTS[0].walk().worlds.disk);
        let view = View { island: 1, seen: 0.0, running: false, now: Instant::now() };
        worlds.from_laid = from_laid;
        worlds.begin(1, Some(false), false, &[]);
        worlds.meet(Stamp { world: 1, state: 1, year: 0.0 }, Instant::now());
        worlds.finish(&view);
        worlds.todo.retain(|what| !matches!(what, Do::Event(_)));
        assert_eq!(worlds.todo, saves);
    }
}

/// Ein Fehler beendet nur, was in der Simulation wirklich endete.
#[test]
fn an_error_ends_only_what_failed() {
    use Failed::*;
    let view = View { island: 1, seen: 0.0, running: true, now: Instant::now() };
    for (all, what, goes, saves, runs) in [
        ("Stroke Calm Jump Sim", Part, true, false, None),
        ("Stroke Calm Jump Sim", Full, true, false, None),
        // Ein Schritt des Zeitraffers, der Sprung wartet dahinter.
        ("Stroke Calm Jump Sim", Step, true, false, Some(false)),
        ("Stroke Calm Jump Sim", Jump, false, false, None),
        ("Stroke Calm Jump", Part, true, true, None),
        ("Stroke Calm Island", Step, true, true, Some(false)),
        ("Stroke Calm Island", Save, false, false, None),
        ("Stroke Calm Island Sim", World, false, false, None),
        ("Stroke Calm Island", Thread, false, false, Some(false)),
        // Vor dem Laden hielt der Zeitraffer an.
        ("Lapse Rewind", Save, false, false, Some(true)),
        ("Lapse F9 Sim", World, false, false, Some(true)),
        ("Lapse Rewind Sim", World, false, false, Some(true)),
        ("Rewind Sim", World, false, false, None),
    ] {
        let mut walk = play(2, all);
        walk.worlds.failed(what, "Fehler".into(), &view);
        let run = walk.worlds.todo.iter().find_map(|what| if let Do::Run(on) = what { Some(*on) } else { None });
        let is = (!walk.worlds.free(), !walk.worlds.saving.is_empty(), run);
        assert_eq!(is, (goes, saves, runs), "{all}, {what:?}");
        assert_eq!(walk.worlds.gone(), what == Thread);
    }
    assert_eq!(play(5, "Stroke Sim Dies").worlds.choice(), None, "keine Antwort hülfe noch");
    // Eben nahm jemand die Datei, und das Menü bot sie noch an.
    let mut walk = play(2, "Calm Take");
    let way = walk.worlds.all[0].way;
    walk.worlds.go(Wish::Rewind(way), &view);
    let says = "Zu dieser Welt führt kein Weg mehr. Die im Bild bleibt";
    assert!(walk.worlds.todo.contains(&Do::Tell(says.into(), true, About::Event)), "{:?}", walk.worlds.todo);
    assert!(walk.worlds.free() && walk.worlds.left(way).is_none());
}

/// Der Dialog zum Beenden warnt, wenn ohne F5 fort wäre, was seitdem geschah.
#[test]
fn quitting_warns_when_nothing_is_kept() {
    for (start, all, warns) in [
        (0, "Stroke", false),
        (0, "Stroke Calm Wait Fails", true),
        (5, "Stroke", false),
        (6, "", false),
        (6, "Lapse", true),
        (7, "Stroke", true),
    ] {
        assert_eq!(play(start, all).worlds.unguarded(), warns, "STARTS[{start}], {all}");
    }
}
