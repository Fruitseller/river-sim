"""Wächter der Auswertung je Ansicht (Issue #341).

    python3 -m unittest discover -s scripts/look/tests -v

Die Stimmen unter `stimmen/` sind gespeicherte Beispiel-Urteile im Format,
das `scripts/look/judge.sh` schreibt (`stimmen.tsv`). Die erwarteten
Entscheidungen stehen in Issue #341 § Messregel, nicht im Code.
"""
import os
import subprocess
import sys
import unittest

HIER = os.path.dirname(os.path.abspath(__file__))
SKRIPT = os.path.join(os.path.dirname(HIER), "auswertung.py")


def auswerten(*args):
    lauf = subprocess.run([sys.executable, SKRIPT, *args], capture_output=True, text=True)
    return lauf.returncode, lauf.stdout


def stimmen(name):
    return os.path.join(HIER, "stimmen", name + ".tsv")


class AnsichtRegel(unittest.TestCase):
    def test_hauptansicht_gewinnt_und_keine_verliert(self):
        # Beispiel aus dem Issue: Hauptansicht 1/6/3, beide anderen 0/0/10.
        code, aus = auswerten("stimmen", stimmen("gewinn"), "--haupt", "tal")
        self.assertIn("ANSICHT tal A 1 B 6 GLEICH 3 FEHLT 0 -> B", aus)
        self.assertIn("ANSICHT diorama A 0 B 0 GLEICH 10 FEHLT 0 -> UNENTSCHIEDEN", aus)
        self.assertIn("ENTSCHEIDUNG B_BEHALTEN", aus)
        self.assertEqual(code, 0)

    def test_gleichstand_in_der_hauptansicht_verwirft(self):
        # 3/5/2: zwei Stimmen Vorsprung reichen nicht.
        code, aus = auswerten("stimmen", stimmen("gleichstand"), "--haupt", "tal")
        self.assertIn("ANSICHT tal A 3 B 5 GLEICH 2 FEHLT 0 -> UNENTSCHIEDEN", aus)
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)

    def test_verlorene_nebenansicht_sperrt_den_sieg(self):
        # Hauptansicht 0/8/2 gewonnen, diorama 5/1/4 an A verloren.
        code, aus = auswerten("stimmen", stimmen("nebenansicht-verliert"), "--haupt", "tal")
        self.assertIn("ANSICHT tal A 0 B 8 GLEICH 2 FEHLT 0 -> B", aus)
        self.assertIn("ANSICHT diorama A 5 B 1 GLEICH 4 FEHLT 0 -> A", aus)
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)

    def test_fehlendes_urteil_ist_unvollstaendig_statt_sieg(self):
        # tal hätte mit 9 B gewonnen; das fehlende zehnte Urteil sperrt.
        code, aus = auswerten("stimmen", stimmen("unvollstaendig"), "--haupt", "tal")
        self.assertIn("ANSICHT tal A 0 B 9 GLEICH 0 FEHLT 1", aus)
        self.assertIn("ENTSCHEIDUNG UNVOLLSTAENDIG", aus)
        self.assertNotIn("B_BEHALTEN", aus)
        self.assertEqual(code, 2)

    def test_bisherige_gesamtregel_steht_daneben(self):
        # Über 30 Urteile: B − A = 5 < 30/3, also nach der alten Regel verworfen.
        _, aus = auswerten("stimmen", stimmen("gewinn"), "--haupt", "tal")
        self.assertIn("GESAMTREGEL A 1 B 6 GLEICH 23 VON 30 -> VERWERFEN", aus)

    def test_zu_wenige_laeufe_sind_unvollstaendig(self):
        # Zeilen, die gar nicht erst geschrieben wurden, fehlen ebenso.
        code, aus = auswerten("stimmen", stimmen("gewinn"), "--haupt", "tal", "--laeufe", "12")
        self.assertIn("ENTSCHEIDUNG UNVOLLSTAENDIG", aus)
        self.assertEqual(code, 2)

    def test_unausgeglichene_reihenfolge_ist_unvollstaendig(self):
        # tal: 10 B, aber 7-mal stand A als X; verlangt sind fünf je Reihenfolge.
        code, aus = auswerten("stimmen", stimmen("reihenfolge-schief"), "--haupt", "tal")
        self.assertIn("ENTSCHEIDUNG UNVOLLSTAENDIG", aus)
        self.assertEqual(code, 2)

    def test_unbekannte_hauptansicht_bricht_ab(self):
        code, aus = auswerten("stimmen", stimmen("gewinn"), "--haupt", "see")
        self.assertNotIn("ENTSCHEIDUNG", aus)
        self.assertEqual(code, 3)

    def test_ausschnitt_allein_gewinnt_keine_runde(self):
        # Der Ausschnitt geht 0/9/1 an B, die Vollbilder bleiben unentschieden.
        code, aus = auswerten("stimmen", stimmen("nur-ausschnitt"), "--haupt", "nah")
        self.assertIn("DIAGNOSE ausschnitt-nah A 0 B 9 GLEICH 1 FEHLT 0 -> B", aus)
        self.assertIn("GESAMTREGEL A 0 B 3 GLEICH 27 VON 30", aus)
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)

    def test_ausschnitt_ist_keine_hauptansicht(self):
        code, _ = auswerten("stimmen", stimmen("nur-ausschnitt"), "--haupt", "ausschnitt-nah")
        self.assertEqual(code, 3)

    def test_bisherige_gesamtregel_als_entscheidung_waehlbar(self):
        code, aus = auswerten("stimmen", stimmen("gewinn"), "--gesamt")
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)


class Aufruffehler(unittest.TestCase):
    # Ein Aufruf- oder Lesefehler darf nie wie VERWERFEN (1) oder
    # UNVOLLSTAENDIG (2) aussehen, judge.sh reicht den Code durch.
    def test_falsche_argumente_enden_mit_3(self):
        code, _ = auswerten("stimmen", stimmen("gewinn"), "--haupt", "tal", "--laeufe", "zehn")
        self.assertEqual(code, 3)

    def test_fehlende_stimmendatei_endet_mit_3(self):
        code, _ = auswerten("stimmen", os.path.join(HIER, "gibt-es-nicht.tsv"), "--irgendeine")
        self.assertEqual(code, 3)


class AbschlussRegel(unittest.TestCase):
    """Abschluss gegen den Start und Vergleichswelten: irgendeine Ansicht
    gewinnt, keine verliert (Issue #341 § Messregel)."""

    def test_eine_gewonnene_ansicht_reicht(self):
        code, aus = auswerten("stimmen", stimmen("gewinn"), "--irgendeine")
        self.assertIn("ENTSCHEIDUNG B_BEHALTEN", aus)
        self.assertEqual(code, 0)

    def test_ohne_gewonnene_ansicht_kein_gesamtsieg(self):
        code, aus = auswerten("stimmen", stimmen("gleichstand"), "--irgendeine")
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)

    def test_eine_verlorene_ansicht_sperrt(self):
        code, aus = auswerten("stimmen", stimmen("nebenansicht-verliert"), "--irgendeine")
        self.assertIn("ENTSCHEIDUNG VERWERFEN", aus)
        self.assertEqual(code, 1)


class Einsammeln(unittest.TestCase):
    """Rohausgaben der Bewerter (`<ansicht>.<bewerter>.<lauf>.out` und die
    Zuordnung `.a_is`) werden zu `stimmen.tsv`. Nur eine exakte letzte
    Zeile `URTEIL: X|Y|GLEICH` zählt."""

    def test_rohurteile_werden_zu_stimmen(self):
        code, aus = auswerten("einsammeln", os.path.join(HIER, "rohurteile"))
        self.assertEqual(code, 0)
        self.assertEqual(aus.splitlines(), [
            "ansicht\tbewerter\tlauf\ta_ist\turteil",
            "tal\tdeepseek\t1\tX\tY",       # gültig
            "tal\tdeepseek\t2\tY\tGLEICH",  # Farbcodes und Leerraum davor
            "tal\tdeepseek\t3\tX\t-",       # Text hinter dem Urteil
            "tal\tdeepseek\t4\tY\t-",       # Bewerter abgestürzt
            "tal\tdeepseek\t5\tX\t-",       # keine Ausgabe
            "tal\tdeepseek\t6\tY\tX",       # nur die letzte Urteilszeile zählt
        ])


class Bedingungen(unittest.TestCase):
    """Ungleiche Aufnahmebedingungen brechen den Vergleich ab, bevor ein
    Bewerter läuft (Startweg #260, Renderer, Viewport, Stufe, Faktor)."""

    def ordner(self, name):
        return os.path.join(HIER, "bedingungen", name)

    def test_gleiche_bedingungen_lassen_vergleichen(self):
        code, aus = auswerten("bedingungen", self.ordner("start"), self.ordner("gleich"))
        self.assertIn("BEDINGUNGEN GLEICH", aus)
        self.assertEqual(code, 0)

    def test_anderer_startweg_bricht_ab(self):
        code, aus = auswerten("bedingungen", self.ordner("start"), self.ordner("hintergrund"))
        self.assertIn("startweg: direkt | hintergrund", aus)
        self.assertIn("BEDINGUNGEN UNGLEICH", aus)
        self.assertEqual(code, 3)

    def test_fehlende_bedingungen_brechen_ab(self):
        code, aus = auswerten("bedingungen", self.ordner("start"), self.ordner("ohne"))
        self.assertIn("BEDINGUNGEN UNGLEICH", aus)
        self.assertEqual(code, 3)


if __name__ == "__main__":
    unittest.main()
