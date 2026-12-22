//! Baut die Swift-Bibliothek `RiverSimBridge` (`../../simbridge`) und linkt sie.
//!
//! - `SIMBRIDGE_LIB_DIR=<ordner>`: fertige Bibliothek von dort, kein Bau (so
//!   ruft der Release-Job cargo auf).
//! - `RS_SWIFT_BIN=<ordner>`: Toolchain an anderer Stelle (wie `scripts/build.sh`),
//!   sonst `swift` aus dem PATH, sonst Swiftly unter `~/.local/share/swiftly`.
//!
//! Gebaut wird immer mit `-c release`, auch für `cargo build` im dev-Profil:
//! Debug ist bei diesen Gittern zu langsam (AGENTS.md).

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const LIB_DIR: &str = "SIMBRIDGE_LIB_DIR";
const SWIFT_BIN: &str = "RS_SWIFT_BIN";

fn main() {
    println!("cargo:rerun-if-env-changed={LIB_DIR}");
    println!("cargo:rerun-if-env-changed={SWIFT_BIN}");

    let renderer = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let swift = Swift::find(&renderer);
    let lib_dir = match env::var_os(LIB_DIR) {
        Some(dir) => PathBuf::from(dir),
        None => build(&renderer, swift.as_ref().unwrap_or_else(|| fail("kein `swift` gefunden"))),
    };
    if let Some(swift) = &swift {
        // Für die Vergleiche mit `simexport` in tests/world.rs und in `sim`.
        println!("cargo:rustc-env=SIMBRIDGE_SWIFT={}", swift.program.display());
        println!("cargo:rustc-env=SIMBRIDGE_SWIFT_LIBS={}", swift.lib_path.display());
        println!("cargo:swift={}", swift.program.display());
        println!("cargo:swift_libs={}", swift.lib_path.display());
    }
    let macos = env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos";
    let lib = lib_dir.join(if macos { "libRiverSimBridge.dylib" } else { "libRiverSimBridge.so" });
    if !lib.is_file() {
        fail(&format!("{} fehlt", lib.display()));
    }
    println!("cargo:rerun-if-changed={}", lib.display());

    let lib_dir = lib_dir.canonicalize().unwrap();
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=RiverSimBridge");
    // Gilt nur für Tests und Beispiele DIESER Crate; ein abhängiges Programm
    // setzt seinen rpath selbst (crates/viewer/build.rs).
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
    /// unter macOS ohne Bedeutung.
    lib_path: PathBuf,
}

impl Swift {
    fn find(renderer: &Path) -> Option<Self> {
        let program = match env::var_os(SWIFT_BIN) {
            Some(dir) => PathBuf::from(dir).join("swift"),
            None => {
                let path = env::var_os("PATH").unwrap_or_default();
                let swiftly = env::home_dir().map(|h| h.join(".local/share/swiftly/bin"));
                env::split_paths(&path).chain(swiftly).map(|dir| dir.join("swift")).find(|p| p.is_file())?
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
         installieren (macOS: Xcode; Linux: Swiftly, s. AGENTS.md § Befehle, samt ncurses-Shim\n\
         unter .tools/swift-libs) bzw. {SWIFT_BIN}=<ordner mit swift> setzen, oder mit\n\
         {LIB_DIR}=<ordner> auf eine fertige Bibliothek zeigen.\n\
         Alle anderen Crates bauen ohne Swift: `cargo build` ohne `-p simbridge`."
    );
    exit(1)
}
