//! Was gerade läuft und anderes sperrt: Zeitsprung, Weltwechsel, Speichern, Beenden. Hier stehen nur
//! die Regeln, ohne GPU und Fenster; Befehle, Pakete und Meldungen gehören `game.rs`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sim::{Failed, Stamp};

use crate::saves::SLOTS;
use crate::ui::format::years;

/// So viel Spielzeit kostet ein Absturz, dazu die Zeit, bis der Pinsel ruht. Je Sicherung rund 108 MB, also gut 1 GB in
/// der Stunde.
const AUTOSAVE: Duration = Duration::from_secs(5 * 60);

/// Laufender Zeitsprung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub from: f64,
    pub years: f64,
    /// Abgebrochen; das laufende Stück rechnet noch zu Ende.
    pub cancelled: bool,
}

/// Die Welt wird gerade ausgetauscht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Neue Insel mit diesem Seed.
    Island(u32),
    /// Spielstand; lief davor der Zeitraffer?
    Load { running: bool },
    /// Eine Welt, aus der man kam ([`Tasks::left`]); lief der Zeitraffer?
    Rewind { way: Way, running: bool },
}

/// Ein Weg zurück im Menü Zeitsprung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Meist vor den letzten Sprung. Endet mit dem nächsten Sprung oder Wechsel, und das sagt das Spiel dazu.
    Last,
    /// Auf eine andere Insel. Bleibt, bis er gegangen wird.
    Other,
    /// In den Spielstand, den ein F5 zuletzt ersetzte, ohne dass die Sitzung ihn kannte ([`crate::saves::former`]). Ihren
    /// eigenen ersetzt sie, ohne ihn aufzuheben: Der vorige ist es also nicht immer.
    Former,
}

/// Eine Welt, aus der man kam, als Datei ([`crate::saves::back`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Left {
    /// Platz der Datei, unter [`SLOTS`].
    pub slot: usize,
    /// `None`: Sie lag beim Start schon da ([`Tasks::adopt`]).
    pub world: Option<World>,
    /// Ist sie die Vergangenheit der Welt im Bild, vor einem Sprung oder weil F9 genau sie wieder lud?
    past: bool,
}

impl Left {
    /// Ihr Eintrag im Menü, von dieser Insel und diesem Jahr aus gesehen.
    fn label(&self, way: Way, island: i64, year: f64) -> String {
        match self.world {
            None if way == Way::Last => "Zur Sicherung davor".into(),
            None => "Zur Sicherung vom letzten Mal".into(),
            Some(w) if w.island != island => format!("Insel {}, Jahr {}", w.island, years(w.year)),
            Some(w) => format!("{} ins Jahr {}", if w.year > year { "Vor" } else { "Zurück" }, years(w.year)),
        }
    }

    fn fresh(&self) -> bool {
        self.world.is_some_and(|w| w.fresh)
    }

    /// Wäre ohne ihre Datei etwas verloren?
    fn counts(&self) -> bool {
        !self.world.is_some_and(|w| w.fresh || w.filed)
    }
}

/// Was von ihr zu sagen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub island: i64,
    pub year: f64,
    /// Aus dem Spielstand geladen?
    pub from_file: bool,
    /// Wie ihr Seed sie macht ([`Tasks::fresh`])?
    pub fresh: bool,
    /// Hat der Spielstand genau diesen Stand ([`Tasks::filed`])?
    pub filed: bool,
}

/// Der Tausch, der eben endete.
pub struct Arrived {
    pub change: Change,
    /// Die Sicherung, aus der die Welt kam.
    pub from: Option<Left>,
    /// Dieser Weg führt in die davor.
    pub back: Option<Way>,
}

/// Ein Speicherbefehl ohne Antwort.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Saving {
    /// F5, mit dem Jahr, das beim Druck im Bild war.
    Game(f64),
    /// Sicherung vor einem Zeitsprung oder Tausch, auf diesen Platz.
    Backup(usize),
    /// Von selbst, für den Fall eines Absturzes, auf diesen Platz. „Zurück“ führt nie dorthin.
    Auto(usize),
}

/// „Speichern und beenden“.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Leaving {
    #[default]
    No,
    /// Ein Zeitsprung oder Weltwechsel endet noch, vorher geht kein Speichern.
    Waiting,
    Saving,
    /// Geschrieben, das Spiel darf gehen.
    Done,
}

/// Was fürs Beenden jetzt zu tun ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Exit {
    Stay,
    Save,
    Quit,
}

#[derive(Default)]
pub struct Tasks {
    jump: Option<Jump>,
    change: Option<Change>,
    /// Speicherbefehle ohne Antwort.
    saving: VecDeque<Saving>,
    /// Ausgang des letzten beantworteten F5.
    saved: bool,
    leaving: Leaving,
    /// Dorthin führen [`Way::Last`] und [`Way::Other`].
    last: Option<Left>,
    other: Option<Left>,
    /// Die dritte vom letzten Mal. Sie rückt nach, sobald einer der beiden Wege frei wird.
    rest: Option<Left>,
    /// Führt [`Way::Former`] irgendwohin?
    former: bool,
    /// Den Spielstand lud oder schrieb diese Sitzung, oder der davor ist aufgehoben.
    known: bool,
    /// Die Welt vor dem laufenden Sprung oder Tausch. Ein Weg wird sie erst, wenn die Zeit vergangen oder die andere
    /// Welt da ist.
    kept: Option<Left>,
    /// Der Platz mit der jüngsten Fassung der Welt im Bild, wenn der Spielstand sie nicht hat.
    own: Option<usize>,
    /// Der Sim-Thread ist tot: Auf Befehle kommt keine Antwort mehr.
    gone: bool,
    /// Dieser Weltstand geht nicht verloren, und seit wann das gilt.
    safe: Option<(Stamp, Instant)>,
    /// So kam die Welt im Bild aus ihrem Seed.
    seeded: Option<u64>,
    /// Dass die automatische Sicherung scheitert, hat der Spieler schon gelesen.
    told: bool,
}

impl Tasks {
    pub fn jump(&self) -> Option<Jump> {
        self.jump
    }

    pub fn change(&self) -> Option<Change> {
        self.change
    }

    pub fn gone(&self) -> bool {
        self.gone
    }

    /// Kein Zeitsprung und kein Weltwechsel?
    pub fn free(&self) -> bool {
        self.jump.is_none() && self.change.is_none()
    }

    /// Weshalb die Welt gerade nichts annimmt, weder Hiebe noch Start oder Halt der Zeit.
    pub fn closed(&self) -> Option<&'static str> {
        match self.change {
            _ if self.gone => Some("Die Simulation ist ausgefallen, das geht nicht mehr"),
            Some(Change::Island(_)) => Some("Die neue Insel entsteht noch"),
            Some(Change::Load { .. }) => Some("Der Spielstand lädt noch"),
            Some(Change::Rewind { .. }) => Some("Die andere Welt lädt noch"),
            None => None,
        }
    }

    /// Weshalb sie gerade nicht getauscht, gespeichert oder übersprungen werden kann.
    pub fn obstacle(&self) -> Option<&'static str> {
        self.closed().or(self.jump.map(|_| "Der Zeitsprung läuft noch"))
    }

    /// Weshalb sie gerade weder springt noch einer anderen weicht.
    pub fn fixed(&self) -> Option<&'static str> {
        self.obstacle().or(self.leaving().then_some("Das Spiel speichert und endet dann"))
    }

    pub fn begin_jump(&mut self, from: f64, years: f64) {
        self.jump = Some(Jump { from, years, cancelled: false });
    }

    /// `false`: Es läuft keiner.
    pub fn cancel_jump(&mut self) -> bool {
        self.jump.as_mut().map(|j| j.cancelled = true).is_some()
    }

    /// Die Simulation meldet das Ende des Sprungs, in diesem Jahr. `true`: Davor geht es zurück. Verging keine Zeit, etwa
    /// weil er gleich wieder abgebrochen wurde, führt „Zurück“ dorthin, wohin es davor führte.
    pub fn end_jump(&mut self, year: f64) -> bool {
        let kept = self.jump.take().and_then(|_| self.kept.take());
        let Some(left) = kept.filter(|l| l.world.is_some_and(|w| w.year < year)) else { return false };
        (self.last, self.own) = (Some(Left { past: true, ..left }), None);
        true
    }

    /// Nie neben einem Zeitsprung ([`Tasks::obstacle`]): Scheiterte der Tausch, liefe der in der
    /// Simulation weiter. Der Befehl geht hinaus, sobald [`Tasks::change_due`] es sagt.
    pub fn begin_change(&mut self, change: Change) {
        self.change = Some(change);
    }

    /// Der Tausch, wenn kein Speichern davor mehr offen ist. Ginge er gleich hinaus und das Speichern
    /// scheiterte, wäre die Welt weg, die es sichern sollte. Neben einem Tausch beginnt kein Speichern:
    /// Fällig wird er nur einmal, am Anfang oder mit der letzten Antwort.
    pub fn change_due(&self) -> Option<Change> {
        self.change.filter(|_| !self.saving())
    }

    /// Die andere Welt ist im Bild, auf dieser Insel, oder sie kommt nicht mehr.
    pub fn end_change(&mut self, island: i64) -> Option<Arrived> {
        let change = self.change.take()?;
        let from = match change {
            Change::Rewind { way: Way::Last, .. } => self.last.take(),
            Change::Rewind { way: Way::Other, .. } => self.other.take(),
            Change::Rewind { way: Way::Former, .. } | Change::Island(_) | Change::Load { .. } => None,
        };
        self.known |= matches!(change, Change::Load { .. });
        self.own = from.filter(Left::counts).map(|l| l.slot);
        let back = self.kept.take().map(|mut left| {
            left.past = matches!(change, Change::Load { .. }) && left.world.is_some_and(|w| w.filed);
            // Eine andere Insel bekommt den Weg, der bleibt. Führt der schon anderswohin, endet auch ihrer bald.
            let far = left.world.is_some_and(|w| !w.fresh && w.island != island);
            self.last = None;
            let (way, place) =
                if far && self.other.is_none() { (Way::Other, &mut self.other) } else { (Way::Last, &mut self.last) };
            *place = Some(left);
            way
        });
        let free = if self.other.is_none() { &mut self.other } else { &mut self.last };
        *free = free.or_else(|| self.rest.take());
        Some(Arrived { change, from, back })
    }

    /// `None` auch für [`Way::Former`], der hat keinen Platz.
    pub fn left(&self, way: Way) -> Option<Left> {
        match way {
            Way::Last => self.last,
            Way::Other => self.other,
            Way::Former => None,
        }
    }

    /// Die Wege zurück und ihre Einträge im Menü, von dieser Insel und diesem Jahr aus gesehen.
    pub fn ways(&self, island: i64, year: f64) -> Vec<(Way, String)> {
        let entry = |way| Some((way, self.left(way)?.label(way, island, year)));
        let former = self.former.then(|| (Way::Former, "Zum aufgehobenen Spielstand".into()));
        [Way::Last, Way::Other].into_iter().filter_map(entry).chain(former).collect()
    }

    /// Auf diesen Plätzen liegen noch Sicherungen früherer Sitzungen, die jüngste zuerst. Nach einem Absturz ist sie oft
    /// jünger als der Spielstand. `former` = dazu der Spielstand vor dem jetzigen.
    pub fn adopt(&mut self, slots: &[usize], former: bool) {
        let left = |k: usize| slots.get(k).map(|&slot| Left { slot, world: None, past: false });
        (self.other, self.last, self.rest, self.former) = (left(0), left(1), left(2), former);
    }

    /// Ersetzte ein F5 jetzt einen Spielstand, den diese Sitzung nicht kennt? Dann ist er vorher aufzuheben: Sie
    /// beginnt immer mit einer Insel, auch wenn einer daliegt. Schreibt schon eines, hat das ihn aufgehoben.
    pub fn strange_save(&self) -> bool {
        !self.known && !self.saving_game()
    }

    /// Ein F5 gelang, `there` = und ersetzte so einen.
    pub fn set_aside(&mut self, there: bool) {
        self.former |= there;
    }

    /// Ist sie noch, wie ihr Seed sie macht: kein Strich, kein Jahr?
    pub fn fresh(&self, here: Stamp) -> bool {
        self.seeded == Some(here.state)
    }

    /// Lohnt vor Sprung oder Tausch eine Sicherung? Eine unberührte Insel (`fresh`) verdrängt nur ihresgleichen.
    pub fn worth_keeping(&self, fresh: bool) -> bool {
        !fresh || self.last.is_none_or(|l| l.fresh())
    }

    /// Platz für die nächste Sicherung, nie einer, zu dem ein Weg führt: Dessen Welt wird vielleicht gleich geladen, und
    /// scheitert der Tausch, führt er weiter dorthin. Die dritte vom letzten Mal weicht nur, wenn sonst keiner frei ist.
    fn spare(&mut self) -> usize {
        let taken = |slot: &usize| [self.last, self.other].iter().flatten().any(|l| l.slot == *slot);
        let rest = |slot: &usize| self.rest.is_some_and(|l| l.slot == *slot);
        let slot = self.own.or_else(|| (0..SLOTS).filter(|slot| !taken(slot)).min_by_key(rest)).unwrap_or_default();
        self.rest = self.rest.filter(|l| l.slot != slot);
        slot
    }

    /// Der Befehl ist unterwegs; `seen` = das Jahr im Bild.
    pub fn begin_save(&mut self, seen: f64) {
        self.saving.push_back(Saving::Game(seen));
        // Es ersetzt die Datei, in der sie auch stehen. Gleich wie es ausgeht: Lieber liegt eine Welt doppelt da.
        let left = [&mut self.last, &mut self.other, &mut self.kept].into_iter().flatten();
        left.filter_map(|l| l.world.as_mut()).for_each(|w| w.filed = false);
    }

    /// Vor einem Zeitsprung oder Tausch ist die Sicherung unterwegs, auf den Platz, den das liefert.
    pub fn begin_backup(&mut self) -> usize {
        let slot = self.spare();
        self.saving.push_back(Saving::Backup(slot));
        slot
    }

    /// `world` ist gesichert. Ein Weg zurück wird daraus erst mit der vergangenen Zeit ([`Tasks::end_jump`]) oder der
    /// anderen Welt ([`Tasks::end_change`]). Nach einem abgesagten Tausch gar nicht: Der Spieler ist ja noch in ihr.
    pub fn backed_up(&mut self, slot: usize, world: World) {
        let left = Left { slot, world: Some(world), past: false };
        self.own = left.counts().then_some(slot);
        if !self.free() {
            self.kept = Some(left);
        }
    }

    pub fn saving(&self) -> bool {
        !self.saving.is_empty()
    }

    /// Schreibt gerade eine Sicherung? Was auf ihrem Platz liegt, ist bis zur Antwort noch das von vorhin.
    pub fn saving_backup(&self) -> bool {
        self.saving.iter().any(|s| !matches!(s, Saving::Game(_)))
    }

    /// Ist ein F5 noch ohne Antwort?
    pub fn saving_game(&self) -> bool {
        self.saving.iter().any(|s| matches!(s, Saving::Game(_)))
    }

    /// Die Antworten kommen in der Reihenfolge der Befehle. Liefert den, zu dem diese gehört.
    pub fn end_save(&mut self, done: bool) -> Option<Saving> {
        let ended = self.saving.pop_front();
        if matches!(ended, Some(Saving::Game(_))) {
            self.saved = done;
        }
        match ended.filter(|_| done) {
            Some(Saving::Game(_)) => (self.own, self.known) = (None, true),
            Some(Saving::Auto(slot)) => self.own = Some(slot),
            Some(Saving::Backup(_)) | None => {}
        }
        ended
    }

    /// Steht dieser Stand im Spielstand oder in dem davor? Zu fragen, bevor eine Sicherung ihn auch hat.
    pub fn filed(&self, here: Stamp) -> bool {
        self.own.is_none() && self.safe.is_some_and(|(safe, _)| safe == here) && !self.fresh(here)
    }

    /// Dieser Stand beendet einen Sprung. Verging keine Zeit, und geschah seit dem letzten sicheren Stand nichts, ist es
    /// derselbe: Die Simulation zählt auch das Ende eines Sprungs, der gleich wieder abgebrochen wurde.
    pub fn unmoved(&mut self, end: Stamp) {
        let Some((safe, _)) = &mut self.safe else { return };
        if *safe == (Stamp { state: end.state - 1, ..end }) {
            if self.seeded == Some(safe.state) {
                self.seeded = Some(end.state);
            }
            *safe = end;
        }
    }

    /// Dieser Stand ist geschrieben, gleich in welche Datei.
    pub fn secured(&mut self, here: Stamp, now: Instant) {
        self.safe = Some((here, now));
    }

    /// Dieser Stand kam an. Eine andere Welt kommt aus einem Seed oder einer Datei, die gäben sie wieder her; `loaded` =
    /// die erste der Sitzung kam aus einer Datei.
    pub fn meet(&mut self, here: Stamp, loaded: bool, now: Instant) {
        if self.safe.is_some_and(|(safe, _)| safe.world == here.world) {
            return;
        }
        let seeded = match self.change {
            Some(Change::Island(_)) => true,
            Some(Change::Rewind { way, .. }) => self.left(way).is_some_and(|l| l.fresh()),
            Some(Change::Load { .. }) => false,
            None => !loaded,
        };
        (self.safe, self.seeded) = (Some((here, now)), seeded.then_some(here.state));
    }

    /// Soll das Spiel die Welt jetzt von selbst sichern?
    pub fn autosave_due(&self, here: Stamp, now: Instant) -> bool {
        let idle = !self.saving() && !self.leaving();
        idle && self.unsaved(here) && self.safe.is_some_and(|(_, since)| now.duration_since(since) >= AUTOSAVE)
    }

    /// Steht dieser Stand in keiner Datei? Solange ein Speichern noch schreibt, zählt es nicht: Vielleicht scheitert es.
    /// In Sprung und Tausch zählt die Sicherung davor, und wer gespeichert beendet, will genau diesen Stand.
    pub fn unsaved(&self, here: Stamp) -> bool {
        let known = self.safe.is_none_or(|(safe, _)| safe.world != here.world || safe.state == here.state);
        !known && self.obstacle().is_none() && self.leaving != Leaving::Done
    }

    /// Sie ist unterwegs, auf den Platz, den das liefert: nie der Rückweg, der bleibt, wie er war.
    pub fn begin_autosave(&mut self) -> usize {
        let slot = self.spare();
        self.saving.push_back(Saving::Auto(slot));
        slot
    }

    /// Gehört die nächste Antwort zu ihr?
    pub fn autosaving(&self) -> bool {
        matches!(self.saving.front(), Some(Saving::Auto(_)))
    }

    /// Sie fällt aus. Der nächste Versuch kommt nach der üblichen Zeit.
    pub fn skip_autosave(&mut self, now: Instant) {
        if let Some((_, since)) = &mut self.safe {
            *since = now;
        }
    }

    /// Sie scheiterte. `true`: Das ist dem Spieler zu sagen, einmal in der Sitzung.
    pub fn autosave_failed(&mut self, now: Instant) -> bool {
        self.skip_autosave(now);
        !std::mem::replace(&mut self.told, true)
    }

    /// Die Plätze, deren Welten nach dieser Sitzung zählen, die wichtigste zuerst; die ersten beiden bietet der nächste
    /// Start an. Erst die im Bild, soweit F5 sie nicht hat, dann die, aus der man zuletzt kam, dann die andere Insel. Auf
    /// den übrigen liegt nur, was eine andere Datei auch hat, oder eine unberührte Insel. `fresh`: Ist es die im Bild?
    pub fn order(&self, fresh: bool) -> Vec<usize> {
        let slot = |s: &Saving| match *s {
            Saving::Game(_) => None,
            Saving::Backup(slot) => (!fresh).then_some(slot),
            Saving::Auto(slot) => Some(slot),
        };
        let own = self.saving.iter().rev().find_map(slot).or(self.own);
        let counts = |l: &Left| l.counts() && !(l.past && own.is_some());
        // Von denen, die beim Start dalagen, ist die andere die jüngere ([`Tasks::adopt`]).
        let adopted = self.last.is_some_and(|l| l.world.is_none());
        let ways = if adopted { [self.other, self.last] } else { [self.last, self.other] };
        let ways = ways.into_iter().flatten().filter(counts).chain(self.rest);
        own.into_iter().chain(ways.map(|l| l.slot)).collect()
    }

    /// Gehört die nächste Antwort zur Sicherung vor einem Zeitsprung?
    pub fn backing_up(&self) -> bool {
        self.jump.is_some() && matches!(self.saving.front(), Some(Saving::Backup(_)))
    }

    /// Die alte Welt bleibt. Laden hatte sie angehalten, sie läuft weiter.
    fn drop_change(&mut self) -> Option<bool> {
        self.kept = None;
        let ran = |c| matches!(c, Change::Load { running: true } | Change::Rewind { running: true, .. });
        self.change.take().is_some_and(ran).then_some(true)
    }

    /// In der Simulation ist etwas gescheitert: Hier endet genau das, was dort endete. `Some`: So
    /// steht jetzt der Zeitraffer.
    pub fn lost(&mut self, what: Failed) -> Option<bool> {
        match what {
            Failed::Part | Failed::Full => None,
            // Ein Teil der Zeit verging vielleicht.
            Failed::Jump => {
                self.end_jump(f64::INFINITY);
                None
            }
            Failed::Step => {
                self.end_jump(f64::INFINITY);
                Some(false)
            }
            Failed::World => self.drop_change(),
            Failed::Save => {
                self.end_save(false);
                // Der Tausch wartete auf dieses Speichern. Ein späteres F5 kann es noch gutmachen, die Sicherung
                // nicht: F9 brächte sonst einen älteren Spielstand als den, den der Spieler eben schreiben wollte.
                if self.saving_game() { None } else { self.drop_change() }
            }
            Failed::Thread => {
                (self.jump, self.change, self.gone) = (None, None, true);
                self.saving.clear();
                self.saved = false;
                Some(false)
            }
        }
    }

    pub fn leave(&mut self) {
        self.leaving = Leaving::Waiting;
    }

    /// „Speichern und beenden“ ist bestätigt und noch nicht gescheitert: Ein Hieb käme jetzt ungewollt
    /// in den Spielstand. Nicht Teil von [`Tasks::closed`], das hielte auch dieses Speichern auf.
    pub fn leaving(&self) -> bool {
        self.leaving != Leaving::No
    }

    /// „Speichern und beenden“ ist bestätigt, sein Befehl aber noch nicht unterwegs: Er wartet auf das Ende
    /// eines Sprungs. Endet das Programm vorher, ist er nachzuholen, nur nicht mit der Welt, die ein Tausch
    /// gerade erst bringt.
    pub fn owes_save(&self) -> bool {
        self.leaving == Leaving::Waiting && self.change.is_none() && !self.gone
    }

    /// Das Speichern kam gar nicht erst in Gang, oder der Spieler verzichtet darauf.
    pub fn stay(&mut self) {
        self.leaving = Leaving::No;
    }

    /// Nach [`Tasks::leave`] in jedem Bild zu fragen. Scheitert das Speichern, bleibt das Spiel offen.
    pub fn exit(&mut self) -> Exit {
        match self.leaving {
            Leaving::Waiting if self.free() => {
                self.leaving = Leaving::Saving;
                Exit::Save
            }
            // Ein F5 davor kann noch offen sein. Es zählt der letzte Befehl, der vom Beenden.
            Leaving::Saving if !self.saving() => {
                self.leaving = if self.saved { Leaving::Done } else { Leaving::No };
                if self.saved { Exit::Quit } else { Exit::Stay }
            }
            _ => Exit::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Fehler beendet nur, was in der Simulation wirklich endete.
    #[test]
    fn an_error_ends_only_what_failed() {
        let (load, island) = (Change::Load { running: true }, Change::Island(3));
        // Danach: Sprung da, Tausch da, Speichern offen, Zeitraffer.
        for (what, change, after) in [
            (Failed::Part, load, (true, true, true, None)),
            (Failed::Full, load, (true, true, true, None)),
            (Failed::Jump, load, (false, true, true, None)),
            (Failed::Step, load, (false, true, true, Some(false))),
            (Failed::World, load, (true, false, true, Some(true))),
            (Failed::World, Change::Load { running: false }, (true, false, true, None)),
            (Failed::World, island, (true, false, true, None)),
            (Failed::World, Change::Rewind { way: Way::Last, running: true }, (true, false, true, Some(true))),
            (Failed::World, Change::Rewind { way: Way::Other, running: false }, (true, false, true, None)),
            (Failed::Save, load, (true, false, false, Some(true))),
            (Failed::Save, Change::Load { running: false }, (true, false, false, None)),
            (Failed::Save, island, (true, false, false, None)),
            (Failed::Thread, load, (false, false, false, Some(false))),
        ] {
            let mut t = Tasks { change: Some(change), ..Tasks::default() };
            t.begin_jump(0.0, 1000.0);
            t.begin_save(0.0);
            let running = t.lost(what);
            assert_eq!((t.jump.is_some(), t.change.is_some(), t.saving(), running), after, "{what:?}, {change:?}");
            assert_eq!(t.gone(), what == Failed::Thread);
        }
    }

    /// Ein Tausch beginnt erst, wenn die Welt davor geschrieben ist. Es zählt das letzte Speichern.
    #[test]
    fn an_exchange_waits_for_the_save_before_it() {
        for change in [Change::Island(3), Change::Load { running: true }] {
            let mut t = Tasks::default();
            t.begin_change(change);
            assert_eq!(t.change_due(), Some(change), "nichts offen");
            for (first, last) in [(true, true), (false, true), (true, false)] {
                let mut t = Tasks::default();
                t.begin_save(0.0);
                t.begin_save(0.0);
                t.begin_change(change);
                assert_eq!(t.change_due(), None);
                for (done, due) in [(first, None), (last, last.then_some(change))] {
                    if done {
                        t.end_save(true);
                    } else {
                        t.lost(Failed::Save);
                    }
                    assert_eq!(t.change_due(), due, "{first}, {last}");
                }
                assert_eq!(t.change().is_some(), last, "{first}, {last}");
            }
        }
    }

    /// Vor einem Sprung liegen F5 und Sicherung hintereinander in der Schlange: Jede Antwort findet ihren Befehl.
    #[test]
    fn a_backup_is_told_from_a_save() {
        let mut t = Tasks::default();
        t.begin_save(100.0);
        t.begin_backup();
        t.begin_jump(100.0, 1000.0);
        assert!(!t.backing_up());
        assert_eq!(t.end_save(true), Some(Saving::Game(100.0)));
        assert!(t.backing_up() && t.saving());
        assert_eq!(t.end_save(true), Some(Saving::Backup(0)));
        assert!(!t.backing_up() && !t.saving());
    }

    fn world(number: u32) -> World {
        World { island: 1337, year: number.into(), from_file: false, fresh: false, filed: false }
    }

    fn stand(world: u32, state: u64) -> Stamp {
        Stamp { world, state, year: 0.0 }
    }

    /// Eine Welt im Modell: Insel und Zustand. Das Jahr zählt hier die Zustände, keiner kommt zweimal vor.
    type Place = (i64, u32);

    /// Tauscht: `from` = die Sicherung, `to` = die neue Welt. `keep` = es gibt vorher etwas zu sichern.
    fn exchange(t: &mut Tasks, change: Change, here: Place, to: (i64, Stamp), now: Instant) -> Option<Way> {
        t.begin_change(change);
        if t.worth_keeping(false) {
            let slot = t.begin_backup();
            t.end_save(true);
            t.backed_up(slot, World { island: here.0, ..world(here.1) });
        }
        assert_eq!(t.change_due(), Some(change));
        t.meet(to.1, false, now);
        t.end_change(to.0).unwrap().back
    }

    /// Alle Folgen von drei Schritten, vom ersten Start und nach zwei oder drei liegengebliebenen Sicherungen. Vor jedem Weg aus
    /// der Welt geschieht dort nichts, etwas, oder etwas samt gelungener oder gescheiterter Sicherung oder F5, und jede
    /// Sicherung und jeder Tausch kann scheitern. `disk` ist, was auf den Plätzen liegt. Nach jedem Schritt endet das
    /// Spiel einmal, sauber und mit einem Absturz.
    #[test]
    fn every_way_out_has_a_way_back() {
        const WAYS: usize = 5 * 6 * 2 * 2;
        let now = Instant::now();
        let ways = [Way::Last, Way::Other];
        for run in 0..3 * WAYS.pow(3) {
            let what = |step: usize| format!("Lauf {run}, Schritt {step}");
            let mut t = Tasks::default();
            let mut disk: [Option<Place>; SLOTS] = [None; SLOTS];
            if run % 3 > 0 {
                disk = [Some((7, 1)), (run % 3 == 2).then_some((9, 9)), Some((8, 2))];
                t.adopt(&[0, 2, 1][..1 + run % 3], false);
            }
            let (mut here, mut game, mut count, mut number) = ((1337, 10), (9, 3), 10, 1);
            // Die unberührten Inseln, und die früheren Stände der Welt im Bild.
            let (mut untouched, mut past) = (vec![here], Vec::new());
            t.meet(stand(1, 10), false, now);
            'steps: for step in 0..3 {
                let code = run / 3 / WAYS.pow(step as u32) % WAYS;
                let (before, action, saves, comes) = (code % 5, code / 5 % 6, code / 30 % 2 == 1, code / 60 == 1);
                let mut next = || {
                    count += 1;
                    count
                };
                let stamp = |place: Place, number: u32| stand(number, place.1.into());
                if before > 0 {
                    here.1 = next();
                    assert!(t.unsaved(stamp(here, number)), "{}: ungesichert, und das Spiel weiß es nicht", what(step));
                }
                if before > 1 {
                    let slot = if before < 4 { Some(t.begin_autosave()) } else { None };
                    if slot.is_none() {
                        t.begin_save(0.0);
                    }
                    assert!(ways.iter().all(|&w| t.left(w).map(|l| l.slot) != slot || slot.is_none()));
                    t.end_save(before != 3);
                    if before != 3 {
                        t.secured(stamp(here, number), now);
                        *slot.map_or(&mut game, |slot| disk[slot].get_or_insert(here)) = here;
                    }
                }

                // Der Weg hinaus.
                let was = ways.map(|w| t.left(w));
                let fresh = t.fresh(stamp(here, number));
                let running = false;
                let change = match action {
                    0 | 1 => None,
                    2 => Some(Change::Load { running }),
                    3 => Some(Change::Island(3)),
                    4 => Some(Change::Rewind { way: Way::Last, running }),
                    _ => Some(Change::Rewind { way: Way::Other, running }),
                };
                let to = match change {
                    None => here,
                    Some(Change::Load { .. }) => game,
                    Some(Change::Island(_)) => {
                        untouched.push((100 + i64::from(number), next()));
                        *untouched.last().unwrap()
                    }
                    Some(Change::Rewind { way, .. }) => match t.left(way) {
                        Some(left) => disk[left.slot].unwrap(),
                        None => break 'steps,
                    },
                };
                change.into_iter().for_each(|c| t.begin_change(c));
                let kept = t.worth_keeping(fresh);
                if kept {
                    let slot = t.begin_backup();
                    if change.is_none() {
                        t.begin_jump(0.0, 100.0);
                    }
                    assert!(was.iter().flatten().all(|l| l.slot != slot), "{}: überschreibt einen Weg", what(step));
                    assert_eq!(t.change_due(), None, "geht, bevor die Sicherung steht");
                    if saves {
                        let filed = t.filed(stamp(here, number));
                        assert_eq!(filed, game == here, "{}", what(step));
                        disk[slot] = Some(here);
                        t.end_save(true);
                        t.secured(stamp(here, number), now);
                        t.backed_up(slot, World { island: here.0, fresh, filed, ..world(here.1) });
                    } else {
                        t.lost(Failed::Save);
                        // Vor einem Sprung nimmt `game.rs` nur die Antwort an.
                        assert!(change.is_none() || t.free(), "eine Welt weicht ungesichert");
                    }
                } else if change.is_none() {
                    t.begin_jump(0.0, 100.0);
                }
                let left = here;
                let mut goes = false;
                if change.is_none() {
                    // Ein Sprung ohne ein vergangenes Jahr (1) endet, wo er begann.
                    goes = action == 0;
                    if goes {
                        here.1 = next();
                        past.push(left);
                    }
                    assert_eq!(t.end_jump(here.1.into()), goes && kept && saves, "{}", what(step));
                } else if !t.free() {
                    assert_eq!(t.change_due(), change, "{}", what(step));
                    if comes {
                        (goes, number, here) = (true, number + 1, to);
                        t.meet(stamp(here, number), false, now);
                        t.end_change(here.0);
                        let same = matches!(change, Some(Change::Load { .. })) && to == left;
                        if same { past.push(left) } else { past.clear() }
                    } else {
                        t.lost(Failed::World);
                    }
                }
                let is = ways.map(|w| t.left(w));

                // Jeder Weg führt, wohin er sagt.
                for l in is.iter().flatten() {
                    let place = disk[l.slot].unwrap();
                    let says = l.world.map_or(place, |w| (w.island, w.year as u32));
                    assert_eq!(place, says, "{}", what(step));
                }
                // Der eine bleibt, bis er gegangen wird, der andere bis zum nächsten Sprung oder Wechsel. Eine unberührte
                // Insel verdrängt niemanden.
                let took = |way| goes && matches!(change, Some(Change::Rewind { way: w, .. }) if w == way);
                assert!(was[1].is_none() || is[1] == was[1] || took(Way::Other), "{}", what(step));
                let stays = !goes || fresh && was[0].is_some_and(|l| !l.fresh());
                assert!(!stays || is[0] == was[0] || took(Way::Last), "{}: {was:?} {is:?}", what(step));
                // Wer ging, kommt zurück.
                let found = is.iter().flatten().any(|l| disk[l.slot] == Some(left));
                assert!(!goes || fresh || !saves || found, "{}: {left:?} ist fort", what(step));

                // Was der nächste Start nach einem Absturz anbietet, und was nach dem Beenden.
                let fresh = untouched.contains(&here);
                assert_eq!(t.fresh(stamp(here, number)), fresh, "{}", what(step));
                let offers = |t: &Tasks, disk: [Option<Place>; SLOTS]| -> Vec<Place> {
                    t.order(fresh).iter().take(2).map(|&slot| disk[slot].unwrap()).chain([game]).collect()
                };
                let own = t.own.is_some();
                let mut ends = vec![(offers(&t, disk), own)];
                let slot = t.unsaved(stamp(here, number)).then(|| t.begin_autosave());
                let mut closed = disk;
                slot.into_iter().for_each(|slot| closed[slot] = Some(here));
                ends.push((offers(&t, closed), own || slot.is_some()));
                if slot.is_some() {
                    t.end_save(false);
                }
                assert!(fresh || ends[1].0.contains(&here), "{}: die Welt im Bild ist fort", what(step));
                // Die andere Welt, die zuletzt im Bild war, und eine davor. Für drei ist kein Platz.
                let place =
                    |l: Left| disk[l.slot].filter(|p| !untouched.contains(p) && !past.contains(p) && *p != game);
                let (last, other) = (is[0].and_then(place), is[1].and_then(place));
                let adopted = is[0].is_some_and(|l| l.world.is_none());
                let [first, then] = if adopted && other.is_some() { [other, last] } else { [last, other] };
                for (offers, own) in ends {
                    assert!(first.is_none_or(|p| offers.contains(&p)), "{}: {first:?} ist fort", what(step));
                    let full = own && first.is_some();
                    assert!(full || then.is_none_or(|p| offers.contains(&p)), "{}: {then:?} ist fort", what(step));
                    assert!(offers.iter().all(|p| !untouched.contains(p)), "{}: bietet Unberührtes an", what(step));
                }
                assert!(t.free() && !t.saving());
            }
        }
    }

    /// Nach einem Absturz ist die erste Taste F9: Die unberührte Startinsel wird nicht gesichert, und der Weg zur
    /// Sicherung bleibt, auch über das Beenden hinaus.
    #[test]
    fn the_start_island_displaces_no_backup() {
        let now = Instant::now();
        let load = Change::Load { running: false };
        for slots in [&[1][..], &[1, 0]] {
            let mut t = Tasks::default();
            t.adopt(slots, false);
            t.meet(stand(1, 1), false, now);
            assert!(t.fresh(stand(1, 1)) && !t.unsaved(stand(1, 1)));
            let labels = t.ways(1337, 0.0);
            if t.worth_keeping(true) {
                let slot = t.begin_backup();
                t.begin_change(load);
                t.end_save(true);
                t.backed_up(slot, World { fresh: true, ..world(0) });
            } else {
                t.begin_change(load);
            }
            assert_eq!(t.change_due(), Some(load));
            t.meet(stand(2, 2), false, now);
            t.end_change(1337);
            assert!(labels.iter().all(|entry| t.ways(1337, 0.0).contains(entry)), "{:?}", t.ways(1337, 0.0));
            assert!(slots.iter().all(|slot| t.order(false).contains(slot)), "das Beenden löscht sie");
            assert!(!t.fresh(stand(2, 2)), "aus einer Datei");
        }
    }

    /// Welt ohne F5, „Neue Insel“, dort ein Sprung und noch einer: Der versprochene Weg führt weiter in die alte Welt.
    /// Sie überlebt auch das Beenden.
    #[test]
    fn a_jump_on_the_new_island_keeps_the_way_home() {
        let now = Instant::now();
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, now);
        let back = exchange(&mut t, Change::Island(3), (1337, 500), (3, stand(2, 9)), now);
        assert_eq!(back, Some(Way::Other));
        let home = t.left(Way::Other);
        for year in [100, 200] {
            let slot = t.begin_backup();
            t.begin_jump(year.into(), 100.0);
            t.end_save(true);
            t.backed_up(slot, World { island: 3, ..world(year) });
            assert!(t.end_jump(f64::from(year) + 100.0));
            let ways = t.ways(3, f64::from(year) + 100.0);
            let says: Vec<_> = ways.iter().map(|(_, entry)| entry.as_str()).collect();
            assert_eq!(says, [format!("Zurück ins Jahr {year}").as_str(), "Insel 1337, Jahr 500"]);
        }
        // Zurück vor den letzten Sprung: Der andere Weg bleibt, dieser führt jetzt voraus.
        let last = Change::Rewind { way: Way::Last, running: false };
        assert_eq!(exchange(&mut t, last, (3, 300), (3, stand(3, 12)), now), Some(Way::Last));
        assert_eq!(t.ways(3, 200.0)[0].1, "Vor ins Jahr 300");
        assert_eq!(t.left(Way::Other), home);
        assert!(t.order(false).contains(&home.unwrap().slot));
        // Die dritte Insel: Der Weg, der bleibt, ist vergeben, also sagt das Spiel, dass dieser bald endet.
        assert_eq!(exchange(&mut t, Change::Island(4), (3, 200), (4, stand(4, 13)), now), Some(Way::Last));
        assert_eq!(t.left(Way::Other), home);
    }

    /// Gleich wieder abgebrochen, und keine Zeit verging: Eine Kopie der Gegenwart ist kein Weg zurück.
    #[test]
    fn a_jump_that_went_nowhere_leaves_the_way_back() {
        let mut t = Tasks::default();
        for (from, to, back) in [(100, 200.0, 100), (200, 200.0, 100), (200, 201.0, 200)] {
            let slot = t.begin_backup();
            t.begin_jump(from.into(), 1000.0);
            t.end_save(true);
            t.backed_up(slot, world(from));
            assert_eq!(t.end_jump(to), to > f64::from(from));
            assert_eq!(t.left(Way::Last).and_then(|l| l.world), Some(world(back)), "{from} bis {to}");
        }
    }

    /// Esc, solange die Sicherung vor dem Sprung noch schreibt: Die Simulation meldet einen neuen Stand, aber es ist der
    /// alte. Die Insel bleibt unberührt und eine gesicherte Welt gesichert. Ein Strich oder ein Jahr dazwischen zählt.
    #[test]
    fn a_jump_that_went_nowhere_changes_nothing() {
        let now = Instant::now();
        for (state, year, same) in [(2, 0.0, true), (3, 0.0, false), (2, 1.0, false)] {
            let end = Stamp { world: 1, state, year };
            let mut t = Tasks::default();
            t.meet(stand(1, 1), false, now);
            t.begin_jump(0.0, 1000.0);
            t.unmoved(end);
            t.end_jump(year);
            assert_eq!((t.fresh(end), t.unsaved(end)), (same, !same), "Stand {state}, Jahr {year}");

            let mut t = Tasks::default();
            t.meet(stand(1, 0), true, now);
            t.secured(stand(1, 1), now);
            t.begin_jump(0.0, 1000.0);
            t.unmoved(end);
            t.end_jump(year);
            assert_eq!((t.fresh(end), t.unsaved(end)), (false, !same), "Stand {state}, Jahr {year}");
        }
    }

    /// Von selbst gesichert wird nur, was seit der letzten Datei neu ist, frühestens nach [`AUTOSAVE`] und nie neben
    /// etwas anderem.
    #[test]
    fn the_world_saves_itself_when_it_changed_and_time_passed() {
        let start = Instant::now();
        let at = |parts: f64| start + AUTOSAVE.mul_f64(parts);
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, start);
        assert!(!t.autosave_due(stand(1, 1), at(0.0)), "eine frische Welt");
        assert!(!t.autosave_due(stand(1, 1), at(9.0)), "nichts geschah");
        assert!(t.autosave_due(stand(1, 2), at(9.0)));
        t.secured(stand(1, 2), at(9.0));
        assert!(!t.autosave_due(stand(1, 3), at(9.9)), "zu früh");
        assert!(t.autosave_due(stand(1, 3), at(10.0)));

        for what in 0..5 {
            match what {
                0 => t.begin_jump(0.0, 100.0),
                1 => t.begin_change(Change::Island(3)),
                2 => t.begin_save(0.0),
                3 => assert_eq!(t.begin_autosave(), 0),
                _ => t.leave(),
            }
            assert!(!t.autosave_due(stand(1, 3), at(20.0)), "neben etwas anderem: {what}");
            match what {
                0 => assert!(!t.end_jump(0.0)),
                1 => assert_eq!(t.lost(Failed::World), None),
                2 | 3 => assert!(t.end_save(true).is_some()),
                _ => t.stay(),
            }
            assert!(t.autosave_due(stand(1, 3), at(20.0)), "danach: {what}");
        }

        t.meet(stand(2, 4), false, at(20.0));
        assert!(!t.autosave_due(stand(2, 4), at(29.0)), "eine andere Welt kommt aus Seed oder Datei");
        assert!(!t.autosave_due(stand(2, 5), at(20.9)));
        assert!(t.autosave_due(stand(2, 5), at(21.0)));
        t.lost(Failed::Thread);
        assert!(!t.autosave_due(stand(2, 5), at(30.0)), "ohne Simulation");
    }

    /// Sie scheitert: ein Wort in der Sitzung, und der nächste Versuch erst nach der üblichen Zeit.
    #[test]
    fn a_failing_autosave_stays_quiet_and_rare() {
        let start = Instant::now();
        let at = |parts: u32| start + AUTOSAVE * parts;
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, start);
        for k in 1..5 {
            assert!(t.autosave_due(stand(1, 2), at(k)));
            t.begin_autosave();
            assert!(t.autosaving());
            t.end_save(false);
            assert_eq!(t.autosave_failed(at(k)), k == 1);
            assert!(!t.autosaving() && !t.autosave_due(stand(1, 2), at(k)));
        }
    }

    /// Das Programm endet ohne Frage: Was in keiner Datei steht, ist dann noch zu schreiben, auch wenn ein F5 gerade
    /// erst schreibt. Mitten in Sprung und Tausch steht die Welt davor schon in einer Datei.
    #[test]
    fn an_end_without_a_question_writes_the_last_world() {
        let now = Instant::now();
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, now);
        assert!(!t.unsaved(stand(1, 1)), "unberührt");
        assert!(t.unsaved(stand(1, 2)));
        t.begin_save(0.0);
        assert!(t.unsaved(stand(1, 2)), "das F5 kann noch scheitern");
        t.end_save(true);
        t.secured(stand(1, 2), now);
        assert!(!t.unsaved(stand(1, 2)) && t.unsaved(stand(1, 3)));
        t.begin_jump(0.0, 100.0);
        assert!(!t.unsaved(stand(1, 3)), "im Sprung");
        t.end_jump(1000.0);
        t.begin_change(Change::Island(3));
        assert!(!t.unsaved(stand(1, 3)), "im Tausch");
        t.lost(Failed::World);
        assert!(t.unsaved(stand(1, 3)));
        // Der Zeitraffer lief nach dem Speichern weiter.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        t.end_save(true);
        t.secured(stand(1, 4), now);
        assert_eq!(t.exit(), Exit::Quit);
        assert!(!t.unsaved(stand(1, 5)), "gespeichert ist gespeichert");
    }

    /// „Speichern und beenden“ mitten im Zeitsprung, dann das Dock: Das Speichern steht noch aus.
    #[test]
    fn a_confirmed_save_is_owed_until_it_is_sent() {
        let mut t = Tasks::default();
        assert!(!t.owes_save());
        t.begin_jump(0.0, 1000.0);
        t.leave();
        t.cancel_jump();
        assert!(t.owes_save());
        assert_eq!(t.exit(), Exit::Stay);
        t.end_jump(1000.0);
        assert!(t.owes_save());
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        assert!(!t.owes_save(), "ginge doppelt hinaus");
        t.leave();
        t.stay();
        assert!(!t.owes_save(), "der Spieler wollte dann doch nicht");
        t.end_save(true);
        t.begin_change(Change::Island(3));
        t.leave();
        assert!(!t.owes_save(), "die andere Insel käme in den Spielstand");
    }

    /// Nach F5 ist die automatische Sicherung davor überholt, ein F5 davor überholt sie nicht. Was beim Beenden noch
    /// schreibt, zählt schon: Seine Antwort liest niemand mehr.
    #[test]
    fn quitting_keeps_what_f5_does_not_have() {
        let mut t = Tasks::default();
        assert!(t.order(false).is_empty());
        t.begin_autosave();
        assert_eq!(t.order(false), [0], "schreibt noch");
        t.begin_save(0.0);
        t.end_save(true);
        assert_eq!(t.order(false), [0]);
        t.end_save(true);
        assert!(t.order(false).is_empty(), "F5 ist jünger");
        t.begin_save(0.0);
        t.begin_autosave();
        t.end_save(true);
        t.end_save(true);
        assert_eq!(t.order(false), [0], "die Sicherung ist jünger");
        t.begin_save(0.0);
        t.lost(Failed::Save);
        assert_eq!(t.order(false), [0], "F5 scheiterte");
        // Ein Sprung sichert auf denselben Platz und macht ihn zum Rückweg.
        assert_eq!(t.begin_backup(), 0);
        t.begin_jump(0.0, 100.0);
        t.end_save(true);
        t.backed_up(0, world(1));
        assert_eq!(t.order(false), [0], "mitten im Sprung");
        t.end_jump(100.0);
        assert_eq!((t.left(Way::Last).map(|l| l.slot), t.order(false)), (Some(0), vec![0]));
        assert_eq!(t.begin_autosave(), 1);
        assert_eq!(t.order(false), [1], "die Welt nach dem Sprung enthält die davor");
        let mut t = Tasks::default();
        t.begin_backup();
        assert_eq!((t.order(false), t.order(true)), (vec![0], vec![]), "von einer unberührten Insel");
    }

    /// Drei offene Welten vom letzten Mal, zwei Wege: Die dritte wird nicht angeboten, aber auch nicht weggeräumt. Sie rückt
    /// nach, sobald einer der Wege gegangen ist, und weicht erst, wenn sonst kein Platz mehr frei ist.
    #[test]
    fn a_third_world_waits_for_its_turn() {
        let now = Instant::now();
        let start = || {
            let mut t = Tasks::default();
            t.adopt(&[2, 0, 1], false);
            t.meet(stand(1, 1), false, now);
            t
        };
        let slots = |t: &Tasks| [Way::Other, Way::Last].map(|way| t.left(way).map(|l| l.slot));
        let t = start();
        assert_eq!((slots(&t), t.order(true)), ([Some(2), Some(0)], vec![2, 0, 1]), "wer nur hineinsieht");
        for (way, after) in [(Way::Other, [Some(1), Some(0)]), (Way::Last, [Some(2), Some(1)])] {
            let mut t = start();
            t.begin_change(Change::Rewind { way, running: false });
            t.meet(stand(2, 2), false, now);
            t.end_change(7);
            assert_eq!(slots(&t), after, "{way:?}");
            // Gleich, was in der Welt noch geschieht: Dieser Weg bleibt, und niemand überschreibt ihn.
            for year in [100, 200] {
                let slot = t.begin_backup();
                t.begin_jump(year.into(), 100.0);
                t.end_save(true);
                t.backed_up(slot, World { island: 7, ..world(year) });
                t.end_jump(f64::from(year) + 100.0);
                assert_eq!(slots(&t)[0], after[0], "{way:?}");
                assert!(t.order(false).contains(&after[0].unwrap()) && Some(slot) != after[0]);
            }
        }
        let mut t = start();
        assert_eq!(t.begin_autosave(), 1, "die Startinsel braucht einen Platz");
        assert_eq!(t.order(false), [1, 2, 0]);
        // Ein freier Platz geht vor.
        let mut t = Tasks::default();
        t.adopt(&[2, 1, 0], false);
        t.last = None;
        assert_eq!((t.begin_autosave(), t.order(false)), (1, vec![1, 2, 0]));
    }

    /// Bauen, springen, weiterbauen, „Zurück ins Jahr …“, und das Fenster schließt: Die Welt nach dem Sprung ist die
    /// zuletzt veränderte. Sie weicht nur der im Bild, auch vor einer Insel, die länger zurückliegt.
    #[test]
    fn quitting_keeps_the_world_changed_last() {
        let now = Instant::now();
        let last = Change::Rewind { way: Way::Last, running: false };
        for island in [false, true] {
            let mut t = Tasks::default();
            t.meet(stand(1, 1), false, now);
            if island {
                exchange(&mut t, Change::Island(3), (1337, 1), (3, stand(2, 2)), now);
            }
            let before = t.begin_backup();
            t.begin_jump(1.0, 1000.0);
            t.end_save(true);
            t.backed_up(before, World { island: 3, ..world(1) });
            assert!(t.end_jump(1001.0));
            exchange(&mut t, last, (3, 1001), (3, stand(3, 9)), now);
            let after = t.left(Way::Last).unwrap().slot;
            let far = t.left(Way::Other).map(|l| l.slot);
            assert_eq!((far.is_some(), t.order(false)), (island, [before, after].into_iter().chain(far).collect()));
        }
        // Wer nur hineinsieht, verliert keine der beiden vom letzten Mal, und die jüngere bleibt die erste.
        let mut t = Tasks::default();
        t.adopt(&[1, 2], false);
        assert_eq!(t.order(true), [1, 2]);
        t.begin_autosave();
        assert_eq!(t.order(false), [0, 1, 2]);
    }

    /// Eine Welt, die der Spielstand auch hat, nimmt keiner anderen den Platz. Das gilt nur, bis das nächste F5 hinausgeht:
    /// Schließt das Fenster, während es noch schreibt, stünde sie sonst nirgends mehr.
    #[test]
    fn a_saved_world_takes_no_place_until_it_is_replaced() {
        let now = Instant::now();
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, now);
        t.begin_save(0.0);
        t.end_save(true);
        t.secured(stand(1, 2), now);
        assert!(t.filed(stand(1, 2)) && !t.filed(stand(1, 3)));
        t.begin_change(Change::Island(3));
        let slot = t.begin_backup();
        t.end_save(true);
        t.backed_up(slot, World { filed: true, ..world(2) });
        t.meet(stand(2, 4), false, now);
        assert_eq!(t.end_change(3).unwrap().back, Some(Way::Other));
        assert!(t.order(false).is_empty());
        t.begin_save(0.0);
        assert_eq!(t.order(false), [slot], "das F5 der neuen Insel ersetzt sie gerade");
        assert!(!t.saving_backup(), "ihr Rang muss auf die Platte, bevor der Spielstand ersetzt ist");
        t.begin_autosave();
        assert!(t.saving_backup());
    }

    /// F9 oder ein Sprung, während sie noch schreibt: Ihr Ausgang ändert daran nichts.
    #[test]
    fn an_autosave_under_way_leaves_the_rest_alone() {
        for done in [true, false] {
            let load = Change::Load { running: true };
            let mut t = Tasks::default();
            let slot = t.begin_autosave();
            t.begin_change(load);
            assert_eq!(t.begin_backup(), slot);
            assert!(t.autosaving() && !t.backing_up() && !t.saving_game());
            t.end_save(done);
            assert_eq!(
                (t.change(), t.change_due(), t.left(Way::Last)),
                (Some(load), None, None),
                "die eigene Sicherung zählt"
            );
            t.end_save(true);
            t.backed_up(slot, world(1));
            assert_eq!(t.change_due(), Some(load));

            let mut t = Tasks::default();
            t.begin_autosave();
            t.begin_backup();
            t.begin_jump(0.0, 100.0);
            assert!(!t.backing_up(), "die Antwort gehört nicht zum Sprung");
            t.end_save(done);
            assert!(t.left(Way::Last).is_none() && t.backing_up());
        }
    }

    /// Der Eintrag nennt, wohin es geht, und die Sicherungen der letzten Sitzungen überschreibt niemand.
    #[test]
    fn the_way_back_says_where_it_leads() {
        let left = Left { slot: 0, world: Some(world(1200)), past: true };
        for (island, year, label) in [
            (1337, 2200.0, "Zurück ins Jahr 1.200"),
            (1337, 1200.0, "Zurück ins Jahr 1.200"),
            (1337, 200.0, "Vor ins Jahr 1.200"),
            (42, 200.0, "Insel 1337, Jahr 1.200"),
        ] {
            assert_eq!(left.label(Way::Last, island, year), label);
        }
        let mut t = Tasks::default();
        t.adopt(&[2, 0, 1], false);
        let ways = [(Way::Last, "Zur Sicherung davor".into()), (Way::Other, "Zur Sicherung vom letzten Mal".into())];
        assert_eq!(t.ways(1337, 0.0), ways);
        assert_eq!(t.begin_backup(), 1);
    }

    /// Die Sitzung beginnt mit einer Insel, auch wenn ein Spielstand daliegt. Den kennt sie erst, wenn sie ihn lud oder
    /// aufhob, und dann führt ein Weg zu ihm.
    #[test]
    fn a_strange_save_is_set_aside_once() {
        let now = Instant::now();
        let (load, island) = (Change::Load { running: false }, Change::Island(3));
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, now);
        t.begin_change(load);
        t.lost(Failed::World);
        assert!(t.strange_save(), "er ließ sich nicht laden");
        exchange(&mut t, island, (1337, 1), (3, stand(2, 2)), now);
        assert!(t.strange_save(), "die neue Insel hat nichts mit ihm zu tun");
        let ways = t.ways(3, 0.0);
        t.begin_save(0.0);
        assert!(!t.strange_save(), "ein zweites F5 höbe vielleicht schon den eigenen auf");
        t.lost(Failed::Save);
        assert!(t.strange_save(), "er liegt noch da");
        t.begin_save(0.0);
        t.end_save(true);
        t.set_aside(true);
        assert!(!t.strange_save(), "das nächste F5 höbe den eigenen Spielstand auf, und jener wäre fort");
        assert_eq!(t.ways(3, 0.0), [&ways[..], &[(Way::Former, "Zum aufgehobenen Spielstand".into())]].concat());
        let former = Change::Rewind { way: Way::Former, running: false };
        exchange(&mut t, former, (3, 5), (1337, stand(3, 3)), now);
        assert!(t.ways(1337, 0.0).iter().any(|(way, _)| *way == Way::Former), "der Weg bleibt");

        let mut t = Tasks::default();
        t.begin_save(0.0);
        t.end_save(true);
        t.set_aside(false);
        assert_eq!((t.strange_save(), t.ways(1337, 0.0)), (false, vec![]), "es gab keinen");
        let mut t = Tasks::default();
        exchange(&mut t, load, (1337, 1), (1337, stand(2, 2)), now);
        assert!(!t.strange_save(), "geladen");
    }

    /// F5 scheitert, die Sicherung für F9 gelingt: Der ältere Spielstand kommt trotzdem nicht. Die Antwort auf die
    /// Sicherung trifft danach ein und ändert nichts, auch nicht, wenn schon der nächste Tausch wartet.
    #[test]
    fn a_failed_save_cancels_the_exchange_despite_a_backup() {
        let load = Change::Load { running: true };
        let mut t = Tasks::default();
        t.begin_save(0.0);
        t.begin_change(load);
        let slot = t.begin_backup();
        assert_eq!((t.lost(Failed::Save), t.change()), (Some(true), None));
        t.begin_change(load);
        assert_eq!(t.begin_backup(), slot);
        t.end_save(true);
        t.backed_up(slot, world(1));
        assert_eq!((t.change_due(), t.left(Way::Last)), (None, None), "die eigene Sicherung steht noch aus");
        t.lost(Failed::Save);
        assert!(t.free() && t.left(Way::Last).is_none());
        t.begin_backup();
        t.end_save(true);
        t.backed_up(slot, world(1));
        assert_eq!((t.left(Way::Last), t.left(Way::Other)), (None, None), "„Zurück“ führt in die Welt, in der man ist");
    }

    /// Bis zur Antwort rollt das Bild weiter: Jede gehört zu dem Jahr, das bei ihrem Befehl zu sehen war.
    #[test]
    fn a_save_remembers_the_year_on_the_screen() {
        let mut t = Tasks::default();
        [100.0, 200.0, 300.0].into_iter().for_each(|seen| t.begin_save(seen));
        assert_eq!(t.end_save(true), Some(Saving::Game(100.0)));
        t.lost(Failed::Save);
        assert_eq!((t.end_save(true), t.saving(), t.end_save(true)), (Some(Saving::Game(300.0)), false, None));
    }

    #[test]
    fn a_cancelled_jump_runs_until_the_simulation_ends_it() {
        let mut t = Tasks::default();
        assert!(!t.cancel_jump());
        t.begin_jump(400.0, 1000.0);
        assert!(t.cancel_jump() && t.jump().is_some_and(|j| j.cancelled));
        t.end_jump(1000.0);
        assert!(t.free());
    }

    /// „Speichern und beenden“ mitten im Zeitsprung wartet sein Ende ab.
    #[test]
    fn leaving_waits_saves_and_quits() {
        let mut t = Tasks::default();
        assert_eq!(t.exit(), Exit::Stay);
        t.begin_jump(0.0, 1000.0);
        assert!(!t.owes_save());
        t.leave();
        t.cancel_jump();
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.owes_save(), "endet das Programm jetzt, fehlt der Spielstand");
        t.end_jump(1000.0);
        assert_eq!(t.exit(), Exit::Save);
        assert!(!t.owes_save(), "speichert zweimal");
        t.begin_save(0.0);
        // Fremde Fehler ändern nichts daran.
        t.lost(Failed::Part);
        assert_eq!(t.exit(), Exit::Stay);
        t.end_save(true);
        assert_eq!((t.exit(), t.exit()), (Exit::Quit, Exit::Stay));
        // Gescheitert: Das Spiel bleibt offen.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        t.lost(Failed::Save);
        assert_eq!((t.exit(), t.exit()), (Exit::Stay, Exit::Stay));
    }

    /// Das Beenden sperrt von der Bestätigung bis zur Antwort aufs Speichern, nach einem Fehler nicht
    /// mehr. Sein eigenes Speichern hält es nicht auf.
    #[test]
    fn leaving_locks_until_the_save_is_answered() {
        let mut t = Tasks::default();
        assert!(!t.leaving());
        t.begin_jump(0.0, 1000.0);
        t.leave();
        t.cancel_jump();
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.leaving() && t.closed().is_none());
        t.end_jump(1000.0);
        assert!(t.leaving() && t.obstacle().is_none(), "steht dem eigenen Speichern im Weg");
        assert_eq!(t.exit(), Exit::Save);
        t.begin_save(0.0);
        assert_eq!(t.exit(), Exit::Stay);
        assert!(t.leaving(), "frei, bevor die Antwort da ist");
        t.lost(Failed::Save);
        assert_eq!(t.exit(), Exit::Stay);
        assert!(!t.leaving(), "bleibt nach einem Fehler gesperrt");
        // Es kam gar nicht in Gang, etwa ohne Ordner.
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.stay();
        assert!(!t.leaving());
    }

    /// Es zählt das Speichern vom Beenden, nicht ein F5 kurz davor.
    #[test]
    fn leaving_waits_for_its_own_save() {
        for (first, own, exit) in [(true, false, Exit::Stay), (false, true, Exit::Quit)] {
            let mut t = Tasks::default();
            t.begin_save(0.0);
            t.leave();
            assert_eq!(t.exit(), Exit::Save);
            t.begin_save(0.0);
            t.end_save(first);
            assert_eq!(t.exit(), Exit::Stay);
            t.end_save(own);
            assert_eq!(t.exit(), exit);
        }
        // Ein früheres F5 gelang, dieses Speichern kam nicht in Gang.
        let mut t = Tasks::default();
        t.begin_save(0.0);
        t.end_save(true);
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.stay();
        assert_eq!(t.exit(), Exit::Stay);
    }

    /// Der Spielstand scheiterte, eine Sicherung danach gelang: Das Spiel bleibt offen. Umgekehrt darf es gehen.
    #[test]
    fn only_the_saved_game_lets_the_game_quit() {
        for (game, exit) in [(true, Exit::Quit), (false, Exit::Stay)] {
            let mut t = Tasks::default();
            t.leave();
            assert_eq!(t.exit(), Exit::Save);
            t.begin_save(0.0);
            t.begin_backup();
            t.end_save(game);
            t.end_save(!game);
            assert_eq!(t.exit(), exit, "Spielstand geschrieben: {game}");
        }
    }

    /// Ist „Speichern und beenden“ bestätigt, weicht die Welt keiner anderen mehr: Sonst käme die in den Spielstand.
    #[test]
    fn a_world_about_to_be_saved_stays() {
        let mut t = Tasks::default();
        assert_eq!(t.fixed(), None);
        t.begin_jump(0.0, 1000.0);
        assert_eq!(t.fixed(), t.obstacle());
        t.leave();
        t.end_jump(1000.0);
        assert!(t.fixed().is_some() && t.obstacle().is_none(), "steht dem eigenen Speichern im Weg");
        t.stay();
        assert_eq!(t.fixed(), None);
    }

    /// Ohne Sim-Thread käme auf keinen Befehl je eine Antwort.
    #[test]
    fn nothing_starts_without_the_simulation() {
        let mut t = Tasks::default();
        assert_eq!(t.obstacle(), None);
        t.begin_save(0.0);
        t.leave();
        assert_eq!(t.exit(), Exit::Save);
        t.lost(Failed::Thread);
        assert!(t.obstacle().is_some() && t.closed().is_some());
        assert_eq!((t.exit(), t.exit()), (Exit::Stay, Exit::Stay));
    }

    /// Neben einem Zeitsprung lässt sich malen und der Zeitraffer schalten, neben einem Tausch nicht.
    #[test]
    fn a_world_in_exchange_takes_nothing() {
        let mut t = Tasks::default();
        t.begin_jump(0.0, 1000.0);
        assert!(t.obstacle().is_some() && t.closed().is_none());
        t.end_jump(1000.0);
        for change in [Change::Island(3), Change::Load { running: true }] {
            t.begin_change(change);
            assert!(t.closed().is_some() && t.obstacle() == t.closed(), "{change:?}");
            t.end_change(1337);
            assert_eq!((t.closed(), t.obstacle()), (None, None));
        }
    }
}
