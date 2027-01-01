#!/usr/bin/env python3
"""Packt das Spiel für Windows: RiverSim.exe, alle DLLs, Ressourcen und Lizenzen als ZIP samt SHA-256.

    python3 scripts/package-windows.py --version v0.1.0 --dll-dir <ordner der Swift-Laufzeit>
                                       [--binary target/release/riversim.exe] [--out dist]

  --dll-dir  Ordner mit DLLs, mehrfach erlaubt. Der Ordner des Programms zählt immer dazu, dorthin legt
             crates/simbridge/build.rs die RiverSimBridge.dll. Die Laufzeit liegt nach der Installation
             von swift.org unter %LOCALAPPDATA%\\Programs\\Swift\\Runtimes\\<version>\\usr\\bin.
  --out      Darin werden nur RiverSim/, das ZIP und seine Prüfsumme ersetzt.

Welche DLLs mitkommen, liest das Skript aus den Importtabellen, vom Programm aus der Reihe nach. Fehlt eine, bricht
es ab. Es läuft auch unter Linux und macOS und braucht nur Python und `cargo` (für den Abgleich der Lizenzen).

Die Visual-C++-Laufzeit von Microsoft kommt nicht mit, LIESMICH.txt nennt sie als Voraussetzung.
"""
import argparse
import hashlib
import re
import shutil
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
BRIDGE = "riversimbridge.dll"
# Gehört zu jedem Windows 10 und 11.
SYSTEM = re.compile(
    r"(api|ext)-ms-.*|ucrtbase\.dll|ntdll\.dll|kernel(32|base)\.dll|(user|gdi|shell|ole|oleaut|advapi|imm|ws2_|crypt|comdlg|comctl"
    r"|setupapi|secur|netapi|psapi|wtsapi)(32)?\.dll|(bcrypt|bcryptprimitives|ncrypt|rpcrt4|shlwapi|shcore|dwmapi|uxtheme"
    r"|winmm|version|dbghelp|userenv|iphlpapi|pathcch|powrprof|propsys|mswsock|dnsapi|normaliz|avrt|hid|cfgmgr32|msvcrt"
    r"|dxgi|d3d1[12]|dcomp|combase|xinput1_4|xinput9_1_0)\.dll")
VC_RUNTIME = re.compile(r"(vcruntime|msvcp|concrt|vccorlib)140.*\.dll")
README = """RiverSim {version} für Windows 11, 64 Bit

Starten: RiverSim.exe. Den Ordner vorher ganz entpacken, das Programm braucht die Dateien daneben.
Die Tasten zeigt H im Spiel, weitere Aufrufe RiverSim.exe --help.

{runtime}Das Programm ist nicht signiert. Windows warnt deshalb beim ersten Start.

Lizenzen: LICENSE und NOTICE (RiverSim), THIRD-PARTY-LICENSES.txt (Rust-Bibliotheken),
SWIFT-RUNTIME-LICENSES.txt (Swift-Laufzeit und ICU), materials/MANIFEST.md (Oberflächen).
Quelltext, auch der Teil unter MPL-2.0: https://github.com/Fruitseller/river-sim
"""
NEEDS_VC = """Voraussetzung: das aktuelle Microsoft Visual C++ Redistributable (x64), meist schon vorhanden. Nennt Windows
beim Start eine fehlende VCRUNTIME140.dll oder MSVCP140.dll oder endet das Spiel ohne Meldung, hier holen:
https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist

"""


def stop(reason):
    sys.exit(f"package-windows: FEHLER: {reason}")


def imports(path):
    """Namen der DLLs, die diese x64-Datei lädt, auch der verzögert geladenen."""
    data = path.read_bytes()
    u16 = lambda at: struct.unpack_from("<H", data, at)[0]
    u32 = lambda at: struct.unpack_from("<I", data, at)[0]
    if data[:2] != b"MZ" or data[u32(0x3C) :][:4] != b"PE\0\0":
        stop(f"{path} ist keine Windows-Datei")
    coff = u32(0x3C) + 4
    optional = coff + 20
    if (u16(coff), u16(optional)) != (0x8664, 0x20B):
        stop(f"{path} ist nicht für x64 gebaut")
    sections = [optional + u16(coff + 16) + 40 * k for k in range(u16(coff + 2))]

    def offset(rva):
        for s in sections:
            size, start, raw_size, raw = struct.unpack_from("<4I", data, s + 8)
            if start <= rva < start + max(size, raw_size):
                return rva - start + raw
        stop(f"{path}: Adresse {rva:#x} liegt in keinem Abschnitt")

    names = set()
    # Verzeichnis 1: 20 Byte je Eintrag, Name an 12. Verzeichnis 13 (verzögert): 32 Byte, Name an 4.
    for directory, size, name in [(1, 20, 12), (13, 32, 4)]:
        table = u32(optional + 112 + 8 * directory) if directory < u32(optional + 108) else 0
        at = table and offset(table)
        while at and (rva := u32(at + name)):
            start = offset(rva)
            names.add(data[start : data.index(b"\0", start)].decode("ascii"))
            at += size
    return names


def collect(binary, folders):
    """Alle DLLs, die mitkommen, und ob die Visual-C++-Laufzeit nötig ist."""
    # Windows unterscheidet Groß- und Kleinschreibung nicht, Linux schon.
    there = {}
    for folder in folders:
        if not folder.is_dir():
            stop(f"Ordner fehlt: {folder}")
        for file in folder.iterdir():
            there.setdefault(file.name.lower(), file)
    found, missing, needs_vc, queue = {}, set(), False, [binary]
    while queue:
        file = queue.pop()
        for name in imports(file):
            low = name.lower()
            if VC_RUNTIME.fullmatch(low):
                needs_vc = True
            elif low in found or SYSTEM.fullmatch(low):
                continue
            elif low in there:
                # Unter dem Namen, den der Lader sucht.
                found[low] = (name, there[low])
                queue.append(there[low])
            else:
                missing.add(f"{name} (für {file.name})")
    if missing:
        stop("Diese DLLs liegen in keinem --dll-dir und gehören nicht zu Windows:\n  " + "\n  ".join(sorted(missing)))
    if BRIDGE not in found:
        stop("Das Programm lädt keine RiverSimBridge.dll, es ist ohne `--features bridge` gebaut und spielt die Attrappe")
    return found.values(), needs_vc


def check_licenses(listed):
    """Die eingecheckte Liste muss jede Bibliothek nennen, die im Programm steckt."""
    # gnullvm ist der Kreuzbau.
    targets = ["--target=x86_64-pc-windows-msvc", "--target=x86_64-pc-windows-gnullvm"]
    tree = subprocess.run(
        ["cargo", "tree", "-p", "game", "--features", "bridge", "-e", "normal", "--locked", *targets]
        + ["--prefix", "none", "--format", "{p}"], cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8")
    if tree.returncode != 0:
        stop("cargo tree scheitert")
    # Eigene Crates stehen mit ihrem Ordner da.
    crates = {" ".join(line.split()[:2]).replace(" v", " ")
              for line in tree.stdout.splitlines() if line and not re.search(r" \((/|[A-Za-z]:)", line)}
    known = {" ".join(line.split()[:2]) for line in listed.read_text(encoding="utf-8").splitlines() if line.startswith("  ")}
    if missing := sorted(crates - known):
        stop(f"{listed.name} ist veraltet (docs/RELEASE.md § Drittlizenzen), es fehlt:\n  " + "\n  ".join(missing))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True)
    parser.add_argument("--dll-dir", type=Path, action="append", default=[])
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/riversim.exe")
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    if not args.binary.is_file():
        stop(f"Programm fehlt: {args.binary} (erst: cargo build --release --locked -p game --features bridge)")

    licenses = ROOT / "THIRD-PARTY-LICENSES.txt"
    check_licenses(licenses)
    dlls, needs_vc = collect(args.binary, [args.binary.parent, *args.dll_dir])

    # Die Ressourcen sucht das Spiel neben sich (crates/renderer/src/resources.rs).
    app = args.out / "RiverSim"
    if app.exists():
        shutil.rmtree(app)
    (app / "materials").mkdir(parents=True)
    shutil.copy(args.binary, app / "RiverSim.exe")
    for name, file in dlls:
        shutil.copy(file, app / name)
    shutil.copytree(ROOT / "shaders", app / "shaders")
    shutil.copytree(ROOT / "paths", app / "paths")
    for name in ["scan_albedo.png", "scan_normal.png", "MANIFEST.md"]:
        shutil.copy(ROOT / "assets/materials" / name, app / "materials")
    for file in [REPO / "LICENSE", REPO / "NOTICE", licenses, ROOT / "SWIFT-RUNTIME-LICENSES.txt"]:
        shutil.copy(file, app)
    readme = README.format(version=args.version, runtime=NEEDS_VC if needs_vc else "")
    # Mit BOM und CRLF, damit jeder Editor von Windows die Umlaute zeigt.
    (app / "LIESMICH.txt").write_text(readme, encoding="utf-8-sig", newline="\r\n")

    tag = re.sub(r"[^A-Za-z0-9._-]", "-", args.version)
    target = args.out / f"RiverSim-{tag}-windows-x64.zip"
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as pack:
        for file in sorted(app.rglob("*")):
            pack.write(file, file.relative_to(args.out))
    with target.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    target.with_name(target.name + ".sha256").write_text(f"{digest}  {target.name}\n", newline="\n")

    for file in sorted(app.glob("*.dll")) + [app / "RiverSim.exe", target]:
        print(f"{file.stat().st_size / 1e6:8.1f} MB  {file.name}")
    print(f"package-windows: fertig: {target}\n  {digest}")


if __name__ == "__main__":
    for stream in (sys.stdout, sys.stderr):
        # Die Konsole eines Windows-Runners kann sonst keine Umlaute.
        stream.reconfigure(encoding="utf-8")
    main()
