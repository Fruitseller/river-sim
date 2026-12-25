//! Die Welten: die im Bild, die auf den Plätzen daneben und der Spielstand. Was Zeitsprung, Wechsel, Speichern und Beenden
//! mit ihnen tun, steht ganz hier, ohne GPU und Fenster. `game.rs` ruft hinein und führt aus, was danach in
//! [`Worlds::todo`] steht; die Tests spielen denselben Ablauf gegen einen Ordner im Speicher.
//!
//! Eine geformte Welt geht nur verloren, wenn der Spieler sie hergab, wenn das Menü vorher sagte, dass ihr Weg endet
//! ([`Entry::ends`]), oder wenn das Spiel davor warnte, dass sie nirgends Platz hat, in ihrem ersten Bild
//! ([`Worlds::tick`]) und im Dialog zum Beenden ([`Worlds::unguarded`]). Und jede weicht erst, wenn das Neue geschrieben
//! ist. Auf welchen Platz, entscheidet allein [`Worlds::room`], und was dort liegt, sieht es vorher nach ([`Worlds::look`]).
//! Hat danach keine Datei mehr, was da stand, bleibt es unter einem anderen Namen liegen ([`Worlds::catch`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use sim::{Failed, Stamp};

use crate::notice::{self, About, way_back};
use crate::saves::{PLACES, RESERVE, SLOTS, Settled};
use crate::ui::format::years;

/// So viel Spielzeit kostet ein Absturz, dazu die Zeit, bis der Pinsel ruht. Je Sicherung rund 108 MB, also gut 1 GB in
/// der Stunde.
pub const AUTOSAVE: Duration = Duration::from_secs(5 * 60);

/// Eine Welt, aus der man kam. Die Nummer gilt für eine Sitzung und kommt nie wieder: Liegt auf ihrem Platz inzwischen
/// eine andere, führt der alte Weg nicht in die.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Way(pub u32);

/// Ein Eintrag im Menü Zeitsprung.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub way: Way,
    pub name: String,
    /// Wann sie gesichert wurde. Inseln derselben Saat heißen sonst gleich.
    pub at: Option<SystemTime>,
    pub ends: Ends,
}

/// Wann ein Weg endet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ends {
    /// Nicht von selbst.
    Never,
    /// Mit dem nächsten Sprung oder Wechsel.
    Leaving,
    /// Und mit dem Beenden: Er führt vor den letzten Sprung der Welt im Bild.
    Quitting,
}

/// Was der Spieler will. Was einen Platz braucht, den es nicht gibt, wartet hier auf seine Antwort.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// So viele Jahre springen, und davor geht es zurück.
    Jump(f64),
    /// Eine neue Insel mit diesem Seed.
    Island(u32),
    /// Der Spielstand.
    Load,
    Rewind(Way),
    /// Die Welt im Bild soll auch einen Absturz überstehen.
    Keep,
    /// Sie soll in den Spielstand, und der davor bleibt erhalten.
    Save,
}

impl Wish {
    fn leaps(self) -> bool {
        matches!(self, Wish::Jump(_))
    }

    fn to(self) -> Option<Way> {
        if let Wish::Rewind(way) = self { Some(way) } else { None }
    }
}

/// Die Antwort auf [`Choice`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Yield {
    /// Diese Welt darf weichen.
    World(Way),
    /// Die, für die der Platz fehlt, geht ohne.
    Shown,
    /// Alles bleibt, wie es ist.
    Nothing,
}

/// Eine Frage, ohne deren Antwort eine Welt verloren ginge.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub title: &'static str,
    pub text: String,
    /// Je Zeile, was sie sagt, und was sie bedeutet.
    pub rows: Vec<(String, Yield)>,
}

/// Was verloren geht, wenn eine Welt ihren Platz verliert. Das Geringere verdrängt nie das Größere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Worth {
    /// Nichts: Sie ist, wie ihr Seed sie macht, kein Strich und kein Jahr.
    Fresh,
    /// Nur Zeit verging.
    Aged,
    /// Ein Strich hat sie geformt, oder der Spieler hat sie mit F5 gespeichert.
    Built,
}

/// Was von einer Welt auf einem Platz zu sagen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub island: i64,
    pub year: f64,
    /// Kam sie aus dem Spielstand?
    pub from_file: bool,
    /// Wann sie gesichert wurde, soweit bekannt.
    pub at: Option<SystemTime>,
}

/// Eine Welt, aus der man kam, als Datei ([`crate::saves::back`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Left {
    way: Way,
    slot: usize,
    worth: Worth,
    /// `None`: Die Datei sagt es nicht.
    world: Option<World>,
    /// Welten mit derselben Nummer kamen in dieser Sitzung auseinander hervor. Die Insel sagt das nicht: Jede Sitzung
    /// beginnt auf derselben, und jede kann dort etwas anderes bauen. Eine, die schon dalag, hat ihre eigene.
    line: u32,
    /// Ist sie der Stand vor dem letzten Sprung der Welt im Bild?
    past: bool,
    /// Hat der Spielstand genau diesen Stand, oder die Datei, mit der die Sitzung begann?
    filed: bool,
    /// Ging sie aus dem hervor, was der Spielstand jetzt hat?
    heir: bool,
}

impl Left {
    /// Ihr Eintrag im Menü, von dieser Welt und diesem Jahr aus gesehen.
    fn label(&self, line: u32, year: f64) -> String {
        match self.world {
            None if self.worth < Worth::Built => "Zur Insel vom letzten Mal".into(),
            None => "Zur Sicherung vom letzten Mal".into(),
            // „Zurück“ heißt es nur in derselben Welt. Auf derselben Insel liegen vielleicht mehrere.
            Some(w) if self.line != line => format!("Insel {}, Jahr {}", w.island, years(w.year)),
            Some(w) => format!("{} ins Jahr {}", if w.year > year { "Vor" } else { "Zurück" }, years(w.year)),
        }
    }

    /// Bleibt sie liegen, obwohl ihr Weg endet, wenn der Spieler die Welt `line` verlässt, die er seit der Ankunft geformt hat
    /// oder nicht? Nur wer in derselben Welt weiterbaut, lässt den Versuch davor hinter sich, und wer dort nur schaut, nicht.
    fn survives(&self, line: u32, shaped: bool) -> bool {
        self.worth == Worth::Built && !self.past && !(self.line == line && shaped)
    }

    /// Wäre ohne ihre Datei etwas verloren?
    fn counts(&self) -> bool {
        self.worth > Worth::Fresh && !self.filed
    }
}

/// Ein Stand der Welt im Bild: der Zustand der Simulation, und wie viele Hiebe bis dahin hinausgingen. Die letzten meldet
/// sie erst etwas später.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    state: u64,
    dabs: u32,
}

/// Diesen Stand gibt es nicht.
const NEVER: Moment = Moment { state: u64::MAX, dabs: 0 };

/// Eine geformte Welt in einer Datei: ihre Nummer ([`Left::line`]) und die Fassung. Spätere haben höhere, zwei Dateien mit
/// demselben Stand dieselbe.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Version {
    line: u32,
    count: u32,
}

/// Die jüngste Sicherung der Welt im Bild.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Own {
    slot: usize,
    worth: Worth,
    at: Moment,
}

/// Ein Speicherbefehl ohne Antwort, mit dem Stand beim Abschicken.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Saving {
    /// F5, mit dem Jahr, das beim Druck im Bild war.
    Game { seen: f64, at: Moment },
    /// Eine Sicherung auf diesen Platz.
    Place { slot: usize, worth: Worth, at: Moment },
}

impl Saving {
    fn at(&self) -> Moment {
        let (Saving::Game { at, .. } | Saving::Place { at, .. }) = self;
        *at
    }
}

/// Wie weit ein Sprung oder Wechsel ist.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Davor schreibt noch etwas. Erst danach steht fest, was schon gesichert ist, und das Spiel entscheidet.
    Held,
    /// Die Welt im Bild wird gesichert.
    Saving,
    /// Die Simulation ist dran.
    Sent,
}

#[derive(Clone, Debug, PartialEq)]
struct Going {
    wish: Wish,
    stage: Stage,
    /// Laden hält den Zeitraffer an. Lief er davor?
    running: bool,
    /// Von diesem Jahr aus.
    from: f64,
    cancelled: bool,
    /// Ein Strich fiel in den Sprung, den die Sicherung davor nicht hat.
    struck: bool,
    /// Die Welt davor, sobald sie gesichert ist. Ein Weg wird sie erst, wenn die Zeit vergangen oder die andere da ist.
    kept: Option<Left>,
    /// Die Welt davor hat nur der Spielstand.
    trusts: bool,
    /// Weshalb es davor nicht zurückgeht.
    unsaved: Option<String>,
    /// Führt ein Weg zurück, und wann endet er?
    back: Option<Ends>,
    /// Kommt die andere Welt aus dem Spielstand?
    from_file: bool,
    /// Hat die Simulation sie schon? Ins Bild kommt sie etwas später.
    met: bool,
}

/// Laufender Zeitsprung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub from: f64,
    pub years: f64,
    /// Abgebrochen; das laufende Stück rechnet noch zu Ende, danach höchstens 15 Jahre.
    pub cancelled: bool,
    /// Vor ihn führt kein Weg.
    pub bare: bool,
    /// Ein Strich fiel hinein: Beim Beenden zählt die Welt mitten daraus statt der davor.
    pub struck: bool,
}

/// „Beenden“, mit F5 davor (`true`) oder ohne.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaving {
    No,
    /// Bestätigt, sein Befehl ist noch nicht unterwegs.
    Waiting(bool),
    Saving,
    /// Geschrieben, das Spiel darf gehen.
    Done,
}

/// Eine der Dateien.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Save,
    Place(usize),
}

/// Was das Spiel für diese Regeln tut, der Reihe nach.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Jump(f64),
    CancelJump,
    Generate(u32),
    Load(Spot),
    Save(Spot),
    /// Zeitraffer an oder aus.
    Run(bool),
    /// Steht damit auch im Protokoll.
    Tell(String, bool, About),
    /// Ein Fehler nur fürs Protokoll: Als Meldung steht er jetzt nicht im Bild.
    Log(String),
    /// Fürs Protokoll der Bildzeiten.
    Event(&'static str),
}

/// Was die Regeln vom Rest des Spiels wissen müssen.
#[derive(Clone, Copy)]
pub struct View {
    /// Insel und Jahr im Bild.
    pub island: i64,
    pub seen: f64,
    /// Läuft der Zeitraffer?
    pub running: bool,
    pub now: Instant,
}

/// Der Ordner des Spielstands, im Spiel [`crate::saves::Folder`].
pub trait Disk {
    /// Sichert, ordnet und löscht dieses Spiel hier von selbst? Neben einem zweiten nie: Auf den Plätzen liegen dessen
    /// Welten.
    fn owned(&self) -> Result<(), String>;
    /// Legt den Ordner an, falls er fehlt.
    fn prepare(&self) -> Result<(), String>;
    /// Woran die Welt in dieser Datei zu erkennen ist. `None`: Es gibt keine.
    fn head(&self, spot: Spot) -> Option<Vec<u8>>;
    /// Liegt auf dem Platz etwas, und sei es keine Datei?
    fn taken(&self, slot: usize) -> bool;
    fn set_aside(&mut self) -> Result<Option<PathBuf>, String>;
    fn settle(&mut self, stash: &Path, to: Option<usize>) -> Settled;
    /// Legt weg, was gleich ersetzt oder gelöscht wird ([`crate::saves::laid`]). `false`: Es ging nicht.
    fn lay_by(&mut self, spot: Spot) -> bool;
    /// Insel, Jahr und Alter der Welt auf dem Platz.
    fn describe(&self, slot: usize) -> Option<(u32, f64, Option<SystemTime>)>;
    /// Hält den Rang der Plätze `mine` für den nächsten Start fest.
    fn rank(&mut self, order: &[(usize, bool)], mine: &[bool; PLACES]);
    fn remove(&mut self, slot: usize);
}

/// Wofür ein Platz gesucht wird.
#[derive(Clone, Copy, PartialEq)]
enum When {
    /// Der Spieler bleibt in der Welt im Bild.
    Stays,
    /// Sie springt oder weicht dieser.
    Leaves(Option<Way>),
    /// Das Spiel endet.
    Closes,
}

/// Hat der Spieler zu diesem Wunsch schon etwas gesagt?
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Nothing,
    /// Er gab eine Welt her.
    Gave,
    /// Es geht ohne Sicherung.
    Bare,
}

/// Wie in [`Disk::rank`].
type Rank = (Vec<(usize, bool)>, [bool; PLACES]);

#[derive(Clone, PartialEq)]
pub struct Worlds<D> {
    pub disk: D,
    /// Von vorn abzuarbeiten.
    pub todo: Vec<Do>,
    /// Ein Ablauf spielt (`--demo`, `--lapse`): Seine Welt braucht niemand wieder.
    scripted: bool,
    /// Der Sim-Thread ist tot: Auf Befehle kommt keine Antwort mehr.
    gone: bool,

    going: Option<Going>,
    /// Speicherbefehle ohne Antwort. Solange es welche gibt, beginnt sonst nichts.
    saving: VecDeque<Saving>,
    /// Das wartet auf eine Antwort, und weshalb sich gar nichts sichern lässt.
    asked: Option<(Wish, Option<String>)>,
    leaving: Leaving,
    /// Das Spiel endet: Dafür ist ein Platz mehr da.
    closing: bool,

    /// Seed der Sitzung; daraus folgt die nächste Insel. Laden ändert ihn nicht.
    seed: u32,
    /// Ist die gezeigte Welt ein Spielstand?
    from_file: bool,
    /// Begann die Sitzung mit einer weggelegten ([`crate::saves::laid`]), die sonst keine Datei hat? Die weicht vielleicht bald.
    pub from_laid: bool,
    here: Option<Stamp>,
    dabs: u32,
    /// Die Nummer der Welt im Bild ([`Left::line`]), und die höchste, die schon vergeben ist.
    line: u32,
    lines: u32,
    /// Hat ein Strich sie geformt oder ein F5 sie gespeichert? Auch schon, bevor sie hier ankam.
    built: bool,
    /// Traf sie seit der Ankunft ein Strich?
    shaped: bool,
    /// Und seit dem letzten Sprung?
    stirred: bool,
    /// So kam sie aus ihrem Seed.
    seeded: Option<Moment>,
    /// So hat sie der Spielstand, oder die Datei, mit der das Spiel begann.
    filed: Option<Moment>,
    own: Option<Own>,
    /// Seit wann (oder seit welchem Versuch) an ihr nichts hängt.
    since: Instant,

    /// Die Welten auf den Plätzen, die wichtigste zuerst.
    all: Vec<Left>,
    /// Der Weg, der mit dem nächsten Sprung oder Wechsel endet.
    last: Option<Way>,
    /// Diese gab der Spieler her. Sie bleibt liegen und im Menü, bis eine andere auf ihrem Platz geschrieben ist.
    given: Option<Way>,
    /// So viele Wege sind schon vergeben.
    ways: u32,
    /// So fand die Sitzung die Plätze vor, oder so beschrieb sie sie zuletzt. Liegt dort etwas anderes, rührt sie es nicht an.
    mine: [Option<Vec<u8>>; PLACES],
    /// Auf diesen liegt etwas, das nicht von ihr ist.
    blocked: [bool; PLACES],
    /// Dieser Rang steht in den Dateien.
    ranked: Option<Rank>,
    /// Die geformten Welten auf den Plätzen, auch die, zu denen kein Weg mehr führt, und zuletzt die im Spielstand. Davon lebt
    /// nur [`Worlds::catch`], damit das Netz nicht dieselben Lücken hat wie die Regeln.
    versions: [Option<Version>; PLACES + 1],

    /// Der Spielstand, wie ihn diese Sitzung zuletzt schrieb oder lud. `None`: Sie kennt ihn nicht.
    head: Option<Vec<u8>>,
    /// Und die Nummer der Welt darin: Nach jedem F9 ist es wieder dieselbe.
    save_line: Option<u32>,
    /// Ging die im Bild aus ihm hervor ([`Left::heir`])?
    heir: bool,
    /// Nur er hat eine Welt, aus der der Spieler ging.
    doubt: bool,
    /// So heißt der Spielstand, den das laufende F5 ersetzt, bis er seinen Platz hat.
    stash: Option<PathBuf>,
    /// Er darf fort sein, sagt der Spieler.
    forgoes: bool,

    /// Der Spieler will gerade keine Welt hergeben. Das gilt bis zum nächsten Strich.
    hushed: bool,
    /// Und für diese Welt gar nicht.
    declined: bool,
    /// Dass sie auch beim Beenden keinen Platz bekommt, hat er schon gelesen.
    warned: bool,
    /// Dass die automatische Sicherung scheitert, hat er schon gelesen.
    told: bool,
    /// Scheiterte das letzte Speichern?
    failing: bool,
    /// „Beenden“ blieb deshalb schon einmal offen. Das zweite schließt, bis ein Strich fällt oder ein Speichern gelingt.
    refused: bool,
    /// Ausgang des letzten beantworteten.
    wrote: bool,
}

impl<D: Disk> Worlds<D> {
    pub fn new(disk: D) -> Worlds<D> {
        Worlds {
            disk,
            todo: Vec::new(),
            scripted: false,
            gone: false,
            going: None,
            saving: VecDeque::new(),
            asked: None,
            leaving: Leaving::No,
            closing: false,
            seed: 0,
            from_file: false,
            from_laid: false,
            here: None,
            dabs: 0,
            line: 0,
            lines: 0,
            built: false,
            shaped: false,
            stirred: false,
            seeded: None,
            filed: None,
            own: None,
            since: Instant::now(),
            all: Vec::new(),
            last: None,
            given: None,
            ways: 0,
            mine: [const { None }; PLACES],
            blocked: [false; PLACES],
            ranked: None,
            versions: [None; PLACES + 1],
            head: None,
            save_line: None,
            heir: false,
            doubt: false,
            stash: None,
            forgoes: false,
            hushed: false,
            declined: false,
            warned: false,
            told: false,
            failing: false,
            refused: false,
            wrote: false,
        }
    }

    /// Die Sitzung beginnt mit der Insel zu diesem Seed. `file`: stattdessen mit einer Datei, `Some(true)` = dem
    /// Spielstand. `found`: was von früheren auf den Plätzen liegt, die wichtigste zuerst, und ob ein Strich sie formte.
    pub fn begin(&mut self, seed: u32, file: Option<bool>, scripted: bool, found: &[(usize, bool)]) {
        (self.seed, self.from_file, self.scripted) = (seed, file.is_some(), scripted);
        self.head = self.disk.head(Spot::Save).filter(|_| file == Some(true));
        // Auch eine Datei, die nichts mehr zählt, darf weichen.
        self.mine = std::array::from_fn(|slot| self.disk.head(Spot::Place(slot)));
        for slot in (0..PLACES).filter(|slot| self.mine[*slot].is_some()).collect::<Vec<_>>() {
            // Ob sie zu Recht nichts zählt, weiß nach einem Absturz niemand.
            self.lines += 1;
            self.versions[slot] = Some(self.new_version(self.lines));
        }
        for &(slot, built) in found {
            let left = self.lying(slot, if built { Worth::Built } else { Worth::Aged });
            self.all.push(left);
        }
        self.look();
    }

    /// Eine Welt, die auf diesem Platz lag, bevor diese Sitzung sie kannte.
    fn lying(&mut self, slot: usize, worth: Worth) -> Left {
        let world = self.disk.describe(slot);
        let world = world.map(|(island, year, at)| World { island: island.into(), year, from_file: false, at });
        self.lines += 1;
        let line = self.lines;
        self.versions[slot] = (worth == Worth::Built).then(|| self.new_version(line));
        Left { way: self.new_way(), slot, worth, world, line, past: false, filed: false, heir: false }
    }

    fn new_version(&mut self, line: u32) -> Version {
        self.lines += 1;
        Version { line, count: self.lines }
    }

    fn new_way(&mut self) -> Way {
        self.ways += 1;
        Way(self.ways)
    }

    // --- Auskunft ----------------------------------------------------------------------

    pub fn jump(&self) -> Option<Jump> {
        let going = self.going.as_ref()?;
        let Wish::Jump(years) = going.wish else { return None };
        let bare = going.stage == Stage::Sent && going.kept.is_none() && !going.trusts;
        Some(Jump { from: going.from, years, cancelled: going.cancelled, bare, struck: going.struck })
    }

    /// Dieser Wechsel läuft.
    pub fn change(&self) -> Option<Wish> {
        self.going.as_ref().map(|going| going.wish).filter(|wish| !wish.leaps())
    }

    /// Entsteht in der Simulation gerade eine andere Welt? Solange die im Bild erst gesichert wird, läuft sie weiter.
    pub fn coming(&self) -> bool {
        self.change().is_some() && self.sent()
    }

    /// Kein Zeitsprung und kein Weltwechsel?
    pub fn free(&self) -> bool {
        self.going.is_none()
    }

    pub fn gone(&self) -> bool {
        self.gone
    }

    /// Weshalb die Welt gerade nichts annimmt, weder Hiebe noch Start oder Halt der Zeit.
    pub fn closed(&self) -> Option<&'static str> {
        match self.change() {
            _ if self.gone => Some("Die Simulation ist ausgefallen, das geht nicht mehr"),
            Some(Wish::Island(_)) => Some("Die neue Insel entsteht noch"),
            Some(Wish::Load) => Some("Der Spielstand lädt noch"),
            Some(_) => Some("Die andere Welt lädt noch"),
            None => None,
        }
    }

    /// Weshalb sie gerade nicht gespeichert werden kann.
    fn obstacle(&self) -> Option<&'static str> {
        self.closed().or(self.going.as_ref().map(|_| "Der Zeitsprung läuft noch"))
    }

    /// Weshalb sie gerade weder springt noch einer anderen weicht.
    fn fixed(&self) -> Option<&'static str> {
        self.obstacle().or(self.leaving().then_some("Das Spiel speichert und endet dann"))
    }

    /// „Beenden“ ist bestätigt und noch nicht gescheitert: Ein Hieb käme jetzt ungewollt in die Datei.
    pub fn leaving(&self) -> bool {
        self.leaving != Leaving::No
    }

    /// So viel Zeit verging für die nächste Sicherung.
    #[cfg(test)]
    pub fn pass(&mut self, time: Duration) {
        self.since = self.since.checked_sub(time).unwrap();
    }

    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// Ist die gezeigte Welt ein Spielstand?
    pub fn loaded(&self) -> bool {
        self.from_file
    }

    fn year(&self) -> f64 {
        self.here.map_or(0.0, |here| here.year)
    }

    fn moment(&self) -> Moment {
        Moment { state: self.here.map_or(0, |here| here.state), dabs: self.dabs }
    }

    /// Was an der Welt im Bild hängt.
    fn worth(&self) -> Worth {
        match self.seeded == Some(self.moment()) {
            _ if self.built => Worth::Built,
            true => Worth::Fresh,
            false => Worth::Aged,
        }
    }

    /// Hat der Spielstand, oder die Datei vom Anfang, genau die Welt im Bild?
    fn filed(&self) -> bool {
        self.filed == Some(self.moment())
    }

    /// Bringt F9 sie? Die Datei, mit der das Spiel begann, bringt es nicht.
    fn reloads(&self) -> bool {
        self.save_line == Some(self.line) && self.filed()
    }

    /// Steht sie so in keiner Datei? Was noch schreibt, zählt nicht: Vielleicht scheitert es.
    fn unsaved(&self) -> bool {
        let at = Some(self.moment());
        self.here.is_some() && self.filed != at && self.seeded != at && self.own.map(|own| own.at) != at
    }

    fn left(&self, way: Way) -> Option<Left> {
        self.all.iter().copied().find(|l| l.way == way)
    }

    fn entry(&self, left: &Left) -> Entry {
        let at = left.world.and_then(|w| w.at);
        let ends = match self.last == Some(left.way) && !left.survives(self.line, self.shaped) {
            true if left.past => Ends::Quitting,
            true => Ends::Leaving,
            false => Ends::Never,
        };
        Entry { way: left.way, name: left.label(self.line, self.year()), at, ends }
    }

    /// Die Wege zurück im Menü. Die zuletzt gesicherte Welt steht oben.
    pub fn ways(&self) -> Vec<Entry> {
        entries(self.all.iter().map(|l| self.entry(l)))
    }

    /// Geht ohne F5 verloren, was seitdem geschah? Weil dieses Spiel nichts sichert, es zuletzt nicht gelang, oder kein Platz
    /// frei ist.
    pub fn unguarded(&self) -> bool {
        !self.scripted
            && (self.disk.owned().is_err()
                || self.failing
                || self.worth() > Worth::Fresh && self.room(self.worth(), When::Closes).is_none())
    }

    // --- Plätze ------------------------------------------------------------------------

    /// Vor jedem Schreiben, Datieren und Löschen: Ein zweites Spiel oder der Mensch kann den Spielstand und die Sicherungen
    /// inzwischen ersetzt, gelöscht oder auf einen freien Platz etwas gelegt haben.
    fn look(&mut self) {
        if self.differs() {
            // Was dieselbe Welt noch hat, ist jetzt vielleicht die einzige Datei. Das steht darin, bevor sonst etwas geschieht.
            self.rank();
        }
    }

    /// Ist im Ordner etwas anders, als es die Sitzung verließ? Was dort nicht mehr ihres ist, vergisst sie.
    fn differs(&mut self) -> bool {
        let mut differs = false;
        for slot in 0..PLACES {
            if self.writes(Spot::Place(slot)) {
                continue;
            }
            if self.mine[slot].is_some() && self.disk.head(Spot::Place(slot)) != self.mine[slot] {
                self.mine[slot] = None;
                self.forget(slot);
                // Vielleicht hatte der Spielstand diese Welt auch. Dann hat sie jetzt nur noch er.
                (self.doubt, differs) = (true, true);
            }
            self.blocked[slot] = self.mine[slot].is_none() && self.disk.taken(slot);
        }
        if !self.writes(Spot::Save) && self.head.is_some() && self.disk.head(Spot::Save) != self.head {
            self.lose_save();
            differs = true;
        }
        differs
    }

    /// Schreibt die Simulation gerade dorthin? Dann liegt dort vielleicht schon das Neue.
    fn writes(&self, spot: Spot) -> bool {
        self.saving.iter().any(|s| match s {
            Saving::Game { .. } => spot == Spot::Save,
            Saving::Place { slot, .. } => spot == Spot::Place(*slot),
        })
    }

    /// Der Spielstand, den diese Sitzung kannte, ist fort oder nicht zu laden. Was nur er hatte, steht in keiner Datei.
    fn lose_save(&mut self) {
        if self.save_line == Some(self.line) {
            self.filed = None;
        }
        self.going.iter_mut().for_each(|going| going.trusts = false);
        (self.head, self.save_line, self.doubt, self.versions[PLACES]) = (None, None, false, None);
        self.unfile();
    }

    /// Keine Sicherung ist mehr überflüssig, weil der Spielstand sie auch hätte.
    fn unfile(&mut self) {
        let kept = self.going.iter_mut().filter_map(|going| going.kept.as_mut());
        self.all.iter_mut().chain(kept).for_each(|l| l.filed = false);
    }

    /// Diese Welten halten ihren Platz, wenn `wish` geschieht: jede geformte außer der, in die es geht, und außer der, deren
    /// Weg damit endet. Bleibt der Spieler, wo er ist, gilt auch der noch. Was er hergab, hält keinen, und eine Insel, die
    /// ihr Seed jederzeit wieder macht, auch nicht.
    fn lasting(&self, wish: Wish) -> impl Iterator<Item = &Left> {
        let stays = matches!(wish, Wish::Keep | Wish::Save);
        self.all.iter().filter(move |l| {
            let last = self.last == Some(l.way) && l.worth > Worth::Fresh;
            let saved = wish == Wish::Load && l.filed && Some(l.line) == self.save_line;
            let holds =
                if last && !stays { l.survives(self.line, self.shaped) } else { last || l.worth == Worth::Built };
            holds && !saved && wish.to() != Some(l.way) && self.given != Some(l.way)
        })
    }

    /// Fehlt für `wish` ein Platz? Sprung und Wechsel brauchen zwei, für davor und danach oder für beide Welten.
    fn crowded(&self, wish: Wish) -> bool {
        let given = self.given.and_then(|way| self.left(way)).map(|l| l.slot);
        let own = self.own.map(|own| own.slot);
        // Der Platz fürs Beenden zählt mit, wenn die Welt im Bild ihn schon hat oder bekommt.
        let extra = usize::from([own, given].contains(&Some(RESERVE)));
        let needs = match wish {
            Wish::Keep if own.or(given).is_some() => return false,
            Wish::Keep => 1,
            Wish::Save => 1 - usize::from(given == Some(RESERVE)),
            _ => 2 - extra,
        };
        let holds = |slot: &usize| self.blocked[*slot] || self.lasting(wish).any(|l| l.slot == *slot);
        (0..SLOTS).filter(holds).count() + needs > SLOTS
    }

    /// Hierhin darf eine Welt, die noch keinen Platz hat. Von selbst weicht nur eine, auf der bloß Zeit verging, die
    /// unwichtigste zuerst, und die, deren Weg noch gilt, erst wenn der Spieler geht. Eine geformte weicht, wenn er sie
    /// hergab. Endet das Spiel, kommen der Platz dafür dazu und zuletzt der Stand vor dem letzten Sprung.
    fn vacant(&self, worth: Worth, when: When) -> Option<usize> {
        let free = |slot: &usize| {
            // Hat der Spielstand dieselbe Fassung, ist ihr Platz frei.
            let own = self.own.is_some_and(|own| own.slot == *slot && Some(own.at) != self.filed);
            !own && !self.blocked[*slot] && self.all.iter().all(|l| l.slot != *slot)
        };
        let to = if let When::Leaves(to) = when { to } else { None };
        let yields = |l: &&Left| {
            let promised = when == When::Stays && self.last == Some(l.way) && l.worth > Worth::Fresh;
            l.worth < Worth::Built && l.worth <= worth && !promised && Some(l.way) != to
        };
        let slot = |l: Left| l.slot;
        let given = self.given.filter(|way| worth == Worth::Built && Some(*way) != to).and_then(|way| self.left(way));
        let past = || self.last.and_then(|way| self.left(way)).filter(|l| l.past);
        (0..SLOTS)
            .find(free)
            .or_else(|| self.all.iter().rfind(yields).copied().map(slot))
            .or(given.map(slot))
            .or_else(|| (when == When::Closes && free(&RESERVE)).then_some(RESERVE))
            .or_else(|| past().filter(|_| when == When::Closes).map(slot))
    }

    /// Und hierhin die im Bild: zuerst auf den Platz mit ihrer vorigen Fassung.
    fn room(&self, worth: Worth, when: When) -> Option<usize> {
        let place = |s: &Saving| if let Saving::Place { slot, .. } = s { Some(*slot) } else { None };
        let own = self.saving.iter().rev().find_map(place).or(self.own.map(|own| own.slot));
        own.or_else(|| self.vacant(worth, when))
    }

    /// Auf diesem Platz liegt jetzt etwas Neues.
    fn wrote_to(&mut self, slot: usize) {
        (self.mine[slot], self.blocked[slot]) = (self.disk.head(Spot::Place(slot)), false);
        self.forget(slot);
    }

    /// Und zwar die Welt im Bild.
    fn wrote_own(&mut self, own: Own) {
        let version = (own.worth == Worth::Built).then(|| self.version(own.at));
        self.wrote_to(own.slot);
        // Vielleicht nahm sie schon jemand fort.
        let version = version.filter(|_| self.mine[own.slot].is_some());
        (self.own, self.versions[own.slot]) = (Some(own), version);
    }

    /// Die Fassung der Welt im Bild, wie sie da steht. Hat sie so schon eine Datei, ist es deren.
    fn version(&mut self, at: Moment) -> Version {
        let own = self.own.filter(|own| own.at == at).and_then(|own| self.versions[own.slot]);
        let saved = self.versions[PLACES].filter(|_| self.filed == Some(at));
        own.or(saved).filter(|v| v.line == self.line).unwrap_or_else(|| self.new_version(self.line))
    }

    /// Das Netz unter allen Regeln: Gleich ersetzt oder löscht das Spiel diese Datei. Hat keine andere dieselbe Welt mindestens
    /// so neu, legt es sie weg. Was der Spieler hergab, ersetzt auch eine neuere Fassung nicht: Die ist vielleicht ein
    /// anderer Versuch. Welche weichen darf, entscheidet es hier nicht. Die Fassung bleibt stehen, bis es geschehen ist:
    /// Scheitert das Schreiben, liegt die Datei noch da. Schreibt die Simulation schon dorthin, war das hier schon.
    fn catch(&mut self, spot: Spot) {
        let of = |k: usize| if k < PLACES { Spot::Place(k) } else { Spot::Save };
        let on = if let Spot::Place(slot) = spot { slot } else { PLACES };
        let Some(old) = self.versions[on].filter(|_| !self.writes(spot)) else { return };
        // Auf eine, die gerade selbst ersetzt wird, ist kein Verlass.
        let stays = |k: &usize| *k != on && !self.writes(of(*k));
        let given = self.given.and_then(|way| self.left(way)).is_some_and(|l| l.slot == on);
        let has = |new: Version| new == old || !given && new.line == old.line && new.count > old.count;
        // Nach einem Absturz weiß es nur die Datei selbst, dass dort der Spielstand noch einmal liegt.
        let twice = || stays(&PLACES) && self.disk.head(spot) == self.disk.head(Spot::Save);
        if !(0..=PLACES).filter(stays).filter_map(|k| self.versions[k]).any(has) && !twice() {
            self.lay_by(spot);
        }
    }

    fn lay_by(&mut self, spot: Spot) {
        if self.disk.owned().is_ok() {
            let what = if self.disk.lay_by(spot) { "Welt weggelegt" } else { "Welt nicht weggelegt" };
            self.todo.push(Do::Event(what));
        }
    }

    /// Was dort lag, ist fort.
    fn forget(&mut self, slot: usize) {
        self.versions[slot] = None;
        self.own.take_if(|own| own.slot == slot);
        self.going.iter_mut().for_each(|going| _ = going.kept.take_if(|l| l.slot == slot));
        if let Some(k) = self.all.iter().position(|l| l.slot == slot) {
            self.take(k);
        }
    }

    fn take(&mut self, k: usize) -> Left {
        let left = self.all.remove(k);
        self.last.take_if(|way| *way == left.way);
        self.given.take_if(|way| *way == left.way);
        left
    }

    /// Der Spieler verlässt die Welt im Bild, oder sie springt; `to` ist die Nummer der nächsten. `kept`: ihre Sicherung.
    /// `again`: F9 bringt genau sie noch einmal. Liefert, wann der Weg dorthin nach einem Wechsel endet, solange der Spieler
    /// in der nächsten nur schaut.
    fn part(&mut self, kept: Option<Left>, to: u32, again: bool) -> Option<Ends> {
        let last = self.last.and_then(|way| self.all.iter().position(|l| l.way == way));
        let Some(left) = kept else {
            // Sie ging ohne Sicherung: Vor ihren letzten Sprung führt der Weg weiter. Aus dem Stand davor ging die nächste
            // auch dann nicht hervor, wenn sie dieselbe Nummer hat.
            if let Some(k) = last.filter(|k| !again && self.all[*k].worth == Worth::Built) {
                (self.all[k].past, self.last) = (false, None);
            }
            return None;
        };
        self.last = None;
        if let Some(k) = last.filter(|k| !self.all[*k].survives(self.line, self.shaped)) {
            self.take(k);
        }
        // Zweimal derselbe Stand braucht nur einen Platz.
        self.all.retain(|l| !(l.filed && left.filed && l.line == left.line));
        let ends = left.worth < Worth::Built || left.past || left.line == to;
        self.last = ends.then_some(left.way);
        self.all.insert(0, left);
        Some(if left.survives(to, false) { Ends::Never } else { Ends::Leaving })
    }

    /// Die Plätze, deren Welten nach dieser Sitzung zählen, die wichtigste zuerst, und ob sie geformt sind. Alle bietet der
    /// nächste Start an. Erst die im Bild, soweit der Spielstand sie nicht hat, dann die anderen. Geformte gehen allen vor, auf
    /// denen nur Zeit verging. Steht die im Bild auf ihrem Platz oder im Spielstand, zählt ihr Stand vor dem letzten Sprung
    /// nicht mehr, außer es geht gerade dorthin zurück.
    fn order(&self) -> Vec<(usize, bool)> {
        let own = self.own.filter(|own| own.worth > Worth::Fresh && Some(own.at) != self.filed);
        let kept = self.going.as_ref().and_then(|going| going.kept).filter(Left::counts);
        let own = own.map(|own| (own.slot, own.worth)).or(kept.map(|l| (l.slot, l.worth)));
        let to = self.going.as_ref().and_then(|going| going.wish.to());
        let counts = |l: &&Left| {
            // Fiel die Simulation aus, dann vielleicht gerade auf dem Weg dorthin.
            let past = l.past && (own.is_some() || self.reloads()) && to != Some(l.way) && !self.gone;
            l.counts() && !past && own.is_none_or(|(slot, _)| slot != l.slot)
        };
        let all = own.into_iter().chain(self.all.iter().filter(counts).map(|l| (l.slot, l.worth)));
        let mut all: Vec<_> = all.map(|(slot, worth)| (slot, worth == Worth::Built)).collect();
        all.sort_by_key(|(_, built)| !built);
        all
    }

    /// Die Plätze dieser Sitzung, auf die gerade keine Sicherung schreibt.
    fn still(&self) -> [bool; PLACES] {
        std::array::from_fn(|slot| self.mine[slot].is_some() && !self.writes(Spot::Place(slot)))
    }

    /// Nach jeder Änderung an den Plätzen.
    fn rank(&mut self) {
        if self.scripted || self.disk.owned().is_err() {
            return;
        }
        if self.ranked.as_ref() == Some(&(self.order(), self.still())) {
            return;
        }
        self.differs();
        // Öffnet jede Datei. Ruckelt das Bild davon, steht hier die Ursache.
        self.todo.push(Do::Event("Rang der Sicherungen"));
        let (order, still) = (self.order(), self.still());
        self.disk.rank(&order, &still);
        self.ranked = Some((order, still));
    }

    // --- Was der Spieler tut -------------------------------------------------------------

    fn tell(&mut self, text: impl Into<String>, error: bool) {
        self.todo.push(Do::Tell(text.into(), error, About::Event));
    }

    /// Steht dem etwas im Weg? Dann sagt es das Spiel.
    fn hindered(&mut self, by: Option<&'static str>) -> bool {
        let Some(what) = by else { return self.here.is_none() };
        self.tell(what, false);
        true
    }

    /// Hiebe gehen an die Welt im Bild. Die Simulation meldet sie erst später, für ihre Datei zählen sie schon jetzt.
    pub fn touch(&mut self) {
        self.dabs += 1;
        (self.built, self.shaped, self.stirred, self.hushed, self.refused) = (true, true, true, false, false);
        if let Some(going) = self.going.as_mut().filter(|going| going.stage != Stage::Held) {
            going.struck = true;
        }
    }

    /// Springen oder in eine andere Welt.
    pub fn go(&mut self, wish: Wish, v: &View) {
        if self.hindered(self.fixed()) {
            return;
        }
        self.asked = None;
        if self.saving.is_empty() {
            return self.depart(wish, Said::Nothing, v);
        }
        self.going = Some(self.off(wish, Stage::Held, v));
    }

    fn off(&self, wish: Wish, stage: Stage, v: &View) -> Going {
        Going {
            wish,
            stage,
            running: v.running,
            from: self.year(),
            cancelled: false,
            struck: false,
            kept: None,
            trusts: false,
            unsaved: None,
            back: None,
            from_file: false,
            met: false,
        }
    }

    /// Es kann losgehen, und nichts schreibt mehr. Erst sichern, sonst bleibt die Welt im Bild.
    fn depart(&mut self, wish: Wish, said: Said, v: &View) {
        self.look();
        let missing = match wish {
            Wish::Rewind(way) if self.left(way).is_none() => {
                Some(("Zu dieser Welt führt kein Weg mehr. Die im Bild bleibt", true))
            }
            Wish::Load if self.disk.head(Spot::Save).is_none() => {
                Some(("Noch kein Spielstand. Erst speichern (F5)", false))
            }
            _ => None,
        };
        if let Some((why, error)) = missing {
            // Was er dafür hergab, behält er.
            self.given = None;
            return self.tell(why, error);
        }
        let (worth, trusts) = (self.worth(), self.reloads());
        let guarded = self.disk.owned().and_then(|()| self.disk.prepare());
        // An ihr hängt etwas, das kein F9 bringt, und der Spieler hat sie nicht hergegeben.
        let precious = worth == Worth::Built && !trusts && said != Said::Bare && !self.scripted;
        let crowded = worth == Worth::Built && said == Said::Nothing && self.crowded(wish);
        // Wer eine Insel verlässt, die weniger zählt als die, zu der der letzte Weg führt, braucht keinen zurück. Vor einen
        // Sprung will er immer zurück. Und F9 auf den Stand, der im Bild ist, ändert nichts.
        let better = self.last.and_then(|way| self.left(way)).is_some_and(|l| l.worth > worth);
        let keeps = said != Said::Bare && (wish.leaps() || !better) && !(trusts && (crowded || wish == Wish::Load));
        let slot = self.room(worth, When::Leaves(wish.to())).filter(|_| keeps && guarded.is_ok());
        match &guarded {
            Err(e) if precious && wish.leaps() => return self.asked = Some((wish, Some(e.clone()))),
            // Eine geformte Welt geht nur, wenn eine Datei genau diesen Stand hat.
            Err(e) if precious && !self.filed() => {
                // Vor dem Laden nicht: Das F5 ersetzte den Spielstand, den der Spieler gerade holen will.
                let first = if wish == Wish::Load { "" } else { ", erst anhalten und speichern (F5)" };
                return self.tell(format!("{e}. Diese Welt bleibt{first}"), true);
            }
            Ok(()) if precious && (crowded || slot.is_none()) => return self.asked = Some((wish, None)),
            _ => {}
        }
        // Eine neue Insel läuft im Tempo der alten weiter, eine geladene Welt steht.
        if matches!(wish, Wish::Load | Wish::Rewind(_)) {
            self.todo.push(Do::Run(false));
        }
        let mut going = self.off(wish, Stage::Saving, v);
        if let Some(slot) = slot {
            self.going = Some(going);
            return self.write_to(slot);
        }
        going.trusts = trusts && wish != Wish::Load;
        if !going.trusts && !self.scripted && said != Said::Bare {
            going.unsaved = guarded.err();
        }
        self.going = Some(going);
        self.send_off();
    }

    /// Die Welt im Bild ist gesichert, oder sie braucht es nicht.
    fn send_off(&mut self) {
        let from = self.year();
        // Seit der Entscheidung kann dort etwas anderes liegen.
        self.look();
        if self.change() == Some(Wish::Load) {
            self.head = self.disk.head(Spot::Save);
        }
        let Some(going) = &mut self.going else { return };
        (going.stage, going.from) = (Stage::Sent, from);
        let what = match going.wish {
            Wish::Jump(years) => Do::Jump(years),
            Wish::Island(seed) => Do::Generate(seed),
            Wish::Rewind(way) => match self.all.iter().find(|l| l.way == way) {
                Some(l) => Do::Load(Spot::Place(l.slot)),
                None => return self.stay("Zu dieser Welt führt kein Weg mehr".into()),
            },
            Wish::Load | Wish::Keep | Wish::Save => Do::Load(Spot::Save),
        };
        self.todo.push(what);
    }

    /// Dieser Sprung oder Wechsel kam nicht. Hatte er den Zeitraffer angehalten, läuft der weiter.
    fn resume(&mut self, going: &Going) {
        if going.running && going.stage != Stage::Held && matches!(going.wish, Wish::Load | Wish::Rewind(_)) {
            self.todo.push(Do::Run(true));
        }
    }

    fn stay(&mut self, e: String) {
        self.given = None;
        if let Some(going) = self.going.take() {
            self.resume(&going);
        }
        self.tell(format!("{}. Diese Welt bleibt", e.trim_end_matches('.')), true);
    }

    pub fn cancel_jump(&mut self) {
        let Some(going) = self.going.as_mut().filter(|going| going.wish.leaps()) else { return };
        if going.stage == Stage::Sent {
            going.cancelled = true;
            self.todo.push(Do::CancelJump);
        } else {
            self.call_off();
        }
    }

    /// Der Sprung oder Wechsel, der noch nicht unterwegs ist, fällt aus. Was der Spieler für ihn hergab, behält er. Was für
    /// die Welt im Bild weicht, gilt weiter.
    fn call_off(&mut self) {
        let Some(going) = self.going.take_if(|going| going.stage != Stage::Sent) else { return };
        if going.stage == Stage::Saving {
            self.given = None;
        }
        self.resume(&going);
    }

    /// F5.
    pub fn save(&mut self, v: &View) {
        if !self.hindered(self.obstacle()) {
            self.asked = None;
            self.store(v);
        }
    }

    /// Schickt F5 ab, beim Beenden auch mitten in einem Zeitsprung: Dort holt [`sim::WorldSource::quit`] es nach. `false`: Es
    /// ging nicht, oder der Spieler hat erst zu antworten.
    fn store(&mut self, v: &View) -> bool {
        self.look();
        // Einen Spielstand, den die Sitzung nicht kennt, oder der als einziger eine Welt hat, hebt es erst auf.
        let unknown = (self.head.is_none() || self.doubt || self.lone()) && !self.writes(Spot::Save);
        let strange = unknown && self.disk.head(Spot::Save).is_some();
        let forgoes = std::mem::take(&mut self.forgoes);
        if strange && !forgoes && !self.closing && self.disk.owned().is_ok() && self.crowded(Wish::Save) {
            self.asked = Some((Wish::Save, None));
            return false;
        }
        let ready = self.disk.prepare();
        if strange && !forgoes {
            // Wo das Dateisystem keinen zweiten Namen kennt, kopiert es 100 MB. Ruckelt das Bild davon, steht hier die Ursache.
            self.todo.push(Do::Event("Spielstand aufheben"));
        }
        match ready.and_then(|()| if strange && !forgoes { self.disk.set_aside() } else { Ok(None) }) {
            Ok(stash) => self.stash = stash.or(self.stash.take()),
            Err(e) => {
                self.given = None;
                self.tell(e, true);
                return false;
            }
        }
        if strange && forgoes {
            self.lay_by(Spot::Save);
        } else if !strange && self.save_line != Some(self.line) {
            // Dieselbe Welt bekommt nur ihre neue Fassung.
            self.catch(Spot::Save);
        }
        // Es ersetzt die Datei, in der sie auch stehen. Gleich wie es ausgeht: Lieber liegt eine Welt doppelt da, und das
        // muss ihr Rang schon vorher sagen.
        self.unfile();
        self.rank();
        (self.built, self.seeded) = (true, None);
        self.saving.push_back(Saving::Game { seen: v.seen, at: self.moment() });
        self.todo.push(Do::Save(Spot::Save));
        true
    }

    /// Steht im Spielstand eine andere Welt als die im Bild, und keine Sicherung ging daraus hervor? Eine ältere Fassung und
    /// ein anderer Versuch haben nicht, was dort steht, und eine hergegebene ist bald fort.
    fn lone(&self) -> bool {
        let goes = |l: &Left| self.given == Some(l.way) || self.writes(Spot::Place(l.slot));
        let heir = |l: &Left| l.heir && Some(l.line) == self.save_line && !goes(l);
        self.save_line.is_some_and(|line| line != self.line) && !self.all.iter().any(heir)
    }

    /// Die Frage, die auf eine Antwort wartet.
    pub fn choice(&self) -> Option<Choice> {
        let (wish, unguarded) = self.asked.as_ref()?;
        if let Some(why) = unguarded {
            let why = why.trim_end_matches('.');
            return Some(Choice {
                title: "Ohne Weg zurück springen?",
                text: format!("{why}. Die Welt davor bleibt nur, wenn du erst anhältst und sie speicherst (F5)."),
                rows: vec![("Springen".into(), Yield::Shown)],
            });
        }
        let (why, shown) = match wish {
            Wish::Jump(_) => ("Für den Weg zurück vor den Sprung fehlt einer", "Keine, ohne Weg zurück springen"),
            Wish::Keep => ("Für die Welt im Bild fehlt einer", "Keine, die im Bild hält nur F5 fest"),
            Wish::Save => ("Für den Spielstand davor fehlt einer", "Keine, der Spielstand davor ist dann fort"),
            _ => ("Für diesen Wechsel fehlt einer", "Die im Bild"),
        };
        let full = (0..SLOTS).all(|slot| self.blocked[slot] || self.all.iter().any(|l| l.slot == slot));
        let places = if full {
            // Der siebte steht nur in der Liste, wenn auf ihm etwas liegt.
            let all = SLOTS + usize::from(self.all.iter().any(|l| l.slot == RESERVE));
            format!("Alle {all} Plätze für Sicherungen sind belegt.")
        } else {
            format!("Die {SLOTS} Plätze für Sicherungen reichen nicht, für davor und danach braucht es je einen.")
        };
        let rivals = entries(self.lasting(*wish).map(|l| self.entry(l)));
        Some(Choice {
            title: "Welche Welt darf weichen?",
            text: format!("{places} {why}. Was hier weicht, ist fort."),
            rows: rivals
                .into_iter()
                .map(|entry| (entry.name, Yield::World(entry.way)))
                .chain([(shown.into(), Yield::Shown)])
                .collect(),
        })
    }

    pub fn answer(&mut self, what: Yield, v: &View) {
        let Some((wish, _)) = self.asked.take() else { return };
        if self.hindered(self.obstacle()) {
            return;
        }
        let said = match what {
            Yield::World(way) => {
                let Some(name) = self.named(way) else {
                    // Ihre Datei nahm jemand, seit die Frage im Bild steht.
                    return self.tell("Zu dieser Welt führt kein Weg mehr. Bitte noch einmal", true);
                };
                // Danach soll er auch erfahren, wenn nichts daraus wurde.
                (self.given, self.told) = (Some(way), false);
                self.tell(format!("„{name}“ weicht, sobald die andere Welt gesichert ist"), false);
                Said::Gave
            }
            Yield::Shown if wish == Wish::Keep => {
                self.declined = true;
                return self.says_unkept();
            }
            Yield::Shown => Said::Bare,
            Yield::Nothing => {
                (self.hushed, self.leaving) = (true, Leaving::No);
                if wish == Wish::Keep {
                    self.says_unkept();
                }
                return;
            }
        };
        match wish {
            Wish::Keep if self.unsaved() => _ = self.write(v),
            Wish::Keep => {}
            Wish::Save => {
                self.forgoes = said == Said::Bare;
                // Wollte er damit beenden, geht es dort weiter ([`Worlds::exit`]).
                if !self.leaving() {
                    self.store(v);
                }
            }
            _ => self.depart(wish, said, v),
        }
    }

    /// Die Welt im Bild bekommt keinen Platz.
    fn says_unkept(&mut self) {
        let what = if self.room(Worth::Built, When::Closes).is_some() {
            "Von selbst sichert das Spiel diese Welt erst beim Beenden. Bis dahin hält sie nur F5 fest"
        } else {
            "Diese Welt bekommt keinen Platz, auch beim Beenden nicht. Fest hält sie nur F5"
        };
        self.tell(what, true);
    }

    /// So steht diese Welt im Menü.
    fn named(&self, way: Way) -> Option<String> {
        let ways = self.ways();
        let k = ways.iter().position(|entry| entry.way == way)?;
        let [name, age] = &crate::ui::format::worlds(&ways)[k];
        Some(if age.is_empty() { name.clone() } else { format!("{name} ({age})") })
    }

    // --- Was von selbst geschieht ----------------------------------------------------------

    /// In jedem Bild: Sichert eine veränderte Welt, sobald der Pinsel ruht (`calm`), oder fragt, welche ihr weicht. Hat sie
    /// auch beim Beenden keinen Platz, und es fragt nicht, sagt es das gleich und einmal: Das Dock fragt später nicht mehr.
    pub fn tick(&mut self, calm: bool, v: &View) {
        self.rank();
        let busy = self.asked.is_some() || self.change().is_some() || !self.saving.is_empty() || self.leaving();
        if busy || self.gone || self.scripted || self.here.is_none() || self.disk.owned().is_err() {
            return;
        }
        let calm = calm && self.free();
        let due = calm && self.unsaved() && v.now.duration_since(self.since) >= AUTOSAVE;
        let homeless = self.room(Worth::Built, When::Closes).is_none();
        let warned = std::mem::replace(&mut self.warned, homeless);
        if calm && self.wants_room(due) {
            return self.asked = Some((Wish::Keep, None));
        }
        if homeless && !warned {
            self.says_unkept();
        }
        if due {
            self.write(v);
        }
    }

    /// Ist zu fragen, welche Welt für die im Bild weicht? Sobald ein Strich sie geformt hat, nicht gleich nach einem Sprung:
    /// Eben hat der Spieler vielleicht für den gewählt, und an ihr hängt nur die Zeit. Dann erst, wenn eine Sicherung fällig
    /// ist, und nach einer gescheiterten auch.
    ///
    /// Ist auch der Platz fürs Beenden belegt, fragt es, bevor er etwas formt: Sonst wäre das im Dock ohne ein Wort fort.
    fn wants_room(&self, due: bool) -> bool {
        if self.hushed || self.declined || self.own.is_some() || self.given.is_some() {
            return false;
        }
        if self.worth() == Worth::Built && self.unsaved() {
            return (self.stirred && !self.failing || due) && self.crowded(Wish::Keep);
        }
        !self.filed() && self.vacant(Worth::Built, When::Closes).is_none()
    }

    /// Schreibt die Welt im Bild auf ihren Platz. `false`: Es ist keiner frei, oder es ging nicht.
    fn write(&mut self, v: &View) -> bool {
        self.since = v.now;
        if self.scripted || self.disk.owned().is_err() {
            return false;
        }
        if let Err(e) = self.disk.prepare() {
            self.write_failed(e);
            return false;
        }
        self.look();
        let when = if self.closing { When::Closes } else { When::Stays };
        let Some(slot) = self.room(self.worth(), when) else { return false };
        self.todo.push(Do::Event("Automatische Sicherung"));
        self.write_to(slot);
        true
    }

    fn write_to(&mut self, slot: usize) {
        // Auf ihrem eigenen Platz ersetzt sie nur, woraus sie hervorging.
        if self.own.is_none_or(|own| own.slot != slot) {
            self.catch(Spot::Place(slot));
        }
        self.saving.push_back(Saving::Place { slot, worth: self.worth(), at: self.moment() });
        self.todo.push(Do::Save(Spot::Place(slot)));
    }

    fn write_failed(&mut self, e: String) {
        self.failing = true;
        let e = e.trim_end_matches('.');
        // Ein F5, das noch schreibt, kann es gutmachen.
        if matches!(self.leaving, Leaving::Waiting(false) | Leaving::Saving) && !self.writes(Spot::Save) {
            self.refuse();
            self.tell(format!("Die Welt lässt sich nicht sichern: {e}. Das Spiel bleibt offen"), true);
        } else if !std::mem::replace(&mut self.told, true) {
            self.tell(format!("Automatische Sicherung gescheitert: {e}"), true);
        } else {
            self.todo.push(Do::Log(e.into()));
        }
    }

    /// Das Spiel bleibt offen, weil nichts geschrieben ist. Was der Spieler fürs Ende hergab, behält er: Sonst überschriebe
    /// es die nächste Sicherung.
    fn refuse(&mut self) {
        (self.leaving, self.closing, self.refused, self.given) = (Leaving::No, false, true, None);
    }

    // --- Was die Simulation meldet -----------------------------------------------------------

    /// Dieser Stand kam an, vielleicht aus einer anderen Welt.
    pub fn meet(&mut self, stamp: Stamp, now: Instant) {
        let again = self.change() == Some(Wish::Load) && self.reloads();
        let old = self.here.replace(stamp);
        if old.is_some_and(|old| old.world == stamp.world) {
            return;
        }
        let wish = self.change();
        let from = wish.and_then(Wish::to).and_then(|way| self.all.iter().position(|l| l.way == way));
        let from = from.map(|k| self.take(k));
        let loads = wish == Some(Wish::Load) || wish.is_none() && self.from_file;
        let line = if wish == Some(Wish::Load) { self.save_line } else { from.map(|l| l.line) };
        let line = line.unwrap_or(self.lines + 1);
        let kept = self.going.as_mut().and_then(|going| going.kept.take());
        let back = self.part(kept, line, again);
        if let Some(going) = &mut self.going {
            (going.back, going.met) = (back, true);
            going.from_file = loads || from.and_then(|l| l.world).is_some_and(|w| w.from_file);
            self.doubt |= going.trusts;
        }
        let worth = from.map_or(if loads { Worth::Built } else { Worth::Fresh }, |l| l.worth);
        (self.line, self.lines) = (line, self.lines.max(line));
        self.heir = from.is_some_and(|l| l.heir);
        let at = self.moment();
        if loads && self.head.is_some() {
            // Ein zweites Mal liegt dieser Stand vielleicht noch auf einem Platz.
            self.all.retain(|l| !(l.filed && l.line == line));
            (self.save_line, self.heir, self.doubt) = (Some(line), true, false);
            if self.versions[PLACES].is_none() {
                self.versions[PLACES] = Some(self.new_version(line));
            }
        }
        self.own = from.map(|l| Own { slot: l.slot, worth, at });
        let stays = loads && !(wish.is_none() && self.from_laid);
        self.filed = (stays || from.is_some_and(|l| l.filed)).then_some(at);
        self.seeded = (worth == Worth::Fresh).then_some(at);
        self.built = worth == Worth::Built;
        (self.shaped, self.stirred, self.declined, self.warned, self.since) = (false, false, false, false, now);
    }

    /// Die andere Welt ist im Bild. Kommt sie nie hinein, weil der Renderer aufgab, bleibt der Wechsel offen: Hiebe und F5
    /// gälten sonst einer Welt, die der Spieler nicht sieht.
    pub fn arrived(&mut self, v: &View) {
        let Some(going) = self.going.take_if(|going| going.met) else { return };
        let (year, back) = (years(v.seen), way_back(going.back));
        let (about, text) = match going.wish {
            Wish::Island(seed) => {
                self.seed = seed;
                (About::Before, format!("Neue Insel {seed}{back}"))
            }
            Wish::Rewind(_) => (About::Halt, format!("Wieder im Jahr {year}, angehalten{back}")),
            _ => (About::Halt, format!("Geladen: Jahr {year}, angehalten{back}")),
        };
        self.from_file = going.from_file;
        self.todo.push(Do::Tell(text, false, about));
    }

    /// Der Sprung ist zu Ende, sein letzter Stand kam eben an.
    pub fn jump_ended(&mut self, v: &View) {
        let Some(going) = self.going.take_if(|going| going.wish.leaps()) else { return };
        let from = going.kept.and_then(|l| l.world).map_or(going.from, |w| w.year);
        if from >= self.year() {
            // Abgebrochen, bevor er begann: Es gibt kein Davor, und „Zurück“ führt, wohin es führte. Die Simulation zählt auch
            // dieses Ende, es ist aber derselbe Stand.
            let (at, mut before) = (self.moment(), self.moment());
            before.state = before.state.saturating_sub(1);
            let own = self.own.as_mut().map(|own| &mut own.at);
            for same in [self.filed.as_mut(), self.seeded.as_mut(), own].into_iter().flatten().filter(|m| **m == before)
            {
                *same = at;
            }
            // Was er für diesen Sprung hergab, behält er.
            self.given.take_if(|_| going.kept.is_some());
            let (text, error) = notice::jump_ended(self.year(), "", None);
            return self.todo.push(Do::Tell(text, error, About::Before));
        }
        self.leapt(&going, v.now);
        // Wo das Spiel nichts sichern kann, weicht die Welt nach dem Sprung auch F9 nicht.
        let back = match going.kept {
            Some(_) => way_back(Some(Ends::Quitting)),
            None if !going.trusts => String::new(),
            None if self.disk.owned().is_ok() => ". F9 führt davor zurück".into(),
            None => ". Die Welt davor steht im Spielstand".into(),
        };
        let (text, error) = notice::jump_ended(self.year(), &back, going.unsaved);
        self.todo.push(Do::Tell(text, error, About::Before));
    }

    /// Die Zeit verging.
    fn leapt(&mut self, going: &Going, now: Instant) {
        if let Some(left) = going.kept {
            self.part(Some(Left { past: true, ..left }), self.line, false);
            self.own = None;
        }
        self.doubt |= going.trusts;
        // Die nächste Sicherung kommt nach der üblichen Zeit, auch wenn davor keine war.
        (self.stirred, self.since) = (going.struck, now);
    }

    /// Ein Speichern ist geschrieben. `bytes`: so groß.
    pub fn saved(&mut self, bytes: usize, v: &View) {
        let Some(saving) = self.saving.pop_front() else { return };
        (self.wrote, self.failing, self.refused, self.told, self.ranked) = (true, false, false, false, None);
        let state = self.moment().state;
        match saving {
            Saving::Game { seen, at } => {
                self.game_saved(Moment { state, ..at });
                self.since = v.now;
                let aside = self.stash.as_ref().and_then(|s| Some(s.file_name()?.display().to_string()));
                let aside = match self.settle(true) {
                    Settled::Same => String::new(),
                    Settled::Placed => ". Der Spielstand davor ist aufgehoben, im Menü Zeitsprung".into(),
                    Settled::Apart => format!(". Der davor liegt daneben, als {}", aside.unwrap_or_default()),
                };
                // Das Bild hängt der Simulation nach. Ohne ein Wort davon läse sich ihr Jahr wie ein Fehler.
                let [year, seen] = [self.year(), seen].map(years);
                let late = if seen == year { String::new() } else { format!(". Das Bild zeigte noch Jahr {seen}") };
                self.tell(format!("Gespeichert: Jahr {year}, {} MB{late}{aside}", bytes.div_ceil(1 << 20)), false);
                self.spare_given();
            }
            Saving::Place { slot, worth, at } => {
                // Lief die Zeit weiter, bis die Simulation schrieb, ist auch das keine unberührte Insel mehr.
                let worth = if state == at.state { worth } else { worth.max(Worth::Aged) };
                let at = Moment { state, ..at };
                self.wrote_own(Own { slot, worth, at });
                self.since = v.now;
                let world = World {
                    island: v.island,
                    year: self.year(),
                    from_file: self.from_file,
                    at: Some(SystemTime::now()),
                };
                let (way, filed) = (self.new_way(), self.filed == Some(at));
                let (line, heir) = (self.line, self.heir);
                let left = Left { way, slot, worth, world: Some(world), line, past: false, filed, heir };
                match &mut self.going {
                    Some(going) if going.stage == Stage::Saving => going.kept = Some(left),
                    Some(_) => {}
                    // Mit dieser hat die Welt im Bild ihren Platz. Was der Spieler dafür hergab, braucht sie nicht mehr.
                    None => self.given = None,
                }
            }
        }
        self.go_on(v);
    }

    /// Geht der Spieler gerade, und dem F5 fehlt etwas, das die Welt im Bild noch hat? Dann ist der letzte Platz ihrer.
    fn pressing(&self) -> bool {
        self.leaving() && self.unsaved()
    }

    /// Nach einem F5 behält der Spieler, was er dafür hergab, außer etwas anderes wartet noch darauf.
    fn spare_given(&mut self) {
        let needed = self.going.is_some() || self.pressing() || !self.saving.is_empty();
        self.given.take_if(|_| !needed);
    }

    fn game_saved(&mut self, at: Moment) {
        let version = self.version(at);
        (self.head, self.save_line, self.doubt) = (self.disk.head(Spot::Save), Some(self.line), false);
        (self.filed, self.versions[PLACES]) = (Some(at), self.head.is_some().then_some(version));
        self.all.iter_mut().for_each(|l| l.heir = false);
        self.heir = true;
        // Eine ältere Fassung braucht niemand mehr. Dieselbe wird wieder wichtig, falls der Spielstand verschwindet.
        self.own.take_if(|own| own.at != at);
        if let Some(own) = &mut self.own {
            (own.worth, self.versions[own.slot]) = (Worth::Built, Some(version));
        }
    }

    /// Der Spielstand davor kommt auf seinen Platz, sobald er ersetzt ist. Braucht den die Welt im Bild, bleibt er daneben
    /// liegen, und der nächste Start holt ihn in die Liste.
    fn settle(&mut self, done: bool) -> Settled {
        if !self.saving.is_empty() {
            return Settled::Same;
        }
        let Some(stash) = self.stash.take() else { return Settled::Same };
        self.look();
        let lists = done && !self.pressing() && self.disk.owned().is_ok();
        let to = self.vacant(Worth::Built, When::Stays).filter(|_| lists);
        if let Some(slot) = to {
            self.catch(Spot::Place(slot));
        }
        let settled = self.disk.settle(&stash, to);
        if let (Settled::Placed, Some(slot)) = (settled, to) {
            self.wrote_to(slot);
            let left = self.lying(slot, Worth::Built);
            self.all.insert(0, left);
        }
        settled
    }

    /// Nach jeder Antwort: Schreibt nichts mehr, geht weiter, was darauf wartete.
    fn go_on(&mut self, v: &View) {
        if !self.saving.is_empty() {
            return;
        }
        match self.going.as_ref().map(|going| (going.stage, going.wish)) {
            Some((Stage::Held, wish)) => {
                self.going = None;
                self.depart(wish, Said::Nothing, v);
            }
            Some((Stage::Saving, _)) => self.send_off(),
            _ => {}
        }
    }

    /// In der Simulation ist etwas gescheitert: Hier endet genau das, was dort endete.
    pub fn failed(&mut self, what: Failed, e: String, v: &View) {
        match what {
            Failed::Save => self.save_failed(e, v),
            Failed::World => {
                if self.change() == Some(Wish::Load) {
                    self.lose_save();
                }
                self.stay(e);
            }
            Failed::Jump | Failed::Step => {
                if let Some(going) = self.going.take_if(|going| what == Failed::Jump && going.wish.leaps()) {
                    self.leapt(&going, v.now);
                }
                // Ein Teil der Zeit verging vielleicht: Diesen Stand hat keine Datei.
                (self.filed, self.seeded) = (None, None);
                self.own.iter_mut().for_each(|own| own.at = NEVER);
                if what == Failed::Step {
                    self.going.iter_mut().for_each(|going| going.running = false);
                    self.todo.push(Do::Run(false));
                }
                self.tell(e, true);
            }
            Failed::Thread => {
                (self.gone, self.going, self.asked, self.given) = (true, None, None, None);
                // Wollte er gerade beenden, erfährt er erst, dass nichts mehr geschrieben wird.
                (self.leaving, self.closing) = (Leaving::No, false);
                self.saving.clear();
                self.wrote = false;
                self.settle(false);
                self.todo.push(Do::Run(false));
            }
            Failed::Part | Failed::Full => self.tell(e, true),
        }
    }

    fn save_failed(&mut self, e: String, v: &View) {
        let Some(saving) = self.saving.pop_front() else { return self.tell(e, true) };
        (self.wrote, self.failing) = (false, true);
        let going = self.going.as_ref().map(|going| (going.stage, going.wish));
        match (saving, going) {
            (Saving::Game { .. }, _) => {
                // Darauf wartete „Beenden“. Der Spieler las noch nicht, dass nichts daraus wurde.
                let quits = self.leaving == Leaving::Waiting(false) && !self.writes(Spot::Save);
                if quits {
                    self.refuse();
                }
                let e = if quits { format!("{}. Das Spiel bleibt offen", e.trim_end_matches('.')) } else { e };
                self.settle(false);
                self.spare_given();
                // Darauf wartete ein Sprung oder Wechsel. Ein späteres F5 kann es noch gutmachen. Sonst brächte F9 einen
                // älteren Spielstand als den, den der Spieler eben schreiben wollte.
                let again = self.writes(Spot::Save);
                match going {
                    Some((Stage::Held, _)) if !again => self.stay(e),
                    _ => self.tell(e, true),
                }
            }
            (_, Some((Stage::Saving, Wish::Jump(_)))) => {
                self.todo.push(Do::Log(e.clone()));
                let asks = self.worth() == Worth::Built && !self.reloads();
                if asks {
                    (self.going, self.given) = (None, None);
                    return self.asked = Some((going.unwrap().1, Some(e)));
                }
                let trusts = self.reloads();
                if let Some(going) = &mut self.going {
                    (going.trusts, going.unsaved) = (trusts, (!trusts).then_some(e));
                }
            }
            (_, Some((Stage::Saving, _))) => self.stay(e),
            _ => self.write_failed(e),
        }
        self.go_on(v);
    }

    // --- Beenden -------------------------------------------------------------------------------

    /// „Beenden“, und mit `save` vorher F5. Danach ist in jedem Bild [`Worlds::exit`] zu fragen.
    pub fn leave(&mut self, save: bool) {
        // Welche Welt käme in den Spielstand, die im Bild oder die, die gerade kommt?
        if let Some(what) = self.closed().filter(|_| save) {
            return self.tell(what, false);
        }
        self.look();
        (self.asked, self.wrote) = (None, false);
        self.leaving = Leaving::Waiting(save);
        if self.sent() && (save || !self.secured()) {
            self.cancel_jump();
        }
        self.call_off();
    }

    /// Rechnet die Simulation gerade einen Sprung oder Wechsel? Hat sie die andere Welt schon, geht es um die.
    fn sent(&self) -> bool {
        self.going.as_ref().is_some_and(|going| going.stage == Stage::Sent && !going.met)
    }

    /// Steht die Welt, die gerade springt oder weicht, schon in einer Datei?
    fn secured(&self) -> bool {
        let kept = |going: &Going| (going.kept.is_some() || going.trusts) && !going.struck;
        self.sent() && self.going.as_ref().is_some_and(|going| !going.wish.leaps() || kept(going))
    }

    /// Darf das Fenster zu? Scheitert das Speichern, bleibt das Spiel offen.
    pub fn exit(&mut self, v: &View) -> bool {
        let leaving = self.leaving();
        // Auf das Bild der anderen Welt kommt es nicht mehr an.
        let there = self.going.as_ref().is_none_or(|going| going.met);
        match self.leaving {
            Leaving::Done => return true,
            Leaving::Saving if self.saving.is_empty() && self.wrote => self.leaving = Leaving::Done,
            Leaving::Saving if self.saving.is_empty() => self.refuse(),
            Leaving::Waiting(_) if self.gone => self.leaving = Leaving::Done,
            Leaving::Waiting(false) if self.secured() => self.leaving = Leaving::Done,
            Leaving::Waiting(save) if there && self.saving.is_empty() && self.asked.is_none() => {
                if save {
                    let sent = self.store(v);
                    // Fragt es erst, geht es nach der Antwort weiter.
                    self.leaving = match (sent, self.asked.is_some()) {
                        (true, _) => Leaving::Saving,
                        (_, true) => Leaving::Waiting(true),
                        _ => Leaving::No,
                    };
                } else {
                    // Scheiterte es daran schon, hat er es gelesen und will trotzdem gehen.
                    self.look();
                    self.closing = true;
                    let writes = self.unsaved() && !self.refused && self.write(v);
                    if self.leaving() {
                        self.leaving = if writes { Leaving::Saving } else { Leaving::Done };
                    }
                }
            }
            _ => {}
        }
        if leaving && !self.leaving() {
            // Das Spiel bleibt offen, und was er dafür hergab, behält er: Sonst überschriebe es die nächste Sicherung.
            self.given = None;
        }
        self.leaving == Leaving::Done
    }

    /// Das Programm endet jetzt. Das Dock und das Abmelden fragen nicht: Was der Spieler zuletzt baute, kommt trotzdem auf
    /// die Platte, wenn es dort noch nicht steht.
    pub fn finish(&mut self, v: &View) {
        self.look();
        self.closing = true;
        // „Speichern und beenden“ wartete noch auf einen Sprung.
        if self.leaving == Leaving::Waiting(true) && !self.gone {
            self.store(v);
        }
        let bare = if self.sent() { !self.secured() } else { self.unsaved() };
        let at = self.moment();
        // Wer gespeichert beendet, will genau diesen Stand. Und einer, der schon schreibt, braucht es nicht noch einmal.
        let enough = self.leaving == Leaving::Done && self.wrote || self.saving.iter().any(|s| s.at() == at);
        if bare && !enough && !self.gone {
            self.write(v);
        }
    }

    /// Alles ist beantwortet, `done` = und geschrieben. Je rund 100 MB: Was niemand mehr braucht, räumt es weg. Ging etwas
    /// schief, liegt dort vielleicht die einzige Fassung: Dann verliert keine ihren Rang.
    pub fn ended(&mut self, done: bool) {
        // Ging etwas schief, trägt eine eben geschriebene schon das richtige Datum.
        let still = self.still();
        for saving in std::mem::take(&mut self.saving).into_iter().filter(|_| done) {
            match saving {
                Saving::Game { at, .. } => self.game_saved(at),
                Saving::Place { slot, worth, at } => self.wrote_own(Own { slot, worth, at }),
            }
        }
        self.settle(done);
        if self.scripted || self.disk.owned().is_err() {
            return;
        }
        self.differs();
        let order = self.order();
        let counts = |slot: usize| order.iter().any(|(kept, _)| *kept == slot);
        let sure = std::array::from_fn(|slot| self.mine[slot].is_some() && (done || still[slot] && counts(slot)));
        self.disk.rank(&order, &sure);
        for slot in (0..PLACES).filter(|slot| sure[*slot] && !counts(*slot)) {
            self.catch(Spot::Place(slot));
            self.disk.remove(slot);
            self.forget(slot);
        }
    }
}

/// Die zuletzt gesicherte steht oben.
fn entries(all: impl Iterator<Item = Entry>) -> Vec<Entry> {
    let mut all: Vec<_> = all.collect();
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    all
}

#[cfg(test)]
mod model;
#[cfg(test)]
mod tests;
