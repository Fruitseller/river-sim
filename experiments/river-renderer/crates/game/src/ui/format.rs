//! Zahlen in deutscher Schreibweise, und wie die Welten im Menü heißen.

use std::time::SystemTime;

use crate::worlds::Entry;

/// Ganze Jahre mit Tausenderpunkten, abgerundet.
pub fn years(year: f64) -> String {
    let digits = format!("{}", year.max(0.0) as u64);
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// „, 1.000 Jahre später“ oder „früher“ hinter einem Satz, zwischen den Jahren, die im Bild standen. Im selben leer.
pub fn since(then: f64, now: f64) -> String {
    let gap = now.floor() - then.floor();
    match years(gap.abs()).as_str() {
        "0" => String::new(),
        n => format!(", {n} Jahr{} {}", if n == "1" { "" } else { "e" }, if gap > 0.0 { "später" } else { "früher" }),
    }
}

/// Name und Alter je Welt. Heißen zwei gleich und sind gleich alt, steht das Alter genauer da, und hilft auch das nicht,
/// bekommt die spätere eine Nummer.
pub fn worlds(all: &[Entry]) -> Vec<[String; 2]> {
    let says = |fine| move |entry: &Entry| [entry.name.clone(), ago(entry.at, fine)];
    let rough: Vec<_> = all.iter().map(says(false)).collect();
    let twin = |own: &[String; 2]| rough.iter().filter(|other| *other == own).count() > 1;
    let mut lines: Vec<[String; 2]> = Vec::new();
    for (world, own) in all.iter().zip(&rough) {
        let line = if twin(own) { says(true)(world) } else { own.clone() };
        let numbered = |k| [if k == 1 { line[0].clone() } else { format!("{} ({k})", line[0]) }, line[1].clone()];
        let line = (1..).map(numbered).find(|line| !lines.contains(line));
        lines.extend(line);
    }
    lines
}

/// Wie lange das her ist, `fine` = mit der nächstkleineren Einheit. Ohne Auskunft leer.
fn ago(at: Option<SystemTime>, fine: bool) -> String {
    let Some(at) = at else { return String::new() };
    let all = at.elapsed().unwrap_or_default().as_secs();
    let (days, hours, minutes, seconds) = (all / 86_400, all / 3600 % 24, all / 60 % 60, all % 60);
    let days_ago = if days == 1 { "1 Tag".into() } else { format!("{} Tagen", years(days as f64)) };
    let (long, short) = match (days, hours, minutes) {
        (0, 0, 0) if !fine => return "eben".into(),
        (0, 0, 0) => (format!("{seconds} Sek."), String::new()),
        (0, 0, _) => (format!("{minutes} Min."), format!(" {seconds} Sek.")),
        (0, _, _) => (format!("{hours} Std."), format!(" {minutes} Min.")),
        _ => (days_ago, format!(" {hours} Std.")),
    };
    format!("vor {long}{}", if fine { &short } else { "" })
}

pub fn decimal(value: f32, places: usize) -> String {
    format!("{value:.places$}").replace('.', ",")
}

/// Pinselradius: ab 3 ganze Zahlen, darunter eine Nachkommastelle.
pub fn radius(value: f32) -> String {
    decimal(value, if value < 2.95 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worlds::{Ends, Way};

    #[test]
    fn an_age_reads_german() {
        let before = |s| SystemTime::now().checked_sub(std::time::Duration::from_secs(s));
        let ages = [30, 90, 59 * 60, 3 * 3600, 86_400, 86_400 * 1234];
        let says = ages.map(|s| ago(before(s), false));
        assert_eq!(says, ["eben", "vor 1 Min.", "vor 59 Min.", "vor 3 Std.", "vor 1 Tag", "vor 1.234 Tagen"]);
        let says = [30, 90, 3 * 3600 + 720, 86_400 + 7200].map(|s| ago(before(s), true));
        assert_eq!(says, ["vor 30 Sek.", "vor 1 Min. 30 Sek.", "vor 3 Std. 12 Min.", "vor 1 Tag 2 Std."]);
        let later = SystemTime::now() + std::time::Duration::from_secs(3600);
        assert_eq!([ago(None, false), ago(Some(later), false)], ["", "eben"], "die Uhr wurde zurückgestellt");
    }

    /// Dieselbe Insel im selben Jahr, mehrmals gesichert: Keine zwei Zeilen lesen sich gleich.
    #[test]
    fn worlds_of_one_name_can_be_told_apart() {
        let before = |s| SystemTime::now().checked_sub(std::time::Duration::from_secs(s));
        let zero = "Insel 1337, Jahr 0";
        let entries = |all: &[(&str, Option<SystemTime>)]| -> Vec<Entry> {
            all.iter().map(|&(name, at)| Entry { way: Way(1), name: name.into(), at, ends: Ends::Never }).collect()
        };
        let all = [(zero, before(10)), (zero, before(25)), (zero, before(130)), ("Insel 3, Jahr 0", before(25))];
        let says = ["vor 10 Sek.", "vor 25 Sek.", "vor 2 Min.", "eben"];
        assert_eq!(worlds(&entries(&all)), all.iter().zip(says).map(|((name, _), at)| [name, at]).collect::<Vec<_>>());
        let same = worlds(&entries(&[(zero, None), (zero, None), (zero, before(7200)), (zero, None)]));
        let names: Vec<_> = same.iter().map(|[name, _]| name.as_str()).collect();
        assert_eq!(names, [zero, "Insel 1337, Jahr 0 (2)", zero, "Insel 1337, Jahr 0 (3)"]);
    }

    #[test]
    fn numbers_read_german() {
        assert_eq!([0.0, 999.9, 1000.0, 1_234_567.0].map(years), ["0", "999", "1.000", "1.234.567"]);
        let says = ["", ", 1 Jahr später", ", 1 Jahr früher", ", 1.000 Jahre später"];
        // 640,1 + 1000 − 640,1 ergibt knapp unter 1000.
        let gaps = [(7.1, 7.9), (7.0, 8.9), (8.0, 7.0), (640.1, 640.1 + 1000.0)];
        assert_eq!(gaps.map(|(then, now)| since(then, now)), says);
        assert_eq!((decimal(1.25, 2), radius(0.6), radius(12.0)), ("1,25".into(), "0,6".into(), "12".into()));
    }
}
