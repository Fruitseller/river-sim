//! Was das Spiel dem Menschen sagt, und wie lange es dasteht. Ohne GPU prüfbar.

use std::time::{Duration, Instant};

use crate::ui::format::years;
use crate::worlds::Ends;

const LEAST: Duration = Duration::from_secs(4);
const LEAST_ERROR: Duration = Duration::from_secs(12);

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
    /// Die Welt steht, seit sie geladen ist.
    Halt,
    /// Die Welt, aus der man eben kam: Der nächste Sprung oder Tausch macht eine andere daraus.
    Before,
}

/// Was davon gerade stimmt.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub running: bool,
    /// Läuft ein Zeitsprung oder ein Tausch der Welt?
    pub busy: bool,
}

pub struct Told {
    pub notice: Notice,
    pub at: Instant,
    about: About,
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
            About::Event => true,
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
        let kinds = [About::Event, About::Halt, About::Before];
        for (what, now, stand) in [
            ("alles steht", still, [true, true, true]),
            ("Zeitraffer", Now { running: true, ..still }, [true, false, true]),
            ("Zeitsprung", Now { busy: true, ..still }, [true, false, false]),
        ] {
            for (about, stand) in kinds.into_iter().zip(stand) {
                assert_eq!(told("x", false, about).stands(Duration::ZERO, now), stand, "{what}: {about:?}");
            }
        }
    }
}
