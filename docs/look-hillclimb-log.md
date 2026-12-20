# Logbuch des visuellen Hill-Climbers

Ablauf und Regeln: `docs/look-hillclimb.md`. Ausgangsstand: Commit 705db55
(Aufnahmen und `game/`-Kopie lokal unter `.tools/look/base/`, gitignoriert).
Urteile stehen als `A x B y GLEICH z` (A = Vergleichsstand, B = neuer Stand),
Bewerter DeepSeek V4.1 Flash, wo nicht anders angegeben.

Befund am Ausgangsstand (Orchestrator, von Auge gegen d/e/f):

- Wasser: einheitlich blaue, flache Bänder mit breitem hellem Milchrand,
  ohne Bett, Böschung und Tiefenverlauf.
- Wald: wenige Noppen-Flecken in `nah`, in `tal` ein gleichförmiger
  Noppenteppich ohne Lichtungen und Farbvariation.
- Fels und Hänge: glatte, weichgezeichnete Flächen; Schnee als
  geschlossene weiße Kappe.
- Küste: breite, unscharfe Sandkleckse, kein Brandungssaum.
- Licht: flaches, kühles Mittagslicht, kein Dunst.

## Problem 1: Wasser liegt im Gelände

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 1 | Flussbett im Render eingeschnitten: Relief-Bake hebt das Land außerhalb des Wasser-Kerns um `bankLift` 0,6 (Böschung, echte Geometrie), Schutzmaske zweistufig, Tiefenverlauf quer zum Band | A 1 B 3 GLEICH 5 (Implementer), Gegenprobe Orchestrator 5 Läufe: A 4 B 4 GLEICH 7 | verworfen | In `nah` gewinnt der Einschnitt 4/5 („sichtbar eingetieft, beschattete Böschung“). In `diorama` und `tal` ist er nicht zu sehen; die A-Stimmen dort begründen mit Wald und Schnee, die sich gar nicht geändert haben (Rauschen), eine nennt zu Recht den hellen Saum, den die angestrahlte Böschung samt beigem Bankmaterial um die Flüsse legt. Schranken waren grün (660 Tests, Hash `95cf93ca1b40985c` unverändert, 19,2 → 18,9 ms). Patch als Grundlage für Nr. 2 aufgehoben (`.tools/look/it01/patch.diff`). |
| 2 | Auf Nr. 1 aufbauend: heller Saum weg (Bank nur knapp über dem Wasserspiegel, `barLift` 0,42, Schutzmaske dreistufig; dunkle Böschung; schmalere Sandbänke mit Kante; dunkler Raster-Ufersaum), Binnenwasser spiegelt schwächer, Stromschnellen-Schaum aus dem Gefälle | Implementer (nicht blind, s. u.): A 9 B 2 GLEICH 4, A 5 B 3 GLEICH 7, A 4 B 1 GLEICH 10. Orchestrator mit blindem Bewerter, 5 Läufe: A 1 B 3 GLEICH 11 | verworfen | `nah` 3× B („Tiefenwirkung: dunkleres Zentrum, hellere Flachwassersäume“), `diorama` und `tal` 9× GLEICH von 10: bei 8 px Flussbreite trägt der Einschnitt nicht. Dunkleres Wasser las ein Lauf als „flauer“, breite helle Bänke las er als „Ufer“. Schranken grün (660 Tests, Hash unverändert); Bildraten-A/B unbrauchbar, weil der Bildschirm schlief. |

Befund zum Werkzeug (2026-11-19): Der Bewerter war bis hierher nicht
zuverlässig blind, er hat als Agent die echten Pfade gelesen. `judge.sh`
ist korrigiert und nachgeeicht (`docs/look-hillclimb.md` § Eichung,
Nachtrag); die Urteile zu Nr. 1 und 2 oben sind mit dem korrigierten
Bewerter bestätigt (Nr. 2) bzw. in der Richtung gleich (Nr. 1).
| 3 | Auf Nr. 1+2 aufbauend: scharfe Uferlinie für alles Binnenwasser (Band und Raster), nasser Streifen, Kiesstreifen innen, Strömungsstreifen, Schaum, gesättigter Türkis-zu-Tiefblau-Verlauf, dunkle Fassung in der Übersicht | Implementer: A 3 B 8 GLEICH 4, A 1 B 9 GLEICH 5, A 5 B 8 GLEICH 2. Orchestrator, 5 Läufe: A 4 B 9 GLEICH 2 | verworfen | Erstmals wirkt die Änderung in allen drei Aufnahmen (`diorama` 3 B, `tal` 3 B, `nah` 3 B), aber 4 A-Stimmen: „helltürkise, uniforme Bänder mit scharf abgesetztem hellem Sandrand, die flach aufliegen“. Der gemalte Saum liest sich als Band, nicht als Tiefe. Schranken grün (660 Tests, Hash unverändert, 19,2 gegen 19,2 ms). |

Drei Verwerfungen am selben Problem → strukturelle Eskalation (Regel 6).
Lehre aus Nr. 1 bis 3: Echte Geometrie (Böschung) wirkt in `nah`, trägt aber
nicht in die Ferne; gemalte Säume (Türkis, Kies, Schaum) tragen in die Ferne,
lesen sich aber wieder als aufgelegtes Band. Stand Nr. 3 liegt als Patch
unter `.tools/look/it03/patch.diff`.

## Problem 1, strukturelle Eskalation

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 4 | Tiefe ist echt statt gemalt: Relief-Bake senkt das Bett unter den Bändern ab (U-Profil, `ReliefRender.bedDepth` 0,9, tiefer je breiter der Lauf), Terrain malt dort Kies; das Band rechnet je Pixel die Wassersäule (Bandfläche minus gerendertes Gelände) und daraus Deckkraft (Beer–Lambert, `WaterRender.ribbonAbsorption` 1,6), Farbe und Uferlinie. Alle gemalten Säume aus Nr. 1–3 und dem #174-Querprofil (Wasserlinie, nasses Ufer, Kies-/Türkis-Streifen, Schaum, Strömungsstreifen, Bogen-Tiefe) entfernt; Land-Anhebung 0,6 → 0,45 | Implementer, 3 Läufe: A 3 B 7 GLEICH 5, A 3 B 4 GLEICH 8, Endstand A 3 B 6 GLEICH 6 | verworfen (Regel) | `nah` 4 B von 5 („helle Flachwasser-/Uferzone, Verlauf von tief zu flach, lesen sich als eingebettete Gewässer mit Bett“); `diorama` 2 B, 3 GLEICH; `tal` 2 A („breitere, flachere Wasserbänder“, „milchiger“). Schranken grün (660 Tests, Hash unverändert, Bildrate 19,5/21,0 → 19,5/21,3 ms Mittel/p95). Die Säule aus dem Tiefenpuffer kostete gemessen 1,2 ms je Bild und ist durch die Höhe aus der Backtextur ersetzt. |


Zweitbewerter nach Nr. 4 (Gemini 4 Hydrogen, blind, derselbe Prompt, je ein
Urteil pro Aufnahme gegen den Ausgangsstand): Stand Nr. 3 gewinnt 3/3
(„tiefes Blaugrün in der Mitte, hellere Flachwasser-Ränder, klar definierte
Sandbänke“), Stand Nr. 4 gewinnt 2/3 und verliert `tal` („blasser, flacher,
graublaue Bänder“). Gemini widerspricht DeepSeek damit bei Nr. 3 deutlich,
nennt aber dieselbe Schwäche wie dessen A-Stimmen: „zu grelle helle
Flusslinien“. Folge: Nr. 4 (echte Tiefe) bleibt verworfen, der Arbeitsbaum
steht wieder auf Nr. 3, und Nr. 5 nimmt genau diese Schwäche weg.

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 5 | Stand Nr. 3 entschärft: kein Cyan (olivgrüner Flachwasserton), Kies nur am Gleithang und unterbrochen, matter Schaum nur an Gefällestufen, kein weißer Seerand, dunkles Ufer | Implementer, 3 Läufe: A 3 B 7 GLEICH 5, A 2 B 7 GLEICH 6, A 2 B 6 GLEICH 7 | verworfen | `nah` durchgehend 4 B von 5; `diorama` und `tal` überwiegend GLEICH, dort bleibt „flache blaue Bänder mit hellen Sandrändern“. Schranken grün bis auf p95: 20,6 → 21,1 ms (kommt aus Nr. 3, Mittel unverändert 19,3 → 19,2 ms). Patch: `.tools/look/it05/patch.diff`. |

### Befund zu Problem 1 nach fünf Versuchen (davon einer strukturell)

Mit Einzelschritten am Wasser ist `B_BEHALTEN` nicht erreichbar. Begründung:

- Die Richtung stimmt in jedem Versuch ab Nr. 3 (B 6 bis 9 von 15, `nah`
  stets 4 von 5, Gemini 3/3 für Nr. 3). Es scheitert an den A-Stimmen: Sobald
  sich zwei Stände sichtbar, aber mäßig unterscheiden, vergibt DeepSeek 2 bis
  4 A-Stimmen von 15, teils mit Gründen, die sich gar nicht geändert haben
  (Wald, Schnee). Erlaubt ist 1. Dieselbe Streuung zeigt die Eichzeile
  `performance` gegen `balanced` (4/6/5).
- In `diorama` und `tal` ist ein Fluss 8 bis 10 px breit. Solange Wald, Fels
  und Licht dort „weit hinter der Referenz“ liegen, urteilt der Bewerter
  GLEICH, egal wie das Wasser aussieht.
- Echte Tiefe (Nr. 4) ist ehrlicher, trägt bei flachem Blick aber schlechter
  als gemalte: schmale Läufe werden milchig. Der Depth-Buffer-Weg kostete
  gemessen 1,2 ms je Frame.

Entscheidung: Der Wasser-Stand Nr. 5 wird NICHT committet, sondern als Patch
aufgehoben. Der Arbeitsbaum geht zurück auf den Ausgangsstand. Wenn die
flächigen Probleme (Wald, Fels, Licht) behalten sind, wird der Patch als
eigene Iteration gegen den dann besseren Stand erneut geprüft.

Nachtrag 2026-11-19: Der Wasser-Stand Nr. 5 liegt auf Wunsch des Eigners als
eigener Draft-PR #230 (Branch `look-water`, Vorher-Nachher-Bilder unter
`docs/look-water/`); dort entscheidet das Auge, nicht der Bewerter.

## Problem 2: Wald als Flächen mit Lichtungen

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 6 | Wald trägt als Fläche: mehr Deckung, dunkles Tannengrün gegen die Wiese, Variation in zwei Skalen (Bestände, Kronen), unregelmäßige Ränder und Lichtungen. Dach hebt nach einer über 4×4 Zellen geglätteten Maske an, Nadelkronen als flache Kuppeln, Kronen stehen nach dem Bestandsrauschen in Gruppen; nur Render (`CanopyRender`, `ForestCanopyMask`, `terrain.gdshader`) | Orchestrator, 5 Läufe: A 0 B 10 GLEICH 5. Implementer am Endstand mit Perf-Umbau: A 2 B 10 GLEICH 3 und A 1 B 11 GLEICH 3; Stand vor gegen nach Perf-Umbau: A 0 B 0 GLEICH 9 | **behalten** | `nah` 5 B von 5 („dichtere, gruppierte Waldflächen“), `diorama` 3 B, `tal` 2 B und 3 GLEICH. A-Stimmen des Implementers kommen aus `tal` („dunkle Kronenschatten und Binnenkontrast“ im alten Stand). Schranken: 661 Tests, Hash `95cf93ca1b40985c` unverändert, Vertragstests grün; `pickaxe_repro` ist rot (`FAIL_INFILL 0.0069 → 0.0067`), am Ausgangsstand mit denselben Zahlen, also nicht von hier. Bildrate zuerst rot (19,2 → 19,6 ms Mittel, mehr Waldfläche), nach Umbau grün: 19,2/20,5 → 18,9/19,7 ms Mittel/p95, weil unter vollem Kronendach das Bodenmaterial und das Erosionsdetail nicht mehr gerechnet werden (Letzteres nicht bit-genau, von Auge gleich). Der Eigner hatte vorab entschieden, den Wald auch mit Einbuße zu behalten. |

## Problem 3: Fels, Hänge und Schnee mit Struktur

Vergleichsstand ab hier: Stand nach Nr. 6 (`.tools/look/keep1/`).

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 7 | Gestein statt Knete: im Relief-Bake eine zweite, feinere Rinnenschar (Felsrippen, ~120 m, voll auf Steilflanken, halb auf Grashängen) und grobe Felsbänke (Schichtstufen im 80-m-Abstand); im Terrain-Shader folgt der Schnee der Form (Rinnen und Schultern, Rippen und Wände aper, ausgefranste Schneegrenze), die Grenze Fels ↔ Wiese franst aus, Grashänge tragen Felsköpfe und Schuttstreifen. Ausgleich der Kosten: Pixel-Rinnendetail 2 statt 3 Oktaven | Orchestrator, 5 Läufe gegen Nr. 6: A 0 B 14 GLEICH 1. Implementer am Endstand: A 1 B 11 GLEICH 3 | **behalten** | `diorama` 5 B, `tal` 5 B, `nah` 4 B: „Felsgrate und Hänge haben sichtbare Struktur und Schatten, die Schneefelder wirken gebrochener statt wie gleichmäßiger Zuckerguss“. Schranken: 661 Tests (Orchestrator nachgefahren), Hash `95cf93ca1b40985c` unverändert, Vertragstests grün (`pickaxe_repro` rot wie am Ausgangsstand), Bildrate 18,8/19,7 → 18,0/19,1 ms Mittel/p95. Lehre: Zeilen im Terrain-Fragmentshader kosten Bildzeit auch unausgeführt (bis +1,4 ms); Struktur gehört in den Bake. |

## Problem 4: Küste, Strand und Flachwasser

Vergleichsstand: Stand nach Nr. 7 (`.tools/look/keep2/`).

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 8 | Küste liest sich als Küste: Brandung als weißer, unterbrochener Strich an der scharfen Wasserlinie (fällt vor Mündungen über die Sedimentfahne weg), kräftiger Türkis-Verlauf nach Wassertiefe mit früherem Knick, sattes dunkles Tiefblau; Strand schmaler (`beachMaxWidthCells` 5 → 4) mit nassem dunklem Sand am Wasser, hellem trockenem dahinter und scharfer Rückkante | Orchestrator, 5 Läufe gegen Nr. 7: A 1 B 10 GLEICH 3 (ein Lauf ohne Urteil). Implementer am Endstand: A 1 B 12 GLEICH 2 | **behalten** | `diorama` 4 B, `tal` 4 B und 1 A, `nah` 2 B und 2 GLEICH: „kräftigeres, tief abgestuftes Wasser mit türkisfarbenem Flachwasser und dunklem Tiefwasser, klarere Uferkanten“. Die A-Stimme begründet mit den Flüssen in den Tälern, die sich nicht geändert haben. Schranken: 661 Tests, Hash `95cf93ca1b40985c` unverändert, Vertragstests grün (`pickaxe_repro` wie gehabt), Bildrate 18,0/19,1 → 18,0/19,1 ms. Rest: einzelne trockene Sandflächen auf Terrassen hinter dem Strand; an tiefen Mündungsrinnen stößt dunkles Meer ohne Türkis an den Sand. |

## Problem 5: Licht und Atmosphäre

Vergleichsstand: Stand nach Nr. 8 (`.tools/look/keep3/`).

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 9 | Tiefere, wärmere Sonne (38° → 30°, Energie 2,4), kühleres Umgebungslicht, AgX-Kontrast 1,38, Sättigung 1,12, weniger Nebel, blauerer Himmel; nur `Lighting.gd` | Implementer: A 0 B 10 GLEICH 5. Orchestrator, 5 Läufe: A 2 B 8 GLEICH 5 | verworfen | Zusammen A 2 B 18 GLEICH 10: es fehlt an B. `diorama` und `tal` je zur Hälfte GLEICH, Licht und Dunst kommen in der Totalen kaum an; in `nah` decken fast schwarze Schlagschatten ganze Hänge zu, Wiesen gelboliv. Schranken grün (661 Tests, Hash unverändert, Bildrate 18,0/19,1 gegen 18,0/19,1 ms). Zweitbewerter Gemini nicht verfügbar (Antigravity 1.4.5 läuft nicht mit dieser T3-Version). |
| 10 | Wie Nr. 9 (Sonne 30°, warm, Energie 2,4), dazu: Schatten über kühleres Himmelslicht geöffnet (Umgebungslicht 0,48, Himmelsanteil 0,80), AgX-Kontrast 1,45, Sättigung 1,15, Himmel oben tiefer blau mit hellerem Horizont, satteres Grün für Wiese, Talboden, Bewuchs und Trockenrasen (Literale in `terrain.gdshader`) | Orchestrator, 5 Läufe gegen Nr. 8: A 0 B 13 GLEICH 2. Implementer, zwei Läufe: A 1 B 11 GLEICH 3 und A 1 B 10 GLEICH 4 | **behalten** | `tal` 5 B, `diorama` 4 B, `nah` 4 B: „durch die kräftigere, gerichtete Beleuchtung und die tieferen Schatten deutlich plastischer“. Verworfener Zwischenstand: offene Schatten plus dichter Dunst las der Bewerter als „flauer und milchiger“ (A 4 B 5 GLEICH 6), er belohnt Kontrast. Schranken: 661 Tests und Hash vom Orchestrator nachgefahren, Vertragstests grün (`pickaxe_repro` wie gehabt), Bildrate 18,0/19,1 gegen 18,0/19,1 ms. Offen: Dunst trägt weiter kaum zur Tiefenstaffelung bei. |

## Problem 1, Wiederprüfung auf dem neuen Stand

Vergleichsstand: Stand nach Nr. 10 (`.tools/look/keep4/`).

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 11 | Wasser-Stand Nr. 5 (PR #230) von Hand auf den Stand mit Wald, Fels, Küste und Licht portiert und nachgezogen: Böschung im Bake neben Rippen und Bänken, scharfe Uferlinie, Tiefenverlauf, Kies am Gleithang; Böschung hebt im Wasser-Kern nie an, Bake mit 60 statt 180 Abgriffen je Pixel | Implementer, Endstand, zwei Läufe: A 2 B 5 GLEICH 8 und A 3 B 8 GLEICH 4, zusammen A 5 B 13 GLEICH 12. Zwischenstände A 4 B 4 GLEICH 7, A 11 B 3 GLEICH 1, A 7 B 3 GLEICH 4, A 3 B 6 GLEICH 6 | verworfen | `nah` 9 B von 10, `diorama` und `tal` überwiegend GLEICH oder A: „blassgraue, trocken wirkende Rinnen“ gegen „breiter, blauer und als Wasser im Bett lesbar“. Das ist ein echter Fehler: Mit der Böschung verschwinden in der Totalen schmale Läufe und ein Hochtalsee oder werden von Landstreifen überdeckt (mit `bankLift` 0 sind sie wieder da); Ursache nicht gefunden. Schmalere Sandbänke las der Bewerter als „Bänder ohne Ufersaum“. Schranken grün (661 Tests, Hash unverändert, Bildrate 18,0/19,1 → 18,0/19,3 ms). Patch: `.tools/look/it11/patch.diff`. |

### Befund zu Problem 1 nach sechs Versuchen

Problem 1 gilt für diesen Kletterer als **nicht erreichbar**. Begründung:

- Sechs Versuche, davon einer strukturell (Nr. 4, echte Tiefe) und einer auf
  dem verbesserten Stand (Nr. 11); Zweitmeinungen von zwei Herstellern liegen
  vor (GLM, DeepSeek). Die Nahsicht gewinnt jedes Mal (4 bis 5 von 5), die
  Totalen nie.
- Der Grund ist nicht mehr nur Bewerter-Rauschen: Die Böschung im Relief-Bake
  setzt an der Schutzmaske an, und bei Läufen von ein bis zwei Zellen Breite
  deckt das angehobene Land das Wasser zu. Was in `nah` als Bett liest,
  löscht in `diorama` und `tal` schmale Läufe.
- Ein Ansatz, der trägt, braucht eine Böschung aus der Band-Geometrie selbst
  (Querschnitt je Lauf mit bekannter Breite) statt aus der Zellmaske, und
  wahrscheinlich breitere sichtbare Läufe in der Totalen. Das berührt die
  Band-Geometrie und die Übergabe Band ↔ Raster und ist ein eigenes Vorhaben.

PR #230 trägt denselben Fehler in der Totalen und bleibt als Anschauung für
die Nahsicht offen.

## Problem 1, zweiter Anlauf (2026-11-20, auf Wunsch des Eigners)

Der Befund „nicht erreichbar“ oben ist damit überholt. Vergleichsstand:
Stand nach Nr. 10 (`.tools/look/keep4/`). Ab Nr. 14 gilt die gelockerte
Regel (`docs/look-hillclimb.md` § Regel: über 30 Urteile B − A ≥ 10, A ≤ 6,
in keiner Aufnahme mehr A als B; Bildrate bis 4 % schlechter erlaubt).
Implementer ab Nr. 14 mit Effort high.

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 12 | Der Fluss wird durch Bewuchs eingebettet statt durch Geländeform: Galeriewald bis ans Ufer (5–14 Zellen), schmalerer kahler Korridor, keine dunkle Konturlinie | Implementer, deckender Saum: A 5 B 10 GLEICH 0 und A 5 B 7 GLEICH 3; mit durchsichtigem Saum (nicht abgegeben) A 1 B 13 GLEICH 1 | verworfen | Der dunkle Ufersaum der Bänder IST die Konturlinie, und er verdeckt nur, dass die Bänder über dem Gelände schweben (Issue #233). Ohne Saum gewinnt der Stand, zeigt aber das Schweben. Das breite Gehölzband fraß die Lichtungen aus Nr. 6 („Baumkugeln gleichmäßig über nahezu alle Hänge“). Bildrate 18,1/19,1 → 16,8/17,9 ms. |
| 13 | Das Band schwebt an der Wurzel nicht mehr, damit kann die Kontur weg: Bandkanten folgen dem Gelände nach unten statt Gelände plus `riverLift`; neuer Wächter `RibbonFloatTests`; Saum 0,6 → 0,12; Gehölzband 3–7 Zellen | Implementer: A 1 B 9 GLEICH 5 und A 2 B 7 GLEICH 6. Orchestrator, 10 Läufe: A 5 B 12 GLEICH 13 (`tal` 3/3) | verworfen, auch nach neuer Regel | Schwebende Messpunkte auf der Produktionswelt 98,3 % → 0,1 %. Der Bewerter sieht das Ende des Schwebens nicht als Gewinn: „Wasser als flaches, hellblau-graues Band statt als eingesenkter Wasserkörper“. In `tal` wuchs die Talmitte zu. Stand bleibt als Grundlage für Nr. 14 im Arbeitsbaum. |
| 14 | Das Wasser selbst lebt (auf Nr. 12+13): Lauf-Größen je Band-Vertex (Kolk ↔ Riffel aus Bogenstärke und Gefälle, Weißwasser an Stufen, Engstellen, Zusammenflüssen); Petrol im Kolk, heller Riffel, Strömungsstriche und fleckiger Schaum, Flüsse spiegeln weniger Himmel, Seen zur Mitte tiefblau; Raster-Wasser zieht mit; Galeriewald nur an Bändern und Seen (2,5–5 Zellen), Grundwald wieder mit voller Sperre | Implementer, 10 Läufe: A 3 B 18 GLEICH 9. Orchestrator, 10 Läufe: A 4 B 21 GLEICH 4 (`diorama` 1/5, `tal` 2/7, `nah` 1/9) | **behalten** (Nr. 12–14 als ein Commit) | „Bei X liest sich der Fluss als Körper im Gelände — Kiesbänke, helle Flachwasserzonen, weiße Stromschnellen und sichtbares Bett —, während Y ihn als gleichmäßig flaches, deckend blaues Band über die Talsohle legt.“ A-Stimmen: „breite helle Sand-/Sedimentschleier“, „teils grelle Glanzspur“. Ein blauerer Ton verlor `diorama` 0/3 gegen Petrol 3/3. Schranken grün (667 Tests, Hash unverändert, Bildrate 18,2/19,3 → 18,0/19,1 ms). |

Lehren: Sechs Versuche scheiterten, weil sie das Bett formen oder bemalen
wollten, während das Band tatsächlich über dem Gelände lag und eine dunkle
Kontur das verdeckte. Erst Ursache (Geometrie), dann Fassung (Bewuchs), dann
Oberfläche (Wechsel entlang des Laufs) trug. Der Bewerter belohnt den
Geometrie-Fix allein nicht; behalten wurde das Paket.

Rest-Schwächen am Wasser: Weißwasser spärlicher und weicher als in
Referenz f; manche Schaumstriche an Gefällestufen zu lang und gleichmäßig;
grauer Ring um Raster-Seen (schon vorher); Wolkenspiegelung auf Seen kaum
sichtbar; `diorama` bleibt meist GLEICH (Läufe 8–10 px breit); der Messlauf
`RiverUphill` rechnet noch mit Bandhöhe minus `riverLift`.

Vorher-Nachher: `docs/look-hillclimb/wasser-{diorama,tal,nah}-vorher-nachher.jpg`.

## Rest-Schwächen nach Nr. 14 (ab 2026-11-20, Implementer GPT-6.2 Sol, Effort high)

Vergleichsstand: Stand nach Nr. 14 (`.tools/look/keep5/`).

| Nr. | Hypothese | Urteil | Ergebnis | Kernsatz |
| --- | --- | --- | --- | --- |
| 15 | Wasser-Reste: gruppierte, kürzere Schaumfahnen; feuchter Boden und fleckiger Kies statt grauem Ring um Raster-Seen; ruhiger Himmelsverlauf auf Seen; stärkerer Himmelsreflex in der Totalen (verworfen, bevor abgegeben) | Implementer, 10 Läufe: A 4 B 3 GLEICH 23 (`diorama` 0/0, `tal` 1/0, `nah` 3/3) | verworfen | Der Bewerter sieht den Unterschied nicht (23 GLEICH). In `nah` hebt sich beides auf: „klar abgesetzte Gischtflecken“ gegen „harte, zackige Weißsplitter“ und eine Wasserfläche, die „stärker mit der Wiese verschwimmt“ (weiches See-Ufer). Schranken grün (667 Tests, Hash unverändert, 17,83 → 17,86 ms). Patch: `.tools/look/it15/patch.diff`. |
| 16 | Küste wie in der Referenz: zwei vorgelagerte, unterbrochene Brecher, breiterer Schelf mit Sedimentschlieren, Strand läuft früher ins Gras aus, Mündungsfahne reicht weiter über den Schelf | Implementer, 10 Läufe: A 3 B 10 GLEICH 17 (`nah` 1/0, verworfen). Orchestrator, zweimal 10 Läufe: A 2 B 14 GLEICH 14 und A 1 B 16 GLEICH 13 (beide `B_BEHALTEN`). Gepoolt über 90 Urteile: A 6 B 40 GLEICH 44, `diorama` 3/15, `tal` 2/23, `nah` 1/2 | **behalten** | „eine breite, abgestufte Brandungszone mit Schaumkämmen, mehreren Wellenlinien und türkisem Flachwasser mit Tiefenverlauf“. `nah` zeigt die Küste nur am Bildrand und ist fast durchweg GLEICH; die eine A-Stimme dort kippte den ersten Lauf, deshalb zwei weitere Läufe und die Regel auf den Pool angewandt (B − A ≥ 1/3, A ≤ 1/5, keine Aufnahme mit mehr A als B). Schranken grün (667 Tests, Hash unverändert, 17,87 → 17,83 ms). Rest: tiefe Mündungsrinnen enden weiter hart im Meer, einzelne helle Terrassen bleiben. |

| 17 | Atmosphäre staffelt die Tiefe: drei Wolken-Höhenschichten mit gemeinsamem Dichtefeld für Körper und Schatten, tiefe Schwaden, wärmeres Direktlicht, Meeresglanz und Horizontblende | Implementer, 10 Läufe: A 4 B 7 GLEICH 19 (`diorama` 1/5, `tal` 2/2, `nah` 1/0) | verworfen | Nur `diorama` gewinnt („warmes Streiflicht, Dunst in den Tälern, Glitzern auf dem Wasser“). In `tal` ist der Himmel ein zu schmales Band, in `nah` las eine Stimme wieder „einen milchigen Dunstschleier“. Zweite Verwerfung am Licht nach Nr. 9: Dunst kostet beim Bewerter Kontrast. Schranken grün (667 Tests, 17,79 → 17,76 ms). Patch: `.tools/look/it17/patch-orch.diff`. |

| 18 | Wald sieht aus wie Wald: spitze Kronen in Hanglagen, rundliche im Tiefland, streuende Größe, matte Farbe mit dunkler Basis und hellen Spitzen, gelbgrüne Akzente, ausfransende Ränder | Implementer, 10 Läufe: A 2 B 8 GLEICH 20. Orchestrator, 10 Läufe: A 3 B 9 GLEICH 18 (`diorama` 1/0). Gepoolt über 60: A 5 B 17 GLEICH 38 | verworfen | Die Richtung stimmt (`nah` 0/7, `tal` 4/10), aber zwei Drittel der Urteile sehen keinen Unterschied, `diorama` gar keinen. Im Bild bleiben es Schuppen statt Noppen: Das Kronendach je Pixel im Terrain-Shader kann keine Baum-Silhouette gegen den Hintergrund zeichnen. Eine echte Lösung bräuchte Geometrie (Instanzbäume sind seit #152 bewusst abgeschafft) und ist ein eigenes Vorhaben. Bildrate laut Implementer bis 3,7 % schlechter, Messung verrauscht. Patch: `.tools/look/it18/patch-orch.diff`. |

## Zweitmeinung zum Gesamt-Diff (2026-11-20)

Gemini 4 Neon hat den Code-Diff 705db55..c1f6ad4 gelesen (elf Befunde), Opus
5.5 hat jeden am Code geprüft und behoben, was stimmte. Kein Look-Schritt:
der Bewerter sieht gegen den Stand davor 15× GLEICH.

- Wald reichte in den gemalten Wasserrand (236 von 11.997 Wasserpunkten,
  Maske bis 0,79; der alte Wächter prüfte nur den verkleinerten Bandkern).
  Der Bandkern reicht jetzt bis zur äußersten verrauschten Wasserlinie.
  Preis: der Galeriewald steht rund 1,5 Zellen weiter vom Ufer zurück, in
  `nah` als schmaler Wiesensaum sichtbar.
- Pinselkuppel und Raycast schwebten am Waldrand bis 0,20 über dem Dach
  (`Main.gd` rechnete ohne die Glättung des Vertex-Shaders).
- Nach einem Pinselstrich wurden die Bänder nicht neu gebaut; das war die
  wahre Ursache der Lade-Abweichung in `canopy.gd` (201 bis 853 Zellen an 13
  Pinselorten). Der Test vergleicht wieder exakt, die Toleranz aus ab35d41
  ist weg.
- Harte Schwellen an Strand, Schnee und Fels blenden stetig; Band-Wächter
  haben wieder eine Untergrenze; 13 Uniforms und `ribbon_flows` sind von
  Wächtern gedeckt; Wolkenspiegelung rechnet nur noch auf Stillwasser.
- Offen: `canopyGuard` kostet gemessen 4,5 ms je Overlay-Takt im
  Hintergrund-Schritt; Schattierungsterme lesen rohe Materialgewichte;
  `RibbonFloatTests` misst auf Linux 4,0 % bei Schranke 5 %.

Schranken: 674 Tests, 0 Fehler; Hash unverändert; neun Godot-Vertragstests
grün; Bildrate 17,8 → 17,9 ms (Rauschen).

## Abschluss (2026-11-20)

Behalten: Nr. 6 (Wald), Nr. 7 (Fels, Hänge, Schnee), Nr. 8 (Küste), Nr. 10
(Licht), Nr. 14 (Wasser, mit Nr. 12 und 13), Nr. 16 (Küste, zweiter Schritt). Verworfen: Nr. 1 bis 5 und 11
(Wasser), Nr. 9 (Licht, erster Anlauf). Die Tabelle darunter ist der Stand
vor Nr. 14; die Zahlen am Endstand mit Wasser stehen bei Nr. 14.

| Prüfung | Ergebnis |
| --- | --- |
| Endstand gegen Ausgangsstand 705db55, `judge.sh`, 5 Läufe | A 0 B 15 GLEICH 0, `B_BEHALTEN` |
| Zweitbewerter Gemini 4 Neon (blind, ein Urteil je Aufnahme, Endstand mit Wasser) | gegen Ausgangsstand 705db55: Endstand 3/3 („Wasser liegt … glaubwürdig im Talbett“ gegen „flaches, gleichförmig dunkelblaues Band“). Gegen den Stand vor Nr. 14: `nah` Endstand, `diorama` und `tal` GLEICH |
| Endstand mit Wasser (Nr. 14), vom Orchestrator gefahren | 667 Tests, 81 übersprungen, 0 Fehler; Hash `95cf93ca1b40985c`; smoke, water_geometry, river_ribbons, water_uniforms, lighting, relief, canopy, ui_layout, graphics_study grün |
| SimCore-Pflichtsuite | 661 Tests, 79 übersprungen, 0 Fehler |
| Godot-Vertragstests | smoke, river_ribbons, water_geometry, water_uniforms, lighting, relief, canopy, ui_layout, water_gpu_tail grün; `pickaxe_repro` rot (`FAIL_INFILL 0.0069 → 0.0067`), am Ausgangsstand ebenso |
| `simperf --hash` | `95cf93ca1b40985c`, unverändert |
| Bildrate (Zeitraffer-A/B, 3456×2104, je Iteration gegen den Stand davor) | 19,2/20,5 → 18,0/19,1 ms Mittel/p95 über alle vier Iterationen |

Kontaktbögen (Ausgangsstand, Endstand, Referenz): `docs/look-hillclimb/kontaktbogen-{diorama,tal,nah}.jpg`.

Offen:

- Wasser im Gelände: mit Nr. 14 behalten; Rest-Schwächen s. zweiter Anlauf.
- `pickaxe_repro` ist auf main rot und gehört in ein eigenes Issue.
- Küste: trockene Sandflächen auf Terrassen hinter dem Strand; dunkles Meer
  ohne Türkis an tiefen Mündungsrinnen.
- Licht: Dunst trägt kaum zur Tiefenstaffelung; `diorama` gewinnt am wenigsten.
- Wald: Kronen in der Nahsicht weiter als runde Noppen lesbar („Ballon-Bäume“).
- Der Prüfpunkt nach fünf behaltenen Iterationen (Zweitmeinung zum Diff) ist
  mit Nr. 14 erreicht (fünf); die Zweitmeinung zum Diff steht aus.

## #341: Regel je Ansicht, erste Runde (2026-12-20)

Ausgangsstand `main` 1894853f, Aufnahmen und `game/`-Kopien je Stand lokal
unter `.tools/look-341/` (gitignoriert; je Stand `commit`, `stand.patch`,
`shots/`, Rohurteile). Rechner Mac16,5 (M4 Max), Godot 4.7.2, Startweg
direkt, Metal Forward+, 3456×2104, `balanced` 0,67 MetalFX; die Bedingungen
waren in allen Vergleichen gleich (`bedingungen.txt`). Bewerter, Prompt,
Regel und Eichung: `docs/look-hillclimb.md` § Eichung (2026-12-20, #341)
und § Regel je Ansicht. Stimmen je Ansicht als `A/B/GLEICH` von 10.

Zur Reihenfolge: Die Hypothesen 3, 4 und 6 standen vor der ersten
Änderung in `versuchN.txt`. Bei 1, 2 und 5 gingen ungewertete Vorschauen
voraus (Licht-Varianten, halber Dunst); die Hypothese wurde danach, aber vor
dem gewerteten Stand und dem Vergleich notiert. Vorschauen und ihre Befunde
stehen als Nachtrag in `versuchN.txt`.

Lücken am Start (eigene Sicht; DeepSeek einzeln je Ansicht gefragt, ordnete
in allen drei Licht und Luft zuerst, dann Fels und Boden, dann Wald und
Wasser):

1. Licht und Luft: flaches, neutrales Licht, blassgrauer Himmel und Dunst
   in `tal`, blockige schwarze Baumschatten in `nah`. Vermutet: Werte in
   `Lighting.gd`, grobe Schattenkaskaden der Bäume.
2. Material: Felswände braun mit senkrechter Holzmaserung bzw. Vorhang
   (`tal` Mitte und rechts, Kamm im `diorama`); Wiesen als glatter,
   gleichförmiger gelbgrüner Filz (Grastöne schwanken nur in der
   Helligkeit).
3. Wald in `tal` als gleichförmiger Brokkoli-Teppich.

| Nr. | Hypothese (vor der Änderung notiert) | Haupt­ansicht | diorama | tal | nah | Alte Gesamtregel | Entscheidung | Schluss |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Licht: Sonne tiefer und wärmer (30 → 26°, Energie 2,7), Himmel blauer, Sättigung 1,22 → kein grauer Schleier, Grate heben sich ab | tal | **A** 10/0/0 | **B** 1/7/2 | 3/7/0 | A 14 B 14 G 2 verworfen | verworfen | `tal` gewinnt („satteres Blau, kräftigeres Grün“), `diorama` verliert: „dunkler graubrauner Schleier über der Flussschlinge“ (Talnebel über dunkleren Schatten), längere Schatten |
| 2 | Licht aus den Einwänden zu 1: Sonne bleibt, Horizont gleich hell aber blauer, Sättigung 1,22, Umgebungslicht ausgeglichen | tal | 0/0/10 | 2/1/7 | 0/1/9 | A 2 B 2 G 26 verworfen | verworfen | Farbe allein sieht der Bewerter nicht; der Sieg von 1 kam aus der Sonne |
| 3 | Fels: Schichtbänder ein Drittel, Fels und Schutt dunkler und kühl (Vorschau-Diagnose: halbe Wand ist Schutt, Beige ist die Sonnenfarbe) | tal | **A** 6/0/4 | **B** 2/8/0 | **A** 4/0/6 | A 12 B 8 G 10 verworfen | verworfen | `tal`: „grauere, kontrastreichere Felswände, klarer weißer Schnee“; `diorama`/`nah`: B „dunkler, flacher, verwaschen“, A „mehr Felsstruktur, Schichtung“. Farbton gewinnt, Abdunklung kostet Struktur |
| **4** | Fels aus 3: Helligkeit und Schichtbänder wie am Start, nur die Albedo von Fels und Schutt gegen die warme Sonne kühl ausgeglichen (gleiche Luminanz) | tal | 1/0/9 | **B** 1/5/4 | 0/0/10 | A 2 B 5 G 23 verworfen | **behalten** | „Felsen kühler grau mit klar getrennten hellen Graten und dunkleren Rillen, X gleichmäßig warm-beige“; eine Gegenstimme im `diorama`: „kälter und lilagrau“ |
| 5 | Luft (dritter Anlauf am Licht, Schleier statt Farbe): Dunst halb so dicht (0,0011 → 0,0005) → Hänge im `diorama` klarer und satter | diorama | 0/0/10 | 0/0/10 | 0/0/10 | A 0 B 0 G 30 verworfen | verworfen | nicht sichtbar; Licht ruht (s. unten) |
| 6 | Fels nach 4: grüne Absätze, flacher liegende Fels- und Schuttflächen tragen Bewuchs | tal | **A** 6/0/4 | **A** 6/2/2 | **A** 8/0/2 | A 20 B 2 G 8 verworfen | verworfen | „graue Felsbänder und -ausbisse im Grün, Y glatt und grasig, weichgespült“; in `tal` „Schnee und obere Felsrücken blassgrün überzogen“ |

Bildzeiten je Versuch (Zeitraffer-A/B interleaved, je 6 Läufe, Flusstal-
Bühne, 3456×2104, `balanced` 0,67, Mittel/p95 als Median über die Läufe;
`.tools/look-341/vN/bildzeit.log`):

| Nr. | A | B |
| --- | --- | --- |
| 1 (gegen Start) | 10,7/12,0 ms | 10,7/12,0 ms |
| 2 (gegen Start) | 10,7/12,0 ms | 10,7/12,0 ms |
| 3 (gegen Start) | 10,7/11,8 ms | 10,6/11,8 ms |
| 4 (gegen Start) | 10,8/12,1 ms | 10,8/12,2 ms |
| 5 (gegen Nr. 4) | 10,7/12,0 ms | 10,7/11,9 ms |
| 6 (gegen Nr. 4) | nur Runde 1–2 gültig: 10,8 und 10,5 ms Mittel | 10,7 und 10,7 ms Mittel |

Nr. 6 wurde unbeaufsichtigt gemessen: ab Runde 3 liefen BEIDE Stände mit
44–50 ms (Bildschirm gesperrt, Akku 3 %), eine Wiederholung mit
`caffeinate` ebenso (A 48,5, B 49,1 ms). Das ist die Umgebung, nicht der
Shader; die absolute Schranke war für Nr. 6 nicht prüfbar, der Vergleich
A/B blieb gleichauf. Nr. 6 ist ohnehin verworfen.

Änderung des behaltenen Stands (Nr. 4, `game/shaders/terrain.gdshader`):
Fels `mix((0.06,0.064,0.072),(0.16,0.158,0.155))` →
`mix((0.052,0.064,0.080),(0.135,0.160,0.190))`, Schutt `(0.22,0.215,0.20)` →
`(0.185,0.218,0.255)` (lineare Albedo; G/R und B/R gleichen die Sonnenfarbe
(1, 0,85, 0,66) aus, Luminanz unverändert). Wand in `tal` 142/120/99 →
134/121/106, mittlere Bildhelligkeit gleich (101,8/101,7).

Technische Prüfung Nr. 4: Bildzeit interleaved 6+6 Läufe (Flusstal-Bühne,
Zeitraffer, 3456×2104, `balanced` 0,67) A 10,8/12,1 ms, B 10,8/12,2 ms
Mittel/p95, 0 Bilder über 33,3 ms; Zeitraffer `nah` 20 s Feinstruktur-
Änderung 1,174 → 1,140, Anteil > 8/255 1,52 → 1,45 % (kein neues Flimmern);
nur Shader-Konstanten, Physik und Geometrie unberührt.

Diagnosen aus den Vorschauen (nicht bewertet, für die nächste Runde):

- Fels: Die Wände in `tal` sind etwa zur Hälfte senkrechte Schuttstreifen
  (Rinnen-Schutt plus Schutt-Karte der Verfeinerung); der „Vorhang“ ist
  Schutt gegen Fels. Mit Fels-Albedo 0 bleibt eine sonnenbeschienene Wand
  bei 66/57/49 (warmer Glanz der Sonne ~20, Rest Umgebung, Makro,
  Dunst); Grau wie im Vorbild (≈ 95/95/82) erreicht die Albedo allein nicht.
- Hänge im `diorama`: gegenüber dem Vorbild bläulich-grau (G−B 10–17 gegen
  25–30), das Material ist es nicht; halber Dunst ändert das kaum. Der
  größere Unterschied ist die Textur: Im Vorbild sind die Hänge dicht mit
  Bäumen und Büschen getupft, bei uns glatter Filz (die Waldmaske kommt aus
  `ForestCanopyMask`, Einzelbäume nur dort).
- Grüne Absätze greifen erst NACH Felsköpfen und Schutt-Karte
  (`amplify_material`); davor setzt die Verfeinerung auf Steilhängen wieder
  Fels und Schutt.

Ruhende Probleme:

- **Licht** (Nr. 1, 2, 5). Ursache: globale Licht- und Luftwerte verschieben
  das ganze Bild um wenige Prozent gleichmäßig; der Bewerter sieht GLEICH
  oder wertet nur Nebenwirkungen. Strukturelle Alternative: Licht als
  Bildinhalt — tiefe Sonne wie in Nr. 1 mit Belichtungsausgleich und ohne
  Talnebel über der Flussschlinge, Wolkenkörper mit Schlagschatten über den
  Hängen wie in d.
- **Fels** ist nicht ruhend (ein Gewinn, zwei Fehlschläge). Nächster Ansatz:
  Bänke nur auf echten Wänden und nur, wo der Relief-Bake eine Bank kodiert,
  als eigener Kanal aus dem Bake statt aus der Normalen im Fragmentshader.

Neu in den Werkzeugen: `scripts/look/runde.sh`, `scripts/look/auswertung.py`
samt Tests (`scripts/look/tests/`, gespeicherte Beispielstimmen für Gewinn,
Gleichstand, Verlust einer Nebenansicht, unvollständige Daten, schiefe
Reihenfolge, Diagnose-Ausschnitt, Rohurteile mit ANSI-Resten und
HTTP-Fehlern, Bedingungsvergleich), Aufnahmebedingungen über die Zeile
`RS_SHOT_BEDINGUNGEN` (`RenderScale.describe`), Matrix-Satz in `shots.sh`
(`LOOK_SATZ=matrix`, `graphics-matrix.sh` mit `RS_MATRIX_GAME`),
`LOOK_LABELS` in `kontaktbogen.py`.

### Abschluss #341 (2026-12-20)

`scripts/look/runde.sh abschluss .tools/look-341/start .tools/look-341/v4`,
Regel `irgendeine` (mindestens eine Ansicht an B, keine an A), neue
Urteile (nicht die aus Nr. 4), Bedingungen gleich:

| Satz | Ansicht | A/B/GLEICH | Ergebnis |
| --- | --- | --- | --- |
| Vollbilder | diorama | 0/0/10 | unentschieden |
| | tal | 1/4/5 | unentschieden (Vorsprung 3 statt 4) |
| | nah | 0/0/10 | unentschieden |
| Vergleichswelten | Seed 42 @ 20.000 Übersicht | 0/0/10 | unentschieden |
| | Seed 42 @ 20.000 Detail | 0/0/10 | unentschieden |
| | Seed 20 @ 100.000 Übersicht | 0/0/10 | unentschieden |
| | Seed 20 @ 100.000 Detail | 1/0/9 | unentschieden |

**Kein Gesamtsieg, kein Rückschritt.** Der Gewinn aus Nr. 4 (`tal` 1/5/4)
wiederholt sich im unabhängigen zweiten Durchgang in derselben Richtung,
aber eine Stimme unter der Schwelle (1/4/5). Die vier B-Stimmen nennen
wieder den Fels („kühleres Grau mit klarer erhaltenen Klüften“ gegen
„warm-beige bis tan, wie Knete oder Sandstein“), die A-Stimmen (`tal` eine,
Seed 20 Detail eine) den wärmeren Fels („wärmer und erdiger“, „trifft den
sonnenbeschienenen Fels der Referenz“). Alte Gesamtregel: Vollbilder
A 1 B 4 GLEICH 25, Vergleichswelten A 1 B 0 GLEICH 39, beide verworfen.

Prüfungen am besten Stand (Nr. 4): SimCore-Pflichtsuite 746 Tests, 85
übersprungen, 0 Fehler; Godot-Vertragstests headless grün
(build_stamp_parity, smoke, water_geometry, river_ribbons, river_spray,
water_uniforms, graphics_study, lighting, relief, canopy, ui_layout,
terrain_tiles, amplify, sun_bake, water_gpu_tail); `simperf --hash`
`95cf93ca1b40985c` (keine Swift-Datei geändert); Kamerafahrt
(`tree-flight.sh`, Start und Nr. 4, je 36 s) ohne Sprünge, schwebendes
Wasser oder verlorene Flüsse;
Zeitraffer `tal` 10 s Feinstruktur-Änderung 1,486 → 1,493 (Rauschen).

Belege: Kontaktbögen Start | bester Stand | Vorbild in
`docs/look-hillclimb/341/kontaktbogen-{diorama,tal,nah}.jpg`, Vergleichswelten
Start | bester Stand in `docs/look-hillclimb/341/vergleichswelten.jpg`; lokal
(gitignoriert) Einzelbilder `.tools/look-341/{start,v4}/matrix/`,
Clip `.tools/look-341/vorher-nachher-tal.mp4`, Kamerafahrt
`.tools/look-341/v4/kamerafahrt.mp4`, Patch `.tools/look-341/v4/stand.patch`.

Größte verbleibende Schwäche: Die Hänge im `diorama` (und die Wiesen in
`tal`) sind glatter, gleichförmiger Filz; im Vorbild sind sie dicht mit
Einzelbäumen und Büschen getupft und wechseln kleinräumig zwischen Wald,
Wiese und Fels. Das ist kein Farbregler, sondern eine Frage, wo Bäume
stehen dürfen (Waldmaske, Einzelbäume außerhalb des geschlossenen Walds).

Eigner-Urteil (2026-12-20): Note **4**. Die Felsfarbe ist besser, das Bild
als Ganzes bleibt bei 4. Ziel 2+ offen.
