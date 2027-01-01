//! Vor Windows 11 24H2 gilt `consoleAllocationPolicy` im Manifest nicht: Ein Doppelklick öffnet neben dem Spiel eine
//! Konsole. Schlösse der Spieler sie, beendete Windows das Spiel, ohne dass es die Welt sichern könnte.

use std::io::IsTerminal;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleProcessList(ids: *mut u32, count: u32) -> u32;
    fn SetStdHandle(which: i32, handle: *mut std::ffi::c_void) -> i32;
    fn FreeConsole() -> i32;
}

/// Löst die Konsole, wenn Windows sie nur für das Spiel anlegte. Aus einem Terminal gestartet gehört sie auch diesem und
/// bleibt. Vor der ersten Ausgabe und dem ersten Faden.
pub fn leave() {
    // SAFETY: `ids` fasst die zwei genannten Einträge. Noch benutzt niemand sonst die Griffe der Ausgabe.
    unsafe {
        let mut ids = [0; 2];
        if GetConsoleProcessList(ids.as_mut_ptr(), 2) != 1 {
            return;
        }
        // Mit der Konsole enden ihre Griffe, und Windows vergibt die Nummern neu: Eine Ausgabe träfe sonst die nächste Datei.
        let (input, output, error) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
        for (which, own) in [(-10, input.is_terminal()), (-11, output.is_terminal()), (-12, error.is_terminal())] {
            if own {
                SetStdHandle(which, std::ptr::null_mut());
            }
        }
        FreeConsole();
    }
}
