//! Was den Start verhindert, meldet das Programm mit Fehlercode, bevor es Fenster oder GPU anfasst, und schreibt es ins
//! Protokoll: Aus dem Bundle gestartet liest niemand stderr.
#![cfg(feature = "bridge")]

#[test]
fn a_broken_save_ends_the_program() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (broken, missing) = (dir.join("kaputt.rsworld"), dir.join("fehlt.rsworld"));
    // Ohne `RR_LOG` gilt das Protokoll neben den Bildern. Die gibt es hier nie, also steht es in dem des Spielers.
    let home = dir.join("heim");
    let logs = if cfg!(target_os = "macos") { "Library/Logs/RiverSim" } else { "logs" };
    let log = home.join(logs).join("frames.log");
    std::fs::write(&broken, "keine Welt").unwrap();
    let shots = dir.join("start-bilder");
    let _ = (std::fs::remove_file(&log), std::fs::remove_dir_all(&shots));
    for file in [broken, missing] {
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_riversim"))
            .args([file.as_os_str(), "--out".as_ref(), shots.as_os_str()])
            .env_remove("RR_LOG")
            .envs([("HOME", &home), ("RR_CACHE", &home)])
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

/// Auch eine falsche Angabe, dort ohne die Hilfe dahinter.
#[test]
fn a_wrong_argument_is_in_the_log() {
    let log = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("angabe.log");
    let _ = std::fs::remove_file(&log);
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_riversim"))
        .arg("--gibt-es-nicht")
        .env("RR_LOG", &log)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    let noted = std::fs::read_to_string(&log).unwrap();
    assert!(noted.ends_with("FEHLER unbekannte Angabe `--gibt-es-nicht`\n"), "{noted}");
}

/// Vertippt liefe die Messung sonst neben anderen schweren Jobs.
#[test]
#[cfg(unix)]
fn a_missing_gate_stops_the_measurement() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_riversim"))
        .args(["--lapse", "1"])
        .env("RR_GATE", "/gibt/es/nicht.sh")
        .env("RR_LOG", dir.join("schleuse.log"))
        .env_remove("RR_MESSUNG")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("RR_GATE: /gibt/es/nicht.sh ist keine Datei"), "{said}");
}
