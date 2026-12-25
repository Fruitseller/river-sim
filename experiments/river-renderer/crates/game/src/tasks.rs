//! Was gerade läuft und anderes sperrt: Zeitsprung, Weltwechsel, Speichern, Beenden. Hier stehen nur
//! die Regeln, ohne GPU und Fenster; Befehle, Pakete und Meldungen gehören `game.rs`.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime};

use sim::{Failed, Stamp};

use crate::saves::{RESERVE, SLOTS};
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
    /// Ein Strich fiel mitten hinein, den die Sicherung davor nicht hat.
    pub struck: bool,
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
    /// Auf eine weitere, die auf diesem Platz liegt. Bleibt auch.
    Waiting(usize),
    /// In den Spielstand, den ein F5 zuletzt ersetzte, ohne dass die Sitzung ihn kannte ([`crate::saves::former`]). Ihren
    /// eigenen ersetzt sie, ohne ihn aufzuheben: Der vorige ist es also nicht immer.
    Former,
}

/// Ein Eintrag im Menü Zeitsprung.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub way: Way,
    pub name: String,
    /// Wann sie gesichert wurde. Inseln derselben Saat heißen sonst gleich.
    pub at: Option<SystemTime>,
    /// Endet dieser Weg mit dem nächsten Sprung oder Wechsel?
    pub ends: bool,
}

/// Wofür eine geformte Welt einen Platz braucht. Ist keiner frei, fragt das Spiel erst, welche weicht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// So viele Jahre springen, und davor geht es zurück.
    Jump(f64),
    /// In eine andere Welt, und die im Bild bleibt erhalten.
    Change(Change),
    /// Die im Bild soll auch einen Absturz überstehen.
    Keep,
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
    /// Ist sie die Vergangenheit der Welt im Bild, vor einem Sprung oder weil genau sie wieder kam?
    past: bool,
    /// Welten mit derselben Nummer kamen in dieser Sitzung auseinander hervor. Die Insel sagt das nicht: Jede Sitzung
    /// beginnt auf derselben, und jede kann dort etwas anderes bauen. `None`: Sie lag beim Start schon da.
    line: Option<u32>,
    /// s. [`Tasks::shaped`], bei der Abreise.
    shaped: bool,
}

impl Left {
    /// Ihr Eintrag im Menü, von dieser Insel, diesem Jahr und dieser Welt ([`Left::line`]) aus gesehen.
    fn label(&self, way: Way, island: i64, year: f64, line: u32) -> String {
        match self.world {
            None if self.worth < Worth::Built && way == Way::Last => "Zur unberührten Insel".into(),
            None if self.worth < Worth::Built => "Zur Insel vom letzten Mal".into(),
            None if way == Way::Last => "Zur Sicherung davor".into(),
            None => "Zur Sicherung vom letzten Mal".into(),
            // „Zurück“ heißt es nur in derselben Welt. Auf derselben Insel liegen vielleicht mehrere.
            Some(w) if w.island != island || self.line != Some(line) => {
                format!("Insel {}, Jahr {}", w.island, years(w.year))
            }
            Some(w) => format!("{} ins Jahr {}", if w.year > year { "Vor" } else { "Zurück" }, years(w.year)),
        }
    }

    /// Bleibt sie liegen, wenn der Spieler eine Welt dieser Nummer verlässt, die er seit der Ankunft geformt hat oder nicht?
    /// Nur wer in derselben Welt weiterbaut, lässt den Versuch davor hinter sich, und wer dort nur schaut, nicht.
    /// Auch eine im Spielstand bleibt: Das nächste F5 ersetzt ihn vielleicht auf einer anderen Insel.
    fn outlasts(&self, line: Option<u32>, shaped: bool) -> bool {
        let same = self.line.is_some() && self.line == line && shaped;
        self.worth == Worth::Built && !self.past && !same
    }

    fn filed(&self) -> bool {
        self.world.is_some_and(|w| w.filed)
    }

    /// Wäre ohne ihre Datei etwas verloren?
    fn counts(&self) -> bool {
        self.worth > Worth::Fresh && !self.filed()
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
    /// Wann sie gesichert wurde, soweit bekannt.
    pub at: Option<SystemTime>,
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
    /// Von selbst, für den Fall eines Absturzes oder beim Beenden, auf diesen Platz.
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

#[derive(Clone, Default, PartialEq)]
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
    /// Die übrigen ([`Way::Waiting`]), die wichtigste zuerst: die ab der dritten vom letzten Mal, und was einem der beiden
    /// Wege wich ([`Tasks::shelve`]).
    rest: Vec<Left>,
    /// Es war kein Platz frei, und der Spieler hat gewählt: Diese Welt darf weichen, oder (`None`) die im Bild geht ohne
    /// Sicherung. Gilt nur für den Sprung, den Tausch oder die Sicherung, vor der das Spiel fragte, und erlischt mit ihr,
    /// auch wenn nichts daraus wird.
    given: Option<Option<usize>>,
    /// Die Welt im Bild soll keine verdrängen, auch wenn sie dann nur mit F5 erhalten bleibt.
    declined: bool,
    /// Seit dem letzten Sprung kam kein Strich dazu.
    leapt: bool,
    /// Das Spiel endet gerade ([`Tasks::close`]).
    closing: bool,
    /// Führt [`Way::Former`] irgendwohin?
    former: bool,
    /// Den Spielstand lud oder schrieb diese Sitzung, oder der davor ist aufgehoben.
    known: bool,
    /// s. [`Tasks::doubt_save`].
    doubt: bool,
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
        self.jump = Some(Jump { from, years, cancelled: false, struck: false });
    }

    /// `false`: Es läuft keiner.
    pub fn cancel_jump(&mut self) -> bool {
        self.jump.as_mut().map(|j| j.cancelled = true).is_some()
    }

    /// Die Simulation meldet das Ende des Sprungs, in diesem Jahr. `true`: Davor geht es zurück. Verging keine Zeit, etwa
    /// weil er gleich wieder abgebrochen wurde, führt „Zurück“ dorthin, wohin es davor führte.
    pub fn end_jump(&mut self, year: f64) -> bool {
        let given = self.given.take().flatten();
        let doubt = std::mem::take(&mut self.doubt);
        self.known &= !(doubt && self.jump.is_some_and(|jump| jump.from < year));
        self.leapt |= self.jump.is_some_and(|jump| jump.from < year);
        let kept = self.jump.take().and_then(|_| self.kept.take());
        let Some(left) = kept.filter(|l| l.world.is_some_and(|w| w.year < year)) else { return false };
        given.into_iter().for_each(|slot| self.forget(slot));
        self.forget_twin(left);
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
            Change::Rewind { way, .. } => self.left(way),
            Change::Island(_) | Change::Load { .. } => None,
        };
        self.given.take().flatten().into_iter().for_each(|slot| self.forget(slot));
        let saved = self.listed().find(|(_, l)| self.loads(change, l)).map(|(_, l)| l);
        from.into_iter().chain(saved).for_each(|l| self.forget(l.slot));
        self.known = (self.known || matches!(change, Change::Load { .. })) && !std::mem::take(&mut self.doubt);
        self.own = from.filter(Left::counts).map(|l| (l.slot, l.worth));
        let back = self.kept.take().map(|mut left| {
            self.forget_twin(left);
            // Es kam dieselbe Welt noch einmal, aus dem Spielstand oder aus ihrer Sicherung.
            let twin = from.is_some_and(|l| l.filed() && left.filed() && l.line == left.line);
            left.past = twin || self.loads(change, &left);
            // Eine andere geformte Insel bekommt den Weg, der bleibt. Führt der schon zu einer, endet auch ihrer bald.
            let far = left.worth == Worth::Built && left.world.is_some_and(|w| w.island != island);
            let stays = far && self.other.is_none_or(|l| l.worth < Worth::Built);
            let old = self.last.take();
            self.last = if stays { self.other.replace(left) } else { Some(left) };
            old.into_iter().for_each(|old| self.shelve(old, left));
            if stays { Way::Other } else { Way::Last }
        });
        if let (None, Some(left)) = (back, &mut self.last) {
            // Die im Bild ging ohne Sicherung: Vor deren letzten Sprung führt der Weg, aber nicht vor den der neuen.
            left.past = false;
        }
        for way in [&mut self.other, &mut self.last] {
            if way.is_none() && !self.rest.is_empty() {
                *way = Some(self.rest.remove(0));
            }
        }
        Some(Arrived { change, from, back })
    }

    /// `new` nimmt den Weg von `old`. Eine geformte Welt bekommt dann einen anderen ([`Left::outlasts`]).
    fn shelve(&mut self, old: Left, new: Left) {
        if !old.outlasts(new.line, new.shaped) {
            return;
        }
        if self.other.is_none() { self.other = Some(old) } else { self.rest.insert(0, old) }
    }

    /// Was auf diesem Platz lag, gibt es nicht mehr.
    fn forget(&mut self, slot: usize) {
        for way in [&mut self.last, &mut self.other] {
            way.take_if(|l| l.slot == slot);
        }
        self.rest.retain(|l| l.slot != slot);
        self.given.take_if(|given| *given == Some(slot));
    }

    /// Hat der Spielstand diesen Stand, und war sie schon einmal so gesichert, ist es zweimal dasselbe.
    fn forget_twin(&mut self, left: Left) {
        let twin = self.listed().find(|(_, l)| l.filed() && left.filed() && l.line == left.line);
        twin.into_iter().for_each(|(_, l)| self.forget(l.slot));
    }

    /// `None` auch für [`Way::Former`], der hat keinen Platz.
    pub fn left(&self, way: Way) -> Option<Left> {
        match way {
            Way::Last => self.last,
            Way::Other => self.other,
            Way::Waiting(slot) => self.rest.iter().copied().find(|l| l.slot == slot),
            Way::Former => None,
        }
    }

    /// Alle, aus denen man kam, und der Weg zu jeder, die wichtigste zuerst.
    fn listed(&self) -> impl Iterator<Item = (Way, Left)> {
        let (last, other) = (self.last.map(|l| (Way::Last, l)), self.other.map(|l| (Way::Other, l)));
        // Von denen, die beim Start dalagen, ist die andere die jüngere ([`Tasks::adopt`]).
        let adopted = self.last.is_some_and(|l| l.line.is_none());
        let ways = if adopted { [other, last] } else { [last, other] };
        ways.into_iter().flatten().chain(self.rest.iter().map(|l| (Way::Waiting(l.slot), *l)))
    }

    /// Die Wege zurück im Menü, von dieser Insel und diesem Jahr aus gesehen. Der zuletzt gesicherte steht oben.
    pub fn ways(&self, island: i64, year: f64) -> Vec<Entry> {
        let mut all: Vec<_> = self.listed().map(|(way, left)| self.entry(way, left, island, year)).collect();
        all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
        let former = Entry { way: Way::Former, name: "Zum aufgehobenen Spielstand".into(), at: None, ends: false };
        all.into_iter().chain(self.former.then_some(former)).collect()
    }

    fn entry(&self, way: Way, left: Left, island: i64, year: f64) -> Entry {
        let at = left.world.and_then(|w| w.at);
        Entry { way, name: left.label(way, island, year, self.line), at, ends: self.ends(way) }
    }

    /// Endet dieser Weg mit dem nächsten Sprung oder Wechsel? Auch wenn das erst gilt, sobald der Spieler hier etwas formt:
    /// Dann stünde die Meldung schon da.
    pub fn ends(&self, way: Way) -> bool {
        way == Way::Last && self.last.is_some_and(|l| !l.outlasts(Some(self.line), true))
    }

    /// Diese geformten Welten halten einen Platz, wenn `wish` geschieht, außer der im Bild und der, in die es geht. Bleibt der
    /// Spieler, wo er ist, hält auch [`Way::Last`] den seinen, gleich wohin er führt: Das Spiel versprach ihn bis zum
    /// nächsten Sprung oder Wechsel.
    fn lasting(&self, wish: Wish) -> impl Iterator<Item = (Way, Left)> {
        self.listed().filter(move |(way, left)| {
            let to = matches!(wish, Wish::Change(Change::Rewind { way: to, .. }) if to == *way);
            let stays = *way != Way::Last || left.outlasts(Some(self.line), self.shaped);
            let saved = matches!(wish, Wish::Change(change) if self.loads(change, left));
            let keeps = wish == Wish::Keep && *way == Way::Last;
            keeps || left.worth == Worth::Built && !to && !saved && stays
        })
    }

    /// Bringt dieses F9 genau den Stand, der dort auch liegt?
    fn loads(&self, change: Change, left: &Left) -> bool {
        matches!(change, Change::Load { .. }) && left.filed() && left.line == self.save_line
    }

    /// Fehlt der Welt im Bild für `wish` ein Platz, ohne dass der Spieler schon gewählt hat? Ein Sprung braucht zwei, für
    /// davor und danach, und ein Tausch auch, für beide Welten.
    pub fn crowded(&self, worth: Worth, wish: Wish) -> bool {
        let needs = if wish == Wish::Keep { 1 } else { 2 };
        worth == Worth::Built && !self.answered() && self.lasting(wish).count() + needs > SLOTS
    }

    /// Ist zu fragen, welche für die Welt im Bild weicht? Vor einem Sprung oder Tausch jedes Mal, sonst nur einmal, sobald
    /// sie geformt ist und keinen Platz hat. Nicht gleich nach einem Sprung: Eben hat er vielleicht für den gewählt, und an
    /// ihr hängt nur die Zeit. Dann erst beim nächsten Strich, oder wenn eine Sicherung fällig ist, und nach einer
    /// gescheiterten auch.
    ///
    /// Ist auch der Platz fürs Beenden belegt, fragt es, bevor er etwas formt: Sonst wäre das im Dock ohne ein Wort fort.
    pub fn asks_room(&self, here: Stamp, now: Instant) -> bool {
        let open = self.free() && !self.declined && !self.saving() && !self.leaving();
        let soon = !self.failing && !self.leapt || self.autosave_due(here, now);
        let short = self.empty().is_none() && self.crowded(self.worth(here), Wish::Keep);
        open && (soon && self.unsaved(here) && short || self.homeless(Worth::Built))
    }

    /// Diese gibt der Spieler für die Welt im Bild her, an der noch nichts hängt.
    pub fn clear(&mut self, slot: usize) {
        self.forget(slot);
    }

    /// Unter diesen kann der Spieler wählen, mit ihrem Platz.
    pub fn rivals(&self, wish: Wish, island: i64, year: f64) -> Vec<(usize, Entry)> {
        let mut all: Vec<_> =
            self.lasting(wish).map(|(way, left)| (left.slot, self.entry(way, left, island, year))).collect();
        all.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.at));
        all
    }

    pub fn answered(&self) -> bool {
        self.given.is_some()
    }

    /// Er hat gewählt: Diese weicht, sobald es so weit ist. `None`: Die im Bild geht ohne Sicherung.
    pub fn give(&mut self, slot: Option<usize>) {
        // Nach einer Antwort soll er auch erfahren, wenn nichts daraus wurde.
        (self.given, self.told) = (Some(slot), false);
    }

    /// Bliebe beim Beenden nichts von der Welt im Bild, weil auf allen Plätzen mehr liegt?
    pub fn homeless(&self, worth: Worth) -> bool {
        let none = self.spare(worth, true).or(self.reserve(worth)).is_none();
        worth > Worth::Fresh && none && !self.last.is_some_and(|l| l.past)
    }

    /// Er will keine hergeben.
    pub fn decline(&mut self) {
        self.declined = true;
    }

    /// Bringt F9 genau die Welt im Bild?
    pub fn reloads(&self, here: Stamp) -> bool {
        // Auch die Datei, mit der das Spiel begann, hat vielleicht diesen Stand. Die bringt F9 nicht.
        self.save_line == Some(self.line) && self.filed(here)
    }

    /// Kommt die Welt im Bild nach `wish` auch ohne einen Platz wieder? F9 bringt sie, solange der Spielstand sie hat, und
    /// das nächste F5 hebt ihn vorher auf ([`Tasks::doubt_save`]). Liegt dort schon einer, wäre der dafür fort.
    pub fn returns(&self, here: Stamp, wish: Wish) -> bool {
        let loads = matches!(wish, Wish::Change(Change::Load { .. }));
        self.reloads(here) && (loads || !self.former)
    }

    /// Geht die Welt im Bild ohne Sicherung, hat nur der Spielstand sie: Das nächste F5 soll ihn vorher aufheben. Bleibt sie
    /// doch, oder steht sie auch in einer Sicherung, ist das hinfällig.
    pub fn doubt_save(&mut self) {
        self.doubt = true;
    }

    /// Der Spielstand lässt sich nicht laden, oder er ist fort. Was nur er hatte, steht in keiner Datei.
    pub fn lose_save(&mut self) {
        if self.own.is_none() && self.save_line == Some(self.line) {
            self.expose();
        }
        self.save_line = None;
        self.unfile();
    }

    /// Die Welt im Bild steht in keiner Datei mehr. Eine unberührte gäbe ihr Seed noch her.
    fn expose(&mut self) {
        let seeded = self.seeded;
        self.safe.iter_mut().filter(|(safe, _)| seeded != Some(safe.state)).for_each(|(safe, _)| safe.state = u64::MAX);
    }

    /// Keine Sicherung ist mehr überflüssig, weil der Spielstand sie auch hätte.
    fn unfile(&mut self) {
        let left = [&mut self.last, &mut self.other, &mut self.kept].into_iter().flatten().chain(&mut self.rest);
        left.filter_map(|l| l.world.as_mut()).for_each(|w| w.filed = false);
    }

    /// Das Spiel endet. Hat die Welt im Bild keinen Platz, bekommt sie den ihrer Vergangenheit, und sonst den dafür
    /// freigehaltenen ([`Tasks::reserve`]).
    pub fn close(&mut self) {
        self.closing = true;
        if self.empty().is_none() {
            self.own = self.last.take_if(|l| l.past).map(|l| (l.slot, l.worth));
        }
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

    /// Die Sitzung beginnt mit der Welt im Spielstand, statt mit einer Insel oder einer anderen Datei.
    pub fn open_save(&mut self) {
        (self.known, self.save_line) = (true, Some(self.lines + 1));
    }

    /// Ersetzte ein F5 jetzt einen Spielstand, den diese Sitzung nicht kennt? Dann ist er vorher aufzuheben: Sie
    /// beginnt immer mit einer Insel, auch wenn einer daliegt. Schreibt schon eines, hat das ihn aufgehoben.
    pub fn strange_save(&self) -> bool {
        (!self.known || self.doubt) && !self.saving_game()
    }

    /// Was von der Sicherung auf diesem Platz zu sagen ist, soweit sie beim Start schon dalag.
    pub fn describe(&mut self, slot: usize, world: World) {
        let all = [&mut self.last, &mut self.other].into_iter().flatten().chain(&mut self.rest);
        all.filter(|l| l.slot == slot).for_each(|l| l.world = Some(world));
    }

    /// Ein F5 gelang, `there` = und ersetzte so einen.
    pub fn set_aside(&mut self, there: bool) {
        self.former |= there;
    }

    /// Ein Strich trifft die Welt im Bild, auch wenn die Simulation ihn noch nicht meldet.
    pub fn touch(&mut self) {
        (self.built, self.shaped, self.leapt) = (true, true, false);
        self.jump.iter_mut().for_each(|jump| jump.struck = true);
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
        self.given != Some(None)
            && self.spare(worth, true).is_some()
            && (leaps || self.last.is_none_or(|l| l.worth <= worth))
    }

    /// Ein Platz, auf dem nichts liegt, was zählt, zuerst der mit der vorigen Fassung der Welt im Bild. Nie einer, zu dem
    /// ein Weg führt: Dessen Welt wird vielleicht gleich geladen, und scheitert der Tausch, führt er weiter dorthin.
    fn empty(&self) -> Option<usize> {
        let taken = |slot| self.last.iter().chain(&self.other).chain(&self.rest).any(|l| l.slot == slot);
        self.own.map(|(slot, _)| slot).or_else(|| (0..SLOTS).find(|slot| !taken(*slot)))
    }

    /// Platz für die nächste Sicherung. Sind alle belegt, weicht von selbst nur eine Insel, auf der bloß Zeit verging,
    /// zuerst eine wartende. Eine geformte erst, wenn der Spieler sie hergibt. Zuletzt, was mit dem Tausch ohnehin endet, der
    /// Stand vor dem letzten Sprung oder der Versuch davor: Scheitert der Tausch, fehlte dieser Weg. Und alle erst, wenn die
    /// neue geschrieben ist ([`Tasks::end_save`]).
    ///
    /// `leaves`: Die Welt im Bild springt, weicht oder das Spiel endet. Sonst weicht [`Way::Last`] nie von selbst.
    fn spare(&self, worth: Worth, leaves: bool) -> Option<usize> {
        let to = self.change.and_then(|change| self.target(change));
        let may = |l: &Left| Some(l.slot) != to && l.worth <= worth;
        let yields = |(way, l): &(Way, Left)| may(l) && l.worth < Worth::Built && (leaves || *way != Way::Last);
        let ends = |l: &Left| self.change.is_some() && !l.outlasts(Some(self.line), self.shaped);
        self.empty()
            .or_else(|| self.listed().filter(yields).last().map(|(_, l)| l.slot))
            .or(self.given.flatten())
            .or_else(|| self.last.filter(|l| may(l) && ends(l)).map(|l| l.slot))
    }

    /// Endet das Spiel, bevor der Spieler sagte, welche Welt weicht, kommt eine geformte hierhin. Nicht, wenn er für sie
    /// keine hergeben wollte.
    fn reserve(&self, worth: Worth) -> Option<usize> {
        let free = self.listed().all(|(_, l)| l.slot != RESERVE);
        (worth == Worth::Built && !self.declined && free).then_some(RESERVE)
    }

    /// Aus dem Platz lädt dieser Tausch.
    fn target(&self, change: Change) -> Option<usize> {
        let Change::Rewind { way, .. } = change else { return None };
        self.left(way).map(|l| l.slot)
    }

    /// Der Befehl ist unterwegs; `seen` = das Jahr im Bild.
    pub fn begin_save(&mut self, seen: f64) {
        self.saving.push_back(Saving::Game(seen));
        self.built = true;
        // Es ersetzt die Datei, in der sie auch stehen. Gleich wie es ausgeht: Lieber liegt eine Welt doppelt da.
        self.unfile();
    }

    /// Vor einem Zeitsprung oder Tausch ist die Sicherung unterwegs, auf den Platz, den das liefert. `None`: Es ist keiner
    /// frei, und keine beginnt. Das sagt vorher schon [`Tasks::worth_keeping`].
    pub fn begin_backup(&mut self, worth: Worth) -> Option<usize> {
        let slot = self.spare(worth, true)?;
        self.saving.push_back(Saving::Backup(slot, worth));
        Some(slot)
    }

    /// `world` ist gesichert. Ein Weg zurück wird daraus erst mit der vergangenen Zeit ([`Tasks::end_jump`]) oder der
    /// anderen Welt ([`Tasks::end_change`]). Nach einem abgesagten Tausch gar nicht: Der Spieler ist ja noch in ihr.
    pub fn backed_up(&mut self, slot: usize, worth: Worth, world: World) {
        let (line, shaped) = (Some(self.line), self.shaped);
        let left = Left { slot, worth, world: Some(world), past: false, line, shaped };
        self.own = left.counts().then_some((slot, worth));
        self.doubt = false;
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
            // Ein F5, das gelingt, sagt nichts über die nächste Sicherung.
            Some(Saving::Game(_)) => (self.saved, self.failing) = (done, self.failing || !done),
            Some(_) => self.failing = !done,
            None => {}
        }
        match ended.filter(|_| done) {
            Some(Saving::Game(_)) => (self.own, self.known, self.save_line) = (None, true, Some(self.line)),
            Some(Saving::Auto(slot, worth)) => self.own = Some((slot, worth)),
            Some(Saving::Backup(..)) | None => {}
        }
        if let Some(Saving::Auto(slot, _) | Saving::Backup(slot, _)) = ended.filter(|_| done) {
            self.forget(slot);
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
        (self.shaped, self.declined, self.leapt) = (false, false, false);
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

    /// Sie ist unterwegs, auf den Platz, den das liefert. `None`: Auf allen liegt, was mehr zählt, oder wohin ein Weg führt,
    /// den das Spiel versprach.
    pub fn begin_autosave(&mut self, worth: Worth) -> Option<usize> {
        let reserve = || self.reserve(worth).filter(|_| self.closing);
        let slot = self.spare(worth, self.closing).or_else(reserve)?;
        self.given = None;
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

    /// Die Plätze, deren Welten nach dieser Sitzung zählen, die wichtigste zuerst, und ob sie geformt sind. Alle bietet der
    /// nächste Start an. Erst die im Bild, soweit F5 sie nicht hat, dann die, aus der man zuletzt kam, dann die andere
    /// Insel, dann die wartenden. Geformte gehen allen vor, auf denen nur Zeit verging. Auf den übrigen liegt nur, was eine
    /// andere Datei auch hat, oder eine Insel, wie ihr Seed sie macht.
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
        let ways = self.listed().map(|(_, left)| left).filter(counts);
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
        (self.kept, self.given, self.doubt) = (None, None, false);
        let ran = |c| matches!(c, Change::Load { running: true } | Change::Rewind { running: true, .. });
        self.change.take().is_some_and(ran).then_some(true)
    }

    /// In der Simulation ist etwas gescheitert: Hier endet genau das, was dort endete. `Some`: So
    /// steht jetzt der Zeitraffer.
    pub fn lost(&mut self, what: Failed) -> Option<bool> {
        match what {
            Failed::Part | Failed::Full => None,
            // Ein Teil der Zeit verging vielleicht, und die Sicherung davor hat die Welt nicht mehr, wie sie ist.
            Failed::Jump | Failed::Step => {
                if self.end_jump(f64::INFINITY) {
                    self.expose();
                }
                (what == Failed::Step).then_some(false)
            }
            Failed::World => {
                if matches!(self.change, Some(Change::Load { .. })) {
                    self.lose_save();
                }
                self.drop_change()
            }
            Failed::Save => {
                self.end_save(false);
                // Der Tausch wartete auf dieses Speichern. Ein späteres F5 kann es noch gutmachen, die Sicherung
                // nicht: F9 brächte sonst einen älteren Spielstand als den, den der Spieler eben schreiben wollte.
                if self.saving_game() || self.change.is_none() { None } else { self.drop_change() }
            }
            Failed::Thread => {
                (self.jump, self.change, self.given, self.gone) = (None, None, None, true);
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
    use crate::saves::PLACES;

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
        World { island: 1337, year: number.into(), from_file: false, filed: false, at: None }
    }

    fn shaped(slots: &[usize]) -> Vec<(usize, bool)> {
        slots.iter().map(|&slot| (slot, true)).collect()
    }

    fn kept(t: &Tasks) -> Vec<usize> {
        t.order().into_iter().map(|(slot, _)| slot).collect()
    }

    fn names(t: &Tasks, island: i64, year: f64) -> Vec<String> {
        t.ways(island, year).into_iter().map(|entry| entry.name).collect()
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

    /// Eine Folge von Schritten durch die Regeln. `disk` ist, was auf den Plätzen liegt.
    #[derive(Clone, PartialEq)]
    struct Walk {
        t: Tasks,
        now: Instant,
        disk: [Option<Place>; PLACES],
        here: Place,
        game: Place,
        count: u32,
        number: u32,
        /// Traf seit der Ankunft ein Strich die Welt im Bild?
        struck: bool,
        /// Die geformten Stände, die unberührten Inseln, und die früheren der Welt im Bild.
        built: Vec<Place>,
        untouched: Vec<Place>,
        past: Vec<Place>,
        /// Diese gab der Spieler her, damit die im Bild einen Platz hat.
        spared: Vec<Place>,
        /// Mit dieser Datei begann das Spiel, wenn es nicht der Spielstand ist.
        opened: Option<Place>,
        /// Wie `Game::from_file`: Kommt eine andere Welt an, gilt das noch von der davor.
        from_file: bool,
        /// Der aufgehobene Spielstand.
        former: Option<Place>,
        /// Diese ging ohne Platz und ohne Frage, weil der Spielstand sie hatte.
        trusted: Vec<Place>,
    }

    /// Die Schritte bis hierher, für die Meldung, wenn etwas nicht stimmt.
    struct Trail<'a> {
        before: Option<&'a Trail<'a>>,
        step: &'a dyn std::fmt::Debug,
    }

    impl std::fmt::Display for Trail<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            self.before.map_or(Ok(()), |before| write!(f, "{before} "))?;
            write!(f, "{:?}", self.step)
        }
    }

    impl Walk {
        fn begin(start: &[(usize, bool)], loaded: bool) -> Walk {
            let (here, game) = ((1337, 10), (9, 3));
            let mut w = Walk {
                t: Tasks::default(),
                now: Instant::now(),
                disk: [None; PLACES],
                here,
                game,
                count: 10,
                number: 1,
                struck: false,
                built: [Some(game), loaded.then_some(here)].into_iter().flatten().collect(),
                untouched: if loaded { Vec::new() } else { vec![here] },
                past: Vec::new(),
                spared: Vec::new(),
                opened: loaded.then_some(here),
                from_file: loaded,
                former: None,
                trusted: Vec::new(),
            };
            for &(slot, shaped) in start {
                let place = (20 + slot as i64, 1);
                w.disk[slot] = Some(place);
                w.built.extend(shaped.then_some(place));
            }
            w.t.adopt(start, false);
            w.t.meet(stand(1, 10), loaded, w.now);
            w
        }

        /// Hat eine Datei diese Welt, die keine Sicherung ist?
        fn in_file(&self, place: Place) -> bool {
            place == self.game || self.opened == Some(place)
        }

        fn next(&mut self) -> u32 {
            self.count += 1;
            self.count
        }

        fn stamp(&self) -> Stamp {
            stand(self.number, self.here.1.into())
        }

        fn worth(&self) -> Worth {
            self.t.worth(self.stamp())
        }

        /// Ein Schritt nach `code`, `idle` = darin vergeht nur Zeit. `asked`: Das Spiel fragte, und `pick` war die Antwort: 0 und 1
        /// geben eine Welt her, reihum jede, 2 keine.
        /// `None`: Den gibt es hier nicht, oder ein anderer Code spielt dasselbe.
        fn step(&self, code: usize, pick: usize, idle: bool, asked: &mut bool, what: &Trail) -> Option<Walk> {
            // Was davor geschieht, der Weg hinaus, ob die Sicherung gelingt, und ob die andere Welt kommt.
            let (before, action, saves, comes) = (code % 5, code / 5 % 7, code / 35 % 2 == 1, code / 70 == 1);
            if action < 2 && comes {
                return None;
            }
            // Die kaputte Datei kommt erst wieder, wenn F5 sie ersetzt.
            const BROKEN: Place = (0, 0);
            if action == 2 && comes && self.game == BROKEN && before != 4 {
                return None;
            }
            let (now, mut w) = (self.now, self.clone());
            let gives_up = |rivals: Vec<(usize, Entry)>| {
                let k = pick * (rivals.len() / 2) + code;
                (pick < 2).then(|| rivals[k % rivals.len()].0)
            };
            // Auch der Platz fürs Beenden ist belegt: Es fragt, bevor hier etwas entsteht.
            if w.t.homeless(Worth::Built) && w.t.asks_room(w.stamp(), now) {
                *asked = true;
                assert!(!w.t.unsaved(w.stamp()), "{what}: hat schon etwas geformt");
                match gives_up(w.t.rivals(Wish::Keep, 0, 0.0)) {
                    None => w.t.decline(),
                    Some(slot) => w.t.clear(slot),
                }
            }
            if before > 0 {
                let shaped = !idle || w.built.contains(&w.here);
                w.here.1 = w.next();
                if !idle {
                    w.t.touch();
                    w.struck = true;
                }
                w.built.extend(shaped.then_some(w.here));
                assert!(w.t.unsaved(w.stamp()), "{what}: ungesichert, und das Spiel weiß es nicht");
            }
            let worth = w.worth();
            assert_eq!(worth == Worth::Built, w.built.contains(&w.here), "{what}");
            if before == 2 || before == 3 {
                if w.t.asks_room(w.stamp(), now + AUTOSAVE) {
                    let rivals = w.t.rivals(Wish::Keep, 0, 0.0);
                    assert!(rivals.len() >= SLOTS, "{what}: fragt, obwohl etwas frei ist");
                    *asked = true;
                    match gives_up(rivals) {
                        None => w.t.decline(),
                        Some(slot) => {
                            w.spared.extend(w.disk[slot]);
                            w.t.give(Some(slot));
                        }
                    }
                }
                let slot = w.t.begin_autosave(worth);
                assert!(slot.is_some() || worth < Worth::Built || w.t.declined, "{what}: die Welt im Bild hat keinen");
                if let Some(slot) = slot {
                    let on = w.t.listed().find(|(_, l)| l.slot == slot);
                    let promised = |(way, l): &(Way, Left)| l.worth == Worth::Built || *way == Way::Last;
                    let on = on.filter(promised).and_then(|_| w.disk[slot]);
                    assert!(on.is_none_or(|on| w.spared.contains(&on)), "{what}: ungefragt über {on:?}");
                    w.t.end_save(before == 2);
                    if before == 3 {
                        w.t.autosave_failed(now);
                        w.spared.clear();
                    }
                    if before == 2 {
                        w.t.secured(w.stamp(), now);
                        w.disk[slot] = Some(w.here);
                    }
                }
            } else if before == 4 {
                if w.t.strange_save() {
                    w.former = Some(w.game);
                    w.t.set_aside(true);
                }
                w.t.begin_save(0.0);
                w.t.end_save(true);
                w.t.secured(w.stamp(), now);
                (w.game, _) = (w.here, w.built.push(w.here));
            }
            let worth = w.worth();

            // Der Weg hinaus.
            let was: Vec<_> = w.t.listed().map(|(way, left)| (way, left, w.disk[left.slot].unwrap())).collect();
            let room = |t: &Tasks| !Tasks { given: None, ..t.clone() }.crowded(Worth::Built, Wish::Keep);
            let (was_free, roomy) = (w.t.empty(), room(&w.t));
            let rewind = |way| Some(Change::Rewind { way, running: false });
            let change = match action {
                0 | 1 => None,
                2 => Some(Change::Load { running: false }),
                3 => Some(Change::Island(3)),
                4 => rewind(Way::Last),
                5 => rewind(Way::Other),
                _ => rewind(Way::Waiting(w.t.rest.first()?.slot)),
            };
            let to = match change {
                None => w.here,
                Some(Change::Load { .. }) => w.game,
                Some(Change::Island(_)) => {
                    let new = (100 + i64::from(w.number), w.next());
                    w.untouched.push(new);
                    new
                }
                Some(Change::Rewind { way, .. }) => w.disk[w.t.left(way)?.slot].unwrap(),
            };
            let wish = change.map_or(Wish::Jump(100.0), Wish::Change);
            let loads = matches!(change, Some(Change::Load { .. }));
            let filed = w.t.filed(w.stamp());
            assert!(filed || w.here != w.game, "{what}: der Spielstand hat sie");
            assert!(!filed || w.in_file(w.here), "{what}: keine Datei hat sie");
            let (crowded, returns) = (w.t.crowded(worth, wish), w.t.returns(w.stamp(), wish));
            assert!(!returns || w.game == w.here, "{what}: F9 bringt eine andere");
            let (mut gives, mut bare) = (None, crowded && returns);
            if crowded && !returns {
                *asked = true;
                match gives_up(w.t.rivals(wish, 0, 0.0)) {
                    None => {
                        bare = true;
                        w.t.give(None);
                    }
                    Some(slot) => {
                        gives = w.disk[slot];
                        assert!(gives != Some(to) || change.is_none(), "{what}: bietet das Ziel an");
                        w.t.give(Some(slot));
                    }
                }
            }
            if returns && !loads {
                w.t.doubt_save();
                w.trusted.extend((bare || !saves).then_some(w.here));
            }
            change.into_iter().for_each(|c| w.t.begin_change(c));
            let kept = !(crowded && returns) && w.t.worth_keeping(worth, change.is_none());
            if !kept && !saves {
                return None;
            }
            let less = change.is_some() && was.iter().any(|(_, l, _)| l.worth > worth);
            assert!(kept || less || bare || worth < Worth::Built, "{what}: eine geformte Welt weicht ungesichert");
            // Was der Spieler hergab, soweit es nicht eben die ist, in die es geht.
            let offered = w.t.given.flatten().filter(|slot| change.is_none() || w.disk[*slot] != Some(to));
            let mut written = false;
            if kept {
                let slot = w.t.begin_backup(worth).unwrap();
                if change.is_none() {
                    w.t.begin_jump(0.0, 100.0);
                }
                let on = was.iter().find(|(_, l, _)| l.slot == slot);
                let may = |(way, l, on): &(Way, Left, Place)| {
                    let given = gives == Some(*on) || w.spared.contains(on);
                    let trial = *way == Way::Last && (l.past || w.struck && on.0 == w.here.0);
                    let ends = change.is_some() && trial && offered.is_none();
                    l.worth < Worth::Built || was_free.is_none() && (given || ends)
                };
                assert!(on.is_none_or(may), "{what}: ungefragt über {on:?}");
                assert_eq!(w.t.change_due(), None, "geht, bevor die Sicherung steht");
                if saves {
                    written = true;
                    w.disk[slot] = Some(w.here);
                    w.t.end_save(true);
                    w.t.secured(w.stamp(), now);
                    let world = World { island: w.here.0, filed, from_file: w.from_file, ..world(w.here.1) };
                    w.t.backed_up(slot, worth, world);
                } else {
                    w.t.lost(Failed::Save);
                    assert!(change.is_none() || w.t.free(), "eine Welt weicht ungesichert");
                }
            } else if change.is_none() {
                w.t.begin_jump(0.0, 100.0);
            }
            let (left, shaped_on) = (w.here, w.struck);
            let mut goes = false;
            if change.is_none() {
                // Ein Sprung ohne ein vergangenes Jahr (1) endet, wo er begann.
                goes = action == 0;
                if goes {
                    w.here.1 = w.next();
                    if w.built.contains(&left) {
                        w.built.push(w.here);
                    }
                    w.past.push(left);
                }
                assert_eq!(w.t.end_jump(w.here.1.into()), goes && written, "{what}");
            } else if !w.t.free() {
                assert_eq!(w.t.change_due(), change, "{what}");
                if comes {
                    (goes, w.number, w.here, w.struck) = (true, w.number + 1, to, false);
                    w.t.meet(w.stamp(), w.from_file, now);
                    // Endet das Spiel jetzt, ist die andere Welt noch nicht im Bild.
                    let rank = w.t.order().into_iter().find(|&(slot, _)| w.disk[slot] == Some(left));
                    let rank = rank.map(|(_, shaped)| shaped);
                    let stays = kept && worth > Worth::Fresh && !w.in_file(left);
                    assert!(!stays || rank == Some(w.built.contains(&left)), "{what}: {rank:?}");
                    let arrived = w.t.end_change(w.here.0).unwrap();
                    w.from_file = match arrived.change {
                        Change::Island(_) => false,
                        Change::Load { .. } => true,
                        Change::Rewind { .. } => arrived.from.and_then(|l| l.world).is_none_or(|w| w.from_file),
                    };
                    if to == left { w.past.push(left) } else { w.past.clear() }
                } else {
                    w.t.lost(Failed::World);
                    if loads {
                        w.trusted.retain(|p| *p != w.game);
                        w.game = BROKEN;
                    }
                }
            }
            w.check(&was, worth, what);

            // Eine geformte Welt geht nur auf zwei Arten verloren: Der Spieler kam aus ihr, baute an derselben Insel weiter und
            // geht wieder. Oder er gab sie her. Das gilt erst, wenn die im Bild gesichert ist und geht, und davor nur, wenn
            // sonst kein Platz für sie frei war. Der Stand vor dem letzten Sprung bleibt so lange auch, wenn er eine hergab.
            for (way, l, place) in was.iter().filter(|(_, l, _)| l.worth == Worth::Built) {
                let there = w.t.listed().any(|(_, o)| w.disk[o.slot] == Some(*place));
                if l.past {
                    let stays = !goes && offered.is_some_and(|slot| slot != l.slot);
                    assert!(there || !stays, "{what}: {place:?} ist fort, und der Tausch gelang nicht");
                    continue;
                }
                let ends = goes || written && change.is_some() && was_free.is_none();
                let trial = ends && shaped_on && place.0 == left.0 && *way == Way::Last;
                let given =
                    (gives == Some(*place) || w.spared.contains(place)) && written && (goes || was_free.is_none());
                let saved = loads && *place == w.game;
                assert!(there || w.here == *place || trial || given || saved, "{what}: {place:?} ist fort");
                let kept = gives == Some(*place) && written && goes && there;
                assert!(!kept, "{what}: {place:?} wurde hergegeben und hält ihren Platz");
            }
            // Wer ging, kommt zurück.
            let found = w.t.listed().any(|(_, l)| w.disk[l.slot] == Some(left));
            assert!(!goes || !written || found, "{what}: {left:?} ist fort");
            // Und wer ohne Platz ging, weil der Spielstand die Welt hatte, auch: Kein F5 ersetzt sie, ohne sie aufzuheben.
            w.trusted.retain(|trusted| w.here != *trusted);
            let there = |p: &Place| w.game == *p || w.former == Some(*p);
            assert!(w.trusted.iter().all(there), "{what}: {:?} ist fort", w.trusted);
            // Was der Spieler als Nächstes formt, hat seinen Platz, soweit es davor einen hatte. Vor den Sprung einer Insel ohne
            // Striche führt aber auch ein Weg, und den gibt nur er her.
            let promised = w.t.last.is_some_and(|l| l.worth < Worth::Built);
            assert!(!roomy || room(&w.t) || promised, "{what}: kein Platz mehr");
            w.spared.clear();
            w.ends(what);
            assert!(w.t.free() && !w.t.saving() && w.t.given.is_none(), "{what}");
            Some(w)
        }

        /// Jeder Weg führt, wohin er sagt, und auf jedem Platz liegt höchstens eine Welt.
        fn check(&self, was: &[(Way, Left, Place)], worth: Worth, what: &Trail) {
            let all: Vec<_> = self.t.listed().collect();
            for (k, (way, l)) in all.iter().enumerate() {
                let place = self.disk[l.slot].unwrap();
                let says = l.world.map_or(place, |w| (w.island, w.year as u32));
                assert_eq!((place, l.worth == Worth::Built), (says, self.built.contains(&place)), "{what}");
                assert!(all[..k].iter().all(|(_, o)| o.slot != l.slot), "{what}: ein Platz, zwei Welten");
                assert_eq!(self.t.left(*way), Some(*l), "{what}: der Weg führt woandershin");
            }
            for (_, _, place) in was.iter().filter(|(_, l, _)| l.worth == Worth::Built && !l.past) {
                let there = all.iter().any(|(_, o)| self.disk[o.slot] == Some(*place)) || self.here == *place;
                assert!(there || worth == Worth::Built, "{what}: {place:?} weicht einer geringeren");
            }
        }

        /// Was der nächste Start nach einem Absturz anbietet, und was nach dem Beenden.
        fn ends(&self, what: &Trail) {
            let worth = self.worth();
            assert_eq!(worth == Worth::Fresh, self.untouched.contains(&self.here), "{what}");
            for quits in [false, true] {
                let (mut t, mut disk) = (self.t.clone(), self.disk);
                let own = t.own.is_some_and(|(slot, _)| disk[slot] == Some(self.here));
                let mut homeless = false;
                // Wie `Game::finish`.
                if quits && t.unsaved(self.stamp()) {
                    homeless = t.homeless(worth);
                    t.close();
                    let slot = t.begin_autosave(worth);
                    assert_eq!(slot.is_none(), homeless, "{what}: die Frage beim Beenden verspricht etwas anderes");
                    let lost = slot.is_none() && worth == Worth::Built;
                    assert!(!lost || t.declined, "{what}: die Welt im Bild ist fort");
                    slot.into_iter().for_each(|slot| disk[slot] = Some(self.here));
                } else if quits {
                    let lies = own || self.in_file(self.here) || worth == Worth::Fresh;
                    assert!(lies, "{what}: die Welt im Bild steht in keiner Datei, und das Spiel weiß es nicht");
                }
                let offers: Vec<_> = t.order().iter().map(|&(slot, _)| disk[slot].unwrap()).collect();
                assert!(offers.iter().all(|p| !self.untouched.contains(p)), "{what}: bietet Unberührtes an");
                let first = offers.iter().position(|p| !self.built.contains(p)).unwrap_or(offers.len());
                assert!(offers[first..].iter().all(|p| !self.built.contains(p)), "{what}: {offers:?}");
                if quits && worth == Worth::Built && !self.in_file(self.here) && !homeless {
                    assert_eq!(offers[0], self.here, "{what}: die Welt im Bild steht nicht vorn");
                }
                let shaped = self.t.listed().filter_map(|(_, l)| self.disk[l.slot]);
                let mut shaped =
                    shaped.filter(|p| self.built.contains(p) && !self.past.contains(p) && !self.in_file(*p));
                assert!(shaped.all(|p| offers.contains(&p)), "{what}: {offers:?}");
            }
        }
    }

    /// Alle Folgen von drei Schritten, vom ersten Start und nach zwei bis sechs liegengebliebenen Sicherungen. Vor jedem Weg
    /// aus der Welt geschieht dort nichts, etwas, oder etwas samt gelungener oder gescheiterter Sicherung oder F5: ein Strich
    /// oder nur Zeit. Jede Sicherung und jeder Tausch kann scheitern, und fragt das Spiel, gibt es jede Antwort. Nach jedem
    /// Schritt endet das Spiel einmal, sauber und mit einem Absturz.
    #[test]
    fn every_way_out_has_a_way_back() {
        const CODES: usize = 5 * 7 * 2 * 2;
        // Vom letzten Mal, und in welchem Schritt nur Zeit vergeht.
        const STARTS: [&[(usize, bool)]; 5] = [
            &[],
            &[(0, true), (2, false)],
            &[(0, true), (2, true), (1, true), (3, false)],
            &[(3, true), (0, true), (2, true), (1, true), (4, true)],
            &[(3, true), (0, true), (2, true), (1, true), (5, true), (4, true)],
        ];
        // Auch der Platz fürs Ende ist belegt.
        const FULL: &[(usize, bool)] = &[(6, true), (3, true), (0, true), (2, true), (1, true), (5, true), (4, true)];
        const IDLE: [[bool; 3]; 3] = [[false; 3], [true; 3], [false, true, true]];
        fn walk(w: &Walk, idle: &[bool], before: &Trail) -> usize {
            let Some((&first, rest)) = idle.split_first() else { return 1 };
            // Scheitert die Sicherung, ist es gleich, wovor: Was dasselbe ergibt, geht nur einmal weiter.
            let (mut runs, mut seen) = (0, Vec::new());
            for code in 0..CODES {
                for pick in 0..3 {
                    let (trail, mut asked) = (Trail { before: Some(before), step: &(code, pick) }, false);
                    let next = w.step(code, pick, first, &mut asked, &trail);
                    if let Some(next) = next.filter(|next| rest.is_empty() || !seen.contains(next)) {
                        runs += walk(&next, rest, &trail);
                        if !rest.is_empty() {
                            seen.push(next);
                        }
                    }
                    if !asked {
                        break;
                    }
                }
            }
            runs
        }
        let mut walks: Vec<_> = STARTS.iter().flat_map(|start| IDLE.map(|idle| (*start, idle, false))).collect();
        // Das Spiel begann mit einer Datei, die nicht der Spielstand ist.
        walks.extend([(STARTS[1], IDLE[0], true), (STARTS[4], IDLE[0], true), (FULL, IDLE[0], false)]);
        std::thread::scope(|s| {
            for (start, idle, loaded) in &walks {
                s.spawn(move || {
                    let trail = Trail { before: None, step: &(start, idle, loaded) };
                    let runs = walk(&Walk::begin(start, *loaded), idle, &trail);
                    assert!(runs > 10_000, "{trail}: nur {runs} Folgen");
                    println!("{trail}: {runs} Folgen");
                });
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
        assert_eq!(names(&t, 4, 0.0)[1], "Zur Sicherung vom letzten Mal");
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
            assert_eq!(names(&t, 1337, year as f64 + 1.0)[0], format!("Zurück ins Jahr {year}"));
            let order = t.order();
            assert!([(0, true), (1, true)].iter().all(|left| order.contains(left)), "Jahr {year}: {order:?}");
        }
        assert_eq!(t.begin_autosave(Worth::Built), Some(5 - t.left(Way::Last).unwrap().slot));
    }

    /// „Zurück ins Jahr …“ bleibt bis zum nächsten Sprung oder Wechsel, auch wenn sonst nichts frei ist: Die automatische
    /// Sicherung nimmt den Platz nicht, sie wartet, und für eine geformte Welt fragt das Spiel.
    #[test]
    fn an_autosave_leaves_the_way_before_the_jump() {
        let mut t = Tasks::default();
        t.adopt(&shaped(&[1, 2, 3, 4, 5]), false);
        t.meet(stand(1, 0), false, Instant::now());
        let slot = t.begin_backup(Worth::Fresh).unwrap();
        t.begin_jump(0.0, 9.0);
        t.end_save(true);
        t.backed_up(slot, Worth::Fresh, world(0));
        assert!(t.end_jump(9.0));
        assert!(!t.asks_room(stand(1, 9), Instant::now()) && t.begin_autosave(Worth::Aged).is_none());
        t.touch();
        assert!(t.asks_room(stand(1, 10), Instant::now()) && t.begin_autosave(Worth::Built).is_none());
        assert_eq!(names(&t, 1337, 9.0)[0], "Zurück ins Jahr 0");
    }

    /// F5, noch ein F5, und während es schreibt, geht der Spieler ohne Sicherung: Nur der Spielstand hat diese Welt, und das
    /// nächste F5 hebt sie auf, auch wenn das vorige erst danach fertig wird.
    #[test]
    fn a_save_under_way_leaves_the_doubt() {
        let now = Instant::now();
        for jumps in [false, true] {
            let mut t = Tasks::default();
            t.adopt(&shaped(&[0, 1, 2, 3, 4, 5]), false);
            t.meet(stand(1, 0), false, now);
            t.touch();
            let wish = if jumps { Wish::Jump(9.0) } else { Wish::Change(Change::Island(3)) };
            t.begin_save(0.0);
            t.end_save(true);
            t.secured(stand(1, 1), now);
            t.begin_save(0.0);
            assert!(t.crowded(Worth::Built, wish) && t.returns(stand(1, 1), wish));
            t.doubt_save();
            if jumps {
                t.begin_jump(0.0, 9.0)
            } else {
                t.begin_change(Change::Island(3))
            }
            t.end_save(true);
            t.secured(stand(1, 1), now);
            if jumps {
                t.end_jump(9.0);
            } else {
                t.end_change(3);
            }
            assert!(t.strange_save(), "Sprung: {jumps}");
            // Danach gilt der Spielstand wieder als bekannt.
            t.begin_save(0.0);
            t.end_save(true);
            assert!(!t.strange_save());
        }
    }

    /// Bricht die Simulation im Sprung ab, hat keine Datei den Stand im Bild, auch wenn die Sicherung davor gerade gelang.
    #[test]
    fn a_failed_jump_leaves_the_world_unsaved() {
        let mut t = Tasks::default();
        t.meet(stand(1, 0), false, Instant::now());
        t.touch();
        let slot = t.begin_backup(Worth::Built).unwrap();
        t.begin_jump(0.0, 9.0);
        t.end_save(true);
        t.secured(stand(1, 1), Instant::now());
        t.backed_up(slot, Worth::Built, world(0));
        assert_eq!(t.lost(Failed::Step), Some(false));
        assert!(t.unsaved(stand(1, 1)) && !t.filed(stand(1, 1)));
    }

    /// Der Spieler gab eine Welt her, doch die Sicherung dafür scheiterte. Danach geht er in genau diese und schaut nur: Ihre
    /// Datei bleibt, beim Beenden und danach.
    #[test]
    fn a_world_given_up_in_vain_stays() {
        let now = Instant::now();
        let mut t = Tasks::default();
        t.adopt(&shaped(&[0, 1, 2, 3, 4, 5]), false);
        t.meet(stand(1, 0), false, now);
        t.touch();
        let (way, given) = (Way::Waiting(3), t.left(Way::Waiting(3)).unwrap().slot);
        t.give(Some(given));
        assert_eq!(t.begin_autosave(Worth::Built), Some(given));
        t.end_save(false);
        assert!(t.autosave_failed(now) && t.failing());
        assert!(!t.asks_room(stand(1, 1), now), "fragt gleich wieder");
        assert!(t.asks_room(stand(1, 1), now + AUTOSAVE), "die nächste Sicherung fragt wieder");
        t.begin_change(Change::Rewind { way, running: false });
        t.meet(stand(2, 0), false, now);
        t.end_change(1337);
        assert_eq!(t.order().first(), Some(&(given, true)), "ihre Datei zählt nicht mehr");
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
            let says = names(&t, 3, f64::from(year) + 100.0);
            assert_eq!(says, [format!("Zurück ins Jahr {year}").as_str(), "Insel 1337, Jahr 500"]);
        }
        // Zurück vor den letzten Sprung: Der andere Weg bleibt, dieser führt jetzt voraus.
        let last = Change::Rewind { way: Way::Last, running: false };
        assert_eq!(exchange(&mut t, last, (3, 300), (3, stand(3, 12)), now), Some(Way::Last));
        assert_eq!(names(&t, 3, 200.0)[0], "Vor ins Jahr 300");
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
        t.begin_save(0.0);
        t.end_save(false);
        assert!(t.failing(), "scheitert F5, scheitert wohl auch die Sicherung beim Beenden");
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
        // Ein freier Platz geht vor, dann weicht eine, auf der nur Zeit verging, und eine geformte erst auf Geheiß.
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1]), false);
        assert_eq!((t.begin_autosave(Worth::Built), kept(&t)), (Some(3), vec![3, 2, 0, 1]));
        let mut t = Tasks::default();
        t.adopt(&[&shaped(&[2, 0, 1, 3, 5])[..], &[(4, false)]].concat(), false);
        assert!(!t.crowded(Worth::Built, Wish::Keep));
        assert_eq!((t.begin_autosave(Worth::Built), kept(&t)), (Some(4), vec![4, 2, 0, 1, 3, 5]));
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1, 3, 5, 4]), false);
        assert_eq!((t.begin_autosave(Worth::Aged), t.worth_keeping(Worth::Aged, true)), (None, false));
        assert_eq!((t.begin_backup(Worth::Built), t.saving()), (None, false), "ungefragt");
        assert!(t.crowded(Worth::Built, Wish::Keep) && !t.crowded(Worth::Aged, Wish::Keep));
        t.give(Some(1));
        assert_eq!((t.begin_autosave(Worth::Built), kept(&t)), (Some(1), vec![1, 2, 0, 3, 5, 4]));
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
        const ALL: [usize; SLOTS] = [2, 0, 1, 3, 5, 4];
        for backup in [false, true] {
            let mut t = Tasks::default();
            t.adopt(&shaped(&ALL), false);
            t.give(Some(3));
            if backup {
                t.begin_change(Change::Island(3));
                assert_eq!(t.begin_backup(Worth::Built), Some(3));
                t.lost(Failed::Save);
            } else {
                assert_eq!(t.begin_autosave(Worth::Built), Some(3));
                t.end_save(false);
            }
            assert_eq!(t.begin_autosave(Worth::Built), None, "erlaubt war es nur für diesen Versuch");
            t.give(Some(3));
            assert_eq!(kept(&t), ALL, "Tausch: {backup}");
            assert_eq!(t.begin_autosave(Worth::Built), Some(3), "der nächste Versuch");
            assert_eq!(kept(&t), [3, 2, 0, 1, 5, 4], "sie schreibt noch");
            t.end_save(true);
            assert_eq!((kept(&t), t.rest.len()), (vec![3, 2, 0, 1, 5, 4], 3));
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
            Left { slot: 0, worth: Worth::Built, world: Some(world(1200)), past: true, line: Some(1), shaped: false };
        for (island, year, label) in [
            (1337, 2200.0, "Zurück ins Jahr 1.200"),
            (1337, 1200.0, "Zurück ins Jahr 1.200"),
            (1337, 200.0, "Vor ins Jahr 1.200"),
            (42, 200.0, "Insel 1337, Jahr 1.200"),
        ] {
            assert_eq!(left.label(Way::Last, island, year, 1), label);
        }
        assert_eq!(left.label(Way::Last, 1337, 2200.0, 2), "Insel 1337, Jahr 1.200", "dort liegt eine andere Welt");
        let mut t = Tasks::default();
        t.adopt(&shaped(&[2, 0, 1]), false);
        // Ohne Auskunft über die Dateien ([`crate::saves::describe`]) sagt nur der Rang etwas.
        let unknown = ["Zur Sicherung vom letzten Mal", "Zur Sicherung davor", "Zur Sicherung vom letzten Mal"];
        assert_eq!(names(&t, 1337, 0.0), unknown);
        for (slot, year) in [(2, 100), (0, 200), (1, 300)] {
            t.describe(
                slot,
                World { at: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(year)), ..world(year as u32) },
            );
        }
        // Auch auf der Startinsel ist jede eine andere Welt. Die jüngste steht oben.
        let known = ["Insel 1337, Jahr 300", "Insel 1337, Jahr 200", "Insel 1337, Jahr 100"];
        assert_eq!(names(&t, 1337, 0.0), known);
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
        let former = Entry { way: Way::Former, name: "Zum aufgehobenen Spielstand".into(), at: None, ends: false };
        assert_eq!(t.ways(3, 0.0), [&ways[..], &[former]].concat());
        let former = Change::Rewind { way: Way::Former, running: false };
        exchange(&mut t, former, (3, 5), (1337, stand(3, 3)), now);
        assert!(t.ways(1337, 0.0).iter().any(|entry| entry.way == Way::Former), "der Weg bleibt");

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
