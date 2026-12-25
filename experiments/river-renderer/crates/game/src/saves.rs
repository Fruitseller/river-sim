//! Ort des Spielstands. Es gibt genau einen Platz; `RR_SAVES` nennt einen anderen Ordner.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Datei des einen Spielstands. Den Ordner legt [`prepare`] an.
pub fn file() -> PathBuf {
    folder(|v| std::env::var_os(v).filter(|v| !v.is_empty())).join("welt.rsworld")
}

/// Plätze für Sicherungen, je rund 108 MB: vier geformte Inseln, die Welt im Bild und ihr Stand vor dem letzten Sprung.
/// Ohne Sprung passt noch eine fünfte. Danach fragt das Spiel, welche weicht (`Tasks::crowded`).
pub const SLOTS: usize = 6;
/// Und einer dazu, den nur das Beenden beschreibt: Das Dock und das Abmelden fragen nicht, welche weicht
/// (`Tasks::close`).
pub const RESERVE: usize = SLOTS;
/// Alle zusammen.
pub const PLACES: usize = SLOTS + 1;

/// Eine Sicherung neben dem Spielstand und im selben Format. Was auf welchem Platz liegt, weiß `Tasks`.
pub fn back(file: &Path, slot: usize) -> PathBuf {
    file.with_file_name(format!("zurueck-{}.rsworld", ["a", "b", "c", "d", "e", "f", "g"][slot]))
}

/// Der Spielstand, den das letzte F5 über einen fremden ersetzte.
pub fn former(file: &Path) -> PathBuf {
    file.with_file_name("welt-davor.rsworld")
}

/// Hebt den Spielstand auf, wenn es einen gibt, bevor ihn ein F5 ersetzt. Er bekommt nur einen zweiten Namen, und wo das
/// nicht geht, eine Kopie. [`former`] heißt er erst nach dem F5 ([`settle`]): Scheitert es, ist der davor noch da.
pub fn set_aside(file: &Path) -> Result<(), String> {
    settle(file, false);
    if !file.is_file() {
        return Ok(());
    }
    // Nie auf eine Datei, die schon daliegt: Ist es der zweite Name von neulich, leerte die Kopie den Spielstand selbst.
    let copy = || std::io::copy(&mut File::open(file)?, &mut File::create_new(aside(file))?).map(drop);
    std::fs::hard_link(file, aside(file)).or_else(|_| copy()).map_err(|e| {
        settle(file, false);
        format!("Der vorige Spielstand lässt sich nicht aufheben: {e}. Nichts gespeichert")
    })
}

fn aside(file: &Path) -> PathBuf {
    file.with_file_name("welt-davor.neu")
}

/// Das F5 nach [`set_aside`] ist geschrieben (`done`), oder es ist unklar, etwa nach einem Absturz: Dann gelang es nicht,
/// solange im Spielstand noch dieselbe Welt steht wie im aufgehobenen, sei der auch nur halb kopiert. `true`: Der ist
/// jetzt [`former`].
pub fn settle(file: &Path, done: bool) -> bool {
    // Im Kopf stehen Länge und Prüfsumme der ganzen Welt. Mehr zu lesen hielte das Bild an, die Datei hat 100 MB.
    let head = |path: &Path| {
        let mut head = Vec::new();
        File::open(path).and_then(|f| f.take(HEAD).read_to_end(&mut head)).map(|_| head)
    };
    if !done && head(&aside(file)).is_ok_and(|old| head(file).is_ok_and(|now| now.starts_with(&old))) {
        let _ = std::fs::remove_file(aside(file));
        return false;
    }
    std::fs::rename(aside(file), former(file)).is_ok()
}

/// So lang ist der Kopf eines Spielstands (`WorldSnapshot.headerLength`), und so beginnt er: Marke und Formatversion.
const HEAD: u64 = 28;
const MAGIC: &[u8] = b"RIVERSIM";
const VERSION: u32 = 12;

/// Die Plätze, auf denen frühere Sitzungen Sicherungen ließen, die wichtigste zuerst, und ob ein Strich sie formte
/// ([`rank`]). Eine ohne Rang entstand gerade erst, aus der Welt im Bild. Was keinen mehr hatte, fehlt.
pub fn left(file: &Path) -> Vec<(usize, bool)> {
    let written = |slot| Some((std::fs::metadata(back(file, slot)).ok()?.modified().ok()?, slot));
    let mut all: Vec<_> = (0..PLACES).filter_map(written).filter(|(at, _)| *at > year(21)).collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|(at, slot)| (slot, at > year(25))).collect()
}

/// Insel, Jahr und Alter der Sicherung auf diesem Platz, ohne die 100 MB zu lesen. `None`: Es ist keine Welt oder die eines
/// anderen Programmstands. Das Datum der Datei sagt nur ihren Rang ([`rank`]), wann sie entstand, sagt das System extra. Was vor 2000 liegt,
/// ist keine Auskunft.
pub fn describe(file: &Path, slot: usize) -> Option<(u32, f64, Option<SystemTime>)> {
    let mut f = File::open(back(file, slot)).ok()?;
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
    let at = f.metadata().and_then(|m| m.created()).ok().filter(|at| *at > self::year(30));
    (year.is_finite() && year >= 0.0).then_some((u32::from_le_bytes(seed.try_into().ok()?), year, at))
}

/// Der 1. Januar so viele Jahre nach 1970, auf einen Tag genau.
fn year(after: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(after * 8766 * 3600)
}

/// Hält den Rang der Plätze (`Tasks::order`) in der Dateizeit fest. So findet der nächste Start nach einem Absturz
/// dasselbe vor wie nach dem Beenden, auch wenn die wichtigere Datei die ältere ist. Eine Sicherung, die danach kommt,
/// ist von selbst die jüngste.
///
/// Eine geformte trägt die Uhrzeit, eine Insel, auf der nur Zeit verging, ein Datum Ende 1993, und was nichts zählt, eines
/// von Anfang 1990. Früher als 1980 geht auf FAT und exFAT nicht, und wegen der Ortszeit dort trennt [`left`] die drei mit
/// einem Jahr Abstand. Nimmt ein Dateisystem gar kein Datum an, gilt nach einem Absturz jede Sicherung als geformt und die
/// jüngste als wichtigste.
pub fn rank(file: &Path, order: &[(usize, bool)]) {
    // Auch der erste liegt etwas zurück: Die Uhr der Dateien geht einige Millisekunden nach.
    let now = SystemTime::now();
    for slot in 0..PLACES {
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
pub fn prepare(file: &Path) -> Result<(), String> {
    let Some(dir) = file.parent() else { return Ok(()) };
    std::fs::create_dir_all(dir).map_err(|e| format!("Ordner {} lässt sich nicht anlegen: {e}", dir.display()))
}

/// Was eine Sitzung im Ordner ihres Spielstands vorfindet.
pub struct Found {
    /// Hält ihn für dieses Spiel. `Err`: Weshalb es dort nichts von selbst sichert, ordnet oder löscht.
    pub folder: Result<Option<File>, String>,
    /// s. [`left`].
    pub left: Vec<(usize, bool)>,
    /// Liegt [`former`] da?
    pub former: bool,
}

/// Öffnet den Ordner von `file` beim Start und räumt auf. Ein Ablauf (`scripted`) lässt ihn, wie er ist, und hält ihn
/// nicht: Das Spiel, das der Mensch daneben startet, sicherte sonst die ganze Sitzung nichts von selbst.
pub fn open(file: &Path, scripted: bool) -> Found {
    if scripted {
        return Found { folder: Err("Ein Ablauf sichert nichts".into()), left: Vec::new(), former: false };
    }
    let folder = claim(file);
    if folder.is_ok() {
        sweep(file);
        settle(file, false);
    }
    Found { folder, left: left(file), former: former(file).is_file() }
}

/// Der Ordner von `file` gehört diesem Spiel, solange der Rückgabewert lebt; nach einem Absturz gibt ihn das System frei.
/// Wo sich nichts sperren lässt, gilt er als frei (`None`: nicht einmal zu öffnen). Nur beim Start zu fragen: Wird er
/// später frei, liegen dort Sicherungen, von denen diese Sitzung nichts weiß, und sie räumte sie weg.
pub fn claim(file: &Path) -> Result<Option<File>, String> {
    prepare(file)?;
    let name = file.parent().unwrap_or(file);
    let dir = File::open(name).ok();
    if dir.as_ref().is_some_and(|dir| matches!(dir.try_lock(), Err(TryLockError::WouldBlock))) {
        return Err("Ein anderes RiverSim läuft schon".into());
    }
    let probe = file.with_file_name(".schreibprobe");
    let written = File::create(&probe).and_then(|_| std::fs::remove_file(&probe));
    written.map_err(|e| format!("In den Ordner {} lässt sich nichts schreiben: {e}", name.display()))?;
    Ok(dir)
}

/// Geschrieben wird neben das Ziel, erst ganz am Ende umbenannt (`WorldSnapshot.write`). Stirbt das Spiel dabei, bleibt
/// das Bruchstück liegen, bis zu 100 MB: unter Linux als `.dat.nosync…`, unter macOS als `welt.rsworld.sb-…`. Nur
/// aufrufen, wem der Ordner gehört ([`claim`]).
pub fn sweep(file: &Path) {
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
    } else {
        var("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join(renderer::resources::APP_ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keine Sicherung trifft je den Spielstand oder eine andere.
    #[test]
    fn backups_lie_beside_the_save() {
        let file = Path::new("/s/welt.rsworld");
        let mut all: Vec<_> = (0..PLACES).map(|slot| back(file, slot)).chain([file.into(), former(file)]).collect();
        assert!(all.iter().all(|f| f.parent() == file.parent()));
        all.sort();
        all.dedup();
        assert_eq!(all.len(), PLACES + 2);
    }

    #[test]
    fn the_youngest_backup_comes_first() {
        let folder = std::env::temp_dir().join(format!("riversim-sicherungen-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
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
            rank(&file, order);
            assert_eq!(left(&file), order);
        }
        // FAT kennt nur Daten ab 1980 und gerade Sekunden, und in einer anderen Zeitzone liest es sich um Stunden versetzt.
        let order = [(1, true), (2, true), (0, false)];
        for hours in [0, 26] {
            rank(&file, &order[hours / 26..]);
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
        rank(&file, &[(0, true), (2, false)]);
        std::fs::write(back(&file, 1), "neu").unwrap();
        assert_eq!(left(&file), [(1, true), (0, true), (2, false)]);
        std::fs::remove_file(back(&file, 0)).unwrap();
        rank(&file, &[(0, true), (2, true), (1, true)]);
        assert_eq!(slots(), [2, 1], "eine fehlt");
        assert_eq!(std::fs::read_to_string(back(&file, 1)).unwrap(), "neu");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Das Menü nennt Insel und Jahr nur, wenn die Datei eine Welt dieses Programms ist: Aus einer fremden läse es irgendetwas.
    #[test]
    fn only_a_world_names_its_island() {
        let folder = std::env::temp_dir().join(format!("riversim-kopf-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        prepare(&file).unwrap();
        let world = |magic: &[u8], version: u32| {
            let sum = [0; HEAD as usize - 12];
            let (settings, long) = ([7; 20], 20_u32.to_le_bytes());
            let (seed, year) = (1337_u32.to_le_bytes(), 250_f64.to_le_bytes());
            std::fs::write(
                back(&file, 0),
                [magic, &version.to_le_bytes(), &sum, &long, &settings, &seed, &year].concat(),
            )
        };
        for (magic, version, is) in [(MAGIC, VERSION, true), (MAGIC, VERSION - 1, false), (b"RIVERSEE", VERSION, false)]
        {
            world(magic, version).unwrap();
            let says = describe(&file, 0).map(|(island, year, _)| (island, year));
            assert_eq!(says, is.then_some((1337, 250.0)), "{magic:?} {version}");
        }
        let swift = include_str!("../../../../../SimCore/Sources/SimCore/WorldSnapshot.swift");
        assert!(swift.contains(&format!("static let version: UInt32 = {VERSION}\n")));
        assert!(swift.contains(&format!("Array(\"{}\".utf8)", str::from_utf8(MAGIC).unwrap())));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Der Rang ändert nicht, wie alt eine Sicherung ist, auch wenn sie eine Weile nichts zählte. Nur macOS verschöbe das.
    #[test]
    fn the_rank_of_a_backup_leaves_its_age() {
        let folder = std::env::temp_dir().join(format!("riversim-alter-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        prepare(&file).unwrap();
        std::fs::write(back(&file, 0), "Welt").unwrap();
        // Nicht jedes Dateisystem kennt es.
        let born = || std::fs::metadata(back(&file, 0)).unwrap().created().ok();
        let before = born();
        for order in [&[][..], &[(0, false)], &[(0, true)]] {
            rank(&file, order);
            assert_eq!(born(), before, "{order:?}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Ein F5 ersetzt den fremden Spielstand, und jede Welt steht dabei zu jeder Zeit in einer Datei. Erst wenn es
    /// geschrieben ist, weicht der davor. Das gilt auch, wenn das Spiel dazwischen abstürzt (`done` = nein) oder beim
    /// Kopieren.
    #[test]
    fn a_replaced_save_stays_beside_the_new_one() {
        let folder = std::env::temp_dir().join(format!("riversim-davor-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        assert_eq!((set_aside(&file), settle(&file, true)), (Ok(()), false), "ohne Ordner");
        prepare(&file).unwrap();
        // Wie `WorldSnapshot.write`: daneben schreiben, umbenennen.
        let write = |text: &str| {
            std::fs::write(folder.join("neu"), text).unwrap();
            std::fs::rename(folder.join("neu"), &file).unwrap();
        };
        let lies = || {
            let mut all: Vec<_> = folder.read_dir().unwrap().map(|e| e.unwrap().path()).collect();
            all.sort();
            all.iter().map(|path| std::fs::read_to_string(path).unwrap()).collect::<Vec<_>>()
        };
        write("Welt 1");
        for (then, done, after) in [
            (None, false, vec!["Welt 1"]),
            (Some("Welt 2"), true, vec!["Welt 1", "Welt 2"]),
            (None, false, vec!["Welt 1", "Welt 2"]),
            (Some("Welt 3"), false, vec!["Welt 2", "Welt 3"]),
        ] {
            let before = lies();
            assert_eq!(set_aside(&file), Ok(()));
            then.into_iter().for_each(write);
            assert!(before.iter().all(|world| lies().contains(world)), "{then:?}: eine Welt steht in keiner Datei");
            assert_eq!(settle(&file, done), then.is_some(), "{then:?}");
            assert_eq!(lies(), after, "{then:?}");
            assert!(!settle(&file, true), "zweimal");
        }
        for part in ["", "Wel", "Welt 3"] {
            std::fs::write(aside(&file), part).unwrap();
            assert!(!settle(&file, false), "kopiert bis „{part}“");
            assert_eq!(lies(), ["Welt 2", "Welt 3"]);
        }
        // Der zweite Name von einem Absturz liegt noch da und lässt sich nicht entfernen: Beide sind dieselbe Datei.
        std::fs::hard_link(&file, aside(&file)).unwrap();
        let mode =
            |bits| std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(bits)).unwrap();
        mode(0o500);
        // Für root gelten die Rechte nicht, dort lässt er sich entfernen.
        let locked = std::fs::File::create(folder.join("probe")).is_err();
        let kept = locked.then(|| set_aside(&file));
        mode(0o700);
        let _ = std::fs::remove_file(folder.join("probe"));
        assert!(kept.is_none_or(|kept| kept.is_err()));
        assert!(!settle(&file, false));
        assert_eq!(lies(), ["Welt 2", "Welt 3"]);
        // Echte Welten erkennt es am Kopf und liest sie nicht: Der trägt die Prüfsumme.
        let swift = include_str!("../../../../../SimCore/Sources/SimCore/WorldSnapshot.swift");
        assert!(swift.contains(&format!("static let headerLength = {HEAD}\n")));
        assert!(swift.contains("[20..28) u64 FNV-1a-64 der Nutzdaten"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Sonst schriebe ein zweites Spiel von selbst über den Rückweg des ersten.
    #[test]
    fn one_game_at_a_time_owns_the_folder() {
        let folder = std::env::temp_dir().join(format!("riversim-ordner-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        let first = claim(&file);
        assert!(first.is_ok(), "beim ersten Start fehlt der Ordner noch");
        assert_eq!(claim(&file).unwrap_err(), "Ein anderes RiverSim läuft schon");
        drop(first);
        assert!(claim(&file).is_ok(), "bleibt nach dem Ende gesperrt");
        assert_eq!(folder.read_dir().unwrap().count(), 0, "die Probe bleibt liegen");
        std::fs::write(&file, "kein Ordner").unwrap();
        assert!(claim(&file.join("welt.rsworld")).is_err());
        // Schreiben ja, öffnen nein: Sperren lässt er sich nicht, sichern schon.
        let mode =
            |bits| std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(bits)).unwrap();
        mode(0o300);
        let free = claim(&file);
        mode(0o700);
        assert!(free.is_ok(), "{free:?}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// `--check` oder `--lapse` läuft, und der Mensch startet daneben sein Spiel: Das hält den Ordner, findet alles vor und
    /// räumt auf. Der Ablauf rührt nichts an, gleich wer zuerst da war.
    #[test]
    fn a_script_leaves_the_folder_to_the_player() {
        let folder = std::env::temp_dir().join(format!("riversim-ablauf-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        prepare(&file).unwrap();
        let scrap = folder.join("welt.rsworld.sb-5f0c1a2b-Xq7");
        for path in [back(&file, 1), aside(&file), former(&file), scrap] {
            std::fs::write(path, "RIVERSIM").unwrap();
        }
        let count = || folder.read_dir().unwrap().count();
        let script = open(&file, true);
        assert!(script.folder.is_err() && script.left.is_empty() && !script.former);
        assert_eq!(count(), 4, "ein Ablauf räumt auf");
        let player = open(&file, false);
        assert!(player.folder.is_ok(), "der Ablauf hält den Ordner");
        assert_eq!((player.left, player.former, count()), (vec![(1, true)], true, 2));
        assert!(open(&file, true).folder.is_err());
        assert!(open(&file, false).folder.is_err(), "ein Ablauf gab den Ordner des Spiels frei");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Nur Bruchstücke von Welten: Der Ordner kann auch anderen gehören (`RR_SAVES`).
    #[test]
    fn a_crash_while_writing_leaves_nothing_for_good() {
        let folder = std::env::temp_dir().join(format!("riversim-bruch-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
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
            std::fs::write(folder.join(name), text).unwrap();
        }
        sweep(&file);
        let mut left: Vec<_> = folder.read_dir().unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        let stays = [".dat.nosync3D0019.RUA3gi", "notizen.txt.sb-5f0c1a2b-Aa2", "welt.rsworld", "zurueck-a.rsworld"];
        assert_eq!(left, stays);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_folder_follows_the_system() {
        let set = |pairs: &'static [(&str, &str)]| {
            folder(move |v| pairs.iter().find(|p| p.0 == v).map(|p| OsString::from(p.1)))
        };
        assert_eq!(set(&[("RR_SAVES", "/s"), ("HOME", "/h")]), Path::new("/s"));
        let home = set(&[("HOME", "/h")]);
        let base = if cfg!(target_os = "macos") { "/h/Library/Application Support" } else { "/h/.local/share" };
        assert_eq!(home, Path::new(base).join("io.github.fruitseller.riversim"));
    }
}
