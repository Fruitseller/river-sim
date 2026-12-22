//! Start mit einem Spielstand, der nicht lädt: Das Programm endet mit Meldung und
//! Fehlercode, bevor es Fenster oder GPU anfasst.
#![cfg(feature = "bridge")]

#[test]
fn a_broken_save_ends_the_program() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (broken, missing) = (dir.join("kaputt.rsworld"), dir.join("fehlt.rsworld"));
    std::fs::write(&broken, "keine Welt").unwrap();
    for file in [broken, missing] {
        let shots = dir.join("start-bilder");
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_riversim"))
            .args([file.as_os_str(), "--out".as_ref(), shots.as_os_str()])
            .env("RR_LOG", dir.join("start.log"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(1), "{said}");
        assert!(said.contains(&format!("Spielstand {} lädt nicht", file.display())), "{said}");
        assert!(!shots.exists(), "lief trotzdem an");
    }
}
