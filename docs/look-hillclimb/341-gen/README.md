# #341 Generationssprung: Arbeitsstand

Auftrag: Issue #341 (zweite Runde, „drei radikale Landschaftsentwürfe").
Arbeitsbranch `t3/issue-341-visual-generation`, Ausgangsstand S = `373da610`
(erste Runde inklusive Felsfarbe).

## Verdeckte Prüfwelten (vor dem ersten Edit gewählt, 2026-12-21)

Erst im Prüfpunkt „Im Spiel geprüft" öffnen, vorher nie rendern:

| Welt | Seed | Jahr |
| --- | --- | --- |
| P1 | 2718 | 45.000 |
| P2 | 31415 | 9.000 |

## Entwurf 1 „Goldenes Flusstal" (Stand 2026-12-21)

Ein Entwurf über die ganze Szene, drei Säulen parallel gebaut und hier
zusammengeführt (Commits `2dd5c240` … `e948a5d5`):

- **Gelände:** gescannte Luftbild-Materialien für Wiese, Hang und moosigen
  Fels (Schichten 5–7 in `scan_albedo/scan_normal`), Gebüschflecken, grüne
  Absätze an Steilhängen; Netz mit vier Vertices je Gitterabstand
  (`RS_TERRAIN_DENSITY`), damit die Verfeinerung als Silhouette ankommt;
  Felsplatten und Felsbänder in der Verfeinerung (`rock_detail`,
  `shaders/amplify/common.glsl`), durch Mittel und Schranke gebunden wie die
  Erosion. `RS_LANDSCAPE=0` zeigt das alte Material im selben Build.
- **Licht und Luft:** tiefere, wärmere Sonne (26°), hellere Belichtung,
  Hangnebel als GPU-platzierte Karten an Bergflanken
  (`shaders/mist_wisps.gdshader`, `RS_MIST=0` aus), schwächere Tiefenschärfe.
- **Fluss** (Säule von `t3/river-visual-generation`): Kiesbänke an den
  Innenbögen, Thalweg und dunkle Wand am Außenbogen, klares Flachwasser;
  Seen und Raster-Zubringer in derselben Tiefenfarbe.
- **Wald** (Säule von `t3/forest-visual-overhaul`): Bestände mit Lichtungen,
  Größenklassen, Fichten, unregelmäßige Laubkronen, Einzelbäume im
  Offenland; der Waldboden folgt derselben Bestandsdichte.

Bilder: `.tools/look/e1s/{nah,tal,diorama}.png` (lokal, nicht im Repo),
Vergleich mit S: `scripts/look/kontaktbogen.py .tools/look/S .tools/look/e1s …`.

Falle: `game/shaders/tree_place.glsl` ist eine importierte Ressource; nach
Änderung oder Cherry-Pick erst `"$GODOT" --headless --path game --import`,
sonst läuft still die alte Fassung (Bäume fehlen fast ganz).

Offene Punkte:
- Werte der Fluss- und Waldsäule stehen noch als Shader-Konstanten, nicht im
  Kalibrier-Register; `pack_scan_materials.py` und `MANIFEST.md` kennen die
  Schichten 5–7 noch nicht.
- Gischt an Stufen liest sich als weiße Watte.
- Bildzeit, `simperf --hash`, Zeitraffer und die verdeckten Prüfwelten sind
  noch nicht geprüft.
