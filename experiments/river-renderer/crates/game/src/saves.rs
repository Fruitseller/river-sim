//! Ort des Spielstands. Wie Godot genau ein Platz; `RR_SAVES` nennt einen anderen Ordner.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Datei des einen Spielstands. Den Ordner legt [`prepare`] an.
pub fn file() -> PathBuf {
    folder(|v| std::env::var_os(v).filter(|v| !v.is_empty())).join("welt.rsworld")
}

/// Legt den Ordner für `file` an.
pub fn prepare(file: &Path) -> Result<(), String> {
    let Some(dir) = file.parent() else { return Ok(()) };
    std::fs::create_dir_all(dir).map_err(|e| format!("Ordner {} lässt sich nicht anlegen: {e}", dir.display()))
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
