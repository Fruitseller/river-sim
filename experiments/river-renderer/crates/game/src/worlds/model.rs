//! Zufällige Folgen von Schritten durch den echten Ablauf, gegen einen Ordner und eine Simulation im Speicher. Jede Welt
//! hat eine Nummer, so ist zu jeder Zeit bekannt, welche in welcher Datei steht und welche der Spieler wiederfinden muss.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::saves::{LAID, back, laid};

/// Eine Welt in einem Stand. Kein Stand kommt zweimal vor, spätere haben höhere Nummern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub id: u32,
    pub island: u32,
    pub year: f64,
    /// Geformt, oder mit F5 gespeichert?
    built: bool,
    /// In dieser Welt der Simulation entstand er. Lädt sie ihn später, ist das eine andere.
    world: u32,
    /// Und in dieser für den Spieler: Aus einer Datei geht es in derselben weiter, nur über das Ende des Spiels nicht.
    line: u32,
    /// Und diese ist es über jedes Ende hinweg.
    origin: u32,
    /// Aus diesem ging er hervor.
    parent: Option<u32>,
}

/// Ein Ordner, in den der Test hineinsehen kann.
pub trait Files: Disk {
    fn write(&mut self, spot: Spot, stand: &Stand);
    fn delete(&mut self, spot: Spot);
    /// Nummern der Welten darin: im Spielstand, auf den Plätzen, daneben.
    fn holds(&self) -> Holds;
    /// Und der weggelegten, die jüngste zuerst.
    fn laid(&self) -> Vec<u32>;
    /// Das Spiel ist zu Ende und beginnt neu.
    fn reopen(&mut self) -> Vec<(usize, bool)>;
    /// Gibt den Ordner her, für ein neues Spiel.
    fn take(&mut self) -> Self;
}

type Holds = (Option<u32>, [Option<u32>; PLACES], Vec<u32>);

/// Im Speicher, mit den Regeln von `saves.rs`. Dass beide dasselbe tun, prüft [`both_folders_do_the_same`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    save: Option<Stand>,
    /// Mit dem Datum der Datei.
    places: [Option<(Stand, u64)>; PLACES],
    stashes: [Option<Stand>; 9],
    laid: Vec<Stand>,
    clock: u64,
    /// Ein anderes Spiel hält den Ordner.
    shared: bool,
}

/// Ab hier gilt ein Datum als Uhrzeit, darunter als „nur Zeit verging“, und null zählt nicht.
const NOW: u64 = 1 << 32;
/// Der Spielstand ist hier älter als jede Sicherung. Zwischen zwei Rängen liegt mehr Zeit als zwischen zwei Schritten.
const HOUR: u64 = 1 << 31;
const RANK: u64 = 1 << 25;

impl Memory {
    /// Ein anderes Spiel hält den Ordner.
    pub fn shared() -> Memory {
        Memory { shared: true, ..Memory::default() }
    }

    fn now(&mut self) -> u64 {
        self.clock += 1;
        NOW + HOUR + self.clock
    }

    fn left(&self) -> Vec<(usize, bool)> {
        let date = |slot: usize| Some((self.places[slot]?.1, slot));
        let mut all: Vec<_> = (0..PLACES).filter_map(date).filter(|(at, _)| *at > 0).collect();
        all.sort_by(|a, b| b.cmp(a));
        all.into_iter().map(|(at, slot)| (slot, at >= NOW)).collect()
    }

    fn on(&self, spot: Spot) -> Option<Stand> {
        match spot {
            Spot::Save => self.save,
            Spot::Place(slot) => self.places[slot].map(|(stand, _)| stand),
        }
    }
}

impl Disk for Memory {
    fn owned(&self) -> Result<(), String> {
        if self.shared { Err("Ein anderes RiverSim läuft schon".into()) } else { Ok(()) }
    }

    fn prepare(&self) -> Result<(), String> {
        Ok(())
    }

    fn head(&self, spot: Spot) -> Option<Vec<u8>> {
        self.on(spot).map(|stand| stand.id.to_le_bytes().into())
    }

    fn taken(&self, slot: usize) -> bool {
        self.places[slot].is_some()
    }

    fn set_aside(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(k) = self.stashes.iter().position(Option::is_none) else { return Err("schon neun".into()) };
        self.stashes[k] = self.save;
        Ok(self.save.map(|_| PathBuf::from(k.to_string())))
    }

    fn settle(&mut self, stash: &Path, to: Option<usize>) -> Settled {
        let k: usize = stash.to_str().unwrap().parse().unwrap();
        if self.stashes[k].map(|s| s.id) == self.save.map(|s| s.id) {
            self.stashes[k] = None;
            return Settled::Same;
        }
        let Some(slot) = to else { return Settled::Apart };
        // Ihr Datum ist das des Spielstands, also älter als jede Sicherung danach.
        self.places[slot] = self.stashes[k].take().map(|stand| (stand, NOW));
        Settled::Placed
    }

    fn lay_by(&mut self, spot: Spot) -> bool {
        let Some(on) = self.on(spot) else { return false };
        self.laid.retain(|l| l.id != on.id);
        self.laid.insert(0, on);
        self.laid.truncate(LAID);
        true
    }

    fn describe(&self, slot: usize) -> Option<(u32, f64, Option<SystemTime>)> {
        self.places[slot].map(|(stand, _)| (stand.island, stand.year, None))
    }

    fn rank(&mut self, order: &[(usize, bool)], mine: &[bool; PLACES]) {
        let now = self.now();
        for slot in (0..PLACES).filter(|slot| mine[*slot]) {
            let place = order.iter().position(|(s, _)| *s == slot);
            let at = place.map_or(0, |k| if order[k].1 { now - RANK * (k as u64 + 1) } else { 100 - k as u64 });
            self.places[slot].iter_mut().for_each(|(_, date)| *date = at);
        }
    }

    fn remove(&mut self, slot: usize) {
        self.places[slot] = None;
    }
}

impl Files for Memory {
    fn write(&mut self, spot: Spot, stand: &Stand) {
        match spot {
            Spot::Save => self.save = Some(*stand),
            Spot::Place(slot) => self.places[slot] = Some((*stand, self.now())),
        }
    }

    fn delete(&mut self, spot: Spot) {
        match spot {
            Spot::Save => self.save = None,
            Spot::Place(slot) => self.places[slot] = None,
        }
    }

    fn holds(&self) -> Holds {
        let places = self.places.map(|on| on.map(|(stand, _)| stand.id));
        (self.save.map(|s| s.id), places, self.stashes.iter().flatten().map(|s| s.id).collect())
    }

    fn laid(&self) -> Vec<u32> {
        self.laid.iter().map(|s| s.id).collect()
    }

    fn reopen(&mut self) -> Vec<(usize, bool)> {
        if !self.shared {
            for k in (0..self.stashes.len()).filter(|k| self.stashes[*k].is_some()).collect::<Vec<_>>() {
                let stash = PathBuf::from(k.to_string());
                if self.settle(&stash, None) == Settled::Same {
                    continue;
                }
                let counts = self.left();
                let to = (0..PLACES).find(|slot| counts.iter().all(|(on, _)| on != slot));
                if let Some(slot) = to
                    && self.head(Spot::Place(slot)) != self.head(Spot::Save)
                {
                    self.lay_by(Spot::Place(slot));
                }
                self.settle(&stash, to);
            }
        }
        self.left()
    }

    fn take(&mut self) -> Memory {
        std::mem::take(self)
    }
}

/// Der echte Ordner. Die Dateien sind kurz, sonst wie echte.
impl Files for crate::saves::Folder {
    fn write(&mut self, spot: Spot, stand: &Stand) {
        let new = self.file.with_file_name("neu");
        std::fs::write(&new, crate::saves::tests::world(stand.id, stand.island, stand.year)).unwrap();
        // Zwei Dateien im selben Takt der Uhr trügen dasselbe Datum. Und aufgehoben behält der Spielstand seines: Hier ist
        // er älter als jede Sicherung, wie in [`Memory`].
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let at = SystemTime::now() + Duration::from_micros(100 * COUNT.fetch_add(1, Ordering::Relaxed));
        let at = if spot == Spot::Save { at - Duration::from_secs(3600) } else { at };
        std::fs::File::options().write(true).open(&new).unwrap().set_modified(at).unwrap();
        std::fs::rename(new, self.path(spot)).unwrap();
    }

    fn delete(&mut self, spot: Spot) {
        let _ = std::fs::remove_file(self.path(spot));
    }

    fn holds(&self) -> Holds {
        let id = |path: PathBuf| crate::saves::tests::number(&std::fs::read(path).ok()?);
        let all = self.file.parent().unwrap().read_dir().unwrap().map(|e| e.unwrap());
        let mut beside: Vec<_> = all.filter(|e| e.file_name().to_string_lossy().starts_with("welt-davor")).collect();
        beside.sort_by_key(|e| e.file_name());
        let places = std::array::from_fn(|slot| id(back(&self.file, slot)));
        (id(self.file.clone()), places, beside.into_iter().filter_map(|e| id(e.path())).collect())
    }

    fn laid(&self) -> Vec<u32> {
        let id = |k| crate::saves::tests::number(&std::fs::read(laid(&self.file, k)).ok()?);
        (0..=LAID).filter_map(id).collect()
    }

    fn reopen(&mut self) -> Vec<(usize, bool)> {
        let file = self.file.clone();
        // Erst den alten loslassen, sonst gilt er als besetzt.
        *self = crate::saves::Folder::closed(file.clone());
        // Startet ein anderer Test gerade einen Prozess, erbt der die Sperre und hält sie noch einen Augenblick. Nach zwei
        // Sekunden bleibt sie, wie sie ist, und der Vergleich mit [`Memory`] schlägt fehl.
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            let (folder, found) = crate::saves::open(&file, false);
            *self = folder;
            let locked = self.owned().is_err_and(|why| why == "Ein anderes RiverSim läuft schon");
            if !locked || Instant::now() > end {
                return found;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn take(&mut self) -> crate::saves::Folder {
        let file = self.file.clone();
        std::mem::replace(self, crate::saves::Folder::closed(file))
    }
}

/// Ein Schritt, und eine Zahl für das, was darin zu wählen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Stroke,
    F5,
    F9,
    Jump,
    Island,
    Rewind,
    Cancel,
    /// Antwort auf die Frage, die offen ist.
    Answer,
    /// Die Simulation tut, was als Nächstes ansteht, oder scheitert daran.
    Sim,
    Fails,
    /// Sie holt alles nach.
    Calm,
    /// Fünf Minuten vergehen.
    Wait,
    /// Ein Schritt im Zeitraffer, der auch scheitern kann.
    Lapse,
    /// Der Sim-Thread stirbt.
    Dies,
    /// Der Renderer gibt auf: Es kommt kein neues Bild mehr.
    Blind,
    /// Beenden im Dialog, ohne und mit Speichern. Aus dem Dock. Ein Absturz.
    Quit,
    SaveAndQuit,
    Dock,
    Crash,
    /// Jemand ersetzt oder löscht den Spielstand, oder eine Sicherung. Auf einen freien Platz legt er vielleicht etwas.
    Foreign,
    Delete,
    Swap,
    Take,
}

use Step::*;

/// Je öfter hier, desto häufiger.
#[rustfmt::skip]
const STEPS: [Step; 52] = [
    Stroke, Stroke, Stroke, Stroke, Stroke, Stroke, Stroke, F5, F5, F5, F5, F9, F9, F9, Jump, Jump, Jump, Jump, Island,
    Island, Island, Island, Rewind, Rewind, Rewind, Rewind, Cancel, Answer, Answer, Answer, Answer, Answer, Sim, Sim,
    Sim, Fails, Calm, Calm, Calm, Wait, Wait, Lapse, Quit, SaveAndQuit, Dock, Crash, Foreign, Delete, Dies, Blind,
    Swap, Take,
];

impl Step {
    pub fn any(number: usize) -> Step {
        STEPS[number % STEPS.len()]
    }

    pub fn named(name: &str) -> Step {
        *STEPS.iter().find(|step| format!("{step:?}") == name).unwrap_or_else(|| panic!("{name}?"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Stroke,
    Jump,
    Generate(u32),
    Load(Spot),
    Save(Spot),
}

/// Ein Weg im Menü: seine Welt, und endet er bald?
type Shown = (Way, u32, bool);

pub struct Walk<D> {
    pub worlds: Worlds<D>,
    pub now: Instant,
    /// So oft begann das Spiel.
    pub sessions: usize,
    /// Jeder Stand, der je entstand.
    stands: Vec<Stand>,
    /// Der in der Simulation, ihre Welt und ihr Zustand, und was sie noch zu tun hat.
    at: u32,
    world: u32,
    state: u64,
    queue: VecDeque<Command>,
    /// Im Zeitsprung: Kam darin ein Strich an?
    jumping: Option<bool>,
    cancelled: bool,
    running: bool,
    /// Die andere Welt ist da, aber noch nicht im Bild. Dort ist noch `seen`. Ist der Renderer ausgefallen (`blind`), kommt sie
    /// auch nicht.
    late: bool,
    seen: u32,
    blind: bool,
    /// In diesem Stand wollte der Spieler springen, wechseln oder beenden, und es darf auch ohne Sicherung geschehen.
    from: u32,
    bare: bool,
    /// Er versuchte es, und die Simulation schreibt vielleicht noch dafür.
    tries: bool,
    /// Der Stand nach dem letzten Strich.
    struck: u32,
    /// Den jüngsten Stand der Welt im Bild, den eine Datei hat, den vor ihrem letzten Sprung, und den Spielstand, den die
    /// Sitzung kennt.
    safe: Option<u32>,
    before: Option<u32>,
    /// Die vor ihren früheren Sprüngen.
    earlier: Vec<u32>,
    known: Option<u32>,
    /// s. [`Stand::line`], für die Welt im Bild, und die höchste Nummer.
    line: u32,
    lines: u32,
    /// s. [`Stand::origin`].
    origin: u32,
    /// Traf ein Strich die Welt, die der Spieler gerade verlässt, und welche Stände lagen vor ihren Sprüngen?
    shaped: bool,
    behind: Vec<u32>,
    /// Diese sind geformt, weil der Spieler sie speicherte. Eine Sicherung davor hält sie noch für weniger wert.
    by_f5: BTreeSet<u32>,
    /// Diese Stände muss der Spieler wiederfinden.
    owed: BTreeSet<u32>,
    /// Diese gab er her, mit ihrem Platz, und diese wichen dort wirklich einer anderen.
    gave: BTreeMap<u32, usize>,
    yielded: BTreeSet<u32>,
    /// Er verzichtet auf den Spielstand davor.
    forgone: Option<u32>,
    /// „Speichern und beenden“, und der Spielstand steht noch nicht.
    wants: bool,
    /// Als er „Beenden“ wählte, war für die Welt im Bild noch Platz, und niemand legte seitdem etwas in den Ordner.
    promised: bool,
    /// Las er in dieser Welt schon, dass sie auch beim Beenden keinen Platz bekommt?
    warned: bool,
    /// Sah das Spiel in dieser Sitzung schon nach, ob die Welt im Bild Platz hat? Im ersten Bild, und davor tut im Spiel
    /// niemand etwas.
    began: bool,
    /// Was in diesem Schritt geschah.
    passed: bool,
    pub ended: bool,
    /// Wohin jeder Weg führt.
    leads: Vec<(Way, u32)>,
    /// Was der Spieler las, und ob es ein Fehler war.
    pub said: Vec<(String, bool)>,
    /// Hier lagen die Welten eines anderen Spiels.
    foreign: Option<[Option<u32>; PLACES]>,
    /// Das legte jemand auf einen Platz, während das Spiel lief. Bis zum Ende rührt es das nicht an.
    strange: [Option<u32>; PLACES],
    /// Das nahm er in diesem Schritt weg.
    robbed: Option<u32>,
}

type Check = Result<(), String>;

macro_rules! check {
    ($is:expr, $($what:tt)*) => {
        if !$is {
            return Err(format!($($what)*));
        }
    };
}

impl<D: Files> Walk<D> {
    /// `places`: geformte und gealterte Welten vom letzten Mal, `save`: Ein Spielstand liegt da.
    pub fn begin(mut disk: D, places: &[(usize, bool)], save: bool) -> Walk<D> {
        let mut stands = Vec::new();
        let mut order = Vec::new();
        let mut mine = [false; PLACES];
        let mut new = |built| {
            let id = stands.len() as u32;
            stands.push(Stand {
                id,
                island: 100 + id,
                year: f64::from(id),
                built,
                world: 0,
                line: 0,
                origin: id,
                parent: None,
            });
            stands[id as usize]
        };
        for &(slot, built) in places {
            disk.write(Spot::Place(slot), &new(built));
            order.push((slot, built));
            mine[slot] = true;
        }
        disk.rank(&order, &mine);
        if save {
            disk.write(Spot::Save, &new(true));
        }
        let mut walk = Walk {
            worlds: Worlds::new(disk),
            now: Instant::now(),
            sessions: 0,
            stands,
            at: 0,
            world: 0,
            state: 0,
            queue: VecDeque::new(),
            jumping: None,
            cancelled: false,
            running: false,
            late: false,
            seen: 0,
            blind: false,
            from: 0,
            bare: false,
            tries: false,
            struck: 0,
            safe: None,
            before: None,
            earlier: Vec::new(),
            known: None,
            line: 0,
            lines: 0,
            origin: 0,
            shaped: false,
            behind: Vec::new(),
            by_f5: BTreeSet::new(),
            owed: BTreeSet::new(),
            gave: BTreeMap::new(),
            yielded: BTreeSet::new(),
            forgone: None,
            wants: false,
            promised: false,
            warned: false,
            began: false,
            passed: false,
            ended: false,
            leads: Vec::new(),
            said: Vec::new(),
            foreign: None,
            strange: [None; PLACES],
            robbed: None,
        };
        walk.worlds.disk.reopen();
        walk.foreign = walk.worlds.disk.owned().is_err().then(|| walk.worlds.disk.holds().1);
        walk.start(false);
        walk
    }

    /// Eine Sitzung beginnt.
    fn start(&mut self, with_save: bool) {
        self.sessions += 1;
        let found = self.worlds.disk.reopen();
        let (save, places, beside) = self.worlds.disk.holds();
        // Was geformt ist, muss von jetzt an erreichbar sein.
        // Die eines anderen Spiels gehören dem.
        let own = |_: &&(usize, bool)| self.foreign.is_none();
        let worthy = |id: &u32, built: bool| built || !self.by_f5.contains(id);
        let listed = found.iter().filter(own).filter_map(|(slot, b)| places[*slot].filter(|id| worthy(id, *b)));
        let there: Vec<_> = listed.chain(save).chain(beside).filter(|id| self.stands[*id as usize].built).collect();
        self.owed.extend(there);
        self.strange = [None; PLACES];
        let save = save.filter(|_| with_save);
        self.worlds.begin(1337, save.map(|_| true), false, &found);
        (self.jumping, self.cancelled, self.running, self.late, self.blind) = (None, false, false, false, false);
        (self.safe, self.before, self.bare, self.struck, self.began) = (save, None, false, 0, false);
        self.known = save;
        // Die neue Sitzung weiß nicht, welche Dateien aus derselben Welt stammen.
        for id in places.into_iter().chain([self.known]).flatten() {
            self.lines += 1;
            self.stands[id as usize].line = self.lines;
        }
        self.lines += 1;
        self.line = self.known.map_or(self.lines, |id| self.stands[id as usize].line);
        self.earlier.clear();
        self.queue.clear();
        self.leads.clear();
        match save {
            Some(id) => (self.at, self.origin) = (id, self.stands[id as usize].origin),
            None => {
                self.origin = self.stands.len() as u32;
                self.new_stand(1337, 0.0, false);
            }
        }
        self.meet_world();
        self.worlds.todo.clear();
    }

    fn stand(&self) -> Stand {
        self.stands[self.at as usize]
    }

    fn new_stand(&mut self, island: u32, year: f64, built: bool) {
        let id = self.stands.len() as u32;
        let parent = Some(std::mem::replace(&mut self.at, id)).filter(|parent| *parent < id);
        let (world, line, origin) = (self.world, self.line, self.origin);
        self.stands.push(Stand { id, island, year, built, world, line, origin, parent });
    }

    /// Was im Bild steht.
    pub fn view(&self) -> View {
        let Stand { island, year, .. } = self.stands[if self.late { self.seen } else { self.at } as usize];
        View { island: island.into(), seen: year, running: self.running, now: self.now }
    }

    fn meet(&mut self) {
        self.state += 1;
        let stamp = Stamp { world: self.world, state: self.state, year: self.stand().year };
        self.worlds.meet(stamp, self.now);
    }

    /// Eine andere Welt kommt an.
    fn meet_world(&mut self) {
        self.world += 1;
        (self.struck, self.from, self.warned) = (0, self.at, false);
        self.owed.remove(&self.at);
        self.yielded.remove(&self.at);
        self.meet();
    }

    /// Ist das der Stand `from` der Welt im Bild oder ein späterer?
    fn follows(&self, id: u32, from: u32) -> bool {
        id == from || id > from && self.stands[id as usize].world == self.world
    }

    /// Ist `id` der Stand `of`, oder ging er in derselben Welt aus ihm hervor?
    fn descends(&self, id: u32, of: u32) -> bool {
        let line = self.stands[of as usize].line;
        let up = |id: &u32| self.stands[*id as usize].parent;
        std::iter::successors(Some(id), up).take_while(|id| self.stands[*id as usize].line == line).any(|id| id == of)
    }

    /// Der Spieler ging aus der Welt im Bild, oder sie sprang: Eine Datei muss sie haben. `None`: Er wollte es so.
    fn kept(&self) -> Result<Option<u32>, String> {
        let found = self.newest(self.from);
        // Die eines anderen Spiels liegt weiter dort.
        let theirs = self.foreign.is_some_and(|places| places.contains(&Some(self.from)));
        // Vielleicht machte sie erst ein F5 dazu, das eben noch schrieb.
        let built = [Some(self.from), found].iter().flatten().any(|id| self.stands[*id as usize].built) && !theirs;
        check!(found.is_some() || self.bare || !built, "{} ging ungesichert", self.from);
        Ok(found.filter(|_| built && !self.bare))
    }

    /// Der Spieler lässt den Stand im Bild hinter sich.
    fn parts(&mut self) {
        self.shaped |= self.struck > 0;
        self.behind.extend(self.earlier.iter().chain(&self.before));
    }

    /// Jetzt vergeht ihre Zeit.
    fn leap(&mut self) -> Check {
        let kept = self.kept()?;
        self.owed.extend(kept);
        self.parts();
        self.earlier.extend(self.before);
        (self.before, self.bare) = (kept, false);
        self.safe.take_if(|_| kept.is_some());
        Ok(())
    }

    /// Der jüngste Stand seit `from`, den eine Datei hat, von der das Spiel weiß.
    fn newest(&self, from: u32) -> Option<u32> {
        self.lying(from).filter(|id| self.holds(*id, true)).max()
    }

    /// Die Stände seit `from`, die in einer Datei stehen. Auf die eines anderen Spiels ist kein Verlass.
    fn lying(&self, from: u32) -> impl Iterator<Item = u32> {
        let (save, places, _) = self.worlds.disk.holds();
        let places = places.into_iter().flatten().filter(|_| self.foreign.is_none());
        places.chain(save).filter(move |id| self.follows(*id, from))
    }

    /// Die Simulation erledigt den nächsten Befehl. `false`: Sie hat keinen.
    fn work(&mut self, ok: bool) -> Result<bool, String> {
        if self.late && !self.blind {
            self.late = false;
            self.worlds.arrived(&self.view());
            return Ok(true);
        }
        // Im Sprung nimmt sie nur Striche an.
        if self.jumping.is_some() && self.queue.front() != Some(&Command::Stroke) {
            self.jumping = None;
            let Stand { island, year, built, .. } = self.stand();
            if ok && !std::mem::take(&mut self.cancelled) {
                self.new_stand(island, year + 50.0, built);
            }
            self.meet();
            self.passed = true;
            if ok {
                self.worlds.jump_ended(&self.view());
            } else {
                self.worlds.failed(Failed::Jump, "Fehler".into(), &self.view());
            }
            return Ok(true);
        }
        let Some(command) = self.queue.pop_front() else { return Ok(false) };
        let missing = command == Command::Load(Spot::Save) && self.worlds.disk.holds().0.is_none();
        let ok = ok && !missing;
        let Stand { island, year, .. } = self.stand();
        match command {
            Command::Stroke => {
                self.new_stand(island, year, true);
                self.struck = self.at;
                self.jumping.iter_mut().for_each(|struck| *struck = true);
                self.meet();
            }
            Command::Jump if std::mem::take(&mut self.cancelled) => {
                // Bevor er begann: derselbe Stand mit neuer Nummer. Lief bis dahin noch der Zeitraffer, verging doch Zeit.
                if self.newest(self.from).is_some_and(|id| year > self.stands[id as usize].year) {
                    self.leap()?;
                    self.passed = true;
                }
                self.meet();
                self.worlds.jump_ended(&self.view());
            }
            Command::Jump if !ok => {
                self.leap()?;
                // Vielleicht verging ein Teil der Zeit.
                self.new_stand(island, year, self.stand().built);
                self.passed = true;
                self.worlds.failed(Failed::Jump, "Fehler".into(), &self.view());
            }
            Command::Jump => {
                self.leap()?;
                self.new_stand(island, year + 50.0, self.stand().built);
                self.jumping = Some(false);
                self.meet();
            }
            Command::Save(_) if !ok => {
                self.worlds.failed(Failed::Save, "Platte voll".into(), &self.view());
                let noted = |what: &Do| matches!(what, Do::Log(e) | Do::Tell(e, true, _) if e.contains("Platte voll"));
                check!(self.worlds.todo.iter().any(noted), "ein gescheitertes Schreiben fehlt im Protokoll");
            }
            Command::Save(spot) => {
                self.save(spot)?;
                let before = self.worlds.disk.holds();
                self.worlds.saved(100 << 20, &self.view());
                self.caught(before)?;
            }
            Command::Load(_) | Command::Generate(_) if !ok => {
                self.worlds.failed(Failed::World, "kaputt".into(), &self.view());
            }
            Command::Load(_) | Command::Generate(_) => {
                let kept = self.kept()?;
                self.owed.extend(kept);
                let (save, places, _) = self.worlds.disk.holds();
                let to = self.worlds.going.as_ref().and_then(|going| going.wish.to());
                let worth = to.and_then(|way| self.worlds.left(way)).map(|l| l.worth);
                self.parts();
                self.seen = self.at;
                self.earlier.extend(self.before.take());
                (self.safe, self.bare) = (None, false);
                let line = self.line;
                match command {
                    Command::Load(Spot::Place(slot)) => {
                        let Some(id) = places[slot] else { return Err(format!("lädt Platz {slot}, der leer ist")) };
                        let says = self.leads.iter().find(|(way, _)| Some(*way) == to).map(|(_, id)| *id);
                        check!(says == Some(id), "der Weg versprach {says:?} und führt nach {id}");
                        (self.at, self.safe) = (id, self.foreign.is_none().then_some(id));
                        // Eine Sicherung von vor dem F5 weiß davon nichts.
                        self.line = self.stand().line;
                        self.stands[id as usize].built &= !self.by_f5.contains(&id) || worth == Some(Worth::Built);
                    }
                    Command::Load(_) => {
                        let Some(id) = save else { return Err("lädt einen Spielstand, den es nicht gibt".into()) };
                        (self.at, self.known, self.safe) = (id, Some(id), Some(id));
                        self.line = self.stand().line;
                    }
                    Command::Generate(seed) => {
                        self.lines += 1;
                        (self.line, self.origin) = (self.lines, self.stands.len() as u32);
                        self.world += 1;
                        self.new_stand(seed, 0.0, false);
                        self.world -= 1;
                    }
                    _ => unreachable!(),
                }
                self.origin = self.stand().origin;
                // Aus einem jüngeren Stand derselben Welt ging der im Bild nicht hervor.
                let (same, at) = (self.line == line, self.at);
                self.earlier.retain(|id| same && *id < at);
                self.meet_world();
                (self.late, self.passed) = (true, true);
            }
        }
        Ok(true)
    }

    /// Der Spielstand, wenn er eine andere Welt hat als die im Bild, und keine Sicherung aus ihm hervorging: Den ersetzt
    /// kein F5 ungefragt. Ein älterer Stand und ein anderer Versuch derselben Welt haben nicht, was dort steht. `given`:
    /// Einer, den der Spieler gerade hergibt, zählt auch nicht.
    fn only(&self, given: bool) -> Option<u32> {
        let (save, places, _) = self.worlds.disk.holds();
        let id = save.filter(|id| self.known == Some(*id) && self.stands[*id as usize].line != self.line)?;
        let given = given && self.worlds.given.is_some();
        let heir = |on: u32| self.descends(on, id) && !(given && self.gave.contains_key(&on));
        (!self.worlds.all.iter().filter_map(|l| places[l.slot]).any(heir)).then_some(id)
    }

    /// Das Netz unter allen Regeln: Was seit `before` ersetzt oder gelöscht ist, hat noch eine Datei, vielleicht in einer
    /// späteren Fassung, oder es ist weggelegt. Ein neuer Versuch derselben Welt gilt auch als spätere Fassung, hier wie in
    /// `Worlds::catch`: Dass der davor zu früh weicht, sieht nur `owed`. Was der Spieler hergab, ist selbst weggelegt.
    fn caught(&self, before: Holds) -> Check {
        let ((save, places, beside), laid) = (self.worlds.disk.holds(), self.worlds.disk.laid());
        let now: Vec<_> = places.into_iter().flatten().chain(save).chain(beside).collect();
        let has = |id: u32| {
            let later = |on: &u32| *on > id && self.stands[*on as usize].origin == self.stands[id as usize].origin;
            now.iter().any(|on| *on == id || later(on)) || laid.contains(&id)
        };
        // Machte sie erst ein F5 so wertvoll, hält ihre Sicherung sie noch für weniger wert.
        let built = |id: &u32| self.stands[*id as usize].built && !self.by_f5.contains(id);
        let was = before.1.into_iter().flatten().filter(built).chain(before.0).chain(before.2);
        if let Some(id) = was.filter(|_| self.foreign.is_none()).find(|id| !has(*id)) {
            return Err(format!("{id} ist ersetzt oder gelöscht, und keine Datei hat sie"));
        }
        let gave = before.1.into_iter().flatten().filter(|id| self.gave.contains_key(id) && built(id));
        match gave.filter(|id| !now.contains(id)).find(|id| !laid.contains(id)) {
            Some(id) => Err(format!("{id} gab der Spieler her, und sie ist nicht weggelegt")),
            None => Ok(()),
        }
    }

    /// Die Datei steht.
    fn save(&mut self, spot: Spot) -> Check {
        let before = self.worlds.disk.holds();
        if spot == Spot::Save {
            self.owed.extend(self.only(true));
        }
        self.wants &= spot != Spot::Save;
        if spot == Spot::Save && !std::mem::replace(&mut self.stands[self.at as usize].built, true) {
            self.by_f5.insert(self.at);
        }
        self.worlds.disk.write(spot, &self.stand());
        self.replace_given();
        self.safe = Some(self.at);
        if spot == Spot::Save {
            self.known = self.safe;
        }
        self.caught(before)
    }

    /// Liegt auf dem Platz einer hergegebenen Welt jetzt eine andere, ist sie zu Recht fort.
    fn replace_given(&mut self) {
        let places = self.worlds.disk.holds().1;
        let replaced = |(id, slot): (&u32, &usize)| places[*slot].filter(|on| on != id).map(|_| *id);
        self.yielded.extend(self.gave.iter().filter_map(replaced));
    }

    /// Nimmt die Aufträge des Spiels entgegen, wie `Game::carry_out`.
    pub fn carry_out(&mut self) -> Check {
        for what in std::mem::take(&mut self.worlds.todo) {
            let harmless = matches!(what, Do::Run(_) | Do::Tell(..) | Do::Log(_) | Do::Event(_));
            check!(harmless || !self.worlds.gone(), "{what:?} an eine ausgefallene Simulation");
            match what {
                Do::Jump(_) => self.queue.push_back(Command::Jump),
                Do::CancelJump => self.cancelled = true,
                Do::Generate(seed) => self.queue.push_back(Command::Generate(seed)),
                Do::Load(spot) => self.queue.push_back(Command::Load(spot)),
                Do::Save(spot) => self.queue.push_back(Command::Save(spot)),
                Do::Run(on) => self.running = on,
                Do::Tell(text, error, _) => {
                    self.warned |= text.contains("bekommt keinen Platz");
                    self.said.push((text, error));
                }
                Do::Log(_) | Do::Event(_) => {}
            }
        }
        Ok(())
    }

    /// Nahm oder ersetzte jemand, was dort lag, und das Spiel hat seitdem nicht nachgesehen?
    fn stale(&self, slot: usize) -> bool {
        self.worlds.mine[slot] != self.worlds.disk.head(Spot::Place(slot)) && self.worlds.mine[slot].is_some()
    }

    /// Welche Welten im Menü stehen.
    fn shown(&self) -> Vec<Shown> {
        let places = self.worlds.disk.holds().1;
        let there = self.worlds.all.iter().filter(|l| !self.stale(l.slot));
        let ends = |l| self.worlds.entry(l).ends != Ends::Never;
        there.map(|l| (l.way, places[l.slot].unwrap_or(u32::MAX), ends(l))).collect()
    }

    /// Was in den Dateien liegt und im Menü steht. Nur das Alter der Welten kennt [`Memory`] nicht.
    pub fn seen(&self) -> String {
        let (save, places, mut beside) = self.worlds.disk.holds();
        beside.sort();
        let menu: Vec<_> = self.worlds.all.iter().map(|l| Entry { at: None, ..self.worlds.entry(l) }).collect();
        format!("{save:?} {places:?} {beside:?} {:?} {menu:?}", self.worlds.disk.laid())
    }

    /// Die Antworten auf die Frage, die offen ist: jede Zeile, und eine Absage. Ihre Folge auf dem Schirm hängt am Alter, und
    /// das kennt [`Memory`] nicht.
    pub fn answers(&self) -> Option<Vec<Yield>> {
        let rows = self.worlds.choice()?.rows;
        let mut all: Vec<_> = rows.iter().map(|row| row.1).chain([Yield::Nothing]).collect();
        all.sort_by_key(|what| if let Yield::World(way) = what { way.0 } else { u32::MAX });
        Some(all)
    }

    /// Ein Schritt, danach sieht ein Bild nach. `Ok(false)`: Den gibt es hier nicht.
    pub fn step(&mut self, step: Step, pick: usize) -> Result<bool, String> {
        let was = self.shown();
        (self.passed, self.ended, self.robbed) = (false, false, None);
        // Eine Frage liegt über allem, und wer beendet, formt nichts mehr.
        let open = self.worlds.asked.clone();
        let asked = self.worlds.choice();
        let free = asked.is_none() && !self.worlds.leaving();
        let v = self.view();
        let next = self.stands.len() as u32;
        let from = if self.queue.contains(&Command::Stroke) { next } else { self.at };
        match step {
            Stroke if free && self.worlds.closed().is_none() => {
                self.worlds.touch();
                self.shaped |= !self.worlds.free();
                self.queue.push_back(Command::Stroke);
            }
            F5 if free => self.worlds.save(&v),
            F9 | Jump | Island | Rewind if free && self.worlds.free() => {
                let wish = match step {
                    F9 => Wish::Load,
                    Jump => Wish::Jump(100.0),
                    Island => Wish::Island(next + 1000),
                    _ if was.is_empty() => return Ok(false),
                    _ => Wish::Rewind(was[pick % was.len()].0),
                };
                (self.from, self.bare, self.tries) = (from, false, true);
                self.worlds.go(wish, &v);
            }
            Cancel if free && self.worlds.jump().is_some() => {
                self.worlds.cancel_jump();
            }
            Answer => {
                let (Some(asked), Some(all)) = (&asked, self.answers()) else { return Ok(false) };
                let wish = self.worlds.asked.as_ref().unwrap().0;
                self.tries = true;
                let what = all[pick % all.len()];
                match what {
                    Yield::World(way) => {
                        check!(wish.to() != Some(way), "bietet das Ziel an");
                        let on = was.iter().find(|(w, ..)| *w == way);
                        let stale = self.worlds.left(way).is_some_and(|l| self.stale(l.slot));
                        check!(on.is_some() || stale, "bietet eine Welt an, die es nicht gibt");
                        self.gave.extend(on.map(|on| on.1).zip(self.worlds.left(way).map(|l| l.slot)));
                    }
                    Yield::Shown if wish == Wish::Save => self.forgone = self.worlds.disk.holds().0,
                    Yield::Shown => self.bare |= wish != Wish::Keep,
                    Yield::Nothing => {}
                }
                self.worlds.answer(what, &v);
                check!(self.worlds.choice().as_ref() != Some(asked), "fragt dasselbe noch einmal");
            }
            Sim | Fails => {
                if !self.work(step == Sim)? {
                    return Ok(false);
                }
            }
            Calm => self.drain()?,
            Wait => {
                self.now += AUTOSAVE;
                self.worlds.tick(true, &self.view());
            }
            // Während die andere Welt noch nicht im Bild ist, startet ihn niemand.
            Lapse if self.jumping.is_none() && (!self.late || self.running) && !self.worlds.gone() => {
                self.running = true;
                let Stand { island, year, built, .. } = self.stand();
                self.new_stand(island, year + 1.0, built);
                self.meet();
                if pick % 8 == 7 {
                    self.worlds.failed(Failed::Step, "Fehler".into(), &self.view());
                }
            }
            Dies if !self.worlds.gone() => {
                self.queue.clear();
                (self.jumping, self.late, self.from) = (None, false, self.at);
                self.worlds.failed(Failed::Thread, "Fehler".into(), &self.view());
            }
            Blind if !self.blind => self.blind = true,
            Quit | SaveAndQuit if self.worlds.leaving == Leaving::No => {
                let free = self.worlds.free();
                self.promised = self.has_room();
                self.worlds.leave(step == SaveAndQuit);
                self.wants = step == SaveAndQuit && self.worlds.leaving();
                if free && self.worlds.leaving() {
                    self.from = from;
                }
            }
            Dock => self.dock(pick, false)?,
            Crash => self.crash(pick)?,
            // Kommt er in der Sekunde, in der die Simulation schon schreibt oder lädt, hilft nichts.
            Foreign | Delete | Swap | Take if self.queue.iter().all(|c| *c == Command::Stroke) => {
                let (save, places, _) = self.worlds.disk.holds();
                let slot = pick % PLACES;
                let (spot, old) = match step {
                    Foreign | Delete => (Spot::Save, save),
                    _ => (Spot::Place(slot), places[slot]),
                };
                if old.is_none() && matches!(step, Delete | Take) || spot != Spot::Save && self.foreign.is_some() {
                    return Ok(false);
                }
                let new = matches!(step, Foreign | Swap).then_some(next);
                (self.robbed, self.promised) = (old, false);
                if spot != Spot::Save {
                    self.strange[slot] = new;
                }
                match new {
                    Some(id) => {
                        self.lines += 1;
                        let line = self.lines;
                        let stand =
                            Stand { id, island: 7, year: 0.5, built: true, world: 0, line, origin: id, parent: None };
                        self.stands.push(stand);
                        self.worlds.disk.write(spot, &stand);
                        self.owed.extend((step == Foreign).then_some(id));
                    }
                    None => self.worlds.disk.delete(spot),
                }
                // Was nur dort lag, nahm der andere mit.
                let gone = |id: &u32| old == Some(*id) && !self.found(*id);
                let lost: Vec<_> = self.owed.iter().copied().filter(gone).collect();
                lost.iter().for_each(|id| _ = self.owed.remove(id));
                let gone = |id: &u32| old == Some(*id) && !self.holds(*id, true);
                (self.safe, self.before) = (self.safe.filter(|id| !gone(id)), self.before.filter(|id| !gone(id)));
                // Machte erst das F5 sie so wertvoll, ist auch das fort.
                if let Some(id) = old.filter(|id| step == Foreign && self.by_f5.contains(id) && self.at != *id) {
                    self.stands[id as usize].built = false;
                }
            }
            _ => return Ok(false),
        }
        self.frame()?;
        self.look_after(&was, self.worlds.asked != open)?;
        Ok(true)
    }

    /// Alles, was ansteht, gelingt.
    fn drain(&mut self) -> Check {
        for _ in 0..50 {
            self.carry_out()?;
            if !self.work(true)? {
                return Ok(());
            }
        }
        Err("kommt nie zur Ruhe".into())
    }

    /// Was `Game` in jedem Bild tut.
    fn frame(&mut self) -> Check {
        self.carry_out()?;
        let calm = !self.queue.contains(&Command::Stroke);
        let w = &self.worlds;
        self.began |= w.asked.is_none() && w.free() && w.saving.is_empty() && !w.leaving();
        self.worlds.tick(calm, &self.view());
        self.warned |= matches!(self.worlds.asked, Some((Wish::Keep, None)));
        self.carry_out()?;
        if self.worlds.leaving() && !self.ended && self.worlds.exit(&self.view()) {
            check!(!self.wants, "„Speichern und beenden“ endet ohne Spielstand");
            self.dock(1, true)?;
        }
        self.carry_out()?;
        Ok(())
    }

    /// Ist für die Welt im Bild beim Beenden noch Platz, und legte dort niemand etwas hin, von dem das Spiel nichts weiß?
    fn has_room(&self) -> bool {
        let room = self.worlds.room(self.worlds.worth(), When::Closes);
        room.is_some_and(|slot| self.worlds.mine[slot] == self.worlds.disk.head(Spot::Place(slot)))
    }

    /// Das Programm endet, wie in `Game::finish`. `asked`: Der Spieler wählte „Beenden“, sonst nahm er das Dock. Ist `pick`
    /// durch vier teilbar, scheitert, was noch zu schreiben ist.
    fn dock(&mut self, pick: usize, asked: bool) -> Check {
        self.carry_out()?;
        // Sie weicht oder springt schon, oder der Spieler hat das Ende bestätigt: Es zählt, was er dabei sah.
        let settled = asked || self.queue.iter().any(|c| !matches!(c, Command::Stroke | Command::Save(_)));
        let promised = if asked { self.promised } else { self.has_room() };
        let expected = self.worlds.room(self.worlds.worth(), When::Closes).is_some();
        let questioned = self.worlds.asked.is_some();
        self.worlds.finish(&self.view());
        // Neben einem anderen Spiel, und wo nirgends Platz ist, bleibt sie ungesichert. Davor warnt der Dialog zum Beenden,
        // und das Dock zeigt keinen: Da muss er es vorher gelesen haben, sobald sie im Bild war, oder die Frage, welche weicht,
        // steht gerade offen. Dass jemand anderes einen Platz nahm, merkt das Spiel vielleicht erst jetzt.
        let taken = expected || self.strange.iter().any(Option::is_some);
        let told = asked || self.warned || questioned || !self.began || self.late || taken;
        let nowhere = self.foreign.is_some()
            || self.worlds.room(self.worlds.worth(), When::Closes).is_none() && !promised && told;
        self.carry_out()?;
        let mut ok = !self.worlds.gone();
        // Einen Sprung oder Wechsel, der noch nicht begann, lässt die Simulation aus.
        for command in std::mem::take(&mut self.queue) {
            match command {
                Command::Stroke => {
                    let Stand { island, year, .. } = self.stand();
                    self.new_stand(island, year, true);
                    (self.struck, self.jumping) = (self.at, None);
                }
                Command::Save(_) if pick.is_multiple_of(4) => ok = false,
                Command::Save(spot) => self.save(spot)?,
                _ => {}
            }
        }
        // Fiel der Renderer aus, räumt das Spiel nicht auf.
        let sure = ok && !self.blind;
        let before = self.worlds.disk.holds();
        self.worlds.ended(sure);
        self.caught(before)?;
        // Mitten im Sprung zählt der Stand davor, wenn es ihn gibt.
        let base = match self.before.filter(|_| self.jumping == Some(false)) {
            Some(before) => before,
            None if settled => self.from.max(self.struck),
            None => self.at,
        };
        // Oder er ließ sie ausdrücklich gehen.
        let gone = settled && self.bare;
        // Räumt das Spiel nicht auf, weiß es auch von der letzten Datei nichts. Finden muss sie der nächste Start.
        let found = if sure { self.newest(base) } else { self.lying(base).max() };
        let excused = !self.stands[base as usize].built || !ok || nowhere || gone;
        check!(found.is_some() || excused, "{base} im Bild ist nach dem Ende fort");
        let found = found.filter(|id| ok && self.stands[*id as usize].built);
        self.replaces(found);
        found.filter(|_| gone).map(|id| self.owed.remove(&id));
        self.restart(pick / 4);
        Ok(())
    }

    /// Das Spiel ist weg, und die Simulation schrieb vorher vielleicht noch etwas, von dem es nichts erfuhr.
    fn crash(&mut self, pick: usize) -> Check {
        for _ in 0..pick % 3 {
            match self.queue.pop_front() {
                Some(Command::Save(spot)) => self.save(spot)?,
                Some(Command::Stroke) => {
                    let Stand { island, year, .. } = self.stand();
                    self.new_stand(island, year, true);
                }
                // In einer anderen Welt oder Zeit schreibt sie nichts mehr.
                _ => break,
            }
        }
        self.replaces(None);
        // Verschwand der Spielstand eben erst, weiß das Spiel noch nicht, dass eine Sicherung davon nun die einzige ist.
        let robbed = self.worlds.head.is_some() && self.worlds.head != self.worlds.disk.head(Spot::Save);
        if robbed {
            let kept = self.worlds.going.as_ref().and_then(|going| going.kept);
            let filed = self.worlds.all.iter().chain(&kept).filter(|l| l.filed).map(|l| l.slot);
            let own = self.worlds.own.filter(|own| Some(own.at) == self.worlds.filed).map(|own| own.slot);
            let places = self.worlds.disk.holds().1;
            filed.chain(own).filter_map(|slot| places[slot]).for_each(|id| _ = self.owed.remove(&id));
        }
        // Ebenso, wenn damit oder mit ihrer Sicherung die Welt im Bild fort ist und nur noch der Stand vor ihrem letzten
        // Sprung daliegt.
        let kept = self.worlds.going.as_ref().and_then(|going| going.kept).map(|l| l.slot);
        if robbed && self.worlds.reloads()
            || self.worlds.own.map(|own| own.slot).or(kept).is_some_and(|slot| self.stale(slot))
        {
            let places = self.worlds.disk.holds().1;
            let past = self.worlds.all.iter().filter(|l| l.past).filter_map(|l| places[l.slot]);
            past.for_each(|id| _ = self.owed.remove(&id));
        }
        self.restart(pick / 3);
        Ok(())
    }

    /// Diesen Stand der Welt im Bild hat eine Datei. Dann zählen die vor ihren Sprüngen nicht mehr.
    fn replaces(&mut self, found: Option<u32>) {
        let there = |id: &u32| self.holds(*id, true) && self.stands[*id as usize].built;
        let id = found.or_else(|| self.safe.or(self.before).filter(there));
        // Der, in den er gerade zurückgeht, zählt weiter. Fiel die Simulation aus, vielleicht dabei.
        let to = self.worlds.going.as_ref().and_then(|going| going.wish.to());
        let to = self.leads.iter().find(|(way, _)| Some(*way) == to).map(|(_, id)| *id);
        let counts = |before: &&u32| id.is_none_or(|id| id == **before) || to == Some(**before) || self.worlds.gone();
        let before: Vec<_> = self.earlier.iter().chain(&self.before).copied().filter(|id| !counts(&id)).collect();
        before.iter().for_each(|id| _ = self.owed.remove(id));
        self.owed.extend(id);
    }

    /// Ein neues Spiel im selben Ordner.
    fn restart(&mut self, pick: usize) {
        self.ended = true;
        self.worlds = Worlds::new(self.worlds.disk.take());
        self.start(pick % 3 == 1);
    }

    /// Findet der Spieler diesen Stand?
    fn found(&self, id: u32) -> bool {
        // Solange ein Sprung oder Wechsel läuft, weiß das Menü noch nichts von der Welt, aus der er gerade geht. Ist die
        // Simulation ausgefallen, zählt erst der nächste Start.
        self.holds(id, self.worlds.gone() || self.worlds.going.as_ref().is_some_and(|going| !going.trusts))
    }

    /// Hat ihn eine Datei, von der das Spiel weiß? Mit `own` auch die der Welt im Bild.
    fn holds(&self, id: u32, own: bool) -> bool {
        let (save, places, beside) = self.worlds.disk.holds();
        let kept = self.worlds.going.as_ref().and_then(|going| going.kept);
        let own = self.worlds.own.filter(|_| own).map(|own| (own.slot, own.worth));
        let mut all = self.worlds.all.iter().chain(&kept).map(|l| (l.slot, l.worth)).chain(own);
        let worthy = |worth| worth == Worth::Built || !self.by_f5.contains(&id);
        let listed = self.foreign.is_none() && all.any(|(slot, worth)| places[slot] == Some(id) && worthy(worth));
        save == Some(id) || beside.contains(&id) || listed
    }

    /// Stimmt nach dem Schritt noch alles?
    fn look_after(&mut self, was: &[Shown], asks: bool) -> Check {
        let now = self.shown();
        let places = self.worlds.disk.holds().1;
        // Im Ordner eines anderen Spiels rührt es keine Sicherung an.
        check!(self.foreign.is_none_or(|before| before == places), "schreibt in einen fremden Ordner");
        for (slot, id) in self.strange.iter().enumerate().filter(|(_, id)| id.is_some()) {
            check!(places[slot] == *id, "was jemand auf Platz {slot} legte, ist fort");
        }
        for (k, l) in self.worlds.all.iter().enumerate() {
            if self.stale(l.slot) {
                continue;
            }
            let Some(id) = places[l.slot] else { return Err(format!("Platz {} im Menü ist leer", l.slot)) };
            check!(self.worlds.all[..k].iter().all(|o| o.slot != l.slot), "zwei Welten auf Platz {}", l.slot);
            check!(self.worlds.own.is_none_or(|own| own.slot != l.slot), "die im Bild liegt auf Platz {}", l.slot);
            let stand = self.stands[id as usize];
            let says = l.world.map(|w| (w.island, w.year));
            check!(says == Some((stand.island.into(), stand.year)), "{id} heißt im Menü {says:?}");
            let theirs = self.foreign.is_some() || self.by_f5.contains(&id);
            check!(!stand.built || l.worth == Worth::Built || theirs, "{id} gilt nicht als geformt");
            match self.leads.iter().find(|(way, _)| *way == l.way) {
                Some((_, to)) => check!(*to == id, "der Weg nach {to} führt jetzt nach {id}"),
                None => self.leads.push((l.way, id)),
            }
        }
        // Und enden soll nur einer, der in dieselbe Welt führt.
        for (_, id, _) in now.iter().filter(|(_, id, ends)| *ends && self.stands[*id as usize].built) {
            let line = self.stands[*id as usize].line;
            check!(line == self.line, "der Weg nach {id} in Welt {line} soll enden, im Bild ist {}", self.line);
        }
        self.replace_given();
        // Wer in der Welt bleibt, behält auch den Weg, der erst mit dem nächsten Sprung endet.
        for (way, id, ends) in was {
            let there = now.iter().any(|(w, ..)| w == way) || self.found(*id) || self.at == *id;
            // Eine unberührte Insel macht ihr Seed jederzeit wieder.
            let Stand { built, year, .. } = self.stands[*id as usize];
            let slight = !built && (self.tries || year == 0.0);
            let may = self.passed || self.ended || self.yielded.contains(id) || !ends || slight;
            let may = may || self.robbed == Some(*id);
            check!(there || may, "der Weg nach {id} ist fort, obwohl niemand ging");
        }
        self.tries &= self.worlds.going.is_some() || self.worlds.asked.is_some() || !self.queue.is_empty();
        self.bare &= self.worlds.going.is_some() || self.worlds.asked.is_some();
        // Nichts Geformtes geht verloren. Ein Weg, der enden sollte, endet nur, wenn der Spieler hier weitergebaut hat, oder
        // vor einen Sprung führte.
        let may = |id: &u32| self.passed && (self.shaped || self.behind.contains(id));
        let ended = was.iter().filter(|(way, id, ends)| *ends && may(id) && now.iter().all(|(w, ..)| w != way));
        ended.for_each(|(_, id, _)| _ = self.owed.remove(id));
        if self.worlds.going.is_none() {
            self.shaped = false;
            self.behind.clear();
        }
        if self.worlds.free() {
            self.owed.extend(self.only(false));
        }
        let lost: Vec<_> = self.owed.iter().copied().filter(|id| !self.found(*id)).collect();
        for id in lost {
            check!(self.yielded.contains(&id) || self.forgone == Some(id), "{id} ist fort");
            self.owed.remove(&id);
        }
        // Wollte er mit F5 beenden, und es wurde nichts daraus, behält er, was er dafür hergab.
        let stayed = self.wants && !self.worlds.leaving();
        self.wants &= !stayed;
        if stayed || self.worlds.given.is_none() && self.queue.iter().all(|c| !matches!(c, Command::Save(_))) {
            self.gave.clear();
        }
        self.forgone.take_if(|_| self.worlds.saving.is_empty() && !self.worlds.forgoes);
        // Gewarnt wird nur, wenn wirklich nirgends Platz ist, und gefragt auch.
        let held = |slot: &usize| {
            let l = self.worlds.all.iter().find(|l| l.slot == *slot);
            self.worlds.blocked[*slot]
                || self.strange[*slot].is_some()
                || l.is_some_and(|l| {
                    l.worth == Worth::Built || self.worlds.last == Some(l.way) && l.worth > Worth::Fresh
                })
        };
        let open = (0..SLOTS).filter(|slot| !held(slot)).count();
        let owned = self.worlds.disk.owned().is_ok();
        let full = open == 0 && held(&RESERVE);
        let excused = !owned || self.worlds.failing || full;
        check!(!self.worlds.unguarded() || excused, "warnt, obwohl {open} Plätze frei sind");
        if let Some((wish, None)) = self.worlds.asked.as_ref().filter(|_| asks) {
            let needs = if matches!(wish, Wish::Keep | Wish::Save) { 1 } else { 2 };
            check!(open < needs, "fragt für {wish:?}, obwohl {open} Plätze frei sind");
        }
        Ok(())
    }

    /// Am Ende jeder Folge: Beantwortet die Simulation alles, hängt nichts.
    pub fn rests(&mut self) -> Check {
        self.ended = false;
        for _ in 0..4 {
            self.drain()?;
            self.frame()?;
        }
        let w = &self.worlds;
        let waits = w.going.as_ref().is_some_and(|going| !self.blind || !going.met);
        check!(!waits && w.saving.is_empty(), "hängt: {:?}, {:?}", w.going, w.saving);
        check!(!w.leaving() || w.asked.is_some(), "endet nicht");
        Ok(())
    }
}
