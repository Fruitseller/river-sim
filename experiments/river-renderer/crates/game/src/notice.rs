//! Was das Spiel dem Menschen sagt, und wie lange es dasteht. Ohne GPU prüfbar.

use std::time::{Duration, Instant};

use renderer::between::Why;
use renderer::pace::Lack;

use crate::ui::format::years;
use crate::worlds::Ends;

const LEAST: Duration = Duration::from_secs(4);
const LEAST_ERROR: Duration = Duration::from_secs(12);
/// So lange gibt es keine Zwischenbilder, bis das eine Meldung wert ist. Bis die ersten kommen, dauert es kürzer.
const LACKING: Duration = Duration::from_millis(1500);

/// Meldung für den Menschen.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// Wovon eine Meldung handelt. Stimmt es nicht mehr, verschwindet sie, auch ungelesen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About {
    /// Es ist geschehen und bleibt wahr.
    Event,
    /// Der Blick, zu dem eine Taste führte: der so vielte der Sitzung.
    View(u32),
    /// Die Welt steht, seit sie geladen ist.
    Halt,
    /// Die Welt, aus der man eben kam: Der nächste Sprung oder Tausch macht eine andere daraus.
    Before,
    /// Die Zwischenbilder. Die nächste Meldung darüber löst sie ab, vor anderen wartet sie.
    Pictures,
}

/// Was Zwischenbilder gerade bringen, und was sie kosten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra {
    /// Bilder/s.
    pub real: u32,
    pub shown: u32,
    /// So viele ms später als ohne sie ist eine Eingabe ganz zu sehen.
    pub later: u32,
}

impl Extra {
    pub fn text(&self) -> String {
        let Extra { real, shown, later } = self;
        format!("Zwischenbilder: {real} echte, {shown} gezeigte Bilder/s, Bedienung rund {later} ms später")
    }
}

/// Weshalb gerade keine laufen. `pace` zählt nur, wenn der Takt keine vorsieht.
pub fn lack(why: Why, pace: Lack) -> &'static str {
    match why {
        Why::Room => match pace {
            Lack::Free => "der geregelte Takt ist aus",
            Lack::Screen => "die Bildrate des Schirms passt nicht",
            Lack::Locked => "sie kamen zu spät, bald neuer Versuch",
            Lack::Load => "die Grafikkarte ist ausgelastet",
        },
        Why::Unsupported => "dieses System kann sie nicht",
        Why::Building => "sie werden noch vorbereitet",
        Why::Still => "das Bild steht",
        Why::Stroke => "der Pinsel formt",
        Why::Gap => "die Bilder kommen zu ungleichmäßig",
        Why::Loading => "die Welt lädt",
        _ => "das Bild wechselt",
    }
}

/// Wann über Zwischenbilder etwas zu sagen ist.
#[derive(Default)]
pub struct Pictures {
    /// Echte und gezeigte Bilder/s der letzten Meldung, darin `None` = keine Zwischenbilder.
    told: Option<Option<[u32; 2]>>,
    /// Seit wann es keine gibt.
    lacking: Option<Instant>,
}

impl Pictures {
    /// Gehen sie an oder auf eine andere Stufe, sofort. Gibt es länger keine, einmal mit dem Grund, bis wieder welche
    /// laufen. `Err(None)`: Es gibt keine, und jeder sieht, warum (Strich, Ruhe).
    pub fn news(&mut self, state: Result<Extra, Option<&str>>, now: Instant) -> Option<String> {
        let (new, text) = match state {
            Ok(extra) => (Some([extra.real, extra.shown]), extra.text()),
            Err(Some(why)) => (None, format!("Keine Zwischenbilder: {why}")),
            Err(None) => {
                self.lacking = None;
                return None;
            }
        };
        let since = *self.lacking.get_or_insert(now);
        if new.is_some() {
            self.lacking = None;
        } else if now - since < LACKING {
            return None;
        }
        (self.told.replace(new) != Some(new)).then_some(text)
    }
}

/// Was davon gerade stimmt.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub views: u32,
    pub running: bool,
    /// Läuft ein Zeitsprung oder ein Tausch der Welt?
    pub busy: bool,
}

pub struct Told {
    pub notice: Notice,
    pub at: Instant,
    pub about: About,
}

impl Told {
    pub fn new(text: String, error: bool, about: About) -> Told {
        Told { notice: Notice { text, error }, at: Instant::now(), about }
    }

    /// Steht sie `age` nach ihrem Beginn noch da? Mindestens so lange, wie man braucht, um sie zu bemerken und zu
    /// lesen, es sei denn, sie stimmt nicht mehr.
    pub fn stands(&self, age: Duration, now: Now) -> bool {
        let least = if self.notice.error { LEAST_ERROR } else { LEAST };
        let reading = Duration::from_millis(1000 + self.notice.text.chars().count() as u64 * 1000 / 15);
        let true_yet = match self.about {
            About::Event | About::Pictures => true,
            About::View(count) => count == now.views,
            About::Halt => !now.running && !now.busy,
            About::Before => !now.busy,
        };
        true_yet && age < least.max(reading)
    }
}

/// Wo der Weg zurück liegt, wenn es einen gibt, und wann er endet: Sonst wäre die Welt fort, die das Spiel eben noch
/// versprach.
pub fn way_back(ends: Option<Ends>) -> String {
    ends.map_or(String::new(), |ends| format!(". Im Menü Zeitsprung geht es zurück{}", until(ends)))
}

/// Bis wann ein Weg gilt.
pub fn until(ends: Ends) -> &'static str {
    match ends {
        Ends::Never => "",
        Ends::Leaving => ", bis zum nächsten Sprung oder Wechsel",
        Ends::Quitting => ", bis zum nächsten Sprung, Wechsel oder Beenden",
    }
}

/// Was am Ende eines Zeitsprungs zu sagen ist, und ob es ein Fehler ist. `back`: was davor führt. `unsaved`: weshalb nichts.
pub fn jump_ended(year: f64, back: &str, unsaved: Option<String>) -> (String, bool) {
    let error = unsaved.is_some();
    let back = unsaved.map_or(back.into(), |e| format!(". Davor geht es nicht zurück: {e}"));
    (format!("Zeitsprung zu Ende: Jahr {}{back}", years(year)), error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str, error: bool, about: About) -> Told {
        Told::new(text.into(), error, about)
    }

    /// So lange (s) steht sie, auf eine Zehntelsekunde.
    fn stays(told: &Told) -> f32 {
        let tenths = (0..600).take_while(|k| told.stands(Duration::from_millis(100 * k), Now::default()));
        tenths.count() as f32 / 10.0
    }

    /// Eine lange Meldung steht, bis sie gelesen sein kann, eine kurze nicht länger als nötig.
    #[test]
    fn a_message_stays_until_it_can_be_read() {
        assert_eq!(stays(&told("Wind: still", false, About::Event)), 4.0);
        assert_eq!(stays(&told("Platte voll", true, About::Event)), 12.0);
        let long =
            "Gespeichert: Jahr 1.895, 103 MB. Das Bild zeigte noch Jahr 1.860. Der Spielstand davor ist aufgehoben";
        assert!((7.0..9.0).contains(&stays(&told(long, false, About::Event))));
        assert!(stays(&told(&long.repeat(3), true, About::Event)) > 20.0);
    }

    /// Wer Zwischenbilder einschaltet, erfährt, ob sie laufen, und wenn nicht, warum. Aber nur einmal.
    #[test]
    fn pictures_between_say_what_they_do() {
        let start = Instant::now();
        let mut pictures = Pictures::default();
        let mut at = |s: f32, state| pictures.news(state, start + Duration::from_secs_f32(s));
        let extra = |real| Extra { real, shown: 120, later: 12 };
        let busy = Err(Some(lack(Why::Room, Lack::Load)));
        let says = |why: &str| Some(format!("Keine Zwischenbilder: {why}"));
        assert_eq!((at(0.0, busy), at(1.4, busy)), (None, None), "vielleicht kommen gleich welche");
        assert_eq!(at(1.6, busy), says("die Grafikkarte ist ausgelastet"));
        assert_eq!(at(9.0, Err(Some("etwas anderes"))), None, "einmal genügt");
        assert_eq!(at(10.0, Ok(extra(60))), Some(extra(60).text()));
        assert_eq!(at(11.0, Ok(Extra { later: 13, ..extra(60) })), None);
        assert_eq!(at(12.0, Ok(extra(40))), Some(extra(40).text()));
        // Ein Aussetzer, ein Strich und die Ruhe danach sind keine Meldung wert.
        assert_eq!((at(13.0, busy), at(14.0, Ok(extra(40)))), (None, None));
        assert_eq!((at(15.0, busy), at(16.0, Err(None)), at(17.0, busy)), (None, None, None));
        assert_eq!(at(18.6, Err(Some(lack(Why::Room, Lack::Locked)))), says("sie kamen zu spät, bald neuer Versuch"));
    }

    /// Gibt es vor einen Zeitsprung kein Zurück, ist das ein Fehler.
    #[test]
    fn the_end_of_a_jump_says_how_to_get_back() {
        let ended = |back, unsaved: Option<&str>| jump_ended(1000.0, back, unsaved.map(String::from));
        let says = |rest: &str| format!("Zeitsprung zu Ende: Jahr 1.000{rest}");
        assert_eq!(ended("", Some("Platte voll")), (says(". Davor geht es nicht zurück: Platte voll"), true));
        assert_eq!(ended("", None), (says(""), false), "abgebrochen, bevor er begann");
        let back = ". Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung, Wechsel oder Beenden";
        assert_eq!(ended(&way_back(Some(Ends::Quitting)), None), (says(back), false));
    }

    /// Sie endet mit dem, wovon sie handelt, und nur damit.
    #[test]
    fn a_message_ends_with_what_it_is_about() {
        let still = Now::default();
        let kinds = [About::Event, About::Halt, About::Before, About::View(0)];
        for (what, now, stand) in [
            ("alles steht", still, [true; 4]),
            ("Zeitraffer", Now { running: true, ..still }, [true, false, true, true]),
            ("Zeitsprung", Now { busy: true, ..still }, [true, false, false, true]),
            ("anderer Blick", Now { views: 1, ..still }, [true, true, true, false]),
        ] {
            for (about, stand) in kinds.into_iter().zip(stand) {
                assert_eq!(told("x", false, about).stands(Duration::ZERO, now), stand, "{what}: {about:?}");
            }
        }
    }
}
