#!/usr/bin/env python3
"""Zwei Fassungen des Renderers bei gleicher Welt, gleichem Jahr und gleicher Kamera vergleichen.

  scripts/ab.py keep <name> [--play]              Arbeitsbaum bauen und als Fassung <name> ablegen
  scripts/ab.py shot  <A> <B> <szene> [--orbit x,z,abstand,gier,neigung]… [rr-Argumente…]
  scripts/ab.py glide <A> <B> <stand,stand,…> [--orbit …]… [rr-Argumente…]
  scripts/ab.py play  <name> [riversim-Argumente…]    diese Fassung spielen, mit eigenem Spielstand

Statt eines Namens steht `.` für den Arbeitsbaum (wird bei Bedarf gebaut). `shot` ist ein Standbild
je Kamera, `glide` der Übergang zwischen je zwei Weltständen als zehn Standbilder, dazu das letzte Bild
des alten Stands (`rr glide --stills`). Von den Angaben für `rr` geht nur ein Teil, die Fehlermeldung
nennt ihn. `play` braucht eine mit `--play`
abgelegte Fassung: Nur dann baut `keep` auch das Spiel und damit die Simulation (Swift). Stände schreibt
`--example record`, einen Spielstand für `play` `--example stand`.

Jede Seite wird nur EINMAL gerendert: Der Vorrat (`exports/ab/bilder`) hängt am INHALT von
Programm, allen Shadern, Szenen (Seed, Jahr), Materialien und Argumenten (Licht, Zeit, Kamera).
Beim nächsten Versuch rechnet also nur noch die geänderte Seite. Einen neuen Grafiktreiber sieht der
Schlüssel nur, wenn er mit dem System kommt (macOS), unter Linux danach `exports/ab/bilder` löschen.
Die Materialien sind auf beiden Seiten die von jetzt: Eine Änderung daran zeigt der Vergleich nicht.
Was fehlt, läuft in EINEM Gang allein durch die Schleuse (`RR_GATE`, s. gate.sh), gebaut wird neben anderen.
Ein zweites ab.py wartet, bis das erste fertig ist, nur ein Spiel läuft daneben weiter.

Ausgabe je Bild (Unterschiede von 255): `fläche` ist der Mittelwert des Quadrats aus 32×32 Pixeln, das sich am
meisten unterscheidet, dazu der größte einzelne, der Anteil über 8 und die Pixel über 24. `rauschen` ist A zweimal, nur
mit dem ersten Stand und der ersten Kamera. Als Unterschied zählt eine Fläche über dem Doppelten davon, mindestens 0,1.
`exports/ab/<A>+<B>/<rang>-<bild>.jpg` (`baum` statt `.`) zeigt die höchstens drei Bilder des letzten Vergleichs
mit der stärksten Fläche: A | B, darunter diese Stelle in voller Auflösung.
`RR_AB` legt den Vorrat woandershin, `RR_MATERIALS` nennt andere Materialien.
Ende 0 = verglichen, 2 = so geht es nicht (die Meldung nennt den Grund), 3 = Quellen, Shader, Szene oder
Material haben sich unterwegs geändert, noch einmal starten; 128 + Nummer nach einem Signal, sonst der Fehler
von cargo, Renderer, Spiel oder Schleuse.
"""
import contextlib
import fcntl
import hashlib
import itertools
import json
import math
import os
import platform
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
STORE = Path(os.environ.get("RR_AB") or ROOT / "exports/ab").resolve()
MATERIALS = Path(os.environ.get("RR_MATERIALS") or ROOT / "assets/materials").resolve()
KEEP_DAYS = 2  # ungenutzte Bilder im Vorrat
SHEETS = 3  # Bildpaare je Vergleich
REPAIR = "Den Ordner löschen: Der nächste Lauf rechnet ihn neu."
CROP = (480, 292)
BLOCK = 32
# Bilder je Lauf und ihre größte Breite × Höhe ohne `--size`: `shot` nimmt die des Exports, gerechnet wird mit einem 6K-Schirm.
PICTURES = {"shot": (1, "6016x3384"), "glide": (12, "1728x1052")}


def stop(text, code=2):
    print(f"ab.py: {text}", file=sys.stderr)
    leave(code)


def leave(code):
    """Endet mit dem Code eines Programms, nach einem Signal wie die Shell mit 128 + Nummer."""
    sys.exit(code if code >= 0 else 128 - code)


@contextlib.contextmanager
def alone():
    """Ein ab.py zur Zeit, je Bau-Ordner (den sich Arbeitsbäume teilen können) und je Vorrat. Sonst baute oder räumte
    ein zweites, was dieses liest."""
    with contextlib.ExitStack() as doors:
        for folder in dict.fromkeys(((ROOT / "target").resolve(), STORE)):
            folder.mkdir(parents=True, exist_ok=True)
            door = os.open(folder, os.O_RDONLY)
            doors.callback(os.close, door)
            try:
                fcntl.flock(door, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                print(f"ab.py: warte, bis ein anderes ab.py fertig ist ({folder})", file=sys.stderr)
                fcntl.flock(door, fcntl.LOCK_EX)
        yield


def heavy(mode, gib, *command):
    """Durch die Schleuse, wie jeder schwere Aufruf (gate.sh). `mode`: RR_PARALLEL für einen Bau, RR_MESSUNG für Bilder,
    die man vergleicht. `gib`: was er höchstens schreibt. Endet ab.py vorher, endet der Auftrag mit. Wer es hart
    beendet (SIGKILL), verhindert nur, dass ein wartender noch beginnt."""
    gate = 'cd "$1"; . scripts/gate.sh; shift; heavy "$@"'
    with tempfile.TemporaryDirectory() as folder:
        door = Path(folder) / "auf"
        door.mkdir()
        job = ["sh", "-c", 'kill -0 "$1" && echo $$ >"$0.neu" && mv "$0.neu" "$0" && shift && exec "$@"', door / "pid", os.getpid(), *command]
        run = subprocess.Popen(["bash", "-c", gate, "ab", ROOT, str(gib), *map(str, job)],
                               env={**os.environ, "RR_PARALLEL": "0", "RR_MESSUNG": "0", mode: "1"},
                               stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            code = run.wait()
        except BaseException:
            # Die Schleuse führt den Auftrag in eigener Prozessgruppe und gibt den Platz frei, sobald er endet.
            # Beendete man sie statt des Auftrags, rechnete er ohne Platz weiter. Nach dem Umbenennen steht seine
            # Nummer da, oder er beginnt nicht mehr.
            pid = door.rename(Path(folder) / "zu") / "pid"
            with contextlib.suppress(ProcessLookupError):
                os.killpg(os.getpgid(int(pid.read_text())) if pid.exists() else run.pid, signal.SIGTERM)
            run.wait()
            raise
    if code:
        leave(code)


def sources(program):
    """Inhalt aller Quellen, auch der nicht committeten: {Pfad: Prüfsumme}. Lieber eine zu viel: Das kostet nur einen Bau."""
    paths = ["Cargo.toml", "Cargo.lock", "crates", ":(exclude,glob)crates/*/preview/**"]  # nur Bilder für die README
    if program == "riversim":
        paths += ["simbridge", "../../SimCore/Sources", "../../SimCore/Package.swift"]
    listed = subprocess.run(["git", "ls-files", "-coz", "--exclude-standard", "--", *paths], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    return {f: digest(ROOT / f) for f in sorted(set(listed.stdout.split("\0"))) if f and (ROOT / f).is_file()}


def crates(files):
    """Die Quellen nach ihrer Kiste: {Kiste: {Pfad: …}}. Cargo.toml und Cargo.lock liest cargo jedes Mal selbst."""
    found = {}
    for f, content in files.items():
        if f.startswith("crates/"):
            found.setdefault(f.split("/")[1], {})[f] = content
    return found


def simulation():
    """Die Bibliothek der Simulation, die `riversim` zur Laufzeit lädt, wie der Bau sie ablegt."""
    built = Path(os.environ.get("SIMBRIDGE_LIB_DIR") or ROOT / "simbridge/.build/release")
    return [f for f in sorted(built.glob("libRiverSimBridge.*")) if f.suffix in (".dylib", ".so")]


def write(file, data):
    new = file.with_suffix(".neu")
    new.write_text(json.dumps(data))
    new.replace(file)


def current(program):
    """Das Programm des Arbeitsbaums. Gebaut wird, wenn Quellen oder Ergebnis nicht die des letzten Baus sind."""
    target = ROOT / "target/ab"  # ein eigener Ordner: Eigene Baue in target/release und die von hier stören sich nicht
    binary = target / "release" / program
    note = binary.with_suffix(".ab.json")

    def look():
        """Die Quellen, dazu die ctime: Sie ist auch dann neu, wenn eine Sicherung mit alter Zeit zurückkommt."""
        found = {}
        for f, h in sources(program).items():
            with contextlib.suppress(FileNotFoundError):  # gerade gelöscht
                found[f] = [h, (ROOT / f).stat().st_ctime_ns]
        return found

    def state():
        # `riversim` lädt die Bibliothek von dort, wo sie beim Bau lag. Arbeitsbäume können sich `target` teilen.
        libraries = simulation() if program == "riversim" else []
        flags = sorted(v for v in os.environ.items() if v[0].startswith(("CARGO_", "RUST")))
        return {"quellen": before, "gebaut": binary.exists() and digest(binary, *libraries), "ort": list(map(str, libraries)),
                "umgebung": hashlib.sha256(repr(flags).encode()).hexdigest()}  # nicht im Klartext: CARGO_REGISTRY_TOKEN

    seen = look()
    before = {f: h for f, (h, _) in seen.items()}
    with contextlib.suppress(FileNotFoundError, ValueError):  # ValueError: halb geschrieben, etwa beim Stromausfall
        if json.loads(note.read_text()) == state():
            return binary
    # cargo urteilt nach der Änderungszeit: Eine zurückgelegte Sicherung (`mv`, `cp -p`) hielte es für schon gebaut.
    # Darum fliegt vorher aus diesem Ordner, was nicht aus dem Inhalt von jetzt entstand, gleich welches Programm es
    # brauchte. Die Quellen bleiben unberührt, sonst übersetzte sie auch der nächste eigene Bau noch einmal.
    stamp, now = target / "kisten.json", crates(before)
    try:
        last = json.loads(stamp.read_text())
    except (FileNotFoundError, ValueError):  # nie gebaut, oder ein Bau wurde hart beendet und es ist unbekannt, woraus
        last = {}
    stale = {name for name in now if now[name] != last.get(name)}
    if "bake" in stale:  # Das Build-Skript der beiden liest auch dessen Quellen.
        stale |= {"flora", "lithos"} & now.keys()
    if program == "riversim":  # Ob die Simulation noch stimmt, erkennt nur SwiftPM, und cargo ruft es nur für diese Kiste auf.
        stale.add("simbridge")
    if stale and target.exists():
        # Gehört eine Kiste noch nicht zum Workspace, nimmt cargo die Liste nicht an, dann fliegen alle eigenen.
        for which in ([f"--package={name}" for name in sorted(stale)], ["--workspace"]):
            clean = ["cargo", "clean", "--locked", "--release", "--target-dir", target, *which]
            done = subprocess.run(clean, cwd=ROOT, capture_output=True, text=True)
            if not done.returncode:
                break
        else:
            stop(f"{done.stderr.strip()}\nHilft sonst nichts: {target} ganz löschen.", done.returncode)
    stamp.unlink(missing_ok=True)
    binary.unlink(missing_ok=True)  # sonst gälte das alte, wenn cargo woandershin baut
    package = ["-p", "viewer"] if program == "rr" else ["-p", "game", "--features", "bridge"]
    try:
        heavy("RR_PARALLEL", 2, "cargo", "build", "--locked", "--release", "--target-dir", target, *package)  # kalt knapp 1 GiB
    finally:
        after = look()  # was sich nur zwischendurch geändert hat, steckt vielleicht im Programm
        if target.exists():
            old, new = crates(seen), crates(after)
            write(stamp, {name: files for name, files in now.items() if old.get(name) == new.get(name)})
    if not binary.exists():
        stop(f"cargo hat {binary} nicht gebaut. Ist CARGO_BUILD_TARGET gesetzt?")
    if program == "riversim" and not simulation():
        stop("Die Bibliothek der Simulation fehlt (SIMBRIDGE_LIB_DIR oder simbridge/.build)")
    if after != seen:
        stop("Die Quellen haben sich während des Baus geändert. Noch einmal starten.", 3)
    write(note, state())
    return binary


def build(program, into):
    """Legt das Programm des Arbeitsbaums nach `into`/bin."""
    parts = [(current(program), "bin")]
    if program == "riversim":
        # Es lädt die Simulation zur Laufzeit, zuerst aus ../Frameworks (crates/game/build.rs). Ohne Kopie spielte eine
        # alte Fassung mit der Simulation von heute.
        parts += [(f, "Frameworks") for f in simulation()]
    for f, folder in parts:
        (into / folder).mkdir(parents=True, exist_ok=True)
        shutil.copy2(f, into / folder)


def place(name):
    """Ordner einer Fassung. Der Name darf nirgends sonst hinführen."""
    # `baum` heißt der Arbeitsbaum in den Ausgaben. macOS unterscheidet Groß- und Kleinschreibung nicht.
    if not re.fullmatch(r"\w[\w.-]*", name) or name != name.lower() or name == "baum":
        stop(f"Name {name!r}: Kleinbuchstaben, Ziffern, `_`, `.` und `-`, vorn weder `.` noch `-`, und nicht `baum`")
    return STORE / "fassungen" / name


def version(name, program):
    """Programm und Shader einer abgelegten Fassung. Sie ändert sich nie, `keep` überschreibt keine."""
    folder = place(name)
    if not folder.exists():
        known = sorted(p.name for p in folder.parent.glob("*"))
        stop(f"Fassung {name} gibt es nicht. Da sind: {', '.join(known) or 'keine'}. Ablegen: scripts/ab.py keep {name}")
    if not (folder / "bin" / program).exists():
        stop(f"Fassung {name} hat kein {program}. Das legt nur `keep <name> --play` ab, und zwar aus dem Arbeitsbaum von jetzt.")
    return folder / "bin" / program, folder / "shaders"


def files(path):
    """Die Datei selbst oder alle im Ordner, auch hinter Verweisen. `.DS_Store` schreibt der Finder beim Ansehen."""
    inside = (Path(folder) / f for folder, _, names in os.walk(path, followlinks=True) for f in names if f != ".DS_Store")
    return [f for f in ([path] if path.is_file() else sorted(inside)) if f.is_file()]


def digest(*paths):
    """Namen und Inhalt von Dateien und Ordnern."""
    h = hashlib.sha256()
    for path in paths:
        for f in files(path):
            h.update(f"{f.relative_to(path)}\0{f.stat().st_size}\0".encode())
            with open(f, "rb") as data:
                while block := data.read(1 << 20):
                    h.update(block)
    return h.hexdigest()


def keep(name, with_game):
    programs = ["rr", "riversim"] if with_game else ["rr"]
    inputs = lambda shaders: (digest(shaders), sources(programs[-1]))  # die von `riversim` umfassen die von `rr`
    folder = place(name)
    if folder.exists():
        stop(f"Fassung {name} gibt es schon, `keep` überschreibt keine. Anderen Namen nehmen oder vorher löschen: {folder}")
    before = inputs(ROOT / "shaders")
    folder.parent.mkdir(parents=True, exist_ok=True)
    # Erst vollständig daneben: Eine halbe Fassung gibt es nicht.
    with tempfile.TemporaryDirectory(dir=STORE, prefix="ab-lauf-") as work:
        new = Path(work) / "neu"
        for program in programs:
            build(program, new)
        shutil.copytree(ROOT / "shaders", new / "shaders")
        if inputs(new / "shaders") != before:
            stop("Shader oder Quellen haben sich während des Baus geändert. Noch einmal starten.", 3)
        new.rename(folder)
    print(folder)


def options(kind, args):
    """Trennt die Kameras von den übrigen Angaben."""
    # Ältere abgelegte Fassungen von `rr` übergehen, was sie nicht kennen, samt dem nächsten Wort: `--force --shaders x`
    # rendert dort mit fremden Shadern.
    known = ["--orbit", "--size", "--set", "--mood", "--look", "--quality"]
    if kind == "shot":
        known += ["--accumulate", "--time", "--after", "--brush"]
    cameras, rest = [], []
    for k in range(0, len(args), 2):
        name, *value = args[k:k + 2]
        if name not in known:
            stop(f"{name}: `{kind}` nimmt {', '.join(known)}, je mit einem Wert dahinter. Mehrere Stände: stand1,stand2")
        if not value:
            stop(f"{name} ohne Wert")
        if name == "--size" and not re.fullmatch(r"\d+x\d+", *value):
            stop(f"--size {value[0]}: erwartet BxH")
        if name == "--look" and "," in value[0]:
            stop(f"--look {value[0]}: hier nur der Name einer Optik. Die Kamera nennt --orbit")
        if name == "--after":  # zählt wie die Szene mit ihrem Inhalt
            value = [",".join(map(str, scenes(value[0])))]
        (cameras if name == "--orbit" else rest).append((name, *value))
    return cameras or [()], rest


def colors(file):
    try:
        return Image.open(file).convert("RGB")
    except OSError as error:
        stop(f"{file} ist nicht lesbar ({error}). {REPAIR}")


def difference(a, b):
    """(stärkste Fläche, größter Unterschied, Anteil über 8 in %, Pixel über 24, Stelle) der Farben zweier Bilder."""
    left, right = colors(a), colors(b)
    if left.size != right.size:
        stop(f"{a} hat {left.size}, {b} hat {right.size} Pixel. `--size` legt sie für beide fest.")
    r, g, blue = ImageChops.difference(left, right).split()
    worst = ImageChops.lighter(ImageChops.lighter(r, g), blue)
    counts = worst.histogram()
    # Der stärkste Block, nicht der stärkste Pixel: Neben einem Funken bliebe die geänderte Fläche ungesehen.
    # Als Kommazahlen, ein einzelner Pixel rundete sonst auf 0. Schwarz ergänzt, sonst zählte ein Funken am Rand mehr.
    # Das Raster viermal, je um einen halben Block versetzt: Was auf einer Ecke liegt, zählte sonst nur zu einem Viertel.
    found, half = [], BLOCK // 2
    for left, top in itertools.product((0, half), repeat=2):
        right, bottom = (math.ceil((side + shift) / BLOCK) * BLOCK - shift for side, shift in zip(worst.size, (left, top)))
        blocks = worst.crop((-left, -top, right, bottom)).convert("F").reduce(BLOCK)
        x, y = max(itertools.product(range(blocks.width), range(blocks.height)), key=blocks.getpixel)
        found.append((blocks.getpixel((x, y)), (x * BLOCK + half - left, y * BLOCK + half - top)))
    area, spot = max(found, key=lambda block: block[0])
    return area, max(k for k, n in enumerate(counts) if n), 100 * sum(counts[9:]) / sum(counts), sum(counts[25:]), spot


def sheet(a, b, spot, out):
    """A | B, darunter die Umgebung der Stelle, auf Bildbreite vergrößert."""
    pair = [colors(a), colors(b)]
    w, h = pair[0].size
    cw, ch = min(CROP[0], w), min(CROP[1], h)
    x, y = (min(max(c - s // 2, 0), full - s) for c, s, full in zip(spot, (cw, ch), (w, h)))
    lower = round(ch * w / cw)
    page = Image.new("RGB", (2 * w, h + lower))
    for k, image in enumerate(pair):
        page.paste(image, (k * w, 0))
        page.paste(image.crop((x, y, x + cw, y + ch)).resize((w, lower), Image.Resampling.NEAREST), (k * w, h))
    page.save(out, quality=90)


def need(kind, runs, size):
    """GiB, die so viele Läufe höchstens schreiben: volle PNG, kaum je größer als ihre Farben roh."""
    pictures, usual = PICTURES[kind]
    w, h = re.fullmatch(r"(\d+)x(\d+)", size or usual).groups()
    return math.ceil(10 * runs * pictures * 3 * int(w) * int(h) / 2**30) / 10


def scenes(text):
    """Ordner aus `a,b`, vom Aufrufer aus gesehen: `rr` läuft in einem anderen."""
    found = [Path(p).resolve() for p in text.split(",")]
    for p in found:
        if not (p / "manifest.json").exists():
            stop(f"{p} ist keine Szene")
    return found


def compare(kind, a, b, worlds, args):
    cameras, rest = options(kind, args)
    worlds = scenes(worlds)
    if kind == "glide" and len(worlds) < 2:
        stop("glide braucht mindestens zwei Stände: stand1,stand2")
    legs = [[w] for w in worlds] if kind == "shot" else [list(p) for p in zip(worlds, worlds[1:])]
    with alone():
        measure(kind, a, b, legs, cameras, rest)


def measure(kind, a, b, legs, cameras, rest):
    copies = tempfile.TemporaryDirectory(dir=STORE, prefix="ab-lauf-")
    tree = Path(copies.name) / "baum"
    sides = [(tree / "bin/rr", tree / "shaders") if name == "." else version(name, "rr") for name in (a, b)]
    if "." in (a, b):  # eine Kopie: Was sich ab jetzt ändert, erreicht den Lauf nicht mehr
        build("rr", tree)
        shutil.copytree(ROOT / "shaders", tree / "shaders")
    prints = [digest(*side) for side in sides]
    if prints[0] == prints[1]:
        stop(f"{a} und {b} sind dieselbe Fassung (Programm und Shader gleich)")
    past = [p for name, value in rest if name == "--after" for p in scenes(value)]
    inputs = {MATERIALS, *itertools.chain(*legs), *past}
    # Die ctime ist auch dann neu, wenn eine Datei unterwegs getauscht und wieder zurückgelegt wurde.
    times = lambda: {p: [(f, f.stat().st_ctime_ns) for f in files(p)] for p in inputs}
    before, seen = times(), {p: digest(p) for p in inputs}
    gpu = sorted(v for v in os.environ.items() if v[0].startswith(("WGPU_", "VK_", "DRI_", "MESA_")))
    fixed = [platform.platform(), gpu, seen[MATERIALS], [seen[p] for p in past]]
    q = lambda v: shlex.quote(str(v))
    stock, jobs, runs = STORE / "bilder", [], []
    finished = Path(copies.name) / "fertig"
    for folder in (stock, finished):
        folder.mkdir(exist_ok=True)

    def ask(side, leg, camera, again=False):
        """Ordner mit den Bildern dieser Seite; fehlt er, kommt der Lauf auf die Liste."""
        binary, shaders = sides[side]
        key = json.dumps([kind, prints[side], [seen[w] for w in leg], camera, rest, fixed, again])
        done = stock / hashlib.sha256(key.encode()).hexdigest()[:24]
        if done.exists():
            os.utime(done)
        elif done not in jobs:
            jobs.append(done)
            new = Path(copies.name) / done.name
            head = [binary, kind, leg[0], *camera, *itertools.chain(*rest), "--shaders", shaders]
            tail = ["--out", new / "bild.png"] if kind == "shot" else ["--to", leg[1], "--stills", new]
            command = " ".join(map(q, head + tail))
            runs.append(f"mkdir {q(new)}; {command} </dev/null >/dev/null; mv {q(new)} {q(finished)}")
        return done

    plan = [(leg, camera, ask(0, leg, camera), ask(1, leg, camera)) for leg in legs for camera in cameras]
    # Rauschen: A läuft einmal doppelt. `alt2` aus `glide` taugt nicht dafür: Aufnahmen desselben Stands
    # liegen INNERHALB eines Laufs 1 % auseinander, dieselbe Aufnahme zweier Läufe unter 0,001 %.
    noise = ask(0, legs[0], cameras[0], again=True)
    begun = time.time()
    if runs:
        with tempfile.NamedTemporaryFile("w", suffix=".sh") as script:
            script.write("set -eu\n" + "\n".join(runs) + "\n")
            script.flush()
            os.environ["RR_MATERIALS"] = str(MATERIALS)
            try:
                heavy("RR_MESSUNG", need(kind, len(runs), dict(rest).get("--size")), "sh", script.name)
            finally:
                # Auch nach einem Fehler: Fertige Bilder bleiben, aber nur, wenn ihr Schlüssel noch stimmt.
                same = times() == before
                for new in finished.iterdir() if same else ():
                    new.rename(stock / new.name)
        if not same:
            stop("Eine Szene oder ein Material hat sich während des Laufs geändert. Noch einmal starten.", 3)
    print(f"gerendert {len(runs)} von {2 * len(plan) + 1}, Rest aus dem Vorrat, {time.time() - begun:.0f} s")

    images = lambda folder: sorted(p.name for p in folder.glob("*.png") if p.name != "alt2.png")
    rows = []
    for leg, camera, left, right in plan:
        name = "-".join(w.name for w in leg) + "".join(f" {v}" for v in camera[1:])
        if not images(left) or images(left) != images(right):
            stop(f"{name}: Das lässt sich nicht vergleichen. {a} hat {images(left)} in {left}, {b} hat {images(right)} in {right}. Fehlt dort ein Bild: {REPAIR}")
        for image in images(left):
            rows.append((name, image[:-4], *difference(left / image, right / image), left / image, right / image))
    if images(noise) != images(plan[0][2]):
        stop(f"Der Doppellauf von {a} hat {images(noise)} in {noise} statt {images(plan[0][2])} in {plan[0][2]}. Fehlt dort ein Bild: {REPAIR}")
    floor = [max(v) for v in zip(*(difference(noise / i, plan[0][2] / i)[:4] for i in images(noise)))]
    print(f"{'fläche':>8} {'größter':>8} {'über 8':>10} {'über 24':>9}  Bild")
    for name, image, area, top, share, far, *_ in [("rauschen", "", *floor), *rows]:
        print(f"{area:8.4f} {top:8} {share:8.4f} % {far:6} px  {name} {image if kind == 'glide' else ''}".rstrip())
    out = STORE / f"{'baum' if a == '.' else a}+{'baum' if b == '.' else b}"  # `+` kommt in keinem Namen vor
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    # Nur die Fläche entscheidet: Funken liegen in jedem Lauf woanders, darunter verschwände eine schwache Änderung.
    changed = [r for r in rows if r[2] > max(2 * floor[0], 0.1)]
    for rank, (name, image, *_, spot, left, right) in enumerate(sorted(changed, key=lambda r: -r[2])[:SHEETS], 1):
        file = out / f"{rank}-{name.replace(' ', '_')}{'-' + image if kind == 'glide' else ''}.jpg"
        sheet(left, right, spot, file)
        print(file)
    if not changed:
        print("Kein Unterschied über dem Rauschen.")
    # `ab-lauf-*` bleibt nach einem harten Abbruch liegen. Nur eigene Namen: `RR_AB` kann irgendwo liegen.
    for old in [*(p for p in stock.iterdir() if re.fullmatch("[0-9a-f]{24}", p.name)), *STORE.glob("ab-lauf-*")]:
        if time.time() - old.stat().st_mtime > KEEP_DAYS * 86400:
            old.rename(Path(copies.name) / f"alt-{old.name}")  # in einem Zug weg: Ein halber Ordner gälte als Treffer


def play(name, args):
    if name == ".":
        with alone():
            binary, shaders = current("riversim"), ROOT / "shaders"
        physics = simulation()[0].parent
    else:
        binary, shaders = version(name, "riversim")
        physics = binary.parent.parent / "Frameworks"
    saves = STORE / "spielstand" / ("baum" if name == "." else name)
    saves.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "RR_MATERIALS": str(MATERIALS), "RR_SAVES": str(saves), "RR_LOG": str(saves / "frames.log")}
    for path in ("LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH"):
        if env.get(path):  # ginge sonst der eigenen Simulation vor
            env[path] = f"{physics}:{env[path]}"
    leave(subprocess.run([binary, *args, "--shaders", shaders], env=env).returncode)


def end(number, _):
    """Wie bei Strg-C bleiben fertige Bilder. Ein zweites Signal bräche das Aufräumen ab, und der Renderer liefe weiter:
    zsh schickt SIGHUP zweimal, wenn das Terminal zugeht."""
    for ending in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(ending, signal.SIG_IGN)
    sys.exit(128 + number)


def main():
    for ending in (signal.SIGTERM, signal.SIGHUP):
        if signal.getsignal(ending) != signal.SIG_IGN:  # `nohup` soll weiter gelten
            signal.signal(ending, end)
    if os.environ.get("RR_GATE"):  # `heavy` wechselt den Ordner und fände sie dort nicht
        os.environ["RR_GATE"] = os.path.abspath(os.environ["RR_GATE"])
    match sys.argv[1:]:
        case ["keep", name, *option] if option in ([], ["--play"]):
            with alone():
                keep(name, bool(option))
        case ["play", name, *args]:
            play(name, args)
        case ["shot" | "glide" as kind, a, b, worlds, *args]:
            compare(kind, a, b, worlds, args)
        case _:
            print(__doc__, file=sys.stderr)
            sys.exit(2)


if __name__ == "__main__":
    main()
