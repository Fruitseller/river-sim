//! Wann jedes Bild wirklich am Schirm stand (`renderer::shown`, Schalter `screen_age`): alle fünf Sekunden eine Zeile
//! `ALTER` mit echten und gezeigten Bildern/s, ihren Abständen, ihrem Alter und der Zeit von der Eingabe bis zum
//! Schirm. Mit Zwischenbildern steht dahinter, wie viel später ein echtes Bild kommt als vorher ohne sie.
//!
//! Ohne den Schalter entsteht nichts davon, auch kein Rückruf an der Fläche.

use std::time::{Duration, Instant};

use renderer::shown::{Image, Shown, Summary};

use crate::journal::Journal;

/// Abstand der Zeilen.
const REPORT: Duration = Duration::from_secs(5);
/// Kürzere Abschnitte sagen nichts.
const LEAST: Duration = Duration::from_secs(1);

pub struct Age {
    shown: Shown,
    since: Instant,
    toll: Toll,
}

/// Was Zwischenbilder an Latenz kosten.
#[derive(Default)]
struct Toll {
    /// Läuft der Abschnitt mit ihnen?
    between: bool,
    /// Alter echter Bilder (Median, ms) im letzten Abschnitt ohne sie, bei derselben Fenstergröße.
    plain: Option<f64>,
}

impl Age {
    pub fn new(shown: Shown) -> Age {
        Age { shown, since: Instant::now(), toll: Toll::default() }
    }

    /// Bei jeder Eingabe, `at` = wann sie geschah (`shown::event_time`). Beim Controller ist es, wann das Spiel sie
    /// abholte: Ihr Alter erscheint damit bis zu einen Bildabstand zu klein.
    pub fn input(&mut self, at: f64) {
        self.shown.input(at);
    }

    /// Jüngste Eingabe bis jetzt.
    pub fn newest(&self) -> Option<f64> {
        self.shown.newest()
    }

    /// Dieses Bild ist übergeben.
    pub fn handed(&mut self, image: Image) {
        self.shown.handed(image);
    }

    /// Niemand sieht das Fenster.
    pub fn pause(&mut self) {
        self.shown.pause();
    }

    /// Andere Größe, andere Last: Der Vergleichswert gilt nicht mehr.
    pub fn resized(&mut self) {
        self.toll.plain = None;
    }

    /// Nach jedem Bild. Mit dem Umschalten beginnt ein neuer Abschnitt.
    pub fn report(&mut self, journal: &mut Journal, between: bool) {
        if self.since.elapsed() >= REPORT || between != self.toll.between {
            self.tell(journal);
            self.toll.between = between;
        }
    }

    /// Der letzte Abschnitt, und alle Bilder einzeln neben das Protokoll: Was die Zeilen nicht beantworten, braucht so
    /// keinen zweiten Lauf.
    pub fn close(&mut self, journal: &mut Journal) {
        self.tell(journal);
        let path = renderer::resources::log_file(None).with_extension("schirm.csv");
        let line = match std::fs::write(&path, self.shown.csv()) {
            Ok(()) => format!("Bilder am Schirm: {}", path.display()),
            Err(e) => format!("{} nicht schreibbar: {e}", path.display()),
        };
        journal.write(&line);
        journal.say(line);
    }

    fn tell(&mut self, journal: &mut Journal) {
        let ran = std::mem::replace(&mut self.since, Instant::now()).elapsed();
        let summary = self.shown.take();
        if ran >= LEAST {
            let line = self.toll.describe(&summary);
            journal.write(&line);
            journal.say(line);
        }
    }
}

impl Toll {
    fn describe(&mut self, s: &Summary) -> String {
        let with = if self.between { "mit Zwischenbildern" } else { "ohne Zwischenbilder" };
        let line = format!("ALTER {with} | {}", s.describe());
        let Some([age, ..]) = s.real_age else { return line };
        if !self.between {
            self.plain = Some(age);
            return line;
        }
        // In Ruhe und im Strich gehen echte Bilder sofort hinaus.
        if s.between == 0 {
            return line;
        }
        match self.plain {
            Some(plain) => {
                let word = if age < plain { "früher" } else { "später" };
                let by = (age - plain).abs();
                format!("{line} | echtes Bild {by:.1} ms {word} als ohne Zwischenbilder ({age:.1} statt {plain:.1})")
            }
            None => {
                format!("{line} | Aufschlag unbekannt: Bei dieser Fenstergröße lief noch nichts ohne Zwischenbilder")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(age: f64, between: u32) -> Summary {
        Summary {
            hertz: 120.0,
            real: 60.0,
            shown: if between > 0 { 120.0 } else { 60.0 },
            between,
            repeats: 0,
            dropped: 0,
            unknown: 0,
            tick: None,
            gap: Some([8.3, 8.4, 16.7]),
            age: Some([0.0; 3]),
            real_age: Some([age, age + 1.0, age + 2.0]),
            real_delay: None,
            between_delay: None,
            wait: None,
            jerk: None,
        }
    }

    /// Verglichen wird nur mit dem, was im selben Lauf gemessen ist.
    #[test]
    fn the_toll_needs_a_run_without_pictures_between() {
        let mut toll = Toll { between: true, plain: None };
        let line = toll.describe(&summary(31.0, 300));
        assert!(line.starts_with("ALTER mit Zwischenbildern | "), "{line}");
        assert!(line.contains("Aufschlag unbekannt"), "{line}");

        toll.between = false;
        let line = toll.describe(&summary(22.5, 0));
        assert!(line.starts_with("ALTER ohne Zwischenbilder | "), "{line}");
        assert!(!line.contains("statt"), "{line}");

        toll.between = true;
        let line = toll.describe(&summary(31.0, 300));
        assert!(line.ends_with("echtes Bild 8.5 ms später als ohne Zwischenbilder (31.0 statt 22.5)"), "{line}");
        // Alles in Ruhe: Es gab keine, also auch keinen Aufschlag.
        let line = toll.describe(&summary(22.0, 0));
        assert!(!line.contains("statt"), "{line}");
        assert_eq!(toll.plain, Some(22.5));
    }
}
