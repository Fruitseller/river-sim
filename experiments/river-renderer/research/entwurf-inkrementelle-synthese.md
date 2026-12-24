# Entwurf: Höhen-Synthese nur für geänderte Gebiete (Issue #344)

Status: **in einfacherer Form gebaut** (2026-12-24, `Blocks` in `fields/synth.rs`). Weil `surface_keep` die Form
überall dort behält, wo die Sim stillstand, braucht es keinen gespeicherten Stand je Stufe und keine zweite Schwelle:
2048² und 4096² rechnen in Blöcken zu 8 × 8 Texeln um das, was sich neu formt, außen bleibt die gröbere Stufe stehen.
Frage 1 unten, gezählt an fünf Paaren aus zwei Welten im Abstand von 170 bis 2000 Jahren: 1,5 bis 6,4 % der Zellen
bewegen sich, mit Saum 10 bis 18 %. Die Synthese eines Stands kostet im Spiel rund 90 statt 215 ms GPU.
Offen sind die Folgefelder (Punkt 6): das Backen des Reliefs kostet je Stand weiter 60 bis 100 ms.

Der Entwurf, wie er davor stand: Jeder neue Stand rechnet die ganze Welt neu
(am Stück gemessen ~225 ms auf dem M4 Max), verteilt auf Bilder (`synth_budget`).

## Wo die Arbeit steckt

Gerechnet aus `BLOCKS`, `BLOCK` und der Stufengröße in `fields/synth.rs`, Welt 112,5.
„Reichweite" = Schritte × Texel: so weit kann ein geänderter Wert höchstens wandern.

| Stufe | Texel (Welt) | Schritte | Mio. Texel-Schritte | Anteil | Reichweite (Welt) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 512² | 0,220 | 96 | 25 | 3 % | 21 |
| 1024² | 0,110 | 80 | 84 | 10 % | 8,8 |
| 2048² | 0,055 | 56 | 235 | 27 % | 3,1 |
| 4096² | 0,027 | 32 | 537 | 61 % | 0,9 |

Die groben Stufen sind billig und hängen weiträumig zusammen, die feinen sind teuer und
örtlich. Daraus folgt der Schnitt:

- **512² und 1024² immer ganz** (13 % der Arbeit). Der Abfluss bleibt damit überall richtig.
- **2048² und 4096² nur in schmutzigen Kacheln** plus Rand in Höhe der Reichweite.

## Ablauf

1. **Kacheln:** 16 × 16 Sim-Zellen (2,5 Welt), also 45 × 45. Schmutzig ist eine Kachel,
   wenn sich ihr Eingang gegen den **zuletzt verrechneten** Stand (nicht den
   vorigen) geändert hat: vorbereitete Höhe, `log(sim_area)`, Schichtebene, Masken. So
   geht langsames Wandern nicht unter der Schwelle verloren.
2. **Zweiter Auslöser:** das Ergebnis der 1024er-Stufe selbst. Hat es sich in einer Kachel
   geändert, obwohl der Eingang gleich blieb (Abfluss von oben), ist sie schmutzig.
3. **Rand:** Die Kachelmenge wächst um 3,1 bzw. 0,9 Welt. Außen gilt der gespeicherte
   Endstand der Stufe als feste Randbedingung.
4. **Rechnen** als `dispatch_workgroups_indirect` über die Kachelliste. Jede Stufe behält dafür
   Höhe und Fluss des letzten Stands (2048² und 4096²: zusammen ~335 MB als Rg32F + Rgba16F).
5. **Übernehmen** mit Blende im Rand, sonst steht dort eine Naht.
6. **Folgefelder:** `height`-Mips, `surface_top`, Weltstufe des Reliefs und Blöcke aus
   derselben Kachelliste. Ohne sie wandert der Engpass nur weiter: das Backen kostete zuletzt
   gemessen 23–42 ms, `surface_top` 6–8 ms.

## Offene Fragen, in dieser Reihenfolge klären

1. **Lohnt es sich?** An zwei Exporten derselben Welt im Abstand eines Zeitraffer-Schritts
   zählen, wie viele Kacheln über der Schwelle liegen. Ist es mehr als etwa ein Drittel, bringt
   der Umbau kaum etwas, und ein größerer Takt mit Überblendung ist der einfachere Weg.
2. **Schwelle:** so klein, dass kein Sprung zu sehen ist, wenn die Kachel nachzieht.
3. **Bindung an die Sim** (`cs_bind`, σ 1,1 Welt) greift weiter als der Rand der feinen
   Stufe: ihr Mittel muss aus dem gespeicherten Stand kommen.

## Prüfung

- Alles schmutzig ⇒ bitgleich mit der heutigen Fassung (wie `sliced_synthesis_equals_the_whole`).
- Eine Zelle geändert ⇒ außerhalb ihrer Kachelmenge bitgleich mit dem alten Stand, innen
  höchstens um eine Schranke neben der vollen Rechnung.
