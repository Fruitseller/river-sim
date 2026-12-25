//! Was den Start verhindert, meldet das Programm mit Fehlercode, bevor es Fenster oder GPU anfasst, und schreibt es ins
//! Protokoll: Aus dem Bundle gestartet liest niemand stderr.
#![cfg(feature = "bridge")]

#[test]
fn a_broken_save_ends_the_program() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (broken, missing) = (dir.join("kaputt.rsworld"), dir.join("fehlt.rsworld"));
    let log = dir.join("start.log");
    std::fs::write(&broken, "keine Welt").unwrap();
    let _ = std::fs::remove_file(&log);
    for file in [broken, missing] {
        let shots = dir.join("start-bilder");
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_riversim"))
            .args([file.as_os_str(), "--out".as_ref(), shots.as_os_str()])
            .env("RR_LOG", &log)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(1), "{said}");
        let what = format!("Spielstand {} lädt nicht", file.display());
        assert!(said.contains(&what), "{said}");
        let noted = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(noted.contains(&format!("FEHLER {what}")), "{noted}");
        assert!(!shots.exists(), "lief trotzdem an");
    }
}
