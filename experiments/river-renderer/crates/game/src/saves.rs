//! Ort des Spielstands. Es gibt genau einen Platz; `RR_SAVES` nennt einen anderen Ordner.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::worlds::{Disk, Spot};

/// Datei des einen Spielstands. Den Ordner legt [`prepare`] an.
pub fn file() -> PathBuf {
    folder(|v| std::env::var_os(v).filter(|v| !v.is_empty())).join("welt.rsworld")
}

/// Plätze für Sicherungen, je rund 108 MB: vier geformte Inseln, die Welt im Bild und ihr Stand vor dem letzten Sprung.
/// Ohne Sprung passt noch eine fünfte. Danach fragt das Spiel, welche weicht.
pub const SLOTS: usize = 6;
/// Und einer dazu fürs Beenden: Das Dock und das Abmelden fragen nicht, welche weicht. Sonst kommt dorthin nur, wofür der
/// Spieler die Welt auf ihm hergab, die neue Fassung einer Welt, die er von dort holte, und beim Start ein aufgehobener
/// Spielstand ohne Platz. Eine Welt, die genau so im Spielstand steht, braucht keinen.
pub const RESERVE: usize = SLOTS;
/// Alle zusammen.
pub const PLACES: usize = SLOTS + 1;

/// Eine Sicherung neben dem Spielstand und im selben Format. Was auf welchem Platz liegt, weiß
/// [`crate::worlds`].
pub fn back(file: &Path, slot: usize) -> PathBuf {
    file.with_file_name(format!("zurueck-{}.rsworld", ["a", "b", "c", "d", "e", "f", "g"][slot]))
}

/// So heißt der Spielstand, den ein F5 ersetzt, bis er seinen Platz hat. Neben einem zweiten Spiel bekommt er keinen, und
/// jeder weitere braucht einen eigenen Namen.
fn stashes(file: &Path) -> impl Iterator<Item = PathBuf> {
    let name = |k| if k == 1 { "welt-davor.rsworld".into() } else { format!("welt-davor-{k}.rsworld") };
    (1..10).map(move |k| file.with_file_name(name(k)))
}

/// Hebt den Spielstand auf, bevor ihn ein F5 ersetzt: Er bekommt einen zweiten Namen, und wo das nicht geht, eine Kopie.
/// Danach gehört [`settle`] gerufen. `None`: Es gibt keinen.
fn set_aside(file: &Path) -> Result<Option<PathBuf>, String> {
    if !file.is_file() {
        return Ok(None);
    }
    let failed = |e| format!("Der vorige Spielstand lässt sich nicht aufheben: {e}. Nichts gespeichert");
    // Nie auf eine Datei, die schon daliegt: Vielleicht hat nur sie diese Welt.
    let Some(stash) = stashes(file).find(|stash| !lies(stash)) else {
        return Err(failed("Im Ordner liegen schon neun".into()));
    };
    let copy = || {
        let mut to = File::create_new(&stash)?;
        std::io::copy(&mut File::open(file)?, &mut to)?;
        // Gleich ist sie die einzige Fassung.
        to.sync_all()
    };
    // Ist der Spielstand ein Verweis, geht es um die Datei dahinter.
    let link = || std::fs::hard_link(file.canonicalize()?, &stash);
    link().or_else(|_| copy()).map_err(|e| {
        settle(file, &stash, None);
        failed(e.to_string())
    })?;
    Ok(Some(stash))
}

/// So viele Welten bleiben liegen, zu denen kein Weg mehr führt, je rund 108 MB. Die jüngste ist die 1.
pub const LAID: usize = 3;

/// `k` = 0: Sie kommt gerade erst.
pub fn laid(file: &Path, k: usize) -> PathBuf {
    file.with_file_name(format!("weggelegt-{k}.rsworld"))
}

/// Gleich ersetzt oder löscht das Spiel `old`, und keine andere Datei hat diese Welt: Unter einem zweiten Namen bleibt sie
/// liegen. Erst wenn sie den hat, weicht dafür die älteste weggelegte. `false`: Sie bekam keinen. FAT und exFAT kennen
/// keinen, und ein Verweis auf ein anderes Laufwerk hat hier auch keinen.
fn lay_by(file: &Path, old: &Path) -> bool {
    let push = || {
        let free = (1..LAID).find(|k| !lies(&laid(file, *k))).unwrap_or(LAID);
        for k in (0..free).rev() {
            let _ = std::fs::rename(laid(file, k), laid(file, k + 1));
        }
    };
    if lies(&laid(file, 0)) {
        // Beim letzten Mal kam ein Absturz dazwischen.
        push();
    }
    // Scheiterte danach das Schreiben, oder holte der Spieler sie zurück, liegt sie schon da.
    let new = head(old);
    let there = (1..=LAID).find(|k| new.is_some() && head(&laid(file, *k)) == new);
    let link = || std::fs::hard_link(old.canonicalize()?, laid(file, 0));
    let named = there.map_or_else(link, |k| std::fs::rename(laid(file, k), laid(file, 0))).is_ok();
    if named {
        push();
    }
    named
}

/// Was aus dem aufgehobenen Spielstand wurde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Settled {
    /// Überflüssig: Im Spielstand steht noch dieselbe Welt.
    Same,
    /// Er ist auf dem Platz.
    Placed,
    /// Er liegt weiter neben dem Spielstand.
    Apart,
}

/// Das F5 nach [`set_aside`] ist beantwortet, oder ein Absturz kam dazwischen. Steht im Spielstand noch dieselbe Welt wie
/// im aufgehobenen, sei der auch nur halb kopiert, ist er überflüssig. Sonst kommt er auf seinen Platz `to`: Erst jetzt
/// weicht, was dort liegt.
fn settle(file: &Path, stash: &Path, to: Option<usize>) -> Settled {
    // Einer, der sich nicht lesen lässt, ist nicht halb kopiert.
    let read = |old: &Vec<u8>| stash.metadata().is_ok_and(|m| m.len().min(HEAD) == old.len() as u64);
    if head(stash).filter(read).is_some_and(|old| head(file).is_some_and(|now| now.starts_with(&old))) {
        return if std::fs::remove_file(stash).is_ok() { Settled::Same } else { Settled::Apart };
    }
    let Some(place) = to.map(|slot| back(file, slot)).filter(|place| std::fs::rename(stash, place).is_ok()) else {
        return Settled::Apart;
    };
    // Schrieb ihn das Spiel, als die Uhr des Rechners falsch ging, gälte er dort als wertlos ([`left`]).
    if let Ok(f) = File::options().write(true).open(&place) {
        _ = f.metadata().and_then(|m| m.modified()).and_then(|at| date(&f, at.max(oldest())));
    }
    Settled::Placed
}

/// Der Kopf dieser Datei. Darin stehen Länge und Prüfsumme der ganzen Welt. Mehr zu lesen hielte das Bild an, die Datei hat
/// 100 MB. Leer, wenn sie sich nicht lesen lässt, und `None`, wenn es keine gibt.
pub fn head(path: &Path) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    let _ = path.is_file().then(|| File::open(path).and_then(|f| f.take(HEAD).read_to_end(&mut head)))?;
    Some(head)
}

/// Liegt hier etwas, und sei es ein Ordner oder ein Verweis ins Leere?
fn lies(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// So lang ist der Kopf eines Spielstands (`WorldSnapshot.headerLength`), und so beginnt er: Marke und Formatversion.
const HEAD: u64 = 28;
const MAGIC: &[u8] = b"RIVERSIM";
const VERSION: u32 = 12;

/// Die Plätze, auf denen frühere Sitzungen Sicherungen ließen, die wichtigste zuerst, und ob ein Strich sie formte
/// ([`rank`]). Eine ohne Rang entstand gerade erst, aus der Welt im Bild. Was keinen mehr hatte, fehlt.
fn left(file: &Path) -> Vec<(usize, bool)> {
    let written = |slot| Some((back(file, slot).metadata().ok()?.modified().ok()?, slot));
    let mut all: Vec<_> = (0..PLACES)
        .filter(|slot| back(file, *slot).is_file())
        .filter_map(written)
        .filter(|(at, _)| *at > year(21))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|(at, slot)| (slot, at > year(25))).collect()
}

/// Insel, Jahr und Alter der Welt in dieser Datei, ohne die 100 MB zu lesen. `None`: Es ist keine Welt oder die eines
/// anderen Programmstands. Das Datum der Datei sagt nur ihren Rang ([`rank`]), wann sie entstand, sagt das System extra. Was
/// vor 2000 liegt, ist keine Auskunft.
fn describe(world: &Path) -> Option<(u32, f64, Option<SystemTime>)> {
    let mut f = File::open(world).ok()?;
    let mut read = |skip: u64| {
        let mut bytes = [0; 12];
        f.seek(SeekFrom::Current(skip as i64)).and_then(|_| f.read_exact(&mut bytes)).ok().map(|()| bytes)
    };
    if read(0)?[..] != [MAGIC, &VERSION.to_le_bytes()].concat() {
        return None;
    }
    // Hinter dem Kopf die Einstellungen, davor ihre Länge, dann Seed und Jahr (`WorldSnapshot.encode`).
    let long = u32::from_le_bytes(read(HEAD - 12)?[..4].try_into().ok()?);
    let world = read(u64::from(long).checked_sub(8)?)?;
    let (seed, year) = world.split_at(4);
    let year = f64::from_le_bytes(year.try_into().ok()?);
    let at = f.metadata().and_then(|m| m.created()).ok().filter(|at| *at > oldest());
    (year.is_finite() && year >= 0.0).then_some((u32::from_le_bytes(seed.try_into().ok()?), year, at))
}

/// Früher ist keine geformte Welt entstanden, sagt die Uhr des Rechners auch 1970 (leerer Akku, noch kein Netz).
fn oldest() -> SystemTime {
    year(30)
}

/// Der 1. Januar so viele Jahre nach 1970, auf einen Tag genau.
fn year(after: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(after * 8766 * 3600)
}

/// Hält den Rang der Plätze `mine` (`Worlds::order`) in der Dateizeit fest. So findet der nächste Start nach einem Absturz
/// dasselbe vor wie nach dem Beenden, auch wenn die wichtigere Datei die ältere ist. Eine Sicherung, die danach kommt,
/// ist von selbst die jüngste.
///
/// Eine geformte trägt die Uhrzeit, eine Insel, auf der nur Zeit verging, ein Datum Ende 1993, und was nichts zählt, eines
/// von Anfang 1990. Früher als 1980 geht auf FAT und exFAT nicht, und wegen der Ortszeit dort trennt [`left`] die drei mit
/// einem Jahr Abstand. Nimmt ein Dateisystem gar kein Datum an, gilt nach einem Absturz jede Sicherung als geformt und die
/// jüngste als wichtigste.
fn rank(file: &Path, order: &[(usize, bool)], mine: &[bool; PLACES]) {
    // Auch der erste liegt etwas zurück: Die Uhr der Dateien geht einige Millisekunden nach.
    let now = SystemTime::now().max(oldest() + Duration::from_secs(3600));
    for slot in (0..PLACES).filter(|slot| mine[*slot]) {
        let place = order.iter().position(|(s, _)| *s == slot);
        let at = place.map_or(year(20), |k| {
            let youngest = if order[k].1 { now } else { year(24) };
            youngest - Duration::from_secs(10 * (k as u64 + 1))
        });
        // Auf manchen Plätzen liegt nichts.
        let _ = File::options().write(true).open(back(file, slot)).and_then(|f| date(&f, at));
    }
}

/// Setzt das Datum der Datei. Läge es vor dem ihrer Entstehung, zöge macOS dieses mit, und die Welt hätte beim nächsten Start
/// kein Alter mehr: Es kommt danach wieder hin.
fn date(file: &File, at: SystemTime) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let born = file.metadata().and_then(|m| m.created());
    file.set_modified(at)?;
    #[cfg(target_os = "macos")]
    if let Ok(born) = born {
        use std::os::macos::fs::FileTimesExt;
        file.set_times(std::fs::FileTimes::new().set_created(born))?;
    }
    Ok(())
}

/// Legt den Ordner für `file` an.
fn prepare(file: &Path) -> Result<(), String> {
    let Some(dir) = file.parent() else { return Ok(()) };
    std::fs::create_dir_all(dir).map_err(|e| format!("Ordner {} lässt sich nicht anlegen: {e}", dir.display()))
}

/// Der Ordner des Spielstands `file`.
pub struct Folder {
    pub file: PathBuf,
    /// Hält ihn für dieses Spiel. `Err`: Weshalb es dort nichts von selbst sichert, ordnet oder löscht.
    hold: Result<Option<File>, String>,
}

impl Folder {
    /// Vor [`open`] rührt das Spiel nichts an.
    pub fn closed(file: PathBuf) -> Folder {
        Folder { file, hold: Err("Das Spiel beginnt gerade erst".into()) }
    }

    pub fn path(&self, spot: Spot) -> PathBuf {
        match spot {
            Spot::Save => self.file.clone(),
            Spot::Place(slot) => back(&self.file, slot),
        }
    }
}

impl Disk for Folder {
    fn owned(&self) -> Result<(), String> {
        self.hold.as_ref().map(drop).map_err(String::clone)
    }

    fn prepare(&self) -> Result<(), String> {
        prepare(&self.file)
    }

    fn head(&self, spot: Spot) -> Option<Vec<u8>> {
        head(&self.path(spot))
    }

    fn taken(&self, slot: usize) -> bool {
        lies(&back(&self.file, slot))
    }

    fn set_aside(&mut self) -> Result<Option<PathBuf>, String> {
        set_aside(&self.file)
    }

    fn settle(&mut self, stash: &Path, to: Option<usize>) -> Settled {
        settle(&self.file, stash, to)
    }

    fn lay_by(&mut self, spot: Spot) -> bool {
        lay_by(&self.file, &self.path(spot))
    }

    fn describe(&self, slot: usize) -> Option<(u32, f64, Option<SystemTime>)> {
        describe(&back(&self.file, slot))
    }

    fn rank(&mut self, order: &[(usize, bool)], mine: &[bool; PLACES]) {
        rank(&self.file, order, mine);
    }

    fn remove(&mut self, slot: usize) {
        let _ = std::fs::remove_file(back(&self.file, slot));
    }
}

/// Öffnet den Ordner von `file` beim Start, räumt auf und liefert, was auf den Plätzen liegt ([`left`]). Ein Ablauf
/// (`scripted`) lässt ihn, wie er ist, und hält ihn nicht: Das Spiel, das der Mensch daneben startet, sicherte sonst die
/// ganze Sitzung nichts von selbst.
pub fn open(file: &Path, scripted: bool) -> (Folder, Vec<(usize, bool)>) {
    if scripted {
        return (Folder { file: file.into(), hold: Err("Ein Ablauf sichert nichts".into()) }, Vec::new());
    }
    let hold = claim(file);
    if hold.is_ok() {
        if let Some(old) = former(file) {
            move_in(&old, file);
        }
        sweep(file);
        // Einer ohne Platz, nach einem Absturz oder aus einem zweiten Spiel. Ist keiner frei, bleibt er liegen.
        // `.neu` hieß er bis Dezember 2026.
        for stash in stashes(file).chain([file.with_file_name("welt-davor.neu")]).filter(|stash| stash.is_file()) {
            // Ist er überflüssig, weicht für ihn nichts.
            if settle(file, &stash, None) == Settled::Same {
                continue;
            }
            let counts = left(file);
            let free = |slot: &usize| {
                let path = back(file, *slot);
                !lies(&path) || path.is_file() && counts.iter().all(|(on, _)| on != slot)
            };
            // Ob zu Recht nichts zählt, was dort liegt, weiß nach einem Absturz niemand.
            let to = (0..PLACES).find(free);
            if let Some(slot) = to
                && head(&back(file, slot)) != head(file)
            {
                lay_by(file, &back(file, slot));
            }
            settle(file, &stash, to);
        }
    }
    (Folder { file: file.into(), hold }, left(file))
}

/// Wo frühere Fassungen unter Windows speicherten: in `%TEMP%`, das Windows von selbst leert. `None`: Hier kommt von dort
/// nichts her.
fn former(file: &Path) -> Option<PathBuf> {
    let ours = std::env::var_os("RR_SAVES").is_none_or(|v| v.is_empty()) && file == self::file();
    (cfg!(windows) && ours).then(|| std::env::temp_dir().join(renderer::resources::APP_ID))
}

/// Holt alle Welten aus dem Ordner `old` zu `file`. Keine ersetzt dabei eine andere: Ist ihr Name hier vergeben, wird sie
/// ein aufgehobener Spielstand, und [`open`] gibt ihr einen Platz. Was sich nicht holen lässt, bleibt, wo es ist.
fn move_in(old: &Path, file: &Path) {
    if old.canonicalize().ok() == file.parent().and_then(|dir| dir.canonicalize().ok()) {
        return;
    }
    let entries = old.read_dir().into_iter().flatten().flatten().map(|entry| entry.path());
    let mut worlds: Vec<_> = entries.filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "rsworld")).collect();
    // Wird es eng, zählt der Spielstand mehr als jede Sicherung.
    worlds.sort_by_key(|from| (from.file_name() != file.file_name(), from.clone()));
    for from in worlds {
        let own = from.file_name().map(|name| file.with_file_name(name));
        let moved = match own.into_iter().chain(stashes(file)).find(|to| !lies(to)) {
            Some(to) => std::fs::rename(&from, &to).or_else(|_| carry(&from, &to)).map_err(|e| e.to_string()),
            None => Err("Im neuen Ordner ist kein Name frei".into()),
        };
        crate::journal::last_words(&match moved {
            Ok(()) => format!("{} liegt jetzt bei den Spielständen", from.display()),
            Err(e) => format!("FEHLER {} bleibt dort liegen: {e}", from.display()),
        });
    }
}

/// Verschiebt eine Welt auf ein anderes Laufwerk. Unter `to` steht sie erst, wenn sie ganz ist, und danach geht die alte.
fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    let part = to.with_extension("umzug");
    let copy = || {
        let (mut old, mut new) = (File::open(from)?, File::create(&part)?);
        std::io::copy(&mut old, &mut new)?;
        // Daran hängt ihr Rang ([`rank`]).
        new.set_modified(old.metadata()?.modified()?)?;
        new.sync_all()?;
        drop((old, new));
        std::fs::rename(&part, to)
    };
    copy().inspect_err(|_| _ = std::fs::remove_file(&part))?;
    // Bliebe die alte daneben, käme sie bei jedem Start noch einmal.
    std::fs::remove_file(from).inspect_err(|_| _ = std::fs::remove_file(to))
}

/// Die Sperre unter Windows, das keinen Ordner sperrt. Die leere Datei bleibt liegen.
const LOCK: &str = ".sperre";

/// Der Ordner von `file` gehört diesem Spiel, solange der Rückgabewert lebt; nach einem Absturz gibt ihn das System frei.
/// Wo sich nichts sperren lässt, gilt er als frei (`None`: nicht einmal zu öffnen). Nur beim Start zu fragen: Wird er
/// später frei, liegen dort Sicherungen, von denen diese Sitzung nichts weiß.
fn claim(file: &Path) -> Result<Option<File>, String> {
    prepare(file)?;
    let name = file.parent().unwrap_or(file);
    let barred = |e| format!("In den Ordner {} lässt sich nichts schreiben: {e}", name.display());
    let lock = if cfg!(windows) {
        let lock = File::options().write(true).create(true).truncate(false).open(file.with_file_name(LOCK));
        Some(lock.map_err(barred)?)
    } else {
        File::open(name).ok()
    };
    if lock.as_ref().is_some_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock))) {
        return Err("Ein anderes RiverSim läuft schon".into());
    }
    let probe = file.with_file_name(".schreibprobe");
    File::create(&probe).and_then(|_| std::fs::remove_file(&probe)).map_err(barred)?;
    Ok(lock)
}

/// Geschrieben wird neben das Ziel, erst ganz am Ende umbenannt (`WorldSnapshot.write`). Stirbt das Spiel dabei, bleibt
/// das Bruchstück liegen, bis zu 100 MB: unter Linux als `.dat.nosync…`, unter macOS als `welt.rsworld.sb-…`. Nur
/// aufrufen, wem der Ordner gehört ([`claim`]).
fn sweep(file: &Path) {
    let targets = (0..PLACES).map(|slot| back(file, slot)).chain([file.into()]);
    let mac: Vec<_> = targets.filter_map(|f| Some(format!("{}.sb-", f.file_name()?.display()))).collect();
    let ours = |path: &Path| {
        let mut start = [0; 8];
        File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *b"RIVERSIM"
    };
    for entry in file.parent().and_then(|dir| dir.read_dir().ok()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let begins = |with: &str| name.to_string_lossy().starts_with(with);
        if mac.iter().any(|start| begins(start)) || begins(".dat.nosync") && ours(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn folder(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = var("RR_SAVES") {
        return dir.into();
    }
    let home = var("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else {
        var("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join(renderer::resources::APP_ID)
}

#[cfg(test)]
pub mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// Ein eigener Ordner je Aufruf, den es noch nicht gibt. Am Ende ist er fort.
    pub struct Dir(pub PathBuf);

    impl Dir {
        pub fn new() -> Dir {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!("riversim-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
            Dir(std::env::temp_dir().join(name))
        }

        pub fn file(&self) -> PathBuf {
            self.0.join("welt.rsworld")
        }

        #[cfg(unix)]
        fn mode(&self, bits: u32) {
            std::fs::set_permissions(&self.0, PermissionsExt::from_mode(bits)).unwrap();
        }

        /// Namen und Inhalt der Dateien darin, ohne die Sperre.
        fn lies(&self) -> Vec<(String, String)> {
            let text = |path: PathBuf| String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
            let entries = self.0.read_dir().unwrap().map(|e| e.unwrap()).filter(|e| e.file_name() != LOCK);
            let mut all: Vec<_> = entries.map(|e| (e.file_name().into_string().unwrap(), text(e.path()))).collect();
            all.sort();
            all
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// So beginnt die Datei einer Welt. `number` steht als Prüfsumme darin.
    pub fn world(number: u32, island: u32, year: f64) -> Vec<u8> {
        let settings = [7; 20];
        let long = [20_u64.to_le_bytes(), u64::from(number).to_le_bytes()].concat();
        let head = [MAGIC, &VERSION.to_le_bytes(), &long].concat();
        [&head[..], &20_u32.to_le_bytes(), &settings, &island.to_le_bytes(), &year.to_le_bytes()].concat()
    }

    pub fn number(world: &[u8]) -> Option<u32> {
        Some(u64::from_le_bytes(world.get(20..28)?.try_into().unwrap()) as u32)
    }

    const ALL: [bool; PLACES] = [true; PLACES];

    /// Keine Sicherung trifft je den Spielstand oder eine andere.
    #[test]
    fn backups_lie_beside_the_save() {
        let file = Path::new("/s/welt.rsworld");
        let places = (0..PLACES).map(|slot| back(file, slot));
        let mut all: Vec<_> = places.chain([file.into()]).chain(stashes(file)).collect();
        assert!(all.iter().all(|f| f.parent() == file.parent()));
        all.sort();
        all.dedup();
        assert_eq!(all.len(), PLACES + 1 + 9);
    }

    #[test]
    fn the_youngest_backup_comes_first() {
        let dir = Dir::new();
        let file = dir.file();
        assert!(left(&file).is_empty(), "ohne Ordner");
        prepare(&file).unwrap();
        std::fs::write(&file, "Spielstand").unwrap();
        assert!(left(&file).is_empty());
        let now = SystemTime::now();
        let slots = || left(&file).into_iter().map(|(slot, _)| slot).collect::<Vec<_>>();
        let cases: [(_, _, &[usize]); 4] = [(1, 60, &[1]), (0, 30, &[0, 1]), (2, 40, &[0, 2, 1]), (1, 10, &[1, 0, 2])];
        for (slot, ago, all) in cases {
            let written = std::fs::File::create(back(&file, slot)).unwrap();
            written.set_modified(now - Duration::from_secs(ago)).unwrap();
            assert_eq!(slots(), all);
        }
        // Der Rang zählt mehr als das Alter, und wer keinen hat, wird nicht mehr angeboten.
        for order in [&[(2, true), (0, true), (1, false)][..], &[(0, true), (2, false)], &[(1, false), (2, false)], &[]]
        {
            rank(&file, order, &ALL);
            assert_eq!(left(&file), order);
        }
        // FAT kennt nur Daten ab 1980 und gerade Sekunden, und in einer anderen Zeitzone liest es sich um Stunden versetzt.
        let order = [(1, true), (2, true), (0, false)];
        for hours in [0, 26] {
            rank(&file, &order[hours / 26..], &ALL);
            for slot in 0..3 {
                let f = std::fs::File::options().write(true).open(back(&file, slot)).unwrap();
                let at = f.metadata().unwrap().modified().unwrap();
                assert!(at > year(10));
                let even = at.duration_since(UNIX_EPOCH).unwrap().as_secs() / 2 * 2;
                f.set_modified(UNIX_EPOCH + Duration::from_secs(even + hours as u64 * 3600)).unwrap();
            }
            assert_eq!(left(&file), order[hours / 26..]);
        }
        // Eine neue Sicherung steht vorn, auch bevor sie einen Rang bekommt.
        rank(&file, &[(0, true), (2, false)], &ALL);
        std::fs::write(back(&file, 1), "neu").unwrap();
        assert_eq!(left(&file), [(1, true), (0, true), (2, false)]);
        std::fs::remove_file(back(&file, 0)).unwrap();
        rank(&file, &[(0, true), (2, true), (1, true)], &ALL);
        assert_eq!(slots(), [2, 1], "eine fehlt");
        assert_eq!(std::fs::read_to_string(back(&file, 1)).unwrap(), "neu");
    }

    /// Was die Sitzung weder vorfand noch schrieb, ist nicht ihres: Sie datiert es nicht, bietet keinen Ordner an, der wie
    /// eine Sicherung heißt, und schreibt nicht darüber.
    #[test]
    fn what_a_session_does_not_know_keeps_its_date() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        std::fs::create_dir(back(&file, 1)).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/nirgends", back(&file, 2)).unwrap();
        // Unter Windows braucht ein Verweis besondere Rechte.
        #[cfg(not(unix))]
        std::fs::create_dir(back(&file, 2)).unwrap();
        std::fs::write(back(&file, 0), "vorher").unwrap();
        let (mut folder, found) = open(&file, false);
        assert_eq!(found, [(0, true)]);
        let heads = (0..PLACES).filter(|slot| folder.head(Spot::Place(*slot)).is_some());
        assert_eq!(heads.collect::<Vec<_>>(), [0]);
        assert_eq!((0..PLACES).filter(|slot| folder.taken(*slot)).collect::<Vec<_>>(), [0, 1, 2]);
        std::fs::write(back(&file, 3), "von einem anderen").unwrap();
        let at = |slot| back(&file, slot).metadata().unwrap().modified().unwrap();
        let (theirs, ours) = (at(3), at(0));
        folder.rank(&[], &std::array::from_fn(|slot| slot == 0));
        assert_eq!(at(3), theirs);
        assert!(at(0) < ours, "die eigene zählt nicht mehr");
        assert_eq!(left(&file), [(3, true)]);
        // Nur auf einen freien Platz: Einen Ordner ersetzt der Spielstand davor nicht.
        std::fs::write(&file, "neu").unwrap();
        std::fs::write(stashes(&file).next().unwrap(), "davor").unwrap();
        let stash = stashes(&file).next().unwrap();
        assert_eq!(folder.settle(&stash, Some(1)), Settled::Apart);
        assert!(back(&file, 1).is_dir() && stash.is_file());
    }

    /// Die drei letzten bleiben, die jüngste vorn, und keine zweimal.
    #[test]
    fn three_worlds_without_a_way_stay_beside() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        let lie = || (0..=LAID).filter_map(|k| number(&std::fs::read(laid(&file, k)).ok()?)).collect::<Vec<_>>();
        let cases = [
            (1, &[1][..]),
            (2, &[2, 1]),
            (2, &[2, 1]),
            (3, &[3, 2, 1]),
            (1, &[1, 3, 2]),
            (4, &[4, 1, 3]),
            (5, &[5, 4, 1]),
        ];
        for (number, all) in cases {
            let place = back(&file, 0);
            let _ = std::fs::remove_file(&place);
            std::fs::write(&place, world(number, 1337, 0.0)).unwrap();
            lay_by(&file, &place);
            assert_eq!(lie(), all);
            assert!(place.is_file(), "sie weicht erst, wenn die neue dasteht");
        }
        lay_by(&file, &file);
        assert_eq!(lie(), [5, 4, 1], "für einen Spielstand, den es nicht gibt, weicht keine");
        std::fs::create_dir(&file).unwrap();
        lay_by(&file, &file);
        assert_eq!(lie(), [5, 4, 1], "und auch nicht, wenn sie keinen zweiten Namen bekommt");
        // Den Namen gab ihr der Spieler, um sie zurückzuholen.
        std::fs::rename(laid(&file, 1), back(&file, 1)).unwrap();
        std::fs::remove_file(back(&file, 0)).unwrap();
        std::fs::write(back(&file, 0), world(6, 1337, 0.0)).unwrap();
        lay_by(&file, &back(&file, 0));
        assert_eq!(lie(), [6, 4, 1], "die Lücke füllt sich, ohne dass eine weicht");
        // Absturz, bevor sie ihre Nummer hatte.
        std::fs::rename(laid(&file, 1), laid(&file, 0)).unwrap();
        lay_by(&file, &back(&file, 1));
        assert_eq!(lie(), [5, 6, 4]);
    }

    /// Das Menü nennt Insel und Jahr nur, wenn die Datei eine Welt dieses Programms ist: Aus einer fremden läse es irgendetwas.
    #[test]
    fn only_a_world_names_its_island() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        let ours = world(1, 1337, 250.0);
        let swapped = |at: usize, with: &[u8]| {
            let mut bytes = ours.clone();
            bytes[at..at + with.len()].copy_from_slice(with);
            bytes
        };
        let cases = [
            (ours.clone(), true),
            (swapped(8, &(VERSION - 1).to_le_bytes()), false),
            (swapped(0, b"RIVERSEE"), false),
            (ours[..60].to_vec(), false),
        ];
        for (bytes, is) in cases {
            std::fs::write(&file, &bytes).unwrap();
            let says = describe(&file).map(|(island, year, _)| (island, year));
            assert_eq!(says, is.then_some((1337, 250.0)), "{bytes:?}");
        }
        let swift = include_str!("../../../../../SimCore/Sources/SimCore/WorldSnapshot.swift");
        assert!(swift.contains(&format!("static let version: UInt32 = {VERSION}\n")));
        assert!(swift.contains(&format!("Array(\"{}\".utf8)", str::from_utf8(MAGIC).unwrap())));
    }

    /// Der Rang ändert nicht, wie alt eine Sicherung ist, auch wenn sie eine Weile nichts zählte. Nur macOS verschöbe das.
    #[test]
    fn the_rank_of_a_backup_leaves_its_age() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        std::fs::write(back(&file, 0), "Welt").unwrap();
        // Nicht jedes Dateisystem kennt es.
        let born = || std::fs::metadata(back(&file, 0)).unwrap().created().ok();
        let before = born();
        for order in [&[][..], &[(0, false)], &[(0, true)]] {
            rank(&file, order, &ALL);
            assert_eq!(born(), before, "{order:?}");
        }
    }

    /// Ein F5 ersetzt den Spielstand, und jede Welt steht dabei zu jeder Zeit in einer Datei. Erst danach weicht, was auf dem
    /// Platz für den davor liegt.
    #[test]
    fn a_replaced_save_gets_its_place() {
        let dir = Dir::new();
        let file = dir.file();
        assert_eq!(set_aside(&file), Ok(None), "ohne Ordner");
        prepare(&file).unwrap();
        // Wie `WorldSnapshot.write`: daneben schreiben, umbenennen.
        let write = |text: &str| {
            std::fs::write(dir.0.join("neu"), text).unwrap();
            std::fs::rename(dir.0.join("neu"), &file).unwrap();
        };
        let worlds = || dir.lies().into_iter().map(|(_, text)| text).collect::<Vec<_>>();
        std::fs::write(back(&file, 0), "alt").unwrap();
        write("Welt 1");
        for (then, to, settled, after) in [
            (None, Some(0), Settled::Same, vec!["Welt 1", "alt"]),
            (Some("Welt 2"), Some(0), Settled::Placed, vec!["Welt 2", "Welt 1"]),
            (Some("Welt 3"), None, Settled::Apart, vec!["Welt 2", "Welt 3", "Welt 1"]),
            (Some("Welt 4"), Some(1), Settled::Placed, vec!["Welt 2", "Welt 4", "Welt 1", "Welt 3"]),
        ] {
            let before = worlds();
            let stash = set_aside(&file).unwrap().unwrap();
            then.into_iter().for_each(write);
            assert!(before.iter().all(|world| worlds().contains(world)), "{then:?}: eine Welt steht in keiner Datei");
            assert_eq!(settle(&file, &stash, to), settled, "{then:?}");
            assert_eq!(worlds(), after, "{then:?}");
        }
        let stash = dir.0.join("welt-davor-2.rsworld");
        for part in ["", "Wel", "Welt 4"] {
            std::fs::write(&stash, part).unwrap();
            assert_eq!(settle(&file, &stash, Some(2)), Settled::Same, "kopiert bis „{part}“");
        }
        // Einer, der sich nicht lesen lässt, ist nicht leer. Für root gelten die Rechte nicht.
        #[cfg(unix)]
        {
            std::fs::write(&stash, "Welt 5").unwrap();
            std::fs::set_permissions(&stash, PermissionsExt::from_mode(0o000)).unwrap();
            assert_eq!(settle(&file, &stash, None), Settled::Apart);
            assert!(stash.is_file());
        }
        // Echte Welten erkennt es am Kopf und liest sie nicht: Der trägt die Prüfsumme.
        let swift = include_str!("../../../../../SimCore/Sources/SimCore/WorldSnapshot.swift");
        assert!(swift.contains(&format!("static let headerLength = {HEAD}\n")));
        assert!(swift.contains("[20..28) u64 FNV-1a-64 der Nutzdaten"));
    }

    /// Lässt sich der Spielstand nicht aufheben, ersetzt ihn auch nichts, und was daliegt, bleibt.
    #[test]
    fn nothing_replaces_a_save_that_cannot_be_kept() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        std::fs::write(&file, "Welt").unwrap();
        for (k, stash) in stashes(&file).enumerate() {
            std::fs::write(stash, format!("Welt {k}")).unwrap();
        }
        let before = dir.lies();
        assert!(set_aside(&file).unwrap_err().ends_with("schon neun. Nichts gespeichert"));
        assert_eq!(dir.lies(), before);
        let [first, second] = [0, 1].map(|k| stashes(&file).nth(k).unwrap());
        // Ein Ordner dieses Namens steht nur auf seinem Platz im Weg.
        [&first, &second].into_iter().for_each(|stash| std::fs::remove_file(stash).unwrap());
        std::fs::create_dir(&first).unwrap();
        assert_eq!(set_aside(&file), Ok(Some(second.clone())));
        #[cfg(unix)]
        {
            std::fs::remove_file(second).unwrap();
            dir.mode(0o500);
            // Für root gelten die Rechte nicht.
            let locked = std::fs::File::create(dir.0.join("probe")).is_err();
            let kept = set_aside(&file);
            dir.mode(0o700);
            assert!(!locked || kept.is_err());
        }
    }

    /// Aufgehobene Spielstände von einem Absturz oder einem zweiten Spiel kommen beim Start auf einen Platz. Ist keiner frei,
    /// bleiben sie liegen.
    #[test]
    fn a_save_left_aside_gets_a_place_at_the_start() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        std::fs::write(&file, "Spielstand").unwrap();
        for slot in 0..RESERVE {
            std::fs::write(back(&file, slot), format!("Insel {slot}")).unwrap();
        }
        // Diese zählt nichts mehr und darf weichen.
        rank(&file, &[], &std::array::from_fn(|slot| slot == 3));
        let aside = |texts: &[&str]| stashes(&file).zip(texts).for_each(|(to, text)| std::fs::write(to, text).unwrap());
        // Aber nicht für einen, der noch im Spielstand steht.
        let before = dir.lies();
        aside(&["Spielstand"]);
        drop(open(&file, false));
        assert_eq!(dir.lies(), before);
        aside(&["Spielstand", "davor", "noch davor", "ganz davor"]);
        let (_folder, found) = open(&file, false);
        assert_eq!(found.len(), PLACES);
        let now = dir.lies();
        let is = |name: &str| now.iter().find(|(n, _)| n == name).map(|(_, text)| text.as_str());
        assert_eq!([is("zurueck-d.rsworld"), is("zurueck-g.rsworld")], [Some("davor"), Some("noch davor")]);
        assert_eq!([is("welt-davor.rsworld"), is("welt-davor-4.rsworld")], [None, Some("ganz davor")]);
        assert_eq!(is("weggelegt-1.rsworld"), Some("Insel 3"));
        assert_eq!(now.len(), PLACES + 3);
    }

    /// Weicht dabei nur der Spielstand noch einmal, verdrängte er unter den weggelegten eine, die sonst nichts hat.
    #[test]
    fn a_copy_of_the_save_is_not_laid_by() {
        for (there, lies) in [("Spielstand", false), ("Insel", true)] {
            let dir = Dir::new();
            let file = dir.file();
            prepare(&file).unwrap();
            std::fs::write(&file, "Spielstand").unwrap();
            (0..PLACES).for_each(|slot| std::fs::write(back(&file, slot), "zählt").unwrap());
            std::fs::write(back(&file, 3), there).unwrap();
            rank(&file, &[], &std::array::from_fn(|slot| slot == 3));
            std::fs::write(dir.0.join("welt-davor.rsworld"), "davor").unwrap();
            drop(open(&file, false));
            assert_eq!(std::fs::read_to_string(back(&file, 3)).unwrap(), "davor");
            assert_eq!(laid(&file, 1).is_file(), lies, "{there}");
        }
    }

    /// Ein aufgehobener Spielstand ist eine geformte Welt, auch wenn er noch den alten Namen trägt oder die Uhr des Rechners
    /// beim Schreiben falsch ging.
    #[test]
    fn a_save_left_aside_counts_whatever_its_date() {
        for name in ["welt-davor.rsworld", "welt-davor.neu"] {
            let dir = Dir::new();
            prepare(&dir.file()).unwrap();
            std::fs::write(dir.0.join(name), "davor").unwrap();
            let f = File::options().write(true).open(dir.0.join(name)).unwrap();
            f.set_modified(UNIX_EPOCH + Duration::from_secs(3600)).unwrap();
            assert_eq!(open(&dir.file(), false).1, [(0, true)], "{name}");
            assert_eq!(dir.lies(), [("zurueck-a.rsworld".into(), "davor".into())]);
        }
    }

    /// Wer den Spielstand woanders liegen hat und hier einen Verweis: Aufgehoben wird die Welt, nicht der Verweis. Der zeigte
    /// nach dem F5 auf die neue.
    #[test]
    #[cfg(unix)]
    fn a_linked_save_is_kept_itself() {
        for written_through in [false, true] {
            let dir = Dir::new();
            let (file, there) = (dir.file(), dir.0.join("woanders"));
            prepare(&file).unwrap();
            std::fs::write(&there, "Welt 1").unwrap();
            std::os::unix::fs::symlink(&there, &file).unwrap();
            lay_by(&file, &file);
            let stash = set_aside(&file).unwrap().unwrap();
            std::fs::write(dir.0.join("neu"), "Welt 2").unwrap();
            std::fs::rename(dir.0.join("neu"), if written_through { &there } else { &file }).unwrap();
            assert_eq!(settle(&file, &stash, Some(0)), Settled::Placed);
            let is = [&file, &back(&file, 0), &laid(&file, 1)].map(|f| std::fs::read_to_string(f).unwrap());
            assert_eq!(is, ["Welt 2", "Welt 1", "Welt 1"]);
        }
    }

    /// Sonst schriebe ein zweites Spiel von selbst über den Rückweg des ersten.
    #[test]
    fn one_game_at_a_time_owns_the_folder() {
        let dir = Dir::new();
        let file = dir.file();
        let first = claim(&file);
        assert!(first.is_ok(), "beim ersten Start fehlt der Ordner noch");
        assert_eq!(claim(&file).unwrap_err(), "Ein anderes RiverSim läuft schon");
        drop(first);
        assert!(claim(&file).is_ok(), "bleibt nach dem Ende gesperrt");
        assert_eq!(dir.lies(), [], "die Probe bleibt liegen");
        std::fs::write(&file, "kein Ordner").unwrap();
        assert!(claim(&file.join("welt.rsworld")).is_err());
        // Schreiben ja, öffnen nein: Sperren lässt er sich nicht, sichern schon.
        #[cfg(unix)]
        {
            dir.mode(0o300);
            let free = claim(&file);
            dir.mode(0o700);
            assert!(free.is_ok(), "{free:?}");
        }
    }

    /// Unter Windows lagen sie in `%TEMP%`. Beim Umzug geht keine verloren, auch wenn es am neuen Ort schon welche gibt.
    #[test]
    fn worlds_from_the_old_folder_come_along() {
        for carried in [false, true] {
            let (old, new) = (Dir::new(), Dir::new());
            let file = new.file();
            [old.file(), file.clone()].iter().for_each(|file| prepare(file).unwrap());
            move_in(&new.0, &file);
            move_in(&old.0.join("fehlt"), &file);
            let names = ["welt.rsworld", "zurueck-a.rsworld", "zurueck-c.rsworld", "weggelegt-1.rsworld"];
            for name in names.into_iter().chain(["frames.log", "welt.rsworld.sb-5f0c1a2b-Xq7"]) {
                std::fs::write(old.0.join(name), name).unwrap();
            }
            rank(&old.file(), &[(2, true), (0, false)], &ALL);
            if carried {
                // Wie auf ein anderes Laufwerk.
                names.iter().for_each(|name| carry(&old.0.join(name), &new.0.join(name)).unwrap());
            } else {
                move_in(&old.0, &file);
            }
            let mut all = names.map(|name| (name.to_string(), name.to_string()));
            all.sort();
            assert_eq!(new.lies(), all);
            assert_eq!(left(&file), [(2, true), (0, false)], "ihr Rang kommt mit");
            assert_eq!(old.lies().len(), 2, "nur Welten ziehen um");

            // Eine ältere Fassung schrieb danach wieder dorthin.
            std::fs::write(old.file(), "später").unwrap();
            std::fs::write(back(&old.file(), 0), "Insel").unwrap();
            move_in(&old.0, &file);
            let now = new.lies();
            assert!(all.iter().all(|world| now.contains(world)), "{now:?}");
            let aside =
                ["welt-davor.rsworld", "welt-davor-2.rsworld"].map(|name| std::fs::read_to_string(new.0.join(name)));
            assert_eq!(aside.map(Result::unwrap), ["später", "Insel"]);
            assert_eq!(old.lies().len(), 2);
            let (_folder, found) = open(&file, false);
            assert_eq!(found.len(), 4, "auch sie haben einen Platz");
        }
    }

    /// Ist am neuen Ort kein Name mehr frei oder lässt sich dort nichts schreiben, bleibt die Welt am alten.
    #[test]
    fn a_world_that_cannot_move_stays() {
        let (old, new) = (Dir::new(), Dir::new());
        let file = new.file();
        [old.file(), file.clone()].iter().for_each(|file| prepare(file).unwrap());
        for taken in stashes(&file).skip(1).chain([file.clone(), back(&file, 0)]) {
            std::fs::write(taken, "hier").unwrap();
        }
        std::fs::write(back(&old.file(), 0), "Insel").unwrap();
        std::fs::write(old.file(), "Spielstand").unwrap();
        move_in(&old.0, &file);
        assert_eq!(std::fs::read_to_string(stashes(&file).next().unwrap()).unwrap(), "Spielstand", "er geht vor");
        assert_eq!(old.lies(), [("zurueck-a.rsworld".into(), "Insel".into())]);
        let before = new.lies();
        assert!(carry(&back(&old.file(), 0), &new.0.join("fehlt/zurueck-a.rsworld")).is_err());
        assert!(carry(&old.0.join("fehlt"), &new.0.join("neu.rsworld")).is_err());
        assert_eq!((old.lies().len(), new.lies()), (1, before));
    }

    /// `--check` oder `--lapse` läuft, und der Mensch startet daneben sein Spiel: Das hält den Ordner, findet alles vor und
    /// räumt auf. Der Ablauf rührt nichts an, gleich wer zuerst da war.
    #[test]
    fn a_script_leaves_the_folder_to_the_player() {
        let dir = Dir::new();
        let file = dir.file();
        prepare(&file).unwrap();
        for name in ["zurueck-b.rsworld", "welt-davor.rsworld", "welt.rsworld.sb-5f0c1a2b-Xq7"] {
            std::fs::write(dir.0.join(name), "RIVERSIM").unwrap();
        }
        let before = dir.lies();
        let script = open(&file, true);
        assert!(script.0.owned().is_err() && script.1.is_empty());
        assert_eq!(dir.lies(), before, "ein Ablauf räumt auf");
        let player = open(&file, false);
        assert_eq!(player.0.owned(), Ok(()), "der Ablauf hält den Ordner");
        let mut slots: Vec<_> = player.1.iter().map(|(slot, _)| *slot).collect();
        slots.sort();
        assert_eq!((slots, dir.lies().len()), (vec![0, 1], 2));
        assert!(open(&file, true).0.owned().is_err());
        assert!(open(&file, false).0.owned().is_err(), "ein Ablauf gab den Ordner des Spiels frei");
    }

    /// Nur Bruchstücke von Welten: Der Ordner kann auch anderen gehören (`RR_SAVES`).
    #[test]
    fn a_crash_while_writing_leaves_nothing_for_good() {
        let dir = Dir::new();
        let file = dir.file();
        sweep(&file);
        prepare(&file).unwrap();
        let world = "RIVERSIM und ein Stück Welt";
        for (name, text) in [
            ("welt.rsworld", world),
            ("zurueck-a.rsworld", world),
            (".dat.nosync3CFFEB.mpl6Pd", world),
            (".dat.nosync3D0019.RUA3gi", "etwas Fremdes"),
            ("welt.rsworld.sb-5f0c1a2b-Xq7", world),
            ("zurueck-d.rsworld.sb-5f0c1a2b-Zz1", ""),
            ("notizen.txt.sb-5f0c1a2b-Aa2", world),
        ] {
            std::fs::write(dir.0.join(name), text).unwrap();
        }
        sweep(&file);
        let left: Vec<_> = dir.lies().into_iter().map(|(name, _)| name).collect();
        let stays = [".dat.nosync3D0019.RUA3gi", "notizen.txt.sb-5f0c1a2b-Aa2", "welt.rsworld", "zurueck-a.rsworld"];
        assert_eq!(left, stays);
    }

    #[test]
    fn the_folder_follows_the_system() {
        let set = |pairs: &'static [(&str, &str)]| {
            folder(move |v| pairs.iter().find(|p| p.0 == v).map(|p| OsString::from(p.1)))
        };
        assert_eq!(set(&[("RR_SAVES", "/s"), ("HOME", "/h")]), Path::new("/s"));
        let home = set(&[("HOME", "/h"), ("APPDATA", "/a")]);
        let base = match std::env::consts::OS {
            "macos" => "/h/Library/Application Support",
            "windows" => "/a",
            _ => "/h/.local/share",
        };
        assert_eq!(home, Path::new(base).join("io.github.fruitseller.riversim"));
    }
}
