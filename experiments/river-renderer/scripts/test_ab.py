#!/usr/bin/env python3
"""Prüft ab.py mit einem Schein-Renderer, ohne GPU: python3 scripts/test_ab.py"""
import fcntl
import os
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image

import ab

HERE = Path(__file__).resolve().parent
# Malt ein graues Bild; `fleck` in den Shadern hellt eine Stelle auf. Schreibt jeden Aufruf mit.
FAKE = """#!/usr/bin/env python3
import os, sys, time
from pathlib import Path
from PIL import Image
a = sys.argv[1:]
opt = lambda k: a[a.index(k) + 1] if k in a else None
with open(os.environ["FAKE_LOG"], "a") as log: log.write(" ".join(a) + "\\n")
spot = (Path(opt("--shaders")) / "s.wgsl").read_text()
if spot.startswith("schreibt "): Path(spot[9:]).write_text("fleck")
if "kaputt" in spot: sys.exit("Shader kaputt")
if spot.startswith("beendet "):
    pid, end = Path(spot[8:]), time.time() + 30
    while not pid.exists():
        if time.time() > end: sys.exit("niemand nennt die Nummer von ab.py")
        time.sleep(0.01)
    Path(f"{pid}.rr").write_text(str(os.getpid()))
    os.kill(int(pid.read_text()), 15)
    time.sleep(60)
image = Image.new("RGB", (200, 120), (98, 98, 98) if "heller" in spot else (90, 90, 90))
if "fleck" in spot: image.paste((200, 90, 90), (140 if a[1].endswith("w2") else 150, 20, 160, 30))
if "funkt" in spot:  # ein Pixel, in jedem Aufruf 10 heller
    image.putpixel((0, 0), (10 * len(Path(os.environ["FAKE_LOG"]).read_text().splitlines()),) * 3)
for name, x, y in (("krümel", 50, 50), ("ecke", 64, 64), ("kante", 64, 80)):  # 15 oder 40 Pixel, die 4 heller sind
    if name in spot: image.paste((94, 94, 94), (x, y, x + 15, y + 1) if name == "krümel" else (x - 5, y - 2, x + 5, y + 2))
if a[0] == "shot": image.convert("RGBA").save(opt("--out"))  # wie `rr`
else:
    for n in ("alt", "000", "100") + ("200",) * ("mehr" in spot): image.save(Path(opt("--stills")) / f"{n}.png")
    if "rauscht" in spot:  # jeder Aufruf 10 heller, aber nur in einem Bild
        runs = Path(os.environ["FAKE_LOG"]).read_text().count("glide")
        light = 10 * runs + 20 * ("etwas" in spot) + 40 * ("weit" in spot)
        Image.new("RGB", image.size, (light,) * 3).save(Path(opt("--stills")) / "100.png")
    image.paste((250, 250, 250), (0, 0, 100, 100))  # innerhalb eines Laufs weichen Aufnahmen ab
    image.save(Path(opt("--stills")) / "alt2.png")
"""


# Was ab.py und die Schleuse aus der Umgebung lesen, kommt hier nur aus den Tests.
ENV = {k: v for k, v in os.environ.items() if not k.startswith(("RR_", "SIMBRIDGE_", "WGPU_"))}


class Case(unittest.TestCase):
    def setUp(self):
        self.extra = {}
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.log = self.root / "aufrufe"
        self.log.touch()
        # Eine Kopie: Im echten Checkout wartete jeder Aufruf auf ein ab.py, das dort gerade läuft.
        self.script = self.root / "checkout/scripts/ab.py"
        self.script.parent.mkdir(parents=True)
        for name in ("ab.py", "gate.sh"):
            shutil.copy(HERE / name, self.script.parent)
        for name, text in (("vor", "a"), ("nach", "a fleck"), ("gleich", "a"), ("bruch", "kaputt")):
            folder = self.root / "ab/fassungen" / name
            (folder / "shaders").mkdir(parents=True)
            (folder / "shaders/s.wgsl").write_text(text)
            (folder / "bin").mkdir()
            (folder / "bin/rr").write_text(FAKE)
            (folder / "bin/rr").chmod(0o755)
        for world in ("w1", "w2"):
            (self.root / world).mkdir()
            (self.root / world / "manifest.json").write_text(world)

    def env(self):
        # TMPDIR: Was ein hart beendetes ab.py liegen lässt, geht mit dem Test.
        return {**ENV, "RR_AB": str(self.root / "ab"), "RR_GATE": "", "FAKE_LOG": str(self.log), "TMPDIR": str(self.root)}

    def ab(self, *args):
        env = {**self.env(), **self.extra}
        done = subprocess.run([sys.executable, self.script, *args], env=env, cwd=self.root, capture_output=True, text=True, timeout=120)
        self.seen = self.log.read_text().splitlines()
        self.log.write_text("")
        return done, len(self.seen)

    def start(self, *args, **more):
        env = {**self.env(), **self.extra, **more}
        run = subprocess.Popen([sys.executable, self.script, *args], env=env, cwd=self.root,
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        self.addCleanup(run.stderr.close)
        self.addCleanup(run.wait)
        self.addCleanup(run.kill)
        return run

    def log_of(self, *args):
        self.ab(*args)
        return "\n".join(self.seen)

    def calls(self, *args):
        self.ab(*args)
        return self.seen


class AbTest(Case):
    def test_finds_the_spot_and_renders_each_side_once(self):
        done, calls = self.ab("shot", "vor", "nach", "w1")
        self.assertEqual((done.returncode, calls), (0, 3), done.stderr)  # A, B und A noch einmal fürs Rauschen
        self.assertIn("     110   0.4167 %    100 px  w1", done.stdout)
        self.assertTrue((self.root / "ab/vor+nach/1-w1.jpg").exists())
        for folder in ("w1", "ab/fassungen/vor/shaders"):
            (self.root / folder / ".DS_Store").write_text("Der Finder war da.")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 0)

    def test_only_what_changed_is_rendered_again(self):
        self.ab("shot", "vor", "nach", "w1")
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text("b fleck")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 1)
        self.assertEqual(self.ab("shot", "vor", "nach", "w1", "--orbit", "1,2,3,0,1")[1], 3)
        self.assertEqual(self.ab("shot", "vor", "nach", "w1", "--time", "4")[1], 3)
        (self.root / "w1/manifest.json").write_text("andere Welt")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 3)

    def test_both_states_of_a_transition_count(self):
        self.assertIn(f"glide {self.root / 'w1'} --shaders {self.root / 'ab/fassungen/vor/shaders'} --to {self.root / 'w2'} --stills ",
                      self.log_of("glide", "vor", "nach", "w1,w2"))
        (self.root / "w2/manifest.json").write_text("andere Welt")
        self.assertEqual(self.ab("glide", "vor", "nach", "w1,w2")[1], 3)

    def test_the_largest_difference_comes_first(self):
        self.ab("shot", "vor", "nach", "w1,w2")
        self.assertEqual(sorted(p.name for p in (self.root / "ab/vor+nach").iterdir()), ["1-w2.jpg", "2-w1.jpg"])

    def test_the_noise_is_the_largest_of_all_pictures(self):
        for lap, (apart, found) in enumerate((("", False), ("etwas", False), ("weit", True))):
            for name, text in (("vor", ""), ("nach", apart)):
                (self.root / "ab/fassungen" / name / "shaders/s.wgsl").write_text(f"rauscht {text} {name} {lap}")
            done, _ = self.ab("glide", "vor", "nach", "w1,w2")
            self.assertIn(" 20.0000       20 100.0000 %", done.stdout)
            self.assertEqual("Kein Unterschied" not in done.stdout, found, "A und B liegen 10, 30 und 50 auseinander, A und A 20")

    def test_transition_compares_every_pair_of_states(self):
        done, calls = self.ab("glide", "vor", "nach", "w1,w2,w1")
        self.assertEqual((done.returncode, calls), (0, 5), done.stderr)  # A einmal doppelt fürs Rauschen
        self.assertIn("       0   0.0000 %      0 px  rauschen", done.stdout)
        self.assertNotIn("Kein Unterschied", done.stdout)
        self.assertNotIn("alt2", done.stdout)
        self.assertIn("w1-w2 000", done.stdout)
        self.assertIn("w2-w1 100", done.stdout)

    def test_the_same_version_twice_is_an_error(self):
        done, calls = self.ab("shot", "vor", "gleich", "w1")
        self.assertEqual((done.returncode, calls), (2, 0))
        self.assertIn("dieselbe Fassung", done.stderr)

    def test_a_failed_render_is_reported_and_not_kept(self):
        for _ in range(2):
            done, _ = self.ab("shot", "vor", "bruch", "w1")
            self.assertNotEqual(done.returncode, 0)
            self.assertIn("Shader kaputt", done.stderr)
            self.assertNotIn("Unterschied", done.stdout)
        self.assertEqual(list((self.root / "ab").glob("ab-lauf-*")), [])
        self.assertEqual(len(list((self.root / "ab/bilder").iterdir())), 1, "nur der fertige Lauf")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 2, "der fertige Lauf bleibt")

    def test_only_its_own_old_folders_are_cleaned_up(self):
        """`RR_AB` kann auf einen Ordner zeigen, in dem schon anderes liegt."""
        store, own, foreign = self.root / "ab", ["bilder/" + "a1" * 12, "ab-lauf-alt"], ["bilder/urlaub", "lauf-nacht"]
        young = "bilder/" + "b2" * 12
        for name in (*own, *foreign, young):
            (store / name).mkdir(parents=True)
        for name in (*own, *foreign):
            os.utime(store / name, (0, 0))
        done, _ = self.ab("shot", "vor", "nach", "w1")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual([name for name in (*own, *foreign, young) if (store / name).exists()], [*foreign, young])

    def test_two_comparisons_never_share_a_folder(self):
        for name in ("vor-nach", "nach-vor"):
            shutil.copytree(self.root / "ab/fassungen/nach", self.root / "ab/fassungen" / name)
        self.ab("shot", "vor-nach", "vor", "w1")
        self.ab("shot", "vor", "nach-vor", "w1")
        self.assertEqual(len(list((self.root / "ab").glob("*/1-w1.jpg"))), 2)

    def test_no_difference_is_said_plainly(self):
        (self.root / "ab/fassungen/gleich/shaders/s.wgsl").write_text("nur ein Kommentar")
        done, _ = self.ab("shot", "vor", "gleich", "w1")
        self.assertIn("Kein Unterschied über dem Rauschen", done.stdout)

    def test_a_small_difference_everywhere_is_one(self):
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text("heller")
        done, _ = self.ab("shot", "vor", "nach", "w1")
        self.assertIn("       8   0.0000 %      0 px  w1", done.stdout)
        self.assertNotIn("Kein Unterschied", done.stdout)
        self.assertTrue((self.root / "ab/vor+nach/1-w1.jpg").exists())

    def test_brighter_everywhere_shows_beside_a_noisy_pixel(self):
        shaders = [self.root / "ab/fassungen" / name / "shaders/s.wgsl" for name in ("vor", "nach")]
        for lap, (right, found) in enumerate((("funkt heller", True), ("funkt krümel", False), ("funkt ecke", True), ("funkt kante", True))):
            for shader, text in zip(shaders, ("funkt", right)):
                shader.write_text(f"{text} {lap}")  # die Nummer, damit nichts aus dem Vorrat kommt
            done, calls = self.ab("shot", "vor", "nach", "w1")
            self.assertEqual(calls, 3, done.stderr)
            self.assertIn("  0.0195       20   0.0042 %      0 px  rauschen", done.stdout)
            self.assertEqual("Kein Unterschied" not in done.stdout, found, done.stdout)

    def test_at_most_three_pairs_are_shown(self):
        cameras = [word for k in range(4) for word in ("--orbit", f"{k},0,9,0,0.5")]
        done, _ = self.ab("shot", "vor", "nach", "w1", *cameras)
        self.assertEqual(len(list((self.root / "ab/vor+nach").iterdir())), 3, done.stderr)

    def test_a_picture_in_use_does_not_expire(self):
        self.ab("shot", "vor", "nach", "w1")
        for folder in (self.root / "ab/bilder").iterdir():
            os.utime(folder, (0, 0))
        self.assertEqual([self.ab("shot", "vor", "nach", "w1")[1] for _ in range(2)], [0, 0])

    def test_pictures_without_a_partner_are_an_error(self):
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text("mehr")
        done, _ = self.ab("glide", "vor", "nach", "w1,w2")
        self.assertEqual(done.returncode, 2)
        self.assertIn("200.png", done.stderr)

    def test_an_emptied_entry_is_an_error(self):
        self.ab("shot", "vor", "nach", "w1")
        pictures = sorted((self.root / "ab/bilder").glob("*/bild.png"))
        self.assertEqual(len(pictures), 3)
        for gone in ([pictures[0]], [pictures[1]], [pictures[2]], pictures):  # A, B und der Doppellauf
            saved = {f: f.read_bytes() for f in gone}
            for f in gone:
                f.unlink()
            done, _ = self.ab("shot", "vor", "nach", "w1")
            self.assertEqual((done.returncode, "Unterschied" in done.stdout), (2, False), done.stderr)
            self.assertTrue(any(str(f.parent) in done.stderr for f in gone), done.stderr)
            gone[0].write_bytes(saved[gone[0]][:len(saved[gone[0]]) // 2])
            for f in gone[1:]:
                f.write_bytes(saved[f])
            done, _ = self.ab("shot", "vor", "nach", "w1")
            self.assertEqual(done.returncode, 2, done.stderr)
            self.assertIn(f"{gone[0]} ist nicht lesbar", done.stderr)
            for f, data in saved.items():
                f.write_bytes(data)
        shutil.rmtree(pictures[0].parent)
        self.assertEqual([self.ab("shot", "vor", "nach", "w1")[1] for _ in range(2)], [1, 0])

    def test_a_wrong_name_is_refused_before_the_build(self):
        build = mock.Mock(side_effect=AssertionError("gebaut"))
        with mock.patch.multiple(ab, ROOT=self.root / "checkout", STORE=self.root / "ab", build=build):
            for sides in ((".", "vorhr"), ("vorhr", ".")):
                with self.assertRaises(SystemExit) as end:
                    ab.compare("shot", *sides, str(self.root / "w1"), [])
                self.assertEqual(end.exception.code, 2)

    def test_what_would_have_no_effect_is_refused(self):
        """Eine ältere abgelegte Fassung von `rr` überginge es still, samt dem Wort danach: Nach `--force` fiele so
        `--shaders` weg."""
        for kind, *args, named in (["glide", "--after", "w1", "--after"], ["glide", "--accumulate", "32", "--accumulate"],
                                   ["shot", "w2", "w2"], ["shot", "--time", "4", "w2", "w2"], ["shot", "--force", "--force"],
                                   ["shot", "--orbt", "1,2,3,0,1", "--orbt"], ["shot", "--orbit=1,2,3,0,1", "--orbit=1,2,3,0,1"],
                                   ["shot", "--shaders", "x", "--shaders"], ["shot", "--time", "--time ohne Wert"],
                                   ["shot", "--look", "1,2,3", "--orbit"], ["shot", "--look", "natur", "--look"]):
            done, calls = self.ab(kind, "vor", "nach", "w1,w2", *args)
            self.assertEqual((done.returncode, calls), (2, 0), args)
            self.assertIn(named, done.stderr)
        self.assertEqual(self.ab("shot", "vor", "nach", "w1", "--set", "sun_elevation=5")[1], 3)

    def test_being_terminated_ends_the_renderer_and_keeps_finished_pictures(self):
        """Der zweite Lauf beendet ab.py, wie es die Zeitgrenze eines Agenten täte, und rechnet dann weiter."""
        gate = self.root / "schleuse.sh"  # der Auftrag in eigener Prozessgruppe, wie in der echten
        gate.write_text(f'set -m\n"$@" &\nset +m\nwait $!; echo frei >>{self.root}/platz\n')
        for k, path in enumerate(("", gate.name)):  # vom Aufrufer aus gesehen
            pid = self.root / f"pid{k}"
            shutil.rmtree(self.root / "ab/bilder", ignore_errors=True)
            (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text(f"beendet {pid}")
            ab = self.start("shot", "vor", "nach", "w1", RR_GATE=path)
            pid.with_suffix(".neu").write_text(str(ab.pid))
            pid.with_suffix(".neu").rename(pid)
            self.assertEqual(ab.wait(30), 143)
            self.gone(Path(f"{pid}.rr"))
            self.assertEqual(len(list((self.root / "ab/bilder").iterdir())), 1)
            self.assertEqual(list((self.root / "ab").glob("ab-lauf-*")), [])
        self.assertEqual((self.root / "platz").read_text(), "frei\n")  # die Schleuse endet von selbst

    def gone(self, note):
        """Der Prozess dieser Nummer ist beendet. Unter Last räumt ihn das System erst kurz nach ab.py weg."""
        end = time.time() + 15
        with self.assertRaises(ProcessLookupError):
            while time.time() < end:
                os.kill(int(note.read_text()), 0)
                time.sleep(0.05)

    def queued(self, wait="sleep 60"):
        """ab.py in der Schlange der Schleuse, dazu die Datei mit deren Nummer."""
        gate, waiting = self.root / "schleuse.sh", self.root / "wartet"
        gate.write_text(f'echo $$ >{waiting}.neu; mv {waiting}.neu {waiting}\n{wait}\n"$@"\n')
        ab, end = self.start("shot", "vor", "nach", "w1", RR_GATE=str(gate)), time.time() + 30
        while not waiting.exists():
            self.assertIsNone(ab.poll(), "ab.py endete, bevor es an der Schleuse stand")
            self.assertLess(time.time(), end, "ab.py kam in 30 s nicht bis zur Schleuse")
            time.sleep(0.01)
        return ab, waiting

    def test_a_waiting_job_ends_with_ab(self):
        """Dann endet die Schleuse, sonst startete der Auftrag später ohne ab.py. SIGHUP: Das Terminal geht zu, es kommt
        mehrmals und darf das Aufräumen nicht abbrechen."""
        for ending in (signal.SIGTERM, signal.SIGHUP):
            ab, waiting = self.queued()
            end = time.time() + 30
            while ab.poll() is None and time.time() < end:
                ab.send_signal(ending)
            self.assertEqual(ab.poll(), 128 + ending)
            self.gone(waiting)
            waiting.unlink()

    def test_a_waiting_job_does_not_begin_after_a_hard_end(self):
        """SIGKILL lässt ab.py keine Zeit, die Schleuse zu beenden. Niemand nähme das Bild mehr ab."""
        free = self.root / "frei"
        ab, waiting = self.queued(f"until test -e {free}; do sleep 0.05; done")
        ab.kill()
        ab.wait()
        free.touch()
        self.gone(waiting)
        self.assertEqual(self.log.read_text(), "")

    def test_nohup_still_holds(self):
        self.addCleanup(signal.signal, signal.SIGHUP, signal.signal(signal.SIGHUP, signal.SIG_IGN))
        ab, _ = self.queued()
        ab.send_signal(signal.SIGHUP)
        with self.assertRaises(subprocess.TimeoutExpired):
            ab.wait(2)
        ab.terminate()
        self.assertEqual(ab.wait(30), 143)

    def test_a_job_that_cannot_leave_its_number_does_not_run(self):
        """Beim Abbruch benennt ab.py den Ordner dafür um: Was dann erst startet, könnte es nicht mehr beenden."""
        gate = self.root / "schleuse.sh"
        gate.write_text('mv "$(dirname "$4")" "$(dirname "$4")-zu"; "$@"\n')
        self.extra["RR_GATE"] = str(gate)
        done, calls = self.ab("shot", "vor", "nach", "w1")
        self.assertEqual(calls, 0)
        self.assertNotEqual(done.returncode, 0)

    def test_an_end_by_signal_is_told_like_a_shell_does(self):
        gate, game = self.root / "schleuse.sh", self.root / "ab/fassungen/vor/bin/riversim"
        # Die Schleuse läuft in einer bash von ab.py. Stürbe nur die Schleuse, meldete schon diese bash 137.
        for script, victim in ((gate, "$PPID"), (game, "$$")):
            script.write_text(f"#!/bin/sh\nkill -KILL {victim}\n")
            script.chmod(0o755)
        self.extra["RR_GATE"] = str(gate)
        for call in (("shot", "vor", "nach", "w1"), ("play", "vor")):
            self.assertEqual(self.ab(*call)[0].returncode, 128 + signal.SIGKILL)

    def test_play_uses_the_kept_version_and_its_own_save(self):
        folder = self.root / "ab/fassungen/vor"
        (folder / "bin/riversim").write_text('#!/bin/sh\necho "$RR_SAVES $RR_LOG $@"\n')
        (folder / "bin/riversim").chmod(0o755)
        done, _ = self.ab("play", "vor", "welt.rsworld", "--seed", "7")
        saves = self.root / "ab/spielstand/vor"
        self.assertEqual(done.stdout.strip(), f"{saves} {saves / 'frames.log'} welt.rsworld --seed 7 --shaders {folder / 'shaders'}")

    def test_play_says_when_the_version_was_kept_without_the_game(self):
        done, _ = self.ab("play", "vor")
        self.assertEqual(done.returncode, 2)
        self.assertIn("--play", done.stderr)

    def test_a_relative_store_works_from_any_folder(self):
        self.extra["RR_AB"] = "ab"
        done, calls = self.ab("shot", "vor", "nach", "w1")
        self.assertEqual((done.returncode, calls), (0, 3), done.stderr)
        self.assertTrue((self.root / "ab/vor+nach/1-w1.jpg").exists())

    def test_the_spot_is_where_most_differs(self):
        left, right = Image.new("RGB", (200, 120)), Image.new("RGB", (200, 120))
        files = [self.root / "l.png", self.root / "r.png"]
        right.putpixel((100, 40), (0, 99, 0))
        for image, file in zip((left, right), files):
            image.save(file)
        self.assertEqual(ab.difference(*files), (99 / 1024, 99, 100 / 24000, 1, (112, 48)), "ein Pixel allein")
        right.putpixel((199, 119), (0, 255, 0))  # am Rand steht nur ein Stück eines Blocks
        right.paste((1, 0, 0), (130, 70, 190, 110))
        right.save(files[1])
        area, *_, spot = ab.difference(*files)
        self.assertEqual((area, spot), (30 / 32, (160, 96)), "die Fläche im versetzten Raster, nicht der stärkere Pixel")
        left.crop((0, 0, 10, 10)).save(files[0])
        with self.assertRaises(SystemExit), mock.patch("sys.stderr"):
            ab.difference(*files)

    def test_the_sheet_shows_a_left_b_right_and_the_spot_below(self):
        left, right = Image.new("RGB", (960, 584), "red"), Image.new("RGB", (960, 584), "blue")
        right.paste("white", (700, 400, 960, 584))
        for name, image in (("l.png", left), ("r.png", right)):
            image.save(self.root / name)
        ab.sheet(self.root / "l.png", self.root / "r.png", (900, 500), self.root / "s.png")
        page = Image.open(self.root / "s.png").convert("RGB")
        self.assertEqual([page.getpixel(at) for at in ((5, 5), (965, 5), (900, 1100), (1900, 1100), (965, 600))],
                         [(255, 0, 0), (0, 0, 255), (255, 0, 0), (255, 255, 255), (0, 0, 255)])

    def test_a_digest_sees_names_and_what_lies_behind_links(self):
        folder, elsewhere = self.root / "w1", self.root / "anderswo"
        elsewhere.mkdir()
        (elsewhere / "heights").write_text("Jahr 900")
        (folder / "buffers").symlink_to(elsewhere)
        found = {ab.digest(folder)}
        (elsewhere / "heights").write_text("Jahr 901")
        found.add(ab.digest(folder))
        (elsewhere / "heights").rename(elsewhere / "höhen")
        found.add(ab.digest(folder))
        self.assertEqual(len(found), 3)

    def test_every_input_of_the_picture_counts(self):
        """Include, Licht, Zeit, Weltstand (Jahr, Seed), Vorgeschichte, Schalter, Treiber und System: Jede Änderung rechnet neu."""
        shared = self.root / "ab/fassungen/nach/shaders/common"
        shared.mkdir()
        (shared / "licht.wgsl").write_text("eins")
        heights = self.root / "w1/buffers"
        heights.mkdir()
        (heights / "heights").write_text("Jahr 900")
        args = ["shot", "vor", "nach", "w1", "--after", "w2", "--mood", "abend"]
        self.assertEqual(self.ab(*args)[1], 3)
        self.assertEqual(self.ab(*args)[1], 0)
        (shared / "licht.wgsl").write_text("zwei")
        self.assertEqual(self.ab(*args)[1], 1, "Include")
        (heights / "heights").write_text("Jahr 901")
        self.assertEqual(self.ab(*args)[1], 3, "Sim-Jahr oder Seed")
        (self.root / "w2/manifest.json").write_text("andere Vorgeschichte")
        self.assertEqual(self.ab(*args)[1], 3, "--after")
        self.assertEqual(self.ab(*args[:-1], "sturm")[1], 3, "Licht")
        self.assertEqual(self.ab(*args, "--set", "sun_elevation=5")[1], 3, "Schalter")
        self.assertEqual(self.ab(*args, "--time", "5")[1], 3, "Zeit")
        self.extra["WGPU_BACKEND"] = "gl"
        self.assertEqual(self.ab(*args)[1], 3, "Treiber")
        (self.root / "sitecustomize.py").write_text("import platform; platform.platform = lambda: 'nächstes System'")
        self.extra["PYTHONPATH"] = str(self.root)
        self.assertEqual(self.ab(*args)[1], 3, "System")

    def test_a_past_is_found_from_where_it_was_named(self):
        """`rr` läuft in einem anderen Ordner. Findet ab.py den Stand nicht, darf auch `rr` ihn nicht erst suchen."""
        self.assertEqual(self.ab("shot", "vor", "nach", "w1", "--after", "w2")[1], 3)
        self.assertIn(f"--after {self.root / 'w2'} ", self.log_of("shot", "vor", "nach", "w1", "--after", "w2", "--time", "4"))
        done, calls = self.ab("shot", "vor", "nach", "w1", "--after", "fehlt")
        self.assertEqual((done.returncode, calls), (2, 0))
        self.assertIn("fehlt", done.stderr)

    def test_the_gate_learns_how_much_is_written(self):
        gate = self.root / "schleuse.sh"
        gate.write_text(f'echo "$RR_WRITE_GB" >>{self.root}/platz\n"$@"\n')
        self.extra["RR_GATE"] = str(gate)
        self.ab("shot", "vor", "nach", "w1")  # drei Bilder
        self.ab("shot", "vor", "nach", "w1,w2")  # zwei fehlen noch
        self.ab("glide", "vor", "nach", "w1,w2,w1", "--size", "3456x2104")  # fünf Läufe
        self.assertEqual((self.root / "platz").read_text().split(), ["0.2", "0.2", "1.3"])
        self.assertEqual(self.ab("shot", "vor", "nach", "w1", "--size", "groß")[0].returncode, 2)

    def test_other_values_are_passed_on_unchanged(self):
        """Auch wenn zufällig ein Ordner so heißt."""
        (self.root / "abend").mkdir()
        self.assertIn("--mood abend ", self.log_of("shot", "vor", "nach", "w1", "--mood", "abend"))

    def test_a_world_that_changes_while_rendering_is_not_kept(self):
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text(f"schreibt {self.root / 'w1/manifest.json'}")
        for _ in range(2):  # Auch beim zweiten Mal wird gerechnet: Der erste Lauf blieb nicht liegen.
            (self.root / "w1/manifest.json").write_text("w1")
            done, calls = self.ab("shot", "vor", "nach", "w1")
            self.assertEqual((done.returncode, calls), (3, 3))
            self.assertIn("während", done.stderr)

    def test_the_materials_count_too(self):
        folder = self.root / "stoffe"
        folder.mkdir()
        (folder / "fels").write_text("eins")
        self.extra["RR_MATERIALS"] = str(folder)
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 3)
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 0)
        (folder / "fels").write_text("zwei")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 3)
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text(f"schreibt {folder / 'fels'}")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[0].returncode, 3)

    def test_the_materials_lie_where_ab_looks(self):
        """Ein falscher Pfad fiele sonst nicht auf: Ein fehlender Ordner zählt wie ein leerer."""
        look = [sys.executable, "-c", "import ab; print(ab.MATERIALS)"]
        found = subprocess.run(look, cwd=HERE, env=ENV, capture_output=True, text=True, check=True).stdout.strip()
        self.assertTrue(list(Path(found).glob("*.png")), found)

    def test_a_world_that_was_swapped_and_put_back_is_not_kept(self):
        """Am Ende stimmt der Inhalt wieder, gerendert ist vielleicht der andere."""
        (self.root / "w1/manifest.json").write_text("fleck")
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text(f"schreibt {self.root / 'w1/manifest.json'}")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[0].returncode, 3)
        self.assertEqual(list((self.root / "ab/bilder").iterdir()), [])

    def test_a_world_that_changes_before_a_failure_is_not_kept(self):
        """Der erste Lauf ändert die Welt und gelingt, der zweite scheitert."""
        (self.root / "ab/fassungen/vor/shaders/s.wgsl").write_text(f"schreibt {self.root / 'w1/manifest.json'}")
        self.assertEqual(self.ab("shot", "vor", "bruch", "w1")[1], 2)
        (self.root / "w1/manifest.json").write_text("w1")
        self.assertEqual(self.ab("shot", "vor", "nach", "w1")[1], 3)


# Wie cargo: baut nur, wenn eine Quelle jünger ist als das Ergebnis in deps, und legt dieses sonst wieder hin.
# Ebenso das Bau-Skript der Brücke, das die Simulation nach FAKE_LIBRARY baut. FAKE_DURING läuft mitten im Bau.
# `clean` wirft weg, was aus den genannten Kisten entstand, aber nur in einem Ordner, den cargo selbst angelegt hat.
# `fremd` gehört nicht zum Workspace.
CARGO = """#!/usr/bin/env python3
import os, shutil, subprocess, sys
from pathlib import Path
out = Path(sys.argv[sys.argv.index("--target-dir") + 1]) / "release"
name = "rr" if "viewer" in sys.argv else "riversim"
source = Path("crates/viewer/main.rs")
if not {"--locked", "--release"} <= set(sys.argv): sys.exit("schriebe Cargo.lock fort, das zählt als geänderte Quelle, oder nähme debug")
if Path("Cargo.lock").exists() and Path("Cargo.lock").read_text() == "veraltet": sys.exit("cannot update the lock file")
mark = out.parent / "CACHEDIR.TAG"
if sys.argv[1] == "clean":
    if not mark.exists(): sys.exit(f"cannot clean {out.parent}: missing or invalid CACHEDIR.TAG file")
    crates = [a.split("=")[1] for a in sys.argv if a.startswith("--package=")] or ["--workspace"]
    if "fremd" in crates: sys.exit("package ID specification `fremd` did not match any packages")
    with open(os.environ["FAKE_LOG"], "a") as log: log.write(" ".join(["clean", *crates]) + "\\n")
    if {"viewer", "--workspace"} & set(crates): shutil.rmtree(out / "deps", ignore_errors=True)
    if {"simbridge", "--workspace"} & set(crates): shutil.rmtree(out / "build", ignore_errors=True)
    sys.exit()
with open(os.environ["FAKE_LOG"], "a") as log: log.write("cargo\\n")
if not out.parent.exists():
    out.parent.mkdir(parents=True)
    mark.touch()
if name == "riversim" and "FAKE_LIBRARY" in os.environ:
    ran, swift, library = out / "build", Path("../../SimCore/Sources/a.swift"), Path(os.environ["FAKE_LIBRARY"])
    if not ran.exists() or max(f.stat().st_mtime_ns for f in (swift, library) if f.exists()) > ran.stat().st_mtime_ns:
        ran.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(swift, library)
        os.utime(ran)
built = out / "deps" / name
if not built.exists() or source.stat().st_mtime_ns > built.stat().st_mtime_ns:
    built.parent.mkdir(parents=True, exist_ok=True)
    program = Path(os.environ["FAKE_RR"]).read_bytes() + b"# " + source.read_bytes()
    if name == "riversim": program = Path(os.environ["FAKE_GAME"]).read_bytes()
    subprocess.run(os.environ.get("FAKE_DURING", "true"), shell=True, check=True)
    built.write_bytes(program)
    built.chmod(0o755)
    (out / name).unlink(missing_ok=True)
if not (out / name).exists(): shutil.copy2(built, out / name)
"""


class WorkTreeTest(Case):
    """`.` und `keep`: der Arbeitsbaum samt allem, was nicht committet ist."""

    def setUp(self):
        super().setUp()
        self.tree = self.root / "repo/experiments/river-renderer"
        for folder in ("scripts", "crates/viewer", "crates/simbridge", "shaders"):
            (self.tree / folder).mkdir(parents=True)
        for name in ("ab.py", "gate.sh"):
            shutil.copy(HERE / name, self.tree / "scripts")
        (self.tree / "shaders/s.wgsl").write_text("a")
        self.source = self.tree / "crates/viewer/main.rs"
        self.source.write_text("eins")
        (self.tree / "crates/simbridge/build.rs").touch()
        (self.root / "bin").mkdir()
        (self.root / "bin/cargo").write_text(CARGO)
        (self.root / "bin/cargo").chmod(0o755)
        (self.root / "fake").write_text(FAKE)
        (self.tree / ".gitignore").write_text("target/\n.build/\n")
        subprocess.run("git init -q && git add -A", shell=True, cwd=self.root / "repo", check=True)
        self.script = self.tree / "scripts/ab.py"
        self.extra = {"PATH": f"{self.root / 'bin'}:{os.environ['PATH']}", "FAKE_RR": str(self.root / "fake")}

    def binary(self):
        return (self.tree / "target/ab/release/rr").read_text().rsplit("# ", 1)[1]

    def test_a_build_runs_beside_others_and_pictures_alone(self):
        """Was der Aufrufer gesetzt hat, zählt nicht: Für beides zugleich kann es nicht stimmen."""
        gate = self.root / "schleuse.sh"
        gate.write_text(f'echo "$RR_PARALLEL $RR_MESSUNG $RR_WRITE_GB" >>{self.root}/platz\n"$@"\n')
        self.extra |= {"RR_GATE": str(gate), "RR_PARALLEL": "1", "RR_MESSUNG": "1"}
        self.ab("shot", "nach", ".", "w1")
        self.assertEqual((self.root / "platz").read_text(), "1 0 2\n0 1 0.2\n")

    def test_uncommitted_source_is_built_even_with_an_old_file_time(self):
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[1], 4)  # cargo und drei Bilder
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[1], 0)
        self.extra["CARGO_NEU"] = "geheim"  # cargo soll entscheiden, ob es neu übersetzt
        self.assertEqual([self.calls("shot", "nach", ".", "w1") for _ in range(2)], [["cargo"], []])
        self.assertNotIn("geheim", (self.tree / "target/ab/release/rr.ab.json").read_text())
        self.source.write_text("zwei")
        os.utime(self.source, (1, 1))  # wie nach `mv` oder `cp -p` einer Sicherung
        self.assertEqual(self.calls("shot", "nach", ".", "w1")[:2], ["clean viewer", "cargo"])
        self.assertEqual(self.binary(), "zwei")

    def test_a_folder_put_back_after_another_build_is_built_again(self):
        """Umbenennen lässt jede Zeit der Dateien darin alt, auch die ctime."""
        crate, saved = self.source.parent, self.root / "sicherung"
        self.ab("shot", "nach", ".", "w1")
        shutil.copytree(crate, saved)
        self.source.write_text("zwei")
        self.ab("shot", "nach", ".", "w1")
        self.assertEqual(self.binary(), "zwei")
        shutil.rmtree(crate)
        saved.rename(crate)
        self.ab("shot", "nach", ".", "w1")
        self.assertEqual(self.binary(), "eins")

    def test_a_first_build_that_never_starts_is_reported(self):
        (self.root / "bin/cargo").write_text("#!/bin/sh\nexit 75\n")
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[0].returncode, 75)

    def test_a_program_built_elsewhere_is_an_error(self):
        """Mit `CARGO_BUILD_TARGET` legt cargo es woandershin. Das alte darf dann nicht gelten."""
        self.ab("shot", "nach", ".", "w1")
        self.source.write_text("zwei")
        (self.root / "bin/cargo").write_text("#!/bin/sh\n")
        for _ in range(2):
            done, calls = self.ab("shot", "nach", ".", "w1")
            self.assertEqual((done.returncode, calls), (2, 0))
            self.assertIn("CARGO_BUILD_TARGET", done.stderr)

    def test_a_change_during_the_build_does_not_stay_in_the_program(self):
        """Gebaut ist sie da vielleicht schon, und die Sicherung danach trägt wieder die Zeit von vorher."""
        self.ab("shot", "nach", ".", "w1")
        self.source.write_text("vorher")
        kept = self.source.stat().st_mtime_ns
        # Solange cargo baut, liegt keine Liste da: Auch wer es hart beendet, hinterlässt keine falsche.
        self.extra["FAKE_DURING"] = f"test ! -e target/ab/kisten.json && printf zwei > {self.source}"
        (self.root / "bin/cargo").write_text(CARGO.replace("    program = Path", "    subprocess.run(os.environ.get('FAKE_DURING', 'true'), shell=True, check=True)\n    program = Path", 1))
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[0].returncode, 3)
        self.assertEqual(self.binary(), "zwei")
        del self.extra["FAKE_DURING"]
        self.source.write_text("vorher")
        os.utime(self.source, ns=(kept, kept))
        self.ab("shot", "nach", ".", "w1")
        self.assertEqual(self.binary(), "vorher")

    def test_a_change_undone_during_the_build_is_an_error(self):
        """Mit einer Sicherung (`mv` hin und zurück): Inhalt und Zeit sind die alten, im Programm steckt anderes."""
        between = "    source.rename('sicherung'); source.write_text('dazwischen')\n    program = Path"
        back = "    os.replace('sicherung', source)\n    built.write"
        (self.root / "bin/cargo").write_text(CARGO.replace("    program = Path", between, 1).replace("    built.write", back))
        os.utime(self.source, (1, 1))
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[0].returncode, 3)
        self.assertEqual((self.binary(), self.source.stat().st_mtime), ("dazwischen", 1))
        (self.root / "bin/cargo").write_text(CARGO)
        self.ab("shot", "nach", ".", "w1")
        self.assertEqual(self.binary(), "eins")

    def test_shaders_edited_during_the_build_are_an_error(self):
        self.extra["FAKE_DURING"] = f"echo fleck > {self.tree / 'shaders/s.wgsl'}"
        done, _ = self.ab("keep", "vorher")
        self.assertEqual(done.returncode, 3, done.stdout)
        self.assertFalse((self.root / "ab/fassungen/vorher").exists())

    def library(self):
        library = self.tree / "simbridge/.build/release" / f"libRiverSimBridge.{'dylib' if sys.platform == 'darwin' else 'so'}"
        library.parent.mkdir(parents=True, exist_ok=True)
        return library

    def swift(self, text):
        """Die Simulation, aus der `cargo` die Bibliothek dieses Arbeitsbaums baut."""
        swift = self.root / "repo/SimCore/Sources/a.swift"
        swift.parent.mkdir(parents=True, exist_ok=True)
        swift.write_text(text)
        self.extra |= {"FAKE_GAME": self.extra["FAKE_RR"], "FAKE_LIBRARY": str(self.library())}
        return swift

    def kept(self, name):
        return (self.root / "ab/fassungen" / name / "Frameworks" / self.library().name).read_text()

    def test_a_foreign_simulation_is_not_trusted(self):
        """Das Programm ist bei jeder Simulation Byte für Byte dasselbe, es lädt sie erst beim Start."""
        self.swift("eigene")
        self.ab("keep", "eins", "--play")
        self.assertEqual(self.calls("keep", "zwei", "--play"), [])
        self.library().write_text("fremde")
        os.utime(self.library(), (1, 1))  # eine zurückgelegte ist älter als der letzte Bau
        self.ab("keep", "drei", "--play")
        self.assertEqual(self.kept("drei"), "eigene")

    def test_each_tree_gets_its_own_simulation(self):
        """Zwei Arbeitsbäume, ein Bau-Ordner: Das Spiel lädt die Bibliothek aus dem Baum, der es zuletzt gebaut hat."""
        self.swift("Simulation")
        self.ab("keep", "eins", "--play")
        first, self.script = self.library(), self.root / "zweiter/experiments/river-renderer/scripts/ab.py"
        shutil.copytree(self.root / "repo", self.root / "zweiter", ignore=shutil.ignore_patterns("target", ".build"))
        self.tree = self.script.parent.parent
        (self.tree / "target").symlink_to(first.parents[3] / "target")
        self.extra["FAKE_LIBRARY"] = str(self.library())
        self.assertIn("cargo", self.calls("keep", "zwei", "--play"))
        self.assertEqual(self.kept("zwei"), "Simulation")
        self.assertEqual(self.calls("keep", "drei", "--play"), [])
        shutil.copy(self.library(), first)
        self.script = first.parents[3] / "scripts/ab.py"
        self.assertIn("cargo", self.calls("keep", "vier", "--play"))

    def test_a_simulation_put_back_with_an_old_time_is_built_again(self):
        """Sonst läge in der Fassung still die Physik davor."""
        for name in ("eins", "zwei"):
            os.utime(self.swift(name), (1, 1))
            self.ab("keep", name, "--play")
            self.assertEqual(self.kept(name), name)

    def test_only_the_changed_crates_are_built_again(self):
        """Alles andere bleibt für cargo, wie es war, gleich welches der zwei Programme zuletzt dran war. Nur
        `simbridge` muss für das Spiel immer laufen, sonst fragte niemand SwiftPM."""
        self.game("true")
        shot, play = ("shot", "nach", ".", "w1"), ("play", ".")
        other, swift = self.tree / "crates/renderer/lib.rs", self.root / "repo/SimCore/Sources/a.swift"
        for f in (other, swift):
            f.parent.mkdir(parents=True)
            f.write_text("eins")
        cleaned = lambda run: [call for call in self.calls(*run) if call.startswith("clean")]
        for run in (shot, play):
            self.ab(*run)
        for k, (f, runs) in enumerate(((self.source, {shot: ["clean viewer"], play: ["clean simbridge"]}),
                                       (other, {play: ["clean renderer simbridge"], shot: []}))):
            f.write_text(f"Stand {k}")
            os.utime(f, (1, 1))
            self.assertEqual({run: cleaned(run) for run in runs}, runs)
        # Ein Tippfehler dazwischen: Was cargo davor geschafft hat, gilt weiter.
        self.source.write_text("Tippfehler")
        self.extra["FAKE_DURING"] = "false"
        self.assertEqual(self.ab(*shot)[0].returncode, 1)
        del self.extra["FAKE_DURING"]
        self.source.write_text("fünf")
        self.assertEqual((cleaned(shot), self.binary()), (["clean viewer"], "fünf"))
        # Was verschwindet, sieht cargo nicht immer: Eine zurückgelegte Sicherung hat auch den Ordner mit alter Zeit.
        swift.unlink()
        self.assertEqual(self.calls(*shot), [])  # `rr` enthält die Simulation nicht
        other.with_name("neu.rs").write_text("neu")
        for change in (lambda: None, other.unlink):
            change()
            self.assertEqual(cleaned(shot), ["clean renderer"])

    def test_the_users_of_the_shared_baker_are_built_again_with_it(self):
        """Ihr Cache-Schlüssel enthält die Quellen von `bake`. Eine alte Zeit daran sähe ihr Build-Skript nicht."""
        shared = self.tree / "crates/bake/src/a.rs"
        for crate in ("bake", "flora", "lithos"):
            (self.tree / "crates" / crate / "src").mkdir(parents=True)
            (self.tree / "crates" / crate / "src/a.rs").write_text("eins")
        self.ab("shot", "nach", ".", "w1")
        shared.write_text("zwei")
        os.utime(shared, (1, 1))
        self.assertEqual(self.calls("shot", "nach", ".", "w1")[:2], ["clean bake flora lithos", "cargo"])

    def test_own_builds_and_these_leave_each_other_alone(self):
        """Fasste ab.py eine Quelle an, übersetzte der nächste eigene Bau sie und alles darüber noch einmal."""
        own = [self.root / "bin/cargo", "build", "--locked", "--release", "--target-dir", "target", "-p", "viewer"]
        other = self.tree / "crates/viewer/andere.rs"
        stamp, times = self.tree / "target/ab/kisten.json", lambda: [f.stat().st_mtime_ns for f in self.tree.rglob("crates/*/*")]
        for text, before in (("eins", lambda: other.write_text("da")), ("zwei", lambda: os.utime(self.source, (1, 1))),
                             ("drei", other.unlink), ("vier", lambda: stamp.unlink())):  # ohne Liste: hart beendet
            self.source.write_text(text)
            before()
            was = times()
            subprocess.run(own, env={**ENV, **self.extra, "FAKE_LOG": str(self.log)}, cwd=self.tree, check=True)
            mine = (self.tree / "target/release/deps/rr").stat().st_mtime_ns
            self.assertIn("cargo", self.calls("shot", "nach", ".", "w1"))
            self.assertEqual((self.binary(), times()), (text, was))
            self.assertEqual((self.tree / "target/release/deps/rr").stat().st_mtime_ns, mine)

    def test_nothing_is_trusted_without_the_list(self):
        """Beendet jemand ab.py hart, ist unbekannt, woraus das entstand, was im Bau-Ordner liegt."""
        self.ab("shot", "nach", ".", "w1")
        notes = [self.tree / "target/ab" / f for f in ("kisten.json", "release/rr.ab.json")]
        for text, spoil in (("zwei", lambda: notes[0].unlink()), ("drei", lambda: [f.write_text("") for f in notes])):  # Stromausfall
            spoil()
            self.source.write_text(text)
            os.utime(self.source, (1, 1))
            self.assertEqual(self.calls("shot", "nach", ".", "w1")[:2], ["clean simbridge viewer", "cargo"])
            self.assertEqual(self.binary(), text)

    def test_a_crate_outside_the_workspace_does_not_stop_the_build(self):
        self.ab("shot", "nach", ".", "w1")
        (self.tree / "crates/fremd").mkdir()
        (self.tree / "crates/fremd/lib.rs").write_text("neu")
        self.source.write_text("zwei")
        os.utime(self.source, (1, 1))
        self.assertEqual(self.calls("shot", "nach", ".", "w1")[:2], ["clean --workspace", "cargo"])
        self.assertEqual(self.binary(), "zwei")

    def test_what_cargo_refuses_is_reported_and_costs_nothing(self):
        lock = self.tree / "Cargo.lock"
        self.ab("shot", "nach", ".", "w1")
        self.source.write_text("zwei")
        lock.write_text("veraltet")
        done, calls = self.ab("shot", "nach", ".", "w1")
        self.assertEqual((done.returncode, calls), (1, 0))
        self.assertIn("lock file", done.stderr)
        lock.write_text("wieder gut")
        self.assertEqual(self.calls("shot", "nach", ".", "w1")[:2], ["clean viewer", "cargo"])

    def test_every_source_counts(self):
        """Auch was noch nicht in git liegt. Den Rest der Simulation braucht nur das Spiel."""
        self.game("true")
        for args, files in ((["shot", "nach", ".", "w1"], ("Cargo.toml", "Cargo.lock", "crates/viewer/neu.rs", "crates/game/src/preview/mod.rs")),
                            (["play", "."], ("simbridge/a.swift", "../../SimCore/Package.swift", "../../SimCore/Sources/a.swift"))):
            self.ab(*args)
            for name in files:
                (self.tree / name).parent.mkdir(parents=True, exist_ok=True)
                (self.tree / name).write_text("neu")
                self.assertIn("cargo", self.calls(*args), name)
                self.assertNotIn("cargo", self.calls(*args), name)

    def test_a_new_preview_is_no_source(self):
        self.ab("shot", "nach", ".", "w1")
        for crate in ("flora", "lithos"):
            (self.tree / "crates" / crate / "preview").mkdir(parents=True)
            (self.tree / "crates" / crate / "preview/wald.png").write_text("neu")
        self.assertEqual(self.calls("shot", "nach", ".", "w1"), [])

    def test_an_edit_during_the_build_is_an_error(self):
        self.extra["FAKE_DURING"] = f"echo drei > {self.source}"
        done, _ = self.ab("shot", "nach", ".", "w1")
        self.assertEqual(done.returncode, 3, done.stdout)
        self.assertIn("während", done.stderr)
        del self.extra["FAKE_DURING"]
        self.assertEqual(self.ab("shot", "nach", ".", "w1")[0].returncode, 0)
        self.assertEqual(self.binary(), "drei\n")

    def game(self, text):
        """Ein Spiel aus einem Shell-Skript, in der Fassung `vor` und im Arbeitsbaum."""
        self.library().write_text("Simulation")
        self.extra["FAKE_GAME"] = str(self.root / "ab/fassungen/vor/bin/riversim")
        Path(self.extra["FAKE_GAME"]).write_text(f"#!/bin/sh\n{text}\n")
        Path(self.extra["FAKE_GAME"]).chmod(0o755)

    def test_one_at_a_time_per_tree_and_per_store(self):
        self.game("true")
        shared = self.root / "geteilt"  # zwei Arbeitsbäume, ein Bau-Ordner
        shared.mkdir()
        (self.tree / "target").symlink_to(shared)
        for folder in (shared, self.root / "ab"):
            for args in (["shot", "vor", "nach", "w1"], ["keep", folder.name], ["play", "."]):
                with self.subTest(folder=folder.name, args=args):
                    door = os.open(folder, os.O_RDONLY)
                    try:
                        fcntl.flock(door, fcntl.LOCK_EX)
                        run = self.start(*args)
                        self.assertTrue(select.select([run.stderr], [], [], 30)[0], "keine Meldung in 30 s")
                        self.assertIn(f"warte, bis ein anderes ab.py fertig ist ({folder})", run.stderr.readline())
                        with self.assertRaises(subprocess.TimeoutExpired):
                            run.wait(0.5)
                    finally:
                        os.close(door)
                    self.assertEqual(run.wait(30), 0)

    def test_the_store_may_be_the_build_folder(self):
        """Sonst wartete ab.py auf sich selbst."""
        self.extra["RR_AB"] = str(self.tree / "target")
        self.assertEqual(self.start("keep", "vorher").wait(15), 0)

    def test_nobody_waits_for_a_game(self):
        for name in ("vor", "."):
            begun, go_on = (self.root / f"{word}{name}" for word in ("begonnen", "weiter"))
            self.game(f"""touch {begun}
for i in $(seq 600); do [ -e {go_on} ] && exit; sleep 0.05; done; exit 9""")
            run, end = self.start("play", name), time.time() + 30
            while not begun.exists():
                self.assertLess(time.time(), end, "das Spiel hat in 30 s nicht begonnen")
                time.sleep(0.01)
            self.assertEqual(self.start("shot", ".", "nach", "w1").wait(15), 0)
            self.assertIsNone(run.poll(), "das Spiel läuft noch")
            go_on.touch()
            self.assertEqual(run.wait(30), 0)

    def test_two_builds_at_once_are_one(self):
        self.extra["FAKE_DURING"] = "sleep 2"
        both = [self.start("keep", name) for name in ("links", "rechts")]
        self.assertEqual([run.wait(60) for run in both], [0, 0])
        self.assertEqual(self.log.read_text(), "cargo\n")

    def test_an_edit_between_two_builds_is_an_error(self):
        """Sonst lägen `rr` und `riversim` aus verschiedenen Quellen in einer Fassung."""
        def build(program, into):
            if program == "riversim":
                self.source.write_text("zwei")
            (into / "bin").mkdir(parents=True, exist_ok=True)

        with mock.patch.multiple(ab, ROOT=self.tree, STORE=self.root / "ab", build=build):
            with self.assertRaises(SystemExit) as end:
                ab.keep("vorher", True)
        self.assertEqual(end.exception.code, 3)
        self.assertFalse((self.root / "ab/fassungen/vorher").exists())

    def test_a_foreign_program_in_target_is_not_trusted(self):
        self.ab("shot", "nach", ".", "w1")
        (self.tree / "target/ab/release/rr").write_text(FAKE + "# fremd")
        self.assertIn("cargo", self.calls("shot", "nach", ".", "w1"))
        self.assertEqual(self.binary(), "eins", "das eigene Programm liegt wieder da")

    def test_shaders_edited_while_rendering_do_not_reach_the_picture(self):
        # `nach` läuft zuerst und ändert den Shader des Arbeitsbaums, bevor dessen Seite dran ist.
        (self.root / "ab/fassungen/nach/shaders/s.wgsl").write_text(f"schreibt {self.tree / 'shaders/s.wgsl'}")
        done, _ = self.ab("shot", "nach", ".", "w1")
        self.assertIn("Kein Unterschied", done.stdout, done.stderr)
        self.assertEqual((self.tree / "shaders/s.wgsl").read_text(), "fleck")
        self.assertIn("     110 ", self.ab("shot", "nach", ".", "w1")[0].stdout)

    def physics(self, text):
        """Schreibt eine Bibliothek, wie die der Simulation, dorthin, wo SwiftPM sie ablegt."""
        library = self.library()
        library.unlink(missing_ok=True)
        (self.root / "sim.rs").write_text(f'#[no_mangle] pub extern "C" fn physics() {{ println!("{text}"); }}')
        name = ["-Clink-arg=-Wl,-install_name,@rpath/libRiverSimBridge.dylib"] if sys.platform == "darwin" else []
        subprocess.run(["rustc", "--crate-type=cdylib", *name, "-o", library, self.root / "sim.rs"], check=True)
        return library.parent

    def test_a_kept_version_plays_with_its_own_simulation(self):
        """Echt gelinkt, mit den Suchpfaden aus crates/game/build.rs: Hier entscheidet der Lader des Systems."""
        built = self.physics("alte Physik")
        (self.root / "game.rs").write_text('extern "C" { fn physics(); } fn main() { unsafe { physics() } }')
        own = f"{'@executable_path' if sys.platform == 'darwin' else '$ORIGIN'}/../Frameworks"
        script = (HERE.parent / "crates/game/build.rs").read_text()
        self.assertIn(f'"{own}"', script)
        paths = [{"own": own, "dir": built}[k] for k in re.findall(r"-rpath,\{(\w+)\}", script)]  # in ihrer Reihenfolge
        rpath = [f"-Clink-arg=-Wl,-rpath,{p}" for p in paths]
        self.extra["FAKE_GAME"] = str(self.root / "game")
        subprocess.run(["rustc", f"-L{built}", "-lRiverSimBridge", *rpath, "-o", self.root / "game", self.root / "game.rs"], check=True)
        done, _ = self.ab("keep", "vorher", "--play")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.physics("neue Physik")
        self.assertEqual(self.ab("play", ".")[0].stdout, "neue Physik\n")
        self.assertEqual(self.ab("play", "vorher")[0].stdout, "alte Physik\n")
        for folder in (built, self.root / "ab/fassungen/vorher/Frameworks"):
            self.extra["DYLD_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"] = str(folder)
            self.assertEqual(self.ab("play", ".")[0].stdout, "neue Physik\n")
            self.assertEqual(self.ab("play", "vorher")[0].stdout, "alte Physik\n")

    def test_the_work_tree_plays_with_its_live_shaders(self):
        """Die Taste R lädt sie im Spiel neu, eine Kopie zeigte die Änderung nicht."""
        self.game('echo "$@"')
        self.assertEqual(self.ab("play", ".")[0].stdout, f"--shaders {self.tree / 'shaders'}\n")

    def test_a_simulation_from_elsewhere_is_kept(self):
        self.game("true")
        own = self.root / "eigene"
        own.mkdir()
        shutil.copy(self.library(), own)
        self.extra["SIMBRIDGE_LIB_DIR"] = str(own)
        self.library().unlink()
        self.ab("keep", "vorher", "--play")
        self.assertTrue((self.root / "ab/fassungen/vorher/Frameworks" / self.library().name).exists())
        # Das Spiel lädt sie weiter von dort, bis es wieder gebaut wird.
        self.library().write_text("Simulation")
        del self.extra["SIMBRIDGE_LIB_DIR"]
        self.assertIn("cargo", self.calls("play", "."))

    def test_keep_builds_the_game_only_on_request(self):
        self.assertEqual(self.calls("keep", "vorher"), ["cargo"])
        kept = self.root / "ab/fassungen/vorher"
        self.assertEqual(sorted(p.name for p in kept.rglob("*")), ["bin", "rr", "s.wgsl", "shaders"])

    def test_a_name_never_leads_out_of_the_store(self):
        for name in ("..", ".", "", "a/b", "-x", "baum", "Baum", "Vor"):
            done, calls = self.ab("keep", name)
            self.assertEqual((done.returncode, calls), (2, 0), name)
            self.assertIn("Name", done.stderr)
        self.assertEqual(self.ab("play", "..")[0].returncode, 2)
        self.assertTrue((self.root / "ab/fassungen/vor/bin/rr").exists())

    def test_keep_never_overwrites(self):
        """Ein zweites `keep vorher` nach der Änderung machte aus dem Vorher das Nachher."""
        self.ab("keep", "vorher")
        self.source.write_text("zwei")
        done, calls = self.ab("keep", "vorher")
        self.assertEqual((done.returncode, calls), (2, 0))
        self.assertIn("gibt es schon", done.stderr)
        self.assertTrue((self.root / "ab/fassungen/vorher/bin/rr").read_text().endswith("eins"))

    def test_a_failed_keep_leaves_nothing(self):
        self.extra["FAKE_GAME"] = self.extra["FAKE_RR"]
        done, _ = self.ab("keep", "vorher", "--play")
        self.assertEqual(done.returncode, 2)
        self.assertIn("Bibliothek", done.stderr)
        self.assertFalse((self.root / "ab/fassungen/vorher").exists())
        self.assertEqual([p.name for p in (self.root / "ab").iterdir()], ["fassungen"])


if __name__ == "__main__":
    unittest.main()
