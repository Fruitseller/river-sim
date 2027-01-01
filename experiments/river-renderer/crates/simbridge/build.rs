//! Baut die Swift-Bibliothek `RiverSimBridge` (`../../simbridge`) und linkt sie.
//!
//! - `SIMBRIDGE_LIB_DIR=<ordner>`: fertige Bibliothek von dort, kein Bau (so
//!   ruft der Release-Job cargo auf).
//! - `RS_SWIFT_BIN=<ordner>`: Toolchain an anderer Stelle, sonst `swift` aus dem
//!   PATH, sonst Swiftly unter `~/.local/share/swiftly`.
//!
//! Unter Windows linkt `ffi.rs` per `raw-dylib`, der Bau braucht dort also keine Importbibliothek
//! und im Kreuzbau nicht einmal die DLL. Die kommt nur neben das Programm.
//!
//! Gebaut wird immer mit `-c release`, auch für `cargo build` im dev-Profil:
//! Debug ist bei diesen Gittern zu langsam (AGENTS.md).

use std::env;
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const LIB_DIR: &str = "SIMBRIDGE_LIB_DIR";
const SWIFT_BIN: &str = "RS_SWIFT_BIN";

fn main() {
    println!("cargo:rerun-if-env-changed={LIB_DIR}");
    println!("cargo:rerun-if-env-changed={SWIFT_BIN}");

    // Nicht `canonicalize`: Dessen `\\?\`-Pfade unter Windows nähme `swift` womöglich nicht an.
    let renderer = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    // Nur unter Windows, das keinen rpath kennt: Neben dem Programm findet es die DLL, und `cargo test` und `cargo run`
    // nehmen diesen Ordner in den Suchpfad auf. OUT_DIR liegt darin unter `build/`.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let beside = out.ancestors().find(|dir| dir.ends_with("build")).unwrap().with_file_name("RiverSimBridge.dll");
    let lib_dir = match env::var_os(LIB_DIR) {
        Some(dir) => PathBuf::from(dir),
        None if os == "windows" && !cfg!(windows) => {
            // Eine von einem früheren Bau käme sonst mit ins Paket.
            let _ = std::fs::remove_file(&beside);
            println!(
                "cargo:warning=Ohne {LIB_DIR} fehlt dem Programm RiverSimBridge.dll, `swift` baut sie nur unter Windows"
            );
            return;
        }
        None => build(renderer, &Swift::find(renderer).unwrap_or_else(|| fail("kein `swift` gefunden"))),
    };
    let lib = lib_dir.join(match os.as_str() {
        "macos" => "libRiverSimBridge.dylib",
        "windows" => "RiverSimBridge.dll",
        _ => "libRiverSimBridge.so",
    });
    if !lib.is_file() {
        fail(&format!("{} fehlt", lib.display()));
    }
    println!("cargo:rerun-if-changed={}", lib.display());

    if os == "windows" {
        if let Err(e) = std::fs::copy(&lib, &beside) {
            fail(&format!("{} lässt sich nicht schreiben: {e}", beside.display()));
        }
        return;
    }
    let lib_dir = lib_dir.canonicalize().unwrap();
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=RiverSimBridge");
    // Gilt nur für Tests und Beispiele DIESER Crate; ein abhängiges Programm
    // setzt seinen rpath selbst (crates/game/build.rs).
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
    println!("cargo:lib_dir={}", lib_dir.display());
}

fn build(renderer: &Path, swift: &Swift) -> PathBuf {
    let package = renderer.join("simbridge");
    for root in [&package, &renderer.join("../../SimCore")] {
        println!("cargo:rerun-if-changed={}", root.join("Sources").display());
        println!("cargo:rerun-if-changed={}", root.join("Package.swift").display());
    }
    let args = ["build", "-c", "release", "--package-path"];
    run(swift.command().args(args).arg(&package));
    PathBuf::from(run(swift.command().args(args).arg(&package).arg("--show-bin-path")).trim())
}

struct Swift {
    program: PathBuf,
    /// `LD_LIBRARY_PATH` samt ncurses-Shim für Debian (AGENTS.md § Befehle);
    /// unter macOS und Windows ohne Bedeutung.
    lib_path: PathBuf,
}

impl Swift {
    fn find(renderer: &Path) -> Option<Self> {
        let name = format!("swift{EXE_SUFFIX}");
        let program = match env::var_os(SWIFT_BIN) {
            Some(dir) => PathBuf::from(dir).join(name),
            None => {
                let path = env::var_os("PATH").unwrap_or_default();
                let swiftly = env::home_dir().map(|h| h.join(".local/share/swiftly/bin"));
                env::split_paths(&path).chain(swiftly).map(|dir| dir.join(&name)).find(|p| p.is_file())?
            }
        };
        let inherited = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let shim = renderer.join("../../.tools/swift-libs");
        let lib_path = env::join_paths(std::iter::once(shim).chain(env::split_paths(&inherited))).unwrap();
        Some(Self { program, lib_path: lib_path.into() })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.env("LD_LIBRARY_PATH", &self.lib_path);
        command
    }
}

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap_or_else(|e| fail(&format!("{command:?} startet nicht: {e}")));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        fail(&format!("{command:?} ist gescheitert:\n{stdout}{}", String::from_utf8_lossy(&out.stderr)));
    }
    stdout
}

fn fail(reason: &str) -> ! {
    eprintln!(
        "simbridge: {reason}\n\n\
         Die Crate `simbridge` braucht die Swift-Bibliothek RiverSimBridge. Entweder Swift 6\n\
         installieren (macOS: Xcode; Windows: swift.org; Linux: Swiftly, s. AGENTS.md § Befehle,\n\
         samt ncurses-Shim unter .tools/swift-libs) bzw. {SWIFT_BIN}=<ordner mit swift> setzen, oder mit\n\
         {LIB_DIR}=<ordner> auf eine fertige Bibliothek zeigen.\n\
         Alle anderen Crates bauen ohne Swift: `cargo build` ohne `-p simbridge`."
    );
    exit(1)
}
