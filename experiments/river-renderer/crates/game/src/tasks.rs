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

/// Was verloren geht, wenn eine Welt ihren Platz verliert. Das Geringere verdrängt nie das Größere.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Worth {
    /// Nichts: Sie ist, wie ihr Seed sie macht, kein Strich und kein Jahr.
    Fresh,
    /// Nur Zeit verging.
    Aged,
    /// Ein Strich hat sie geformt, oder der Spieler hat sie mit F5 gespeichert.
    Built,
}

/// Eine Welt, aus der man kam, als Datei ([`crate::saves::back`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Left {
    /// Platz der Datei, unter [`SLOTS`].
    pub slot: usize,
    pub worth: Worth,
    /// `None`: Sie lag beim Start schon da ([`Tasks::adopt`]).
    pub world: Option<World>,
    /// Ist sie die Vergangenheit der Welt im Bild, vor einem Sprung oder weil F9 genau sie wieder lud?
    past: bool,
    /// Welten mit derselben Nummer kamen in dieser Sitzung auseinander hervor. Die Insel sagt das nicht: Jede Sitzung
    /// beginnt auf derselben, und jede kann dort etwas anderes bauen. `None`: Sie lag beim Start schon da.
    line: Option<u32>,
    /// s. [`Tasks::shaped`], bei der Abreise.
    shaped: bool,
}

impl Left {
    /// Ihr Eintrag im Menü, von dieser Insel und diesem Jahr aus gesehen.
    fn label(&self, way: Way, island: i64, year: f64) -> String {
        match self.world {
            None if self.worth < Worth::Built && way == Way::Last => "Zur unberührten Insel".into(),
            None if self.worth < Worth::Built => "Zur Insel vom letzten Mal".into(),
            None if way == Way::Last => "Zur Sicherung davor".into(),
            None => "Zur Sicherung vom letzten Mal".into(),
            Some(w) if w.island != island => format!("Insel {}, Jahr {}", w.island, years(w.year)),
            Some(w) => format!("{} ins Jahr {}", if w.year > year { "Vor" } else { "Zurück" }, years(w.year)),
        }
    }

    /// Wäre ohne ihre Datei etwas verloren?
    fn counts(&self) -> bool {
        self.worth > Worth::Fresh && !self.world.is_some_and(|w| w.filed)
    }
}

/// Was von ihr zu sagen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub island: i64,
    pub year: f64,
    /// Aus dem Spielstand geladen?
    pub from_file: bool,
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
    /// Sicherung einer solchen Welt vor einem Zeitsprung oder Tausch, auf diesen Platz.
    Backup(usize, Worth),
    /// Von selbst, für den Fall eines Absturzes, auf diesen Platz. „Zurück“ führt nie dorthin.
    Auto(usize, Worth),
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
    /// Für diese ist im Menü kein Weg frei, die wichtigste zuerst: die dritte und vierte vom letzten Mal, und was einem
    /// Weg wich ([`Tasks::shelve`]). Sie rücken nach. Geschrieben wird hierher erst, wenn sonst kein Platz frei ist.
    rest: Vec<Left>,
    /// Führt [`Way::Former`] irgendwohin?
    former: bool,
    /// Den Spielstand lud oder schrieb diese Sitzung, oder der davor ist aufgehoben.
    known: bool,
    /// Die Welt vor dem laufenden Sprung oder Tausch. Ein Weg wird sie erst, wenn die Zeit vergangen oder die andere
    /// Welt da ist.
    kept: Option<Left>,
    /// Der Platz mit der jüngsten Fassung der Welt im Bild, wenn der Spielstand sie nicht hat, und was an der hängt. Bis
    /// zum Ende eines Tauschs ist es die davor, auch wenn die neue schon da ist.
    own: Option<(usize, Worth)>,
    /// Der Sim-Thread ist tot: Auf Befehle kommt keine Antwort mehr.
    gone: bool,
    /// Dieser Weltstand geht nicht verloren, und seit wann das gilt.
    safe: Option<(Stamp, Instant)>,
    /// So kam die Welt im Bild aus ihrem Seed.
    seeded: Option<u64>,
    /// Die Nummer der Welt im Bild ([`Left::line`]).
    line: u32,
    /// Die höchste, die schon vergeben ist.
    lines: u32,
    /// Und die der Welt im Spielstand, sobald diese Sitzung F5 oder F9 drückte: Nach jedem F9 ist es wieder dieselbe.
    save_line: Option<u32>,
    /// Traf seit ihrer Ankunft ein Strich die Welt im Bild? `built` erbt sie vielleicht nur.
    shaped: bool,
    /// Hat ein Strich sie geformt oder ein F5 sie gespeichert?
    built: bool,
    /// Dass die automatische Sicherung scheitert, hat der Spieler schon gelesen.
    told: bool,
    /// Scheiterte die letzte Sicherung?
    failing: bool,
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
        self.own = None;
        if let Some(old) = self.last.replace(Left { past: true, ..left }) {
            self.shelve(old, left);
        }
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
        self.own = from.filter(Left::counts).map(|l| (l.slot, l.worth));
        let back = self.kept.take().map(|mut left| {
            left.past = matches!(change, Change::Load { .. }) && left.world.is_some_and(|w| w.filed);
            // Eine andere geformte Insel bekommt den Weg, der bleibt. Führt der schon zu einer, endet auch ihrer bald.
            let far = left.worth == Worth::Built && left.world.is_some_and(|w| w.island != island);
            let stays = far && self.other.is_none_or(|l| l.worth < Worth::Built);
            let old = self.last.take();
            self.last = if stays { self.other.replace(left) } else { Some(left) };
            old.into_iter().for_each(|old| self.shelve(old, left));
            if stays { Way::Other } else { Way::Last }
        });
        for way in [&mut self.other, &mut self.last] {
            if way.is_none() && !self.rest.is_empty() {
                *way = Some(self.rest.remove(0));
            }
        }
        Some(Arrived { change, from, back })
    }

    /// `old` weicht aus dem Menü, `new` nimmt den Weg. Eine geformte Welt wartet dann ab, statt verloren zu gehen. Nur wer
    /// in derselben Welt weiterbaut, lässt den Versuch davor hinter sich, und wer dort nur schaut, nicht.
    fn shelve(&mut self, old: Left, new: Left) {
        let same = old.line.is_some() && old.line == new.line && new.shaped;
        if old.worth < Worth::Built || old.past || same || !old.counts() {
            return;
        }
        if self.other.is_none() { self.other = Some(old) } else { self.rest.insert(0, old) }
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

    /// Auf diesen Plätzen liegen noch Sicherungen früherer Sitzungen, die wichtigste zuerst ([`Tasks::order`]). Nach einem
    /// Absturz ist sie oft jünger als der Spielstand. `former` = dazu der Spielstand vor dem jetzigen.
    pub fn adopt(&mut self, slots: &[(usize, bool)], former: bool) {
        let worth = |built| if built { Worth::Built } else { Worth::Aged };
        let left = |slot, worth| Left { slot, worth, world: None, past: false, line: None, shaped: false };
        let mut all = slots.iter().map(|&(slot, built)| left(slot, worth(built)));
        (self.other, self.last) = (all.next(), all.next());
        (self.rest, self.former) = (all.collect(), former);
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

    /// Ein Strich trifft die Welt im Bild, auch wenn die Simulation ihn noch nicht meldet.
    pub fn touch(&mut self) {
        (self.built, self.shaped) = (true, true);
    }

    /// Was an der Welt im Bild hängt.
    pub fn worth(&self, here: Stamp) -> Worth {
        match self.seeded == Some(here.state) {
            _ if self.built => Worth::Built,
            true => Worth::Fresh,
            false => Worth::Aged,
        }
    }

    /// Lohnt vor einem Sprung (`leaps`) oder Tausch eine Sicherung? Wer eine Insel verlässt, die weniger zählt als die, zu
    /// der [`Way::Last`] führt, braucht keinen Weg zurück. Vor einen Sprung will er immer zurück, die andere wartet dann.
    pub fn worth_keeping(&self, worth: Worth, leaps: bool) -> bool {
        self.spare(worth).is_some() && (leaps || self.last.is_none_or(|l| l.worth <= worth))
    }

    /// Ein Platz, auf dem nichts liegt, was zählt, zuerst der mit der vorigen Fassung der Welt im Bild. Nie einer, zu dem
    /// ein Weg führt: Dessen Welt wird vielleicht gleich geladen, und scheitert der Tausch, führt er weiter dorthin.
    fn empty(&self) -> Option<usize> {
        let taken = |slot| self.last.iter().chain(&self.other).chain(&self.rest).any(|l| l.slot == slot);
        self.own.map(|(slot, _)| slot).or_else(|| (0..SLOTS).find(|slot| !taken(*slot)))
    }

    /// Platz für die nächste Sicherung. Von denen, die warten, weicht die unwichtigste, aber keine, die mehr zählt, und erst,
    /// wenn die neue geschrieben ist ([`Tasks::end_save`]).
    fn spare(&self, worth: Worth) -> Option<usize> {
        self.empty().or_else(|| self.rest.last().filter(|l| l.worth <= worth).map(|l| l.slot))
    }

    /// Der Befehl ist unterwegs; `seen` = das Jahr im Bild.
    pub fn begin_save(&mut self, seen: f64) {
        self.saving.push_back(Saving::Game(seen));
        self.built = true;
        // Es ersetzt die Datei, in der sie auch stehen. Gleich wie es ausgeht: Lieber liegt eine Welt doppelt da.
        let left = [&mut self.last, &mut self.other, &mut self.kept].into_iter().flatten();
        left.filter_map(|l| l.world.as_mut()).for_each(|w| w.filed = false);
    }

    /// Vor einem Zeitsprung oder Tausch ist die Sicherung unterwegs, auf den Platz, den das liefert. `None`: Es ist keiner
    /// frei, und keine beginnt. Das sagt vorher schon [`Tasks::worth_keeping`].
    pub fn begin_backup(&mut self, worth: Worth) -> Option<usize> {
        let slot = self.spare(worth)?;
        self.saving.push_back(Saving::Backup(slot, worth));
        Some(slot)
    }

    /// `world` ist gesichert. Ein Weg zurück wird daraus erst mit der vergangenen Zeit ([`Tasks::end_jump`]) oder der
    /// anderen Welt ([`Tasks::end_change`]). Nach einem abgesagten Tausch gar nicht: Der Spieler ist ja noch in ihr.
    pub fn backed_up(&mut self, slot: usize, worth: Worth, world: World) {
        let (line, shaped) = (Some(self.line), self.shaped);
        let left = Left { slot, worth, world: Some(world), past: false, line, shaped };
        self.own = left.counts().then_some((slot, worth));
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
        match ended {
            Some(Saving::Game(_)) => self.saved = done,
            Some(_) => self.failing = !done,
            None => {}
        }
        match ended.filter(|_| done) {
            Some(Saving::Game(_)) => (self.own, self.known, self.save_line) = (None, true, Some(self.line)),
            Some(Saving::Auto(slot, worth)) => self.own = Some((slot, worth)),
            Some(Saving::Backup(..)) | None => {}
        }
        if let Some(Saving::Auto(slot, _) | Saving::Backup(slot, _)) = ended.filter(|_| done) {
            self.rest.retain(|l| l.slot != slot);
        }
        ended
    }

    /// Steht dieser Stand im Spielstand oder in dem davor? Zu fragen, bevor eine Sicherung ihn auch hat.
    pub fn filed(&self, here: Stamp) -> bool {
        self.own.is_none() && self.safe.is_some_and(|(safe, _)| safe == here) && self.seeded != Some(here.state)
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
        let worth = match self.change {
            Some(Change::Island(_)) => Worth::Fresh,
            Some(Change::Rewind { way, .. }) => self.left(way).map_or(Worth::Built, |l| l.worth),
            Some(Change::Load { .. }) => Worth::Built,
            None => {
                if loaded {
                    Worth::Built
                } else {
                    Worth::Fresh
                }
            }
        };
        let back = match self.change {
            Some(Change::Rewind { way, .. }) => self.left(way).and_then(|l| l.line),
            Some(Change::Load { .. }) => self.save_line,
            _ => None,
        };
        self.line = back.unwrap_or(self.lines + 1);
        self.lines = self.lines.max(self.line);
        // Nur F9 und F5 meinen den Spielstand. `loaded` gilt auch, wenn die Sitzung mit einer anderen Datei begann.
        if matches!(self.change, Some(Change::Load { .. })) {
            self.save_line = Some(self.line);
        }
        self.shaped = false;
        (self.safe, self.built) = (Some((here, now)), worth == Worth::Built);
        self.seeded = (worth == Worth::Fresh).then_some(here.state);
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

    /// Sie ist unterwegs, auf den Platz, den das liefert: nie der Rückweg, der bleibt, wie er war. `None`: Auf allen
    /// anderen liegt, was mehr zählt.
    pub fn begin_autosave(&mut self, worth: Worth) -> Option<usize> {
        let slot = self.spare(worth)?;
        self.saving.push_back(Saving::Auto(slot, worth));
        Some(slot)
    }

    /// Gehört die nächste Antwort zu ihr?
    pub fn autosaving(&self) -> bool {
        matches!(self.saving.front(), Some(Saving::Auto(..)))
    }

    /// Sie fällt aus. Der nächste Versuch kommt nach der üblichen Zeit.
    pub fn skip_autosave(&mut self, now: Instant) {
        if let Some((_, since)) = &mut self.safe {
            *since = now;
        }
    }

    /// Scheiterte die letzte Sicherung? Dann ist nicht zu versprechen, dass die Welt das Beenden übersteht.
    pub fn failing(&self) -> bool {
        self.failing
    }

    /// Sie scheiterte. `true`: Das ist dem Spieler zu sagen, einmal in der Sitzung.
    pub fn autosave_failed(&mut self, now: Instant) -> bool {
        self.skip_autosave(now);
        self.failing = true;
        !std::mem::replace(&mut self.told, true)
    }

    /// Die Plätze, deren Welten nach dieser Sitzung zählen, die wichtigste zuerst, und ob sie geformt sind; die ersten
    /// beiden bietet der nächste Start an. Erst die im Bild, soweit F5 sie nicht hat, dann die, aus der man zuletzt kam,
    /// dann die andere Insel, dann die wartenden. Geformte gehen allen vor, auf denen nur Zeit verging. Auf den
    /// übrigen liegt nur, was eine andere Datei auch hat, oder eine Insel, wie ihr Seed sie macht.
    pub fn order(&self) -> Vec<(usize, bool)> {
        let written = |s: &Saving| match *s {
            Saving::Backup(slot, worth) | Saving::Auto(slot, worth) => (worth > Worth::Fresh).then_some((slot, worth)),
            Saving::Game(_) => None,
        };
        // Hatte der Spielstand die Welt vor dem Sprung, und ein F5 mitten daraus ersetzt ihn, zählt ihre Sicherung wieder.
        let before = self.kept.filter(Left::counts).map(|l| (l.slot, l.worth));
        let own = self.saving.iter().rev().find_map(written).or(self.own).or(before);
        // Schreibt eine auf den Platz einer wartenden, zählt schon die neue.
        let counts = |l: &Left| l.counts() && !(l.past && own.is_some()) && own.is_none_or(|(slot, _)| slot != l.slot);
        // Von denen, die beim Start dalagen, ist die andere die jüngere ([`Tasks::adopt`]).
        let adopted = self.last.is_some_and(|l| l.world.is_none());
        let ways = if adopted { [self.other, self.last] } else { [self.last, self.other] };
        let ways = ways.into_iter().flatten().chain(self.rest.iter().copied()).filter(counts);
        let all = own.into_iter().chain(ways.map(|l| (l.slot, l.worth)));
        let mut all: Vec<_> = all.map(|(slot, worth)| (slot, worth == Worth::Built)).collect();
        all.sort_by_key(|(_, built)| !built);
        all
    }

    /// Gehört die nächste Antwort zur Sicherung vor einem Zeitsprung?
    pub fn backing_up(&self) -> bool {
        self.jump.is_some() && matches!(self.saving.front(), Some(Saving::Backup(..)))
    }

    /// Die alte Welt bleibt. Laden hatte sie angehalten, sie läuft weiter.
    pub fn drop_change(&mut self) -> Option<bool> {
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
        t.begin_backup(Worth::Built);
        t.begin_jump(100.0, 1000.0);
        assert!(!t.backing_up());
        assert_eq!(t.end_save(true), Some(Saving::Game(100.0)));
        assert!(t.backing_up() && t.saving());
        assert_eq!(t.end_save(true), Some(Saving::Backup(0, Worth::Built)));
        assert!(!t.backing_up() && !t.saving());
    }

    fn world(number: u32) -> World {
        World { island: 1337, year: number.into(), from_file: false, filed: false }
    }

    fn shaped(slots: &[usize]) -> Vec<(usize, bool)> {
        slots.iter().map(|&slot| (slot, true)).collect()
    }

    fn kept(t: &Tasks) -> Vec<usize> {
        t.order().into_iter().map(|(slot, _)| slot).collect()
    }

    fn stand(world: u32, state: u64) -> Stamp {
        Stamp { world, state, year: 0.0 }
    }

    /// Eine Welt im Modell: Insel und Zustand. Das Jahr zählt hier die Zustände, keiner kommt zweimal vor.
    type Place = (i64, u32);

    /// Tauscht eine geformte Welt gegen `to`.
    fn exchange(t: &mut Tasks, change: Change, here: Place, to: (i64, Stamp), now: Instant) -> Option<Way> {
        t.begin_change(change);
        if t.worth_keeping(Worth::Built, false) {
            let slot = t.begin_backup(Worth::Built).unwrap();
            t.end_save(true);
            t.backed_up(slot, Worth::Built, World { island: here.0, ..world(here.1) });
        }
        assert_eq!(t.change_due(), Some(change));
        t.meet(to.1, false, now);
        t.end_change(to.0).unwrap().back
    }

    /// Alle Folgen von drei Schritten, vom ersten Start und nach zwei oder vier liegengebliebenen Sicherungen. Vor jedem Weg
    /// aus der Welt geschieht dort nichts, etwas, oder etwas samt gelungener oder gescheiterter Sicherung oder F5: ein Strich
    /// oder nur Zeit. Jede Sicherung und jeder Tausch kann scheitern. `disk` ist, was auf den Plätzen liegt. Nach jedem
    /// Schritt endet das Spiel einmal, sauber und mit einem Absturz.
    #[test]
    fn every_way_out_has_a_way_back() {
        const WAYS: usize = 5 * 6 * 2 * 2;
        // Vom letzten Mal, und in welchem Schritt nur Zeit vergeht.
        const STARTS: [&[(usize, bool)]; 4] = [
            &[],
            &[(0, true), (2, false)],
            &[(0, true), (2, true), (1, true), (3, false)],
            &[(3, true), (0, true), (2, true), (1, true)],
        ];
        const IDLE: [[bool; 3]; 3] = [[false; 3], [true; 3], [false, true, true]];
        let now = Instant::now();
        let ways = [Way::Last, Way::Other];
        let walk = |start: &[(usize, bool)], idle: [bool; 3], loaded: bool, run: usize| {
            let codes = [0, 1, 2].map(|step| run / WAYS.pow(step) % WAYS);
            if codes.iter().any(|code| code / 5 % 6 < 2 && code / 60 == 1) {
                // Ein Sprung bringt keine andere Welt: Das spielt schon ein anderer Lauf.
                return;
            }
            let what = |step: usize| format!("{start:?}, {idle:?}, Datei {loaded}, Lauf {run}, Schritt {step}");
            let mut t = Tasks::default();
            let mut disk: [Option<Place>; SLOTS] = [None; SLOTS];
            let (mut here, mut game, mut count, mut number) = ((1337, 10), (9, 3), 10, 1);
            // Die geformten Stände, die unberührten Inseln, und die früheren der Welt im Bild.
            let (mut built, mut untouched, mut past) = (vec![game], vec![here], Vec::new());
            // Traf seit der Ankunft ein Strich die Welt im Bild?
            let mut struck = false;
            // Wie `Game::from_file`: Kommt eine andere Welt an, gilt das noch von der davor.
            let mut from_file = loaded;
            for &(slot, shaped) in start {
                let place = (20 + slot as i64, 1);
                disk[slot] = Some(place);
                built.extend(shaped.then_some(place));
            }
            t.adopt(start, false);
            t.meet(stand(1, 10), loaded, now);
            // Auch die Datei, mit der das Spiel begann, hat ihre Welt.
            let in_file = |game: Place, place: Place| place == game || loaded && place == (1337, 10);
            if loaded {
                built.push(here);
                untouched.clear();
            }
            'steps: for step in 0..3 {
                let code = codes[step];
                let (before, action, saves, comes) = (code % 5, code / 5 % 6, code / 30 % 2 == 1, code / 60 == 1);
                let mut next = || {
                    count += 1;
                    count
                };
                let stamp = |place: Place, number: u32| stand(number, place.1.into());
                let all =
                    |t: &Tasks| -> Vec<Left> { t.last.into_iter().chain(t.other).chain(t.rest.clone()).collect() };
                let (was_all, was_disk) = (all(&t), disk);
                if before > 0 {
                    let shaped = !idle[step] || built.contains(&here);
                    here.1 = next();
                    if !idle[step] {
                        t.touch();
                        struck = true;
                    }
                    built.extend(shaped.then_some(here));
                    assert!(t.unsaved(stamp(here, number)), "{}: ungesichert, und das Spiel weiß es nicht", what(step));
                }
                let worth = t.worth(stamp(here, number));
                assert_eq!(worth == Worth::Built, built.contains(&here), "{}", what(step));
                if before > 1 {
                    let slot = if before < 4 { t.begin_autosave(worth) } else { None };
                    if before == 4 {
                        t.begin_save(0.0);
                    }
                    assert!(ways.iter().all(|&w| t.left(w).map(|l| l.slot) != slot || slot.is_none()));
                    if before == 4 || slot.is_some() {
                        t.end_save(before != 3);
                        if before != 3 {
                            t.secured(stamp(here, number), now);
                            *slot.map_or(&mut game, |slot| disk[slot].get_or_insert(here)) = here;
                        }
                    }
                    if before == 4 {
                        built.push(here);
                    }
                }
                let worth = t.worth(stamp(here, number));

                // Der Weg hinaus.
                let was = ways.map(|w| t.left(w));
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
                let kept = t.worth_keeping(worth, change.is_none());
                let less = change.is_some() && was[0].is_some_and(|l| l.worth > worth);
                assert!(kept || less || worth < Worth::Built, "{}: eine geformte Welt weicht ungesichert", what(step));
                if kept {
                    let slot = t.begin_backup(worth).unwrap();
                    if change.is_none() {
                        t.begin_jump(0.0, 100.0);
                    }
                    assert!(was.iter().flatten().all(|l| l.slot != slot), "{}: überschreibt einen Weg", what(step));
                    assert_eq!(t.change_due(), None, "geht, bevor die Sicherung steht");
                    if saves {
                        let filed = t.filed(stamp(here, number));
                        assert!(filed || here != game, "{}: der Spielstand hat sie", what(step));
                        assert!(!filed || in_file(game, here), "{}: keine Datei hat sie", what(step));
                        disk[slot] = Some(here);
                        t.end_save(true);
                        t.secured(stamp(here, number), now);
                        t.backed_up(slot, worth, World { island: here.0, filed, from_file, ..world(here.1) });
                    } else {
                        t.lost(Failed::Save);
                        // Vor einem Sprung nimmt `game.rs` nur die Antwort an.
                        assert!(change.is_none() || t.free(), "eine Welt weicht ungesichert");
                    }
                } else if change.is_none() {
                    t.begin_jump(0.0, 100.0);
                }
                let (left, shaped_on) = (here, struck);
                let mut goes = false;
                if change.is_none() {
                    // Ein Sprung ohne ein vergangenes Jahr (1) endet, wo er begann.
                    goes = action == 0;
                    if goes {
                        here.1 = next();
                        built.extend(built.contains(&left).then_some(here));
                        past.push(left);
                    }
                    assert_eq!(t.end_jump(here.1.into()), goes && kept && saves, "{}", what(step));
                } else if !t.free() {
                    assert_eq!(t.change_due(), change, "{}", what(step));
                    if comes {
                        (goes, number, here, struck) = (true, number + 1, to, false);
                        t.meet(stamp(here, number), from_file, now);
                        // Endet das Spiel jetzt, ist die andere Welt noch nicht im Bild.
                        let rank = t.order().into_iter().find(|&(slot, _)| disk[slot] == Some(left));
                        let rank = rank.map(|(_, shaped)| shaped);
                        let stays = kept && worth > Worth::Fresh && !in_file(game, left);
                        assert!(!stays || rank == Some(built.contains(&left)), "{}: {rank:?}", what(step));
                        let arrived = t.end_change(here.0).unwrap();
                        from_file = match arrived.change {
                            Change::Island(_) => false,
                            Change::Load { .. } => true,
                            Change::Rewind { .. } => arrived.from.and_then(|l| l.world).is_none_or(|w| w.from_file),
                        };
                        let same = matches!(change, Some(Change::Load { .. })) && to == left;
                        if same { past.push(left) } else { past.clear() }
                    } else {
                        t.lost(Failed::World);
                    }
                }
                let is = ways.map(|w| t.left(w));

                // Jeder Weg führt, wohin er sagt, und auf jedem Platz liegt höchstens eine Welt.
                for (k, l) in all(&t).iter().enumerate() {
                    let place = disk[l.slot].unwrap();
                    let says = l.world.map_or(place, |w| (w.island, w.year as u32));
                    assert_eq!((place, l.worth == Worth::Built), (says, built.contains(&place)), "{}", what(step));
                    assert!(all(&t)[..k].iter().all(|o| o.slot != l.slot), "{}: ein Platz, zwei Welten", what(step));
                }
                // Der eine bleibt, bis er gegangen wird, und weicht nur einer geformten Insel, der andere bis zum nächsten
                // Sprung oder Wechsel. Geht dort etwas schief, bleibt auch er.
                let took = |way| goes && matches!(change, Some(Change::Rewind { way: w, .. }) if w == way);
                let gives = |l: Left| l.worth < Worth::Built && worth == Worth::Built;
                assert!(was[1].is_none_or(|l| is[1] == was[1] || took(Way::Other) || gives(l)), "{}", what(step));
                let stays = !goes || !kept;
                assert!(!stays || is[0] == was[0] || took(Way::Last), "{}: {was:?} {is:?}", what(step));
                // Wer ging, kommt zurück.
                let found = is.iter().flatten().any(|l| disk[l.slot] == Some(left));
                assert!(!goes || !kept || !saves || found, "{}: {left:?} ist fort", what(step));
                // Eine geformte Welt geht nur auf zwei Arten verloren: Der Spieler kam aus ihr, baute an derselben Insel
                // weiter und geht wieder. Oder eine andere geformte steht auf ihrem Platz, und keiner war mehr frei. Einen
                // davon hält vielleicht noch der Stand vor dem letzten Sprung.
                let listed = all(&t);
                for l in was_all.iter().filter(|l| l.worth == Worth::Built && !l.past && l.counts()) {
                    let place = was_disk[l.slot].unwrap();
                    let there = listed.iter().any(|o| o.slot == l.slot) && disk[l.slot] == Some(place);
                    let trial = goes && shaped_on && place.0 == left.0 && was_all[0] == *l;
                    let taken = |slot| {
                        t.own.is_some_and(|(own, _)| own == slot)
                            || disk[slot] == Some(left)
                            || listed
                                .iter()
                                .chain(&was_all)
                                .any(|o| o.slot == slot && (o.past || o.worth == Worth::Built))
                    };
                    let full = disk[l.slot] != Some(place) && (0..SLOTS).all(taken);
                    assert!(there || here == place || trial || full, "{}: {place:?} ist fort", what(step));
                    assert!(there || here == place || worth == Worth::Built, "{}: weicht einer geringeren", what(step));
                }

                // Was der nächste Start nach einem Absturz anbietet, und was nach dem Beenden.
                let worth = t.worth(stamp(here, number));
                assert_eq!(worth == Worth::Fresh, untouched.contains(&here), "{}", what(step));
                let ends = [false, true].map(|quits| {
                    let mut t =
                        Tasks { last: t.last, other: t.other, rest: t.rest.clone(), own: t.own, ..Tasks::default() };
                    let mut disk = disk;
                    if quits
                        && here.1 != 0
                        && t.own.is_none_or(|(slot, _)| disk[slot] != Some(here))
                        && !in_file(game, here)
                    {
                        let slot = if worth > Worth::Fresh { t.begin_autosave(worth) } else { None };
                        assert!(slot.is_some() || worth < Worth::Built, "{}: die Welt im Bild ist fort", what(step));
                        slot.into_iter().for_each(|slot| disk[slot] = Some(here));
                    }
                    t.order().iter().map(|&(slot, _)| disk[slot].unwrap()).collect::<Vec<_>>()
                });
                for (offers, quits) in ends.iter().zip([false, true]) {
                    assert!(offers.iter().all(|p| !untouched.contains(p)), "{}: bietet Unberührtes an", what(step));
                    let first = offers.iter().position(|p| !built.contains(p)).unwrap_or(offers.len());
                    assert!(offers[first..].iter().all(|p| !built.contains(p)), "{}: {offers:?}", what(step));
                    if quits && worth == Worth::Built && !in_file(game, here) {
                        assert_eq!(offers[0], here, "{}: die Welt im Bild steht nicht vorn", what(step));
                    }
                    // Von den geformten fehlt eine nur, wenn die vier Plätze voll davon sind.
                    let shaped = is.iter().flatten().filter_map(|l| disk[l.slot]);
                    let mut shaped = shaped.filter(|p| built.contains(p) && !past.contains(p) && !in_file(game, *p));
                    assert!(shaped.all(|p| offers.contains(&p)), "{}: {offers:?}", what(step));
                }
                assert!(t.free() && !t.saving());
            }
        };
        let mut walks: Vec<_> = STARTS.iter().flat_map(|start| IDLE.map(|idle| (*start, idle, false))).collect();
        // Das Spiel begann mit einer Datei, die nicht der Spielstand ist.
        walks.push((&[(0, true)], IDLE[0], true));
        std::thread::scope(|s| {
            for (start, idle, loaded) in walks {
                let walk = &walk;
                s.spawn(move || (0..WAYS.pow(3)).for_each(|run| walk(start, idle, loaded, run)));
            }
        });
    }

    /// Eine gebaute Insel, dann dreimal „Neue Insel“ im Zeitraffer, ohne dort etwas zu bauen, und das Spiel endet. Beim
    /// nächsten Mal läuft auch die Startinsel nur. Der erste Weg im Menü führt jedes Mal zur gebauten.
    #[test]
    fn islands_that_only_aged_displace_no_built_one() {
        let now = Instant::now();
        let mut t = Tasks::default();
        t.meet(stand(1, 1), false, now);
        t.touch();
        let (mut slots, mut home) = (Vec::new(), None);
        for session in 0..3 {
            if session > 0 {
                t = Tasks::default();
                t.adopt(&slots, false);
                t.meet(stand(1, 1), false, now);
            }
            for number in 1..4 {
                let here = stand(number, u64::from(number) * 10);
                let worth = t.worth(here);
                assert_eq!(worth, if home.is_none() { Worth::Built } else { Worth::Aged });
                if let Some(slot) = t.begin_autosave(worth) {
                    assert_ne!(Some(slot), home);
                    t.end_save(true);
                }
                t.begin_change(Change::Island(number + 1));
                if t.worth_keeping(worth, false) {
                    let slot = t.begin_backup(worth).unwrap();
                    assert_ne!(Some(slot), home);
                    t.end_save(true);
                    t.backed_up(slot, worth, World { island: number.into(), ..world(1) });
                    home = home.or(Some(slot));
                }
                t.meet(stand(number + 1, u64::from(number + 1) * 10 - 1), false, now);
                t.end_change((number + 1).into());
                assert_eq!(t.left(Way::Other).map(|l| l.slot), home, "Sitzung {session}, Insel {number}");
            }
            let worth = t.worth(stand(4, 40));
            assert!(t.begin_autosave(worth).is_some_and(|slot| Some(slot) != home));
            t.end_save(true);
            slots = t.order();
            assert_eq!(slots[0], (home.unwrap(), true), "Sitzung {session}: {slots:?}");
            assert!(slots.len() > 1 && slots[1..].iter().all(|(_, built)| !built));
        }
        assert_eq!(t.ways(4, 0.0)[1], (Way::Other, "Zur Sicherung vom letzten Mal".into()));
    }

    /// Zwei gebaute Inseln vom letzten Mal, und auf der Startinsel springt nur die Zeit: Es geht jedes Mal davor zurück, und
    /// beide liegen noch da, bis auf der dritten gebaut wird und darüber hinaus.
    #[test]
    fn a_jump_leaves_a_way_back_and_both_built_islands() {
        let mut t = Tasks::default();
        t.adopt(&[(1, true), (0, true)], false);
        t.meet(stand(1, 0), false, Instant::now());
        for year in 0..4 {
            if year == 3 {
                t.touch();
            }
            let worth = t.worth(stand(1, year));
            assert!(t.worth_keeping(worth, true), "Jahr {year}");
            let slot = t.begin_backup(worth).unwrap();
            assert!(slot > 1, "Jahr {year}");
            t.begin_jump(year as f64, 1.0);
            t.end_save(true);
            t.backed_up(slot, worth, world(year as u32));
            assert!(t.end_jump(year as f64 + 1.0));
            assert_eq!(t.ways(1337, year as f64 + 1.0)[0].1, format!("Zurück ins Jahr {year}"));
            let order = t.order();
            assert!([(0, true), (1, true)].iter().all(|left| order.contains(left)), "Jahr {year}: {order:?}");
        }
        assert_eq!(t.begin_autosave(Worth::Built), Some(5 - t.left(Way::Last).unwrap().slot));
    }

    /// Nach einem Absturz ist die erste Taste F9: Die unberührte Startinsel wird nicht gesichert, und der Weg zur
    /// Sicherung bleibt, auch über das Beenden hinaus.
    #[test]
    fn the_start_island_displaces_no_backup() {
        let now = Instant::now();
        let load = Change::Load { running: false };
        for slots in [&[1][..], &[1, 0]] {
            let mut t = Tasks::default();
            t.adopt(&shaped(slots), false);
            t.meet(stand(1, 1), false, now);
            assert!(t.worth(stand(1, 1)) == Worth::Fresh && !t.unsaved(stand(1, 1)));
            let labels = t.ways(1337, 0.0);
            if t.worth_keeping(Worth::Fresh, false) {
                let slot = t.begin_backup(Worth::Fresh).unwrap();
                t.begin_change(load);
                t.end_save(true);
                t.backed_up(slot, Worth::Fresh, world(0));
            } else {
                t.begin_change(load);
            }
            assert_eq!(t.change_due(), Some(load));
            t.meet(stand(2, 2), false, now);
            t.end_change(1337);
            assert!(labels.iter().all(|entry| t.ways(1337, 0.0).contains(entry)), "{:?}", t.ways(1337, 0.0));
            assert!(slots.iter().all(|slot| kept(&t).contains(slot)), "das Beenden löscht sie");
            assert_eq!(t.worth(stand(2, 2)), Worth::Built, "aus einer Datei");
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
            let slot = t.begin_backup(Worth::Built).unwrap();
            t.begin_jump(year.into(), 100.0);
            t.end_save(true);
            t.backed_up(slot, Worth::Built, World { island: 3, ..world(year) });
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
        assert!(kept(&t).contains(&home.unwrap().slot));
        // Die dritte Insel: Der Weg, der bleibt, ist vergeben, also sagt das Spiel, dass dieser bald endet.
        assert_eq!(exchange(&mut t, Change::Island(4), (3, 200), (4, stand(4, 13)), now), Some(Way::Last));
        assert_eq!(t.left(Way::Other), home);
    }

    /// Gleich wieder abgebrochen, und keine Zeit verging: Eine Kopie der Gegenwart ist kein Weg zurück.
    #[test]
    fn a_jump_that_went_nowhere_leaves_the_way_back() {
        let mut t = Tasks::default();
        for (from, to, back) in [(100, 200.0, 100), (200, 200.0, 100), (200, 201.0, 200)] {
            let slot = t.begin_backup(Worth::Built).unwrap();
            t.begin_jump(from.into(), 1000.0);
            t.end_save(true);
            t.backed_up(slot, Worth::Built, world(from));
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
            assert_eq!((t.worth(end) == Worth::Fresh, t.unsaved(end)), (same, !same), "Stand {state}, Jahr {year}");

            let mut t = Tasks::default();
            t.meet(stand(1, 0), true, now);
            t.secured(stand(1, 1), now);
            t.begin_jump(0.0, 1000.0);
            t.unmoved(end);
            t.end_jump(year);
            assert_eq!((t.worth(end), t.unsaved(end)), (Worth::Built, !same), "Stand {state}, Jahr {year}");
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
                3 => assert_eq!(t.begin_autosave(Worth::Built), Some(0)),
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
            t.begin_autosave(Worth::Built);
            assert!(t.autosaving());
            t.end_save(false);
            assert_eq!(t.autosave_failed(at(k)), k == 1);
            assert!(!t.autosaving() && !t.autosave_due(stand(1, 2), at(k)));
        }
        t.begin_save(0.0);
        t.end_save(true);
        assert!(t.failing(), "ein F5 sagt nichts über die nächste Sicherung");
        t.begin_autosave(Worth::Built);
        t.end_save(true);
        assert!(!t.failing());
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
        assert!(kept(&t).is_empty());
        t.begin_autosave(Worth::Built);
        assert_eq!(kept(&t), [0], "schreibt noch");
        t.begin_save(0.0);
        t.end_save(true);
        assert_eq!(kept(&t), [0]);
        t.end_save(true);
        assert!(kept(&t).is_empty(), "F5 ist jünger");
        t.begin_save(0.0);
        t.begin_autosave(Worth::Built);
        t.end_save(true);
        t.end_save(true);
        assert_eq!(kept(&t), [0], "die Sicherung ist jünger");
        t.begin_save(0.0);
        t.lost(Failed::Save);
        assert_eq!(kept(&t), [0], "F5 scheiterte");
        // Ein Sprung sichert auf denselben Platz und macht ihn zum Rückweg.
        assert_eq!(t.begin_backup(Worth::Built), Some(0));
        t.begin_jump(0.0, 100.0);
        t.end_save(true);
        t.backed_up(0, Worth::Built, world(1));
        assert_eq!(kept(&t), [0], "mitten im Sprung");
        t.end_jump(100.0);
        assert_eq!((t.left(Way::Last).map(|l| l.slot), kept(&t)), (Some(0), vec![0]));
        assert_eq!(t.begin_autosave(Worth::Built), Some(1));
        assert_eq!(kept(&t), [1], "die Welt nach dem Sprung enthält die davor");
        for (worth, stays) in [(Worth::Built, vec![(0, true)]), (Worth::Aged, vec![(0, false)]), (Worth::Fresh, vec![])]
        {
            let mut t = Tasks::default();
            t.begin_backup(worth);
            assert_eq!(t.order(), stays, "{worth:?}");
        }
    }

    /// Drei offene Welten vom letzten Mal, zwei Wege: Die dritte wird nicht angeboten, aber auch nicht weggeräumt. Sie rückt
    /// nach, sobald einer der Wege gegangen ist, und weicht erst, wenn sonst kein Platz mehr frei ist.
    #[test]
    fn a_third_world_waits_for_its_turn() {
        let now = Instant::now();
        let start = || {
            let mut t = Tasks::default();
            t.adopt(&shaped(&[2, 0, 1]), false);
            t.meet(stand(1, 1), false, now);
            t
        };
        let slots = |t: &Tasks| [Way::Other, Way::Last].map(|way| t.left(way).map(|l| l.slot));
        let t = start();
        assert_eq!((slots(&t), kept(&t)), ([Some(2), Some(0)], vec![2, 0, 1]), "wer nur hineinsieht");
        for (way, after) in [(Way::Other, [Some(1), Some(0)]), (Way::Last, [Some(2), Some(1)])] {
            let mut t = start();
            t.begin_change(Change::Rewind { way, running: false });
            t.meet(stand(2, 2), false, now);
            t.end_change(7);
            assert_eq!(slots(&t), after, "{way:?}");
            // Gleich, was in der Welt noch geschieht: Dieser Weg bleibt, und niemand überschreibt ihn.
            for year in [100, 200] {
                let slot = t.begin_backup(Worth::Built).unwrap();
                t.begin_jump(year.into(), 100.0);
                t.end_save(true);
                t.backed_up(slot, Worth::Built, World { island: 7, ..world(year) });
                t.end_jump(f64::from(year) + 100.0);
                assert_eq!(slots(&t)[0], after[0], "{way:?}");
                assert!(kept(&t).contains(&after[0].unwrap()) && Some(slot) != after[0]);
            }
        }
        // Ein freier Platz geht vor, dann weicht die letzte, aber keiner Insel, auf der nur Zeit verging.
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1]), false);
        assert_eq!((t.begin_autosave(Worth::Built), kept(&t)), (Some(3), vec![3, 2, 0, 1]));
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1, 3]), false);
        assert_eq!((t.begin_autosave(Worth::Aged), t.worth_keeping(Worth::Aged, true)), (None, false));
        assert_eq!((t.begin_backup(Worth::Aged), t.saving()), (None, false), "ungefragt");
        assert_eq!((t.begin_autosave(Worth::Built), kept(&t)), (Some(3), vec![3, 2, 0, 1]));
    }

    /// Jede Sitzung beginnt auf derselben Insel, und in zwei oder drei davon baute der Spieler etwas anderes, ohne F5. Geht
    /// er danach nur zwischen diesen Welten hin und her, liegt jede nach dem Beenden noch da, gleich in welcher Folge.
    #[test]
    fn worlds_built_on_the_same_island_stay_apart() {
        let now = Instant::now();
        for (slots, steps) in [(&[2, 0][..], 5), (&[2, 0, 1], 5)] {
            for choice in 0..1 << steps {
                let mut t = Tasks::default();
                t.adopt(&shaped(slots), false);
                t.meet(stand(1, 1), false, now);
                for step in 0..steps {
                    let way = if choice >> step & 1 == 1 { Way::Other } else { Way::Last };
                    if t.left(way).is_none() {
                        continue;
                    }
                    t.begin_change(Change::Rewind { way, running: false });
                    // Von der Startinsel, an der nichts hängt, führt kein Weg zurück.
                    if step > 0 {
                        let slot = t.begin_backup(Worth::Built).unwrap();
                        t.end_save(true);
                        t.backed_up(slot, Worth::Built, world(0));
                    }
                    t.meet(stand(step + 2, 1), false, now);
                    t.end_change(1337);
                }
                let mut left = kept(&t);
                left.sort();
                let mut all = slots.to_vec();
                all.sort();
                assert_eq!(left, all, "Folge {choice:05b}");
            }
        }
    }

    /// F5, weiterbauen und mit F9 verwerfen: Jeder Versuch löst den davor ab, statt auf Kosten der anderen Inseln zu
    /// bleiben. Auch einen Spielstand, den die Sitzung nicht schrieb.
    #[test]
    fn attempts_thrown_away_with_f9_count_as_one() {
        let (now, load) = (Instant::now(), Change::Load { running: false });
        for saved in [true, false] {
            let mut t = Tasks::default();
            t.adopt(&shaped(&[2, 0]), false);
            t.meet(stand(1, 1), false, now);
            if saved {
                t.begin_save(0.0);
                t.end_save(true);
            } else {
                // Die Startinsel, an der nichts hängt, geht ohne Sicherung.
                t.begin_change(load);
                t.meet(stand(2, 2), false, now);
                t.end_change(1337);
            }
            for attempt in 0..4 {
                t.touch();
                exchange(&mut t, load, (1337, 10 + attempt), (1337, stand(3 + attempt, 2)), now);
                // Ihre Plätze allein sagen es nicht, die sind gleich wieder belegt.
                let old = t.last.iter().chain(&t.other).chain(&t.rest).filter(|l| l.line.is_none()).count();
                assert_eq!(old, 2, "Versuch {attempt}: eine Insel von gestern ist fort");
                let own = t.left(Way::Last).unwrap();
                assert_eq!(own.world.unwrap().year, f64::from(10 + attempt), "der letzte Versuch");
            }
            assert!(kept(&t).len() <= 4, "{:?}", kept(&t));
        }
    }

    /// Die Nummer des Spielstands kommt nur von F5 und F9. Kommt eine neue Insel an, solange die Welt davor aus einer Datei
    /// war, oder begann die Sitzung mit einer anderen Datei, ist er trotzdem eine andere Welt: Wer nach F9 in ihm baut und
    /// geht, behält die Insel davor.
    #[test]
    fn the_save_is_no_attempt_at_another_island() {
        let (now, load) = (Instant::now(), Change::Load { running: false });
        let shows = |t: &mut Tasks, change: Change, place: Place, number: u32| {
            t.meet(stand(number, 0), true, now);
            t.end_change(place.0).unwrap_or_else(|| panic!("{change:?}"));
        };
        for other_file in [false, true] {
            let mut t = Tasks::default();
            // Eine geformte von gestern hält den Weg, der bleibt.
            t.adopt(&shaped(&[3]), false);
            t.meet(stand(1, 1), other_file, now);
            if !other_file {
                t.begin_change(load);
                shows(&mut t, load, (9, 0), 2);
                t.begin_change(Change::Island(3));
                shows(&mut t, Change::Island(3), (3, 0), 3);
            }
            // Bauen, F9, im Spielstand bauen, springen.
            t.touch();
            t.begin_change(load);
            let island = t.begin_backup(Worth::Built).unwrap();
            t.end_save(true);
            t.backed_up(island, Worth::Built, World { island: 3, ..world(0) });
            shows(&mut t, load, (9, 0), 4);
            t.touch();
            let before = t.begin_backup(Worth::Built).unwrap();
            t.begin_jump(0.0, 100.0);
            t.end_save(true);
            t.backed_up(before, Worth::Built, World { island: 9, ..world(0) });
            assert!(t.end_jump(100.0));
            exchange(&mut t, Change::Island(4), (9, 100), (4, stand(5, 0)), now);
            // Der Platz allein sagt es nicht, er ist gleich wieder belegt.
            let mut all = t.last.iter().chain(&t.other).chain(&t.rest);
            assert!(all.any(|l| l.world.is_some_and(|w| w.island == 3)), "Datei {other_file}: die Insel ist fort");
        }
    }

    /// Springen, weiterbauen, „Zurück“ und dort nur schauen: Wer danach auf eine andere Insel geht, verliert die Welt nach
    /// dem Sprung nicht. Erst wer in der Vergangenheit weiterbaut, lässt sie hinter sich.
    #[test]
    fn a_look_at_the_past_costs_no_world() {
        let now = Instant::now();
        for builds in [false, true] {
            let mut t = Tasks::default();
            t.meet(stand(1, 1), false, now);
            t.touch();
            let before = t.begin_backup(Worth::Built).unwrap();
            t.begin_jump(0.0, 1000.0);
            t.end_save(true);
            t.backed_up(before, Worth::Built, world(0));
            assert!(t.end_jump(1000.0));
            t.touch();
            exchange(&mut t, Change::Rewind { way: Way::Last, running: false }, (1337, 1000), (1337, stand(2, 0)), now);
            let after = t.left(Way::Last).unwrap().slot;
            if builds {
                t.touch();
            }
            exchange(&mut t, Change::Island(3), (1337, 0), (3, stand(3, 0)), now);
            assert_eq!(kept(&t).contains(&after), !builds, "{builds}: {:?}", kept(&t));
        }
    }

    /// Alle Plätze sind belegt, und das Schreiben scheitert: Auf dem, der weichen sollte, liegt die alte Welt noch heil.
    #[test]
    fn a_failed_write_forgets_no_world() {
        for backup in [false, true] {
            let mut t = Tasks::default();
            t.adopt(&shaped(&[2, 0, 1, 3]), false);
            if backup {
                t.begin_change(Change::Island(3));
                assert_eq!(t.begin_backup(Worth::Built), Some(3));
                t.lost(Failed::Save);
            } else {
                assert_eq!(t.begin_autosave(Worth::Built), Some(3));
                t.end_save(false);
            }
            assert_eq!(kept(&t), [2, 0, 1, 3], "Tausch: {backup}");
            assert_eq!(t.begin_autosave(Worth::Built), Some(3), "der nächste Versuch");
            assert_eq!(kept(&t), [3, 2, 0, 1], "sie schreibt noch");
            t.end_save(true);
            assert_eq!((kept(&t), t.rest.len()), (vec![3, 2, 0, 1], 1));
        }
    }

    /// F5, ein Sprung, „Speichern und beenden“, und noch im Sprung schließt das Dock das Spiel: Das F5 mitten daraus
    /// ersetzt den Stand davor, also zählt dessen Sicherung.
    #[test]
    fn a_save_from_within_a_jump_leaves_the_world_before_it() {
        let mut t = Tasks::default();
        let slot = t.begin_backup(Worth::Built).unwrap();
        t.begin_jump(0.0, 1000.0);
        t.end_save(true);
        t.backed_up(slot, Worth::Built, World { filed: true, ..world(0) });
        assert!(kept(&t).is_empty(), "der Spielstand hat sie");
        t.leave();
        assert!(t.owes_save());
        t.begin_save(500.0);
        assert_eq!(kept(&t), [slot]);
        t.end_save(true);
        assert_eq!(kept(&t), [slot]);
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
            let before = t.begin_backup(Worth::Built).unwrap();
            t.begin_jump(1.0, 1000.0);
            t.end_save(true);
            t.backed_up(before, Worth::Built, World { island: 3, ..world(1) });
            assert!(t.end_jump(1001.0));
            exchange(&mut t, last, (3, 1001), (3, stand(3, 9)), now);
            let after = t.left(Way::Last).unwrap().slot;
            let far = t.left(Way::Other).map(|l| l.slot);
            assert_eq!((far.is_some(), kept(&t)), (island, [before, after].into_iter().chain(far).collect()));
        }
        // Wer nur hineinsieht, verliert keine der beiden vom letzten Mal, und die jüngere bleibt die erste.
        let mut t = Tasks::default();
        t.adopt(&shaped(&[1, 2]), false);
        assert_eq!(kept(&t), [1, 2]);
        t.begin_autosave(Worth::Built);
        assert_eq!(kept(&t), [0, 1, 2]);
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
        let slot = t.begin_backup(Worth::Built).unwrap();
        t.end_save(true);
        t.backed_up(slot, Worth::Built, World { filed: true, ..world(2) });
        t.meet(stand(2, 4), false, now);
        assert_eq!(t.end_change(3).unwrap().back, Some(Way::Other));
        assert!(kept(&t).is_empty());
        t.begin_save(0.0);
        assert_eq!(kept(&t), [slot], "das F5 der neuen Insel ersetzt sie gerade");
        assert!(!t.saving_backup(), "ihr Rang muss auf die Platte, bevor der Spielstand ersetzt ist");
        t.begin_autosave(Worth::Built);
        assert!(t.saving_backup());
    }

    /// F9 oder ein Sprung, während sie noch schreibt: Ihr Ausgang ändert daran nichts.
    #[test]
    fn an_autosave_under_way_leaves_the_rest_alone() {
        for done in [true, false] {
            let load = Change::Load { running: true };
            let mut t = Tasks::default();
            let slot = t.begin_autosave(Worth::Built).unwrap();
            t.begin_change(load);
            assert_eq!(t.begin_backup(Worth::Built), Some(slot));
            assert!(t.autosaving() && !t.backing_up() && !t.saving_game());
            t.end_save(done);
            assert_eq!(
                (t.change(), t.change_due(), t.left(Way::Last)),
                (Some(load), None, None),
                "die eigene Sicherung zählt"
            );
            t.end_save(true);
            t.backed_up(slot, Worth::Built, world(1));
            assert_eq!(t.change_due(), Some(load));

            let mut t = Tasks::default();
            t.begin_autosave(Worth::Built);
            t.begin_backup(Worth::Built);
            t.begin_jump(0.0, 100.0);
            assert!(!t.backing_up(), "die Antwort gehört nicht zum Sprung");
            t.end_save(done);
            assert!(t.left(Way::Last).is_none() && t.backing_up());

            // Eine Insel, auf der nur Zeit verging, bekommt neben einer geformten keine eigene. Dann wartet der Tausch
            // nur auf diese.
            let mut t = Tasks::default();
            t.adopt(&shaped(&[0, 2]), false);
            t.begin_autosave(Worth::Aged);
            t.begin_change(load);
            assert!(!t.worth_keeping(Worth::Aged, false) && t.change_due().is_none());
            t.end_save(done);
            assert_eq!(t.change_due(), Some(load), "gleich wie sie ausgeht: {done}");
        }
    }

    /// Der Eintrag nennt, wohin es geht, und die Sicherungen der letzten Sitzungen überschreibt niemand.
    #[test]
    fn the_way_back_says_where_it_leads() {
        let left =
            Left { slot: 0, worth: Worth::Built, world: Some(world(1200)), past: true, line: None, shaped: false };
        for (island, year, label) in [
            (1337, 2200.0, "Zurück ins Jahr 1.200"),
            (1337, 1200.0, "Zurück ins Jahr 1.200"),
            (1337, 200.0, "Vor ins Jahr 1.200"),
            (42, 200.0, "Insel 1337, Jahr 1.200"),
        ] {
            assert_eq!(left.label(Way::Last, island, year), label);
        }
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1]), false);
        let ways = [(Way::Last, "Zur Sicherung davor".into()), (Way::Other, "Zur Sicherung vom letzten Mal".into())];
        assert_eq!(t.ways(1337, 0.0), ways);
        assert_eq!(t.begin_backup(Worth::Built), Some(3));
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
        let slot = t.begin_backup(Worth::Built).unwrap();
        assert_eq!((t.lost(Failed::Save), t.change()), (Some(true), None));
        t.begin_change(load);
        assert_eq!(t.begin_backup(Worth::Built), Some(slot));
        t.end_save(true);
        t.backed_up(slot, Worth::Built, world(1));
        assert_eq!((t.change_due(), t.left(Way::Last)), (None, None), "die eigene Sicherung steht noch aus");
        t.lost(Failed::Save);
        assert!(t.free() && t.left(Way::Last).is_none());
        t.begin_backup(Worth::Built);
        t.end_save(true);
        t.backed_up(slot, Worth::Built, world(1));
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
            t.begin_backup(Worth::Built);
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
