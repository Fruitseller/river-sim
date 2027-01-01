//! Randloses Vollbild, umzuschalten mit F11 und im Menü Bild. Die letzte Wahl steht neben dem Spielstand und gilt beim
//! nächsten Start. Solange der Spieler nichts wählte, beginnt das Spiel im Fenster, außer auf einem Handheld: Windows, ein
//! kleiner Schirm ([`small`]), und der Controller führt, bevor die erste Insel da ist.
//!
//! macOS hat dafür den grünen Knopf und belegt F11 selbst. Dort bietet das Spiel nichts an und merkt sich nichts.

use std::path::{Path, PathBuf};

use winit::window::{Fullscreen, Window};

const OFFERED: bool = cfg!(not(target_os = "macos"));

pub struct Full {
    file: PathBuf,
    /// Was für diesen Start gilt. `None`: Der Spieler hat noch nie gewählt.
    chosen: Option<bool>,
}

impl Full {
    /// `given`: So verlangt es der Aufruf, nur für diesen Start. Ein Ablauf (`scripted`) misst nicht in der Größe, die der
    /// Spieler zufällig zuletzt wählte.
    pub fn open(file: PathBuf, given: Option<bool>, scripted: bool) -> Full {
        let chosen = given.or_else(|| if scripted { Some(false) } else { read(&file).filter(|_| OFFERED) });
        Full { file, chosen }
    }

    /// Damit öffnet das Fenster.
    pub fn first(&self) -> Option<Fullscreen> {
        borderless(self.chosen == Some(true))
    }

    /// Der Controller führt, und noch ist keine Insel da. Erst jetzt steht fest, ob es einen gibt: Windows nennt ihn nicht
    /// immer schon beim Öffnen des Fensters.
    pub fn greet(&self, window: &Window) {
        let fits = |m: winit::monitor::MonitorHandle| small(m.size().into(), m.scale_factor());
        if cfg!(windows) && self.chosen.is_none() && window.current_monitor().is_some_and(fits) {
            window.set_fullscreen(borderless(true));
        }
    }

    /// Der Spieler schaltet um. `Err`: Es gilt, aber nur bis zum Beenden.
    pub fn toggle(&mut self, window: &Window) -> Result<(), String> {
        if !OFFERED {
            return Ok(());
        }
        let on = window.fullscreen().is_none();
        window.set_fullscreen(borderless(on));
        self.chosen = Some(on);
        write(&self.file, on).map_err(|e| format!("Das Spiel kann sich das Vollbild nicht merken: {e}"))
    }

    /// Für den Eintrag im Menü, `None` = es gibt keinen.
    pub fn shown(&self, window: &Window) -> Option<bool> {
        OFFERED.then(|| window.fullscreen().is_some())
    }
}

/// Auf dem Schirm, auf dem das Fenster liegt.
fn borderless(on: bool) -> Option<Fullscreen> {
    on.then_some(Fullscreen::Borderless(None))
}

/// Höchstens 1280×800 logische Punkte: 7 Zoll mit 1080p und 150 %, 8 Zoll mit 1600p und 200 %. Ein kleines Notebook kann
/// genauso viele haben, deshalb entscheidet dazu der Controller.
fn small(size: [u32; 2], scale: f64) -> bool {
    let [wide, tall] = size.map(|s| f64::from(s) / scale);
    wide <= 1280.5 && tall <= 800.5
}

fn read(file: &Path) -> Option<bool> {
    match std::fs::read_to_string(file).ok()?.trim() {
        "an" => Some(true),
        "aus" => Some(false),
        _ => None,
    }
}

fn write(file: &Path, on: bool) -> std::io::Result<()> {
    file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(file, if on { "an" } else { "aus" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_handheld_has_a_small_screen() {
        for (size, scale) in [([1920, 1080], 1.5), ([1920, 1200], 1.5), ([2560, 1600], 2.0), ([1280, 800], 1.0)] {
            assert!(small(size, scale), "{size:?} mal {scale}");
        }
        for (size, scale) in [([1920, 1080], 1.0), ([1920, 1080], 1.25), ([1366, 768], 1.0), ([2560, 1440], 1.5)] {
            assert!(!small(size, scale), "{size:?} mal {scale}");
        }
    }

    /// Die Wahl gilt beim nächsten Start, aber nicht für Abläufe, und der Aufruf geht vor.
    #[test]
    fn the_last_choice_counts_at_the_next_start() {
        let dir = std::env::temp_dir().join(format!("riversim-vollbild-{}", std::process::id()));
        let file = dir.join("neu/vollbild.txt");
        let start = |given, scripted| Full::open(file.clone(), given, scripted).chosen;
        assert_eq!(start(None, false), None);
        for on in [true, false] {
            write(&file, on).unwrap();
            assert_eq!(start(None, false), OFFERED.then_some(on));
            assert_eq!([start(None, true), start(Some(!on), false)], [Some(false), Some(!on)]);
        }
        std::fs::write(&file, "kaputt").unwrap();
        assert_eq!(start(None, false), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
