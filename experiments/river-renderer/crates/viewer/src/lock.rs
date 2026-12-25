//! Höchstens EIN schwerer Job (GPU, Kodierung, Build) zur Zeit auf diesem Mac,
//! über alle Agenten hinweg, und nur bei genug Akku: unter Volllast entlädt
//! sich der Akku trotz Netzteil, und bei leerem Akku laufen Messungen bis zu
//! viermal langsamer, taugen also ohnehin nichts.
//!
//! Der reguläre Weg ist die Schleuse `schwer.sh` (Freigabe, Akku, Netzteil,
//! Platz, Zeitgrenze). Wer `rr` direkt startet, landet trotzdem dort: liegt die
//! Schleuse neben dem genannten Export (`exports/_abgabe/schwer.sh`; `RR_GATE=<pfad>`
//! gilt stattdessen, leer = keine, wie in `scripts/gate.sh`), startet `rr` sich durch sie neu, mit unveränderter
//! Umgebung, also auch `RR_WER`. „Jetzt nicht“ (75) kommt als Exit-Code zurück.
//! Ohne Schleuse (frischer Klon) gilt hier dieselbe Sperre (Ordner `/tmp/rr-schwer.lock` mit der Datei
//! `pid`; der Eintrag eines toten Prozesses gilt als frei), Netzteil und Akku ab
//! `RR_MIN_BATT` (25) %. Hält sie schon ein Vorfahr (Schleuse, `rr locked`),
//! läuft der Befehl darunter mit.
//!
//! Wer nur wartet, trägt eine Marke `/tmp/rr-schwer.wait.<pid>`; `foreign`
//! zählt ihn dann nicht als laufenden Renderer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;

const LOCK: &str = "/tmp/rr-schwer.lock";

fn holder(lock: &Path) -> Option<u32> {
    std::fs::read_to_string(lock.join("pid")).ok()?.trim().parse().ok()
}

/// Halter aller Plätze der Schleuse: `LOCK` und daneben `…lock2`, `…lock3` und so fort.
fn holders(first: &Path) -> Vec<u32> {
    let (Some(dir), Some(name)) = (first.parent(), first.file_name().and_then(|n| n.to_str())) else { return vec![] };
    let slots = std::fs::read_dir(dir).into_iter().flatten().flatten();
    slots.filter(|e| e.file_name().to_string_lossy().starts_with(name)).filter_map(|e| holder(&e.path())).collect()
}

/// Gibt die Sperre beim Fallenlassen frei.
pub struct Guard {
    held: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.held {
            let _ = std::fs::remove_dir_all(LOCK);
        }
    }
}

/// Marke „wartet nur“, solange der Wert lebt.
struct Waiting(PathBuf);

impl Waiting {
    fn new() -> Waiting {
        let path = PathBuf::from(format!("/tmp/rr-schwer.wait.{}", std::process::id()));
        let _ = std::fs::write(&path, "");
        Waiting(path)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Stromversorgung für Protokoll und Sperre; leer, wo es kein `pmset` gibt.
#[derive(Clone, Debug, Default)]
pub struct Power {
    pub battery_percent: Option<u32>,
    pub on_mains: Option<bool>,
    /// Energiemodus: 0 automatisch, 1 sparsam, 2 hohe Leistung (`powermode`; ältere
    /// macOS-Versionen kennen nur `lowpowermode` 0/1). Am Akku gilt oft ein anderer.
    pub mode: Option<u32>,
}

fn output(command: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(command).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Power {
    pub fn now() -> Power {
        let settings = output("pmset", &["-g"]);
        output("pmset", &["-g", "batt"]).map_or(Power::default(), |t| Power::parse(&t, settings.as_deref()))
    }

    fn parse(batt: &str, settings: Option<&str>) -> Power {
        let percent = batt.split('%').next().and_then(|t| t.rsplit(|c: char| !c.is_ascii_digit()).next());
        Power {
            battery_percent: percent.filter(|_| batt.contains('%')).and_then(|p| p.parse().ok()),
            on_mains: Some(batt.contains("AC Power")),
            mode: settings.and_then(|t| {
                let mut lines = t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>());
                lines.find(|w| w.len() == 2 && matches!(w[0], "powermode" | "lowpowermode"))?[1].parse().ok()
            }),
        }
    }

    pub fn describe(&self) -> String {
        let Some(percent) = self.battery_percent else { return "Strom unbekannt".into() };
        let source = if self.on_mains == Some(true) { "Netzteil" } else { "NUR AKKU" };
        let mode = match self.mode {
            Some(0) => "automatisch",
            Some(1) => "STROMSPAREND",
            Some(2) => "hohe Leistung",
            _ => "unbekannt",
        };
        format!("Akku {percent} %, {source}, Energiemodus {mode}")
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "battery_percent": self.battery_percent, "on_mains": self.on_mains, "power_mode": self.mode,
        })
    }

    /// `least`: Akkugrenze in %.
    fn enough(&self, least: u32) -> bool {
        self.on_mains != Some(false) && self.battery_percent.is_none_or(|p| p >= least)
    }
}

/// Akkugrenze in % (`RR_MIN_BATT`).
fn least(set: Option<std::ffi::OsString>) -> anyhow::Result<u32> {
    let Some(text) = set else { return Ok(25) };
    let percent = text.to_str().and_then(|t| t.parse().ok()).filter(|p| *p <= 100);
    percent.with_context(|| format!("RR_MIN_BATT={text:?} ist keine Zahl von 0 bis 100 (%)"))
}

/// Prozessliste: pid → (Eltern-pid, Befehl samt Argumenten).
fn processes() -> HashMap<u32, (u32, String)> {
    let text = output("ps", &["-axo", "pid=,ppid=,args="]).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (pid, parent) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            Some((pid, (parent, parts.collect::<Vec<_>>().join(" "))))
        })
        .collect()
}

fn descends(all: &HashMap<u32, (u32, String)>, mut pid: u32, from: u32) -> bool {
    while pid > 1 {
        if pid == from {
            return true;
        }
        pid = all.get(&pid).map_or(0, |p| p.0);
    }
    false
}

/// Laufende fremde Renderer (rr, rr-…, rc, riversim) ohne eigene Verwandte und
/// ohne solche, die nur auf die Sperre warten oder nicht auf der GPU rechnen.
pub fn foreign() -> usize {
    let root = std::process::id();
    let all = processes();
    let renders = |args: &str| {
        let mut words = args.split_whitespace();
        let name = words.next().unwrap_or("").rsplit('/').next().unwrap_or("").to_lowercase();
        let idle = matches!(words.next(), Some("locked" | "steady" | "side" | "synth"));
        !idle && (name == "rr" || name == "riversim" || name == "rc" || name.starts_with("rr-"))
    };
    all.iter()
        .filter(|(pid, (_, args))| {
            renders(args)
                && !descends(&all, **pid, root)
                && !descends(&all, root, **pid)
                && !Path::new(&format!("/tmp/rr-schwer.wait.{pid}")).exists()
        })
        .count()
}

/// Die genannte Schleuse, sonst die zu den Exporten, die in den Argumenten vorkommen. Leer genannt heißt: keine.
fn gate(args: &[String], over: Option<std::ffi::OsString>) -> anyhow::Result<Option<PathBuf>> {
    if let Some(path) = over.map(PathBuf::from) {
        let none = path.as_os_str().is_empty();
        anyhow::ensure!(none || path.is_file(), "RR_GATE: {} ist keine Datei (leer = ohne Schleuse)", path.display());
        return Ok((!none).then_some(path));
    }
    let root = |arg: &String| {
        let path = std::path::absolute(arg).ok()?;
        path.ancestors().find(|p| p.file_name().is_some_and(|n| n == "exports")).map(Path::to_path_buf)
    };
    Ok(args.iter().filter_map(root).map(|r| r.join("_abgabe/schwer.sh")).find(|p| p.is_file()))
}

/// Misst der Befehl Zeiten? Dann muss er allein laufen (`RR_MESSUNG=1` der Schleuse).
fn measures(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "bench") || args.iter().any(|a| a == "--timings")
}

/// Nimmt die Sperre für einen schweren Job; wartet auf Akku und andere Jobs.
pub fn heavy() -> anyhow::Result<Guard> {
    let own = std::process::id();
    let all = processes();
    if holders(Path::new(LOCK)).into_iter().any(|h| descends(&all, own, h)) {
        return Ok(Guard { held: false });
    }
    // Hält kein Vorfahr einen Platz, geht es durch die Schleuse.
    let args: Vec<String> = std::env::args().collect();
    if let Some(gate) = gate(&args[1..], std::env::var_os("RR_GATE"))? {
        use std::os::unix::process::CommandExt;
        let mut job = std::process::Command::new(&gate);
        job.arg(std::env::current_exe()?).args(&args[1..]);
        if measures(&args[1..]) {
            job.env("RR_MESSUNG", "1");
        }
        // Ersetzt diesen Prozess; kehrt nur bei einem Fehler zurück.
        return Err(job.exec()).with_context(|| format!("Schleuse {} nicht startbar", gate.display()));
    }
    let least = least(std::env::var_os("RR_MIN_BATT"))?;
    let mut mark: Option<Waiting> = None;
    let mut told = String::new();
    loop {
        let holder = holder(Path::new(LOCK));
        let all = holder.map(|_| processes()).unwrap_or_default();
        if holder.is_some_and(|h| descends(&all, own, h)) {
            return Ok(Guard { held: false });
        }
        let power = Power::now();
        let (reason, pause) = if !power.enough(least) {
            (format!("{}, unter der Grenze", power.describe()), 30)
        } else {
            match std::fs::create_dir(LOCK) {
                Ok(()) => {
                    std::fs::write(Path::new(LOCK).join("pid"), format!("{own}\n")).context(LOCK)?;
                    return Ok(Guard { held: true });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).context(LOCK),
            }
            match holder {
                Some(h) if !all.contains_key(&h) => {
                    let _ = std::fs::remove_dir_all(LOCK);
                    continue;
                }
                Some(h) => (format!("{LOCK} hält {h}: {}", all[&h].1.chars().take(100).collect::<String>()), 1),
                None => (format!("{LOCK} ist belegt"), 1),
            }
        };
        if told != reason {
            eprintln!("rr wartet: {reason}");
            told = reason;
        }
        mark.get_or_insert_with(Waiting::new);
        std::thread::sleep(Duration::from_secs(pause));
    }
}

/// `rr locked <befehl…>`: führt einen fremden Befehl (etwa ffmpeg) unter der Sperre aus.
pub fn run(command: &[String]) -> anyhow::Result<()> {
    let (exe, args) = command.split_first().context("Aufruf: rr locked <befehl…>")?;
    let guard = heavy()?;
    let status =
        std::process::Command::new(exe).args(args).status().with_context(|| format!("{exe} nicht startbar"))?;
    drop(guard);
    std::process::exit(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_state_is_read_from_pmset() {
        let text = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=237)\t11%; charging; present: true\n";
        let p = Power::parse(text, Some(" standby 1\n powermode            2\n"));
        assert_eq!((p.battery_percent, p.on_mains, p.mode), (Some(11), Some(true), Some(2)));
        assert!(!p.enough(25) && p.enough(11));
        let p = Power::parse("Now drawing from 'Battery Power'\n -x\t100%; discharging\n", None);
        assert_eq!((p.battery_percent, p.on_mains), (Some(100), Some(false)));
        assert!(!p.enough(0), "ohne Netzteil nie");
        assert!(Power::default().enough(100), "ohne pmset (Linux) keine Grenze");
    }

    /// Vertippt liefe der schwere Job sonst ohne Schleuse oder unter der falschen Grenze.
    #[test]
    fn a_mistyped_guard_stops_the_job() {
        assert_eq!(least(None).unwrap(), 25);
        assert_eq!(least(Some("40".into())).unwrap(), 40);
        // Über 100 wartete der Job für immer.
        for text in ["", "40%", "vierzig", "101", "-1"] {
            assert!(least(Some(text.into())).is_err(), "{text}");
        }
        assert_eq!(gate(&[], Some("".into())).unwrap(), None);
        let said = gate(&[], Some("/gibt/es/nicht.sh".into())).unwrap_err().to_string();
        assert!(said.contains("/gibt/es/nicht.sh"), "{said}");
    }

    #[test]
    fn gate_is_found_next_to_the_export() {
        let root = std::env::temp_dir().join(format!("rr-gate-{}", std::process::id()));
        let gate_dir = root.join("exports/_abgabe");
        std::fs::create_dir_all(&gate_dir).unwrap();
        let args = ["shot".to_string(), root.join("exports/1337-nah").display().to_string()];
        assert_eq!(gate(&args, None).unwrap(), None);
        std::fs::write(gate_dir.join("schwer.sh"), "").unwrap();
        assert_eq!(gate(&args, None).unwrap(), Some(gate_dir.join("schwer.sh")));
        assert_eq!(gate(&["shot".into(), "synth".into()], None).unwrap(), None);
        assert_eq!(gate(&args, Some("".into())).unwrap(), None, "leer heißt auch hier ohne Schleuse");
        assert!(gate(&args, Some(gate_dir.clone().into())).is_err(), "ein Ordner ist keine");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_slot_of_the_gate_counts() {
        let root = std::env::temp_dir().join(format!("rr-slots-{}", std::process::id()));
        for (slot, pid) in [("x.lock", "11"), ("x.lock2", "22\n"), ("x.lock3", "33"), ("x.wait", "44"), ("x.lock4", "")]
        {
            std::fs::create_dir_all(root.join(slot)).unwrap();
            std::fs::write(root.join(slot).join("pid"), pid).unwrap();
        }
        let mut found = holders(&root.join("x.lock"));
        found.sort();
        assert_eq!(found, [11, 22, 33]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn timed_commands_ask_to_run_alone() {
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(measures(&args("bench exports/1337-nah")) && measures(&args("glide a --to b --timings")));
        assert!(!measures(&args("shot x --out bench")) && !measures(&args("path x --mp4 a.mp4")));
    }

    #[test]
    fn descent_follows_parents() {
        let all: HashMap<u32, (u32, String)> =
            [(5, 1), (9, 5), (12, 9)].map(|(p, parent)| (p, (parent, String::new()))).into();
        assert!(descends(&all, 12, 5) && descends(&all, 9, 9) && !descends(&all, 5, 12));
    }
}
