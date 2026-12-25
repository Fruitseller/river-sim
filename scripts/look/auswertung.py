#!/usr/bin/env python3
"""Auswertung des blinden Paarvergleichs je Ansicht (Issue #341).

    scripts/look/auswertung.py stimmen <stimmen.tsv> --haupt <ansicht> [--laeufe 10]
    scripts/look/auswertung.py stimmen <stimmen.tsv> --irgendeine [--laeufe 10]
    scripts/look/auswertung.py stimmen <stimmen.tsv> --gesamt [--laeufe 10]
    scripts/look/auswertung.py einsammeln <urteils-ordner> > stimmen.tsv
    scripts/look/auswertung.py bedingungen <A-ordner> <B-ordner>

`stimmen.tsv` schreibt `scripts/look/judge.sh`: je Urteil Ansicht, Bewerter,
Lauf, welcher Kandidat A war (`a_ist` X oder Y) und das Urteil des Bewerters
(X, Y, GLEICH oder `-` für fehlend bzw. ungültig).

Regel je Ansicht: B gewinnt die Ansicht mit mindestens VORSPRUNG Stimmen
Vorsprung und höchstens HOECHSTENS_GEGEN Stimmen für A, A spiegelbildlich,
sonst unentschieden. Mit `--haupt` steigt B auf, wenn die vorher benannte
Hauptansicht an B geht und keine Ansicht an A; mit `--irgendeine` (Abschluss
gegen den Start, Vergleichswelten) reicht irgendeine gewonnene Ansicht.
Fehlt ein Urteil, fehlen Zeilen oder ist die Reihenfolge nicht je zur Hälfte
X und Y, lautet die Entscheidung UNVOLLSTAENDIG (Exit 2): nur die fehlenden
Urteile nachholen, gültige nicht neu würfeln. Ansichten, deren Name mit
`ausschnitt-` beginnt, sind Diagnose: Sie stehen als DIAGNOSE da und zählen
für keine Regel. Exit 0 = B_BEHALTEN,
1 = VERWERFEN, 3 = Aufruf- oder Lesefehler. Daneben steht immer die bisherige
Gesamtregel (Zeile GESAMTREGEL).

`bedingungen` vergleicht die `bedingungen.txt` zweier Aufnahme-Ordner Zeile
für Zeile (Rechner, Godot, Startweg #260, Renderer, Viewport,
Qualitätsstufe, Faktor, Verfahren je Ansicht). Fehlt eine oder weicht eine
Zeile ab: BEDINGUNGEN UNGLEICH, Exit 3. Geschrieben hat sie
scripts/look/shots.sh, das mit Godot entfallen ist: letzter Stand in e6439904.
"""
import argparse
import csv
import os
import re
import sys

VORSPRUNG = 4
HOECHSTENS_GEGEN = 2
AUSSCHNITT = "ausschnitt-"


def lies_stimmen(pfad):
    ansichten = {}
    with open(pfad, newline="") as fh:
        for zeile in csv.DictReader(fh, delimiter="\t"):
            zaehler = ansichten.setdefault(zeile["ansicht"],
                                           {"A": 0, "B": 0, "GLEICH": 0, "FEHLT": 0, "a_als_X": 0, "a_als_Y": 0})
            zaehler[stimme(zeile["a_ist"], zeile["urteil"])] += 1
            zaehler["a_als_" + zeile["a_ist"]] += 1
    return ansichten


def stimme(a_ist, urteil):
    if urteil == "GLEICH":
        return "GLEICH"
    if urteil not in ("X", "Y"):
        return "FEHLT"
    return "A" if urteil == a_ist else "B"


def sieger(z, laeufe):
    # Fehlende Zeilen und eine schiefe Reihenfolge sperren wie ein fehlendes
    # Urteil: verlangt sind `laeufe` Urteile je Ansicht, je Reihenfolge die Hälfte.
    if z["FEHLT"] or z["a_als_X"] + z["a_als_Y"] != laeufe or abs(z["a_als_X"] - z["a_als_Y"]) > 1:
        return "UNVOLLSTAENDIG"
    if z["B"] - z["A"] >= VORSPRUNG and z["A"] <= HOECHSTENS_GEGEN:
        return "B"
    if z["A"] - z["B"] >= VORSPRUNG and z["B"] <= HOECHSTENS_GEGEN:
        return "A"
    return "UNENTSCHIEDEN"


def gesamtregel(ansichten):
    """Die Regel vor #341 (docs/look-hillclimb.md § Regel): über alle Urteile
    B − A ≥ 1/3, A ≤ 1/5, keine Ansicht mit mehr A als B."""
    a = sum(z["A"] for z in ansichten.values())
    b = sum(z["B"] for z in ansichten.values())
    g = sum(z["GLEICH"] for z in ansichten.values())
    n = a + b + g
    ok = n > 0 and 3 * (b - a) >= n and 5 * a <= n and all(z["A"] <= z["B"] for z in ansichten.values())
    fehlt = any(z["FEHLT"] for z in ansichten.values())
    return a, b, g, n, "UNVOLLSTAENDIG" if fehlt else "B_BEHALTEN" if ok else "VERWERFEN"


def befehl_stimmen(args):
    alle = lies_stimmen(args.datei)
    # Ein Ausschnitt ist Diagnose (Issue #341): er steht da, zählt aber für
    # keine Regel und gewinnt allein keine Runde.
    diagnose = {k: z for k, z in alle.items() if k.startswith(AUSSCHNITT)}
    ansichten = {k: z for k, z in alle.items() if not k.startswith(AUSSCHNITT)}
    if args.haupt is not None and args.haupt not in ansichten:
        print("Hauptansicht %s fehlt in %s (Vollbilder: %s)"
              % (args.haupt, args.datei, " ".join(ansichten)), file=sys.stderr)
        return 3
    urteile = {}
    for art, gruppe in (("ANSICHT", ansichten), ("DIAGNOSE", diagnose)):
        for name, z in gruppe.items():
            urteile[name] = sieger(z, args.laeufe)
            print("%s %s A %d B %d GLEICH %d FEHLT %d -> %s"
                  % (art, name, z["A"], z["B"], z["GLEICH"], z["FEHLT"], urteile[name]))
    for name in diagnose:
        del urteile[name]
    a, b, g, n, gesamt = gesamtregel(ansichten)
    print("GESAMTREGEL A %d B %d GLEICH %d VON %d -> %s" % (a, b, g, n, gesamt))
    if "UNVOLLSTAENDIG" in urteile.values():
        print("ENTSCHEIDUNG UNVOLLSTAENDIG (fehlende Urteile nachholen, gültige nicht neu würfeln)")
        return 2
    if args.gesamt:
        behalten = gesamt == "B_BEHALTEN"
    else:
        gewonnen = "B" in urteile.values() if args.irgendeine else urteile[args.haupt] == "B"
        behalten = gewonnen and "A" not in urteile.values()
    print("ENTSCHEIDUNG " + ("B_BEHALTEN" if behalten else "VERWERFEN"))
    return 0 if behalten else 1


ANSI = re.compile(r"\x1b\[[0-9;]*m")
URTEIL = re.compile(r"^\s*URTEIL:\s*(X|Y|GLEICH)\s*$")


def urteil_aus(pfad):
    """Nur eine exakt passende LETZTE Urteilszeile zählt; sonst `-`."""
    if not os.path.isfile(pfad):
        return "-"
    with open(pfad, errors="replace") as fh:
        zeilen = [ANSI.sub("", z) for z in fh.read().splitlines()]
    urteile = [z for z in zeilen if re.match(r"^\s*URTEIL:", z)]
    treffer = URTEIL.match(urteile[-1]) if urteile else None
    return treffer.group(1) if treffer else "-"


def befehl_einsammeln(args):
    zeilen = []
    for datei in os.listdir(args.ordner):
        if not datei.endswith(".a_is"):
            continue
        ansicht, bewerter, lauf = datei[:-len(".a_is")].rsplit(".", 2)
        with open(os.path.join(args.ordner, datei)) as fh:
            a_ist = fh.read().strip()
        urteil = urteil_aus(os.path.join(args.ordner, datei[:-len(".a_is")] + ".out"))
        zeilen.append((ansicht, bewerter, int(lauf), a_ist, urteil))
    print("ansicht\tbewerter\tlauf\ta_ist\turteil")
    for z in sorted(zeilen):
        print("%s\t%s\t%d\t%s\t%s" % z)
    return 0


def lies_bedingungen(ordner):
    pfad = os.path.join(ordner, "bedingungen.txt")
    if not os.path.isfile(pfad):
        return None
    with open(pfad) as fh:
        return dict(z.rstrip("\n").split("=", 1) for z in fh if "=" in z)


def befehl_bedingungen(args):
    a, b = lies_bedingungen(args.a), lies_bedingungen(args.b)
    if a is None or b is None:
        for name, werte in ((args.a, a), (args.b, b)):
            if werte is None:
                print("fehlt: %s/bedingungen.txt" % name)
        print("BEDINGUNGEN UNGLEICH")
        return 3
    abweichend = [k for k in sorted(set(a) | set(b)) if a.get(k) != b.get(k)]
    for k in abweichend:
        print("%s: %s | %s" % (k, a.get(k, "-"), b.get(k, "-")))
    if abweichend:
        print("BEDINGUNGEN UNGLEICH")
        return 3
    print("BEDINGUNGEN GLEICH")
    return 0


class Parser(argparse.ArgumentParser):
    """Aufruffehler enden mit 3, nicht mit argparses 2 (= UNVOLLSTAENDIG)."""

    def error(self, message):
        self.print_usage(sys.stderr)
        print("%s: Fehler: %s" % (self.prog, message), file=sys.stderr)
        sys.exit(3)


def main():
    p = Parser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="befehl", required=True, parser_class=Parser)
    s = sub.add_parser("stimmen")
    s.add_argument("datei")
    regel = s.add_mutually_exclusive_group(required=True)
    regel.add_argument("--haupt", help="Hauptansicht: sie muss gewinnen, keine andere darf verlieren")
    regel.add_argument("--irgendeine", action="store_true",
                       help="Abschluss: irgendeine Ansicht gewinnt, keine verliert")
    regel.add_argument("--gesamt", action="store_true",
                       help="bisherige Regel über alle Urteile (vor #341)")
    s.add_argument("--laeufe", type=int, default=10)
    s.set_defaults(f=befehl_stimmen)
    e = sub.add_parser("einsammeln", help="Rohurteile eines judge.sh-Ordners als stimmen.tsv ausgeben")
    e.add_argument("ordner")
    e.set_defaults(f=befehl_einsammeln)
    b = sub.add_parser("bedingungen", help="Aufnahmebedingungen zweier Aufnahme-Ordner vergleichen")
    b.add_argument("a")
    b.add_argument("b")
    b.set_defaults(f=befehl_bedingungen)
    args = p.parse_args()
    try:
        code = args.f(args)
    except Exception as e:  # Lesefehler u. Ä.: nie als 1 (VERWERFEN) melden
        print("Fehler: %s" % e, file=sys.stderr)
        code = 3
    sys.exit(code)


if __name__ == "__main__":
    main()
