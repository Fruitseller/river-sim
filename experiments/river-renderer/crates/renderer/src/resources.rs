//! Wo die Dateien des Programms liegen: der EINE Ort für Shader, Material-Scans,
//! Kamerafahrten und den Platten-Cache (Tabelle: `docs/RELEASE.md`).
//!
//! Reihenfolge der Lese-Ordner: Umgebungsvariable (gilt auch, wenn der Ordner fehlt,
//! damit ein Tippfehler auffällt) → `../Resources/<name>` neben dem Programm
//! (App-Bundle) → `<name>` neben dem Programm → Quellbaum, in dem gebaut wurde.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Bundle-Kennung, zugleich Name des Cache-Ordners.
pub const APP_ID: &str = "io.github.fruitseller.riversim";

/// Shader-Wurzel (`RR_SHADERS`), zur Laufzeit gelesen, nicht eingebettet.
pub fn shaders() -> PathBuf {
    find("RR_SHADERS", "shaders", "../../shaders")
}

/// Material-Scans (`RR_MATERIALS`).
pub fn materials() -> PathBuf {
    find("RR_MATERIALS", "materials", "../../assets/materials")
}

/// Kamerafahrten (`RR_PATHS`).
pub fn paths() -> PathBuf {
    find("RR_PATHS", "paths", "../../paths")
}

/// Platten-Cache der Generatoren (`RR_CACHE`, sonst der Cache-Ordner des Nutzers). Er
/// entsteht beim ersten Schreiben; die Generatoren prüfen selbst, ob er zu ihren
/// Quellen passt, und rechnen ohne Schreibrecht jedes Mal neu.
pub fn cache() -> PathBuf {
    cache_in(|name| std::env::var_os(name).filter(|v| !v.is_empty()))
}

/// Protokoll der Bildzeiten (`RR_LOG` = Datei). Ein Ablauf ohne Fenster schreibt es zu seinen Bildern nach `out`: In dem
/// des Spielers schöbe er dessen Sitzungen hinaus.
pub fn log_file(out: Option<&Path>) -> PathBuf {
    log_in(|name| std::env::var_os(name).filter(|v| !v.is_empty()), out)
}

fn log_in(var: impl Fn(&str) -> Option<OsString>, out: Option<&Path>) -> PathBuf {
    match (var("RR_LOG"), out, var("HOME")) {
        (Some(file), ..) => file.into(),
        (_, Some(out), _) => out.join("frames.log"),
        (.., Some(home)) if cfg!(target_os = "macos") => Path::new(&home).join("Library/Logs/RiverSim/frames.log"),
        _ => cache_in(var).join("logs/frames.log"),
    }
}

fn cache_in(var: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = var("RR_CACHE") {
        return dir.into();
    }
    let base = if cfg!(target_os = "macos") {
        var("HOME").map(|h| Path::new(&h).join("Library/Caches"))
    } else if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from)
    } else {
        var("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| var("HOME").map(|h| Path::new(&h).join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join(APP_ID)
}

fn find(var: &str, name: &str, source: &str) -> PathBuf {
    let set = std::env::var_os(var).filter(|v| !v.is_empty());
    // Aufgelöst, damit auch ein Verweis auf das Programm im Bundle dessen Ordner findet.
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).ok();
    search(set, exe.as_deref().and_then(Path::parent), name, &Path::new(env!("CARGO_MANIFEST_DIR")).join(source))
}

fn search(set: Option<OsString>, exe_dir: Option<&Path>, name: &str, source: &Path) -> PathBuf {
    if let Some(dir) = set {
        return dir.into();
    }
    exe_dir
        .into_iter()
        .flat_map(|d| [d.join("../Resources").join(name), d.join(name)])
        .find(|d| d.is_dir())
        .unwrap_or_else(|| source.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" };

    #[test]
    fn variable_then_bundle_then_beside_then_source() {
        let root = std::env::temp_dir().join(format!("rr-resources-{}", std::process::id()));
        let exe = root.join("Contents/MacOS");
        std::fs::create_dir_all(&exe).unwrap();
        let source = Path::new("/quelle/shaders");
        let look = |set: Option<&str>| search(set.map(Into::into), Some(&exe), "shaders", source);
        assert_eq!(look(None), source);
        std::fs::create_dir_all(exe.join("shaders")).unwrap();
        assert_eq!(look(None), exe.join("shaders"));
        std::fs::create_dir_all(root.join("Contents/Resources/shaders")).unwrap();
        assert_eq!(look(None), exe.join("../Resources/shaders"));
        assert_eq!(look(Some("/gibt/es/nicht")), Path::new("/gibt/es/nicht"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_lives_in_the_users_cache_folder() {
        let home = |name: &str| (name == HOME).then(|| "/heim".into());
        let sub = match std::env::consts::OS {
            "macos" => "Library/Caches",
            "windows" => "",
            _ => ".cache",
        };
        assert_eq!(cache_in(home), Path::new("/heim").join(sub).join(APP_ID));
        assert_eq!(cache_in(|_| Some("/eigener".into())), Path::new("/eigener"));
    }

    /// Nur Sitzungen im Fenster stehen im Protokoll des Spielers.
    #[test]
    fn a_run_without_a_window_keeps_its_own_log() {
        let home = |name: &str| (name == HOME).then(|| "/heim".into());
        let out = Some(Path::new("/bilder"));
        assert!(log_in(home, None).starts_with("/heim"));
        assert_eq!(log_in(home, out), Path::new("/bilder/frames.log"));
        let set = |name: &str| (name == "RR_LOG").then(|| "/eigenes.log".into());
        assert_eq!([log_in(set, None), log_in(set, out)], [Path::new("/eigenes.log"); 2]);
    }

    /// Im Checkout finden alle drei Lese-Ordner ihre Dateien.
    #[test]
    fn source_tree_is_found() {
        for (dir, file) in [(shaders(), "common/frame.wgsl"), (materials(), "scan_albedo.png"), (paths(), "fluss.json")]
        {
            assert!(dir.join(file).is_file(), "{} fehlt", dir.join(file).display());
        }
    }
}
