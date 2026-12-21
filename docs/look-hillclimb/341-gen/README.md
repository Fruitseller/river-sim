# #341 Generationssprung: Arbeitsstand

Auftrag: Issue #341 (zweite Runde, „drei radikale Landschaftsentwürfe").
Arbeitsbranch `t3/issue-341-visual-generation`, Ausgangsstand S = `373da610`
(erste Runde inklusive Felsfarbe).

## Stand zur Übernahme nach `main` (2026-12-21)

Noch nicht die 2+ (Urteil des Eigners), aber ein Zwischenstand, der vor
dem nächsten Sprung nach `main` soll. Standard sind jetzt, jeweils mit
A/B-Schalter im selben Build:

| Teil | Abschnitt unten | Zurück mit |
| --- | --- | --- |
| Goldenes Flusstal (Licht, Wald-Bestände, Fluss-Entwurf, Dichte nach Abstand) | Entwurf 1 | – |
| „Licht und Luft" (Himmel, Luftperspektive, Kumulus aus einer Streuformel) | „Licht und Luft" | `RS_AIR=0` |
| Fels, Wände und Schnee | Fels, Wände und Schnee | `RS_ROCK=0` |
| Fels als Geometrie | Fels als Geometrie | `RS_CRAGS=0` |
| Küste und Meer | Säule Küste und Meer | `RS_COAST=0` |
| Wald aus Laubbüscheln (Eigner) | Experiment „Wald" | alter Laubbaum entfernt |
| Wolken mit Quellkuppen, offenes Meer mit Windfeld (Eigner) | Wolken und offenes Meer | `RS_SKYSEA=0` |
| Wiese und Boden (Eigner) | Experiment „Wiese und Boden" | `RS_GROUND=0` |
| SMAA statt MSAA 2× | Bildzeit-Budget | `RS_AA=msaa` |

Geparkt bzw. verworfen: Gegenlicht (Sonnenrichtung), ruhigeres Flachwasser.
Sim unverändert (`SimCore/Sources/SimCore` unberührt). Bildzeit in `nah`
mit SMAA 23,5 ms p95 (Budget 33,3), `main` ~13 ms.

## Verdeckte Prüfwelten (vor dem ersten Edit gewählt, 2026-12-21)

Erst im Prüfpunkt „Im Spiel geprüft" öffnen, vorher nie rendern:

| Welt | Seed | Jahr |
| --- | --- | --- |
| P1 | 2718 | 45.000 |
| P2 | 31415 | 9.000 |

Geöffnet zur Übernahme (2026-12-21), je Diorama, Tal und Nah gegen `main`
(`.tools/look/pruefwelten/P1-vergleich.jpg`, `P2-vergleich.jpg`): P1 (alte,
steile Felsinsel) ohne Befund. P2 zeigte auf dem offenen Meer im
Vordergrund viele gleich große helle Ovale (Schaumkronen wie Konfetti):
Kronen unter einem Pixel blenden seitdem ganz aus, die Dichte ist auf gut
ein Drittel gesenkt, die Kronen sind blasser und weicher
(`ocean_coast.gdshaderinc`, `P2-schaumkronen.jpg`).

## Entwurf 1 „Goldenes Flusstal" (Stand 2026-12-21)

Ein Entwurf über die ganze Szene, drei Säulen parallel gebaut und hier
zusammengeführt (Commits `2dd5c240` … `e948a5d5`):

- **Gelände:** gescannte Luftbild-Materialien für Wiese, Hang und moosigen
  Fels (Schichten 5–7 in `scan_albedo/scan_normal`), Gebüschflecken, grüne
  Absätze an Steilhängen; Netz nahe der Kamera mit zwei bis vier Vertices je
  Gitterabstand (Dichte je Kachel nach Abstand, s. Bildzeit unten), damit
  die Verfeinerung als Silhouette ankommt;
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

## Bildzeit Entwurf 1

Zeitraffer, `scripts/timelapse-timing.sh .tools/look/S-game game`, je 5
Läufe interleaved, M4 Max, 3456×2104 maximiert, `balanced` 0,67 MetalFX,
Median über die Läufe:

| Stand | Mittel | p95 | p99 |
| --- | ---: | ---: | ---: |
| S (`373da610`) | 10,7 ms | 12,1 ms | 17,2 ms |
| E1, Netz überall Dichte 4 | 34,5 ms | 41,1 ms | – |
| E1, Dichte nach Abstand, Abstand zur AABB | 23,1 ms | 26,3 ms | 30,0 ms |
| E1, Dichte nach Abstand, Abstand zum Gelände | 15,5 ms | 17,4 ms | 22,8 ms |

Budget #235: 33,3 ms p95. Das dichte Netz überall kostete vor allem
Fragment-Arbeit: Dreiecke unter einem Pixel werden in 2×2-Blöcken
schattiert, der teure Terrain-Shader läuft dann mehrfach je Pixel.
`TerrainTiles.update_lod` wählt deshalb je Kachel die Dichte 1/2/4, sobald
eine Dreieckskante mindestens 3 px lang ist (Hysterese 1,25, eine Kachel
je Bild neu). Den Abstand misst es zum Geländepunkt der Kachel, nicht zur
AABB, denn die reicht über die Höhe der ganzen Welt: Mit ihr galten Kacheln
weit unter der Kamera als nah. Gegen Risse an Dichtegrenzen hängt an dichten
Kacheln eine Schürze (Randreihe 0,6 Welteinheiten abgesenkt, `UV2.x`); jede
Kachel liest die feine Fläche auf der Mip-Stufe ihrer Dichte
(`instance uniform tile_lod`).

Zerlegung in der Messbühne (`BudgetProbe`, Zustand `d1` = überall Dichte 1,
gleiche Kamera, Leerlauf): Dichte nach Abstand 14,6 ms, `d1` 13,5 ms.
Nah-Ansicht mit Dichte nach Abstand gegen feste Dichte 4: mittlere
Pixelabweichung 1,4/255, nur ferne Grate etwas gröber.

`RS_TERRAIN_DENSITY=1|2|4` legt die Dichte überall fest (A/B im selben Build).

## Prüfungen Entwurf 1

- Blinder Bewerter (`scripts/look/judge.sh`, DeepSeek V4.1 Flash, je
  Ansicht 10 Läufe, Reihenfolge ausgeglichen) S gegen E1: diorama 0:10,
  tal 0:10, nah 0:10 für E1 (Begründung meist: Mischwald mit Lichtungen
  statt gleichförmigem Teppich).
- `simperf --hash` auf Basis `1894853f` und auf E1 gleich
  (`95cf93ca1b40985c`, M4 Max): die Sim ist unberührt.
- SimCore-Pflichtsuite grün (746 Tests, 0 Fehler); Godot-Vertragstests
  headless und mit Fenster (amplify, sun_bake, canopy) grün.

## Phase 2: drei Entwürfe im selben Build (Stand 2026-12-21)

`RS_LOOK=golden|alpin|kueste` (`game/scripts/LookPreset.gd`), einzelne
Stellwerte für Versuche über `RS_LOOK_SET='{"schlüssel": wert}'`.

- `golden` „Goldenes Flusstal“: Entwurf 1.
- `alpin` „Hochalpines Relief“ (Branch `t3/alpine-relief-look`): Felsbänder
  ab mittlerer Neigung, schärfere Grate, Schuttkegel aus stärkerer
  thermischer Erosion in der Verfeinerung, Schnee unter der Sim-Schneegrenze
  in Rinnen, Wolkenmeer in den Gebirgstälern, kühles hohes Licht.
- `kueste` „Bewaldetes Küstengebirge“ (Branch `t3/kueste-landschaftsentwurf`):
  Hangwald bis an die Grate außerhalb der Waldmaske, Lawinenbahnen,
  geschlossenes immergrünes Dach, Küstennebelbank mit Körper
  (`coast_fog.gdshader`), weiches Licht.

Kontaktbogen 4×3 (S | golden | alpin | kueste × diorama, tal, nah):
`LOOK_LABELS=… python3 scripts/look/raster.py <aus.jpg> .tools/look/S
.tools/look/p2-golden .tools/look/p2-alpin .tools/look/p2-kueste`, Aufnahmen
je Entwurf `RS_LOOK=<name> scripts/look/shots.sh <ordner>` auf `29f91ff2`.

Blinder Bewerter paarweise (je Ansicht 10 Läufe, A zuerst genannt):

| A – B | diorama | tal | nah | gesamt |
| --- | --- | --- | --- | --- |
| golden – alpin | 9:1 | 8:2 | 8:1 | 25:4 |
| golden – kueste | 6:4 | 9:1 | 10:0 | 25:5 |
| alpin – kueste | 4:6 | 7:3 | 9:1 | 20:10 |

Rangfolge golden > alpin > kueste. Gegen alpin nennt der Bewerter
„kreidig weiß-grau überzogene“ Flanken, für kueste in der Totale die
geschlossenen Waldflächen mit Lichtungen (golden dort: „verstreute
Einzelbäume auf gelbgrünem Grund“).

Kombinationsversuche auf golden über `RS_LOOK_SET` (Bewerter gegen golden):
dichterer Wald aus kueste (`canopy_close` 0,6, `forest_cloak` 0,4) 7:3 bei
8× GLEICH; dazu Küstennebel 17:0 für golden (tal 10:0). Die kueste-Merkmale
tragen golden nicht, golden bleibt Kern. Kleine Stellwerte wertet der
Bewerter als GLEICH: der nächste Sprung muss strukturell sein.

## „Licht und Luft" (seit E3 Standard, bis dahin `RS_EXPERIMENT=1`)

**Seit E3 Standard** (`Lighting.air()`, `RS_AIR=0` nimmt das Licht von E1;
`RS_EXPERIMENT=1` ist damit frei für die nächste Variante). E3 gegen E1
(mit Fels und Küste): Fable 23:7 (tal 10:0, diorama 8:2, nah 5:5), sipgate
15:6 bei 9 GLEICH, DeepSeek 14:1 bei 15 GLEICH. Die Niederlagen in `nah`
nennen das ziegelartige Schichtraster der Felswände.

Bis dahin experimentelle Variante über E1. Ohne den Schalter rendert
alles wie E1 (Aufnahmen vor und nach dem Umbau: nah 0,10, tal 0,12, diorama
0,11 von 255 mittlere Abweichung, das Rauschen zweier Läufe).

Was sie ersetzt:

| E1 | Experiment | Warum |
| --- | --- | --- |
| Gemalter Himmelsverlauf (`ProceduralSkyMaterial`) | `air_sky.gdshader`: Rayleigh und Mie aus `air_model.gdshaderinc`, Sonnenscheibe | Himmel, Horizont und Umgebungslicht kommen aus derselben Formel wie die Luft vor dem Gelände; die Ferne geht ohne Kante in den Himmel über. |
| Exponentieller Nebel | Luft-Pass (`Air.gd`, `AirEffect.gd`, `shaders/air/pass.glsl`): ein Compute-Pass über Farbe und Tiefe nach den transparenten Flächen | Durchlass und Streulicht je Farbkanal: Ferne wird blauer und heller statt grau. Die Sonne streut nur in besonnter Luft (Abgriffe gegen die Schattenkarte von `SunBake`). |
| Drei Wolken-Ebenen über dem Kamm, Wolkenschatten als Albedo-Faktor | Kumulus als Volumen im selben Pass; Schatten als Sonnenschatten (`v_sun_lit`) auf Land und Meer, unter Wolken tritt auch die Himmelsspiegelung zurück | Wolken stehen als Körper über dem Meer, ihre Schatten nehmen nur das Sonnenlicht weg, nicht die Farbe. |
| Umgebungslicht überall gleich (plus SSAO) | Himmelskarte (`SkyBake.gd`, `shaders/sun_bake/sky.glsl`): Horizontwinkel in 16 Richtungen je Texel, einmal je Gelände-Update; `AO` und farbiges Streulicht der besonnten Nachbarhänge (`EMISSION`) | Täler und Wandfüße sehen weniger Himmel als Grate, ein Tal gegenüber einer Sonnenwand wird warm aufgehellt. |
| Belichtung und Gradation E1 | wärmere Sonne, mehr Kontrast und Sättigung (`AIR_*` in `Lighting.gd`) | Erste, neutralere Fassung las der Bewerter als ausgewaschen. |

Alle Werte stehen als `AIR_*`-Konstanten in `Lighting.gd`, nicht im
Kalibrier-Register. Die Materialien bekommen nur den Lichthaken
(`SUN_BAKE_FRAGMENT` in `sun_bake.gdshaderinc`), ihre Farblogik bleibt.

Wolken: Die Wolkenkarte (`shaders/air/cloud_map.glsl`, kachelnd, 1024²,
einmal beim Start gerechnet) ist die Oberseite der Wolken, ein 3D-Rauschen
verschiebt die Oberfläche. Der Strahl kreist den Eintritt in die Wolke ein
(Bisektion) statt je Pixel zu versetzen: der Versatz stand als Korn im Bild,
ohne ihn standen Höhenlinien. Über der Insel dünnt eine feste Maske die
Wolken aus (`AIR_CLOUD_CLEAR`, `AIR_CLOUD_KEEP`), sonst verdeckt ein dichtes
Feld das Gelände.

### Bildzeit

`scripts/timelapse-timing.sh game`, 3456×2104, `balanced` (0,67, MetalFX),
M4 Max, abwechselnd mit und ohne Schalter, je Zeile Median über 3 Läufe:

| Lauf | Mittel | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: |
| mit 1 | 15,8 ms | 17,4 ms | 22,3 ms | 23,9 ms |
| ohne 1 | 15,6 ms | 17,3 ms | 22,7 ms | 24,2 ms |
| mit 2 | 15,8 ms | 17,2 ms | 22,2 ms | 24,4 ms |
| ohne 2 | 15,5 ms | 17,2 ms | 22,7 ms | 24,9 ms |

Der Pass läuft dabei (geprüft: 2315×1409, alle Parameter gesetzt). Er kostet
kaum mehr, als er einspart: Nebel, drei transparente Wolken-Ebenen und das
Wolkenrauschen in jedem Material fallen weg. In einer Totalen mit viel Meer
und Wolken im Bild (`RS_TIMING_CAMERA="0,0;150.0;0.7;0.6"`, je 2 Läufe):
13,5 / 14,8 ms mit gegen 12,8 / 14,3 ms ohne (Mittel / p95). Nativ
(`quality`, je 1 Lauf): 29,0 gegen 28,8 ms.

### Ruhe im Zeitraffer

`scripts/look/zeitraffer-video.sh` und `flimmern.py`, 12 s, je Ansicht mit
und ohne Schalter: Änderung der Feinstruktur im Mittel tal 1,90 gegen 2,00,
diorama 1,45 gegen 1,39 (von 255). Der Himmelsstreifen (obere 16 % des
Bilds, außerhalb der Messbox) ändert sich von Bild zu Bild im Mittel um
0,27 (tal) bzw. 0,44 (diorama), höchstens 0,97: die Wolken driften, sie
springen nicht. Himmelskarte und Sonnenschatten blenden wie bisher über die
Dauer des Höhen-Uploads.

### Bewerter

Blindvergleich E1 (A) gegen „Licht und Luft" (B), `scripts/look/judge.sh`,
DeepSeek, zehn Urteile je Ansicht:

| Ansicht | E1 | Licht und Luft | GLEICH | Regel |
| --- | ---: | ---: | ---: | --- |
| diorama | 0 | 4 | 6 | B |
| tal | 1 | 7 | 2 | B |
| nah | 0 | 3 | 7 | unentschieden |
| gesamt | 1 | 14 | 15 | B behalten |

Das Ziel 30:0 ist nicht erreicht. Der Bewerter stimmt GLEICH, wo Flüsse,
Fels, Wald und Küste dieselbe Struktur haben, und rechnet Wolken als Lage
statt als Qualität heraus; die Stimmen für B nennen Himmel, Dunst über dem
Horizont, das Blau des Meeres und das Licht auf den Hängen. Die eine Stimme
für E1 (tal) nennt das milchige ferne Meer. In `nah` ist kaum Himmel und
kaum Ferne im Bild, dort bleibt nur die Farbe des Meeres oben rechts.

Verlauf: Der erste Stand (neutrale Abstimmung, doppelte Dunstdichte) endete
6 : 5 bei 9 GLEICH, der Bewerter las den Dunst als milchig. Halbe
Dunstdichte, wärmere Sonne, mehr Kontrast und Sättigung brachten 0 : 12
bei 9 GLEICH. Die Tabelle oben ist der Endstand.

Eine von fünf Aufnahmen desselben Stands (`tal`) wich einmalig um 3,8 von
255 von den anderen ab (Wasserglanz, Licht auf den Felswänden); die übrigen
vier decken sich auf 0,08 bis 0,15. Ursache offen, nicht reproduziert.

### Offen

- Die Himmelskarte ist kosinusgewichtet gerechnet zu schwach, um im Bild zu
  tragen; der Empfänger hebt sie mit einem Exponenten (`AIR_SKY_CONTRAST`).
  Das Waldinnere ist nicht dunkler als die Wiese daneben: die Karte kennt
  nur die Geländehöhe, nicht die Bäume.
- Wolken sind weiche Kuppen ohne feine Fransen; aus der Nähe (unter 30
  Welteinheiten) fehlt Detail. Die Tiefenschärfe liest die Tiefe des
  Geländes hinter der Wolke, nahe Wolken können deshalb unscharf werden.
- Wolkenschatten auf dem Meer sind aus flachem Blickwinkel schwach: dort
  trägt die Himmelsspiegelung das Bild, und die tritt nur über `SPECULAR`
  zurück.
- Kein Sonnenglitzern auf dem Meer und keine Sonnenscheibe in den drei
  Ansichten (die Sonne steht hinter der Kamera); beides gehört zur
  Meeresfläche bzw. zur Kamerawahl.
- Über der Insel bleiben nur einzelne kleine Wolken; Wolkenschatten auf dem
  Land sind damit selten.
- `performance` und `gl_compatibility` (kein RenderingDevice) bleiben beim
  E1-Licht.
- Die vier verdeckten Prüfwelten sind mit und ohne Schalter aufgenommen
  (`LOOK_SATZ=matrix`) und angesehen, aber nicht bewertet: keine Fehler,
  Wolken mit Schatten über dem Meer, die Insel bleibt frei. Aus der steilen
  Totalen lesen sich die Kumulus als kleine gleichförmige Tupfen.

## Fels, Wände und Schnee (Branch `t3/alpine-rock-snow`, 2026-12-21)

Befund auf E1: Wände wie geschmolzenes Wachs mit Höhenlinien (`strata()` in
`amplify/common.glsl` hing an der Höhe), senkrechte Rinnen-Vorhänge,
gestreckte Textur; Schnee wie Zuckerguss; Felsrücken im Grasland verschmiert.

Umbau, ein Schalter `RS_ROCK=0` stellt Verfeinerung und Terrain-Shader auf
den alten Weg (A/B im selben Build):

- **Eine Gesteinsgeometrie für GPU-Verfeinerung und Shader**
  (`game/shaders/rock_geology.gdshaderinc`): Schichtung als Potential
  `h + G(x,z)` statt Iso-Höhen (einfallende, verfaltete Bänke von 24 m,
  Pakete von 85 m, gebankt oder massig), Klüfte als Voronoi je Bank versetzt
  (38 m, fein 9 m). `TerrainAmplifier.gd` stellt die Datei jedem
  Compute-Pass voran, `terrain.gdshader` bindet sie ein.
- **Verfeinerung**: Kluftschwächung in der Härte (Rinnen folgen den Klüften),
  `rock_geo_form` mit stetigen Paketstufen und Pfeiler-Rückversatz statt der
  Höhenbänder, durch `mean.glsl` UND `bind.glsl` (Bindung an die Sim
  unverändert). Der Abtrag der Verfeinerung ist an Wänden auf die Hälfte
  gedämpft (`geo_wall_erosion` 0,5): voll zog er den senkrechten
  Rinnenkamm, bei 0,2 hielt `tests/amplify.gd` das strenge Zellmittel nicht
  (größte Abweichung 0,037 > 0,03 Welteinheiten).
- **Shader**: Bänke mit Ton je Härte, Bankfugen nur in gebankten Paketen,
  Blöcke mit eigener Kippung, nur teils offene Klüfte, Wasserstreifen unter
  den Bänken, Verwitterungsflecken; feine Klüftung auf allem Fels (auch auf
  Rücken und Platten, in der Aufsicht-Pixelgröße). Großer Fels-Scan auf
  echter Größe (Poly Haven `marble_cliff_05`, 20 m), fein derselbe versetzt.
- **Schnee je Pixel**: die Sim liefert die Menge, die Form entscheidet, wo er
  liegt: Gleitwinkel samt Felsrelief, Senken und Rinnen sammeln (nicht in
  Wandrunsen), Luv abgeblasen, körnige Kante aus einem Luftbild-Scan von
  Altschnee (Poly Haven `snow_field_aerial`, 80 m). Eis bleibt in seiner
  Menge.

Bildzeit (interleaved, `scripts/timelapse-timing.sh`, je 3 Läufe, M4 Max,
3456×2104, `balanced` 0,67, Stand `8ac18e56`; danach nur Schnee-Schwellen
und `geo_wall_erosion` geändert, kostenneutral):

| Stand | Mittel | p95 | p99 | Max | > 33,3 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| E1 (`c7b842f5`) | 15,4 ms | 17,8 ms | 22,5 ms | 24,4 ms | 0 |
| Fels/Schnee | 16,9 ms | 19,1 ms | 24,2 ms | 26,3 ms | 0 |

Flimmern (`scripts/look/zeitraffer-video.sh`, 20 s, `flimmern.py`, Änderung
fein Mittel / > 8/255): Tal `RS_ROCK=0` 2,00 / 3,60 %, neu 1,95 / 3,43 %;
Diorama 1,40 / 1,59 %, neu 1,36 / 1,54 %. Keine zusätzliche Unruhe.

Assets: `game/assets/materials/MANIFEST.md` Zeilen 8 und 9 (CC0).

Blindurteil gegen E1 (`scripts/look/judge.sh`, 10 je Ansicht, A = E1,
B = neu; der Bewerter-Dienst lieferte nach sechs Anläufen 21 von 30):

| Stand | Diorama A/B/gleich | Tal A/B/gleich | Nah A/B/gleich |
| --- | --- | --- | --- |
| i5 (`19ea9699`, kaum Schnee) | 7 / 1 / 2 | 3 / 7 / 0 | 1 / 4 / 0 |
| i9 (`bc77391b`, Schnee zurück) | 1 / 0 / 9 | 1 / 2 / 2 | 0 / 3 / 3 |

Lehre aus i5: weniger Schnee verliert jede Ansicht mit Gipfeln, auch wenn
der Fels gewinnt; der Schnee muss bleiben und nur seine Form ändern.


## Talnebel unter „Licht und Luft" (2026-12-21)

Aus der Totalen lagen die Lagen des Talnebels (`valley_fog.gdshader`) als
graue, unbeleuchtete Flecken über dem Talboden: der erste Eindruck ist
Schmutz auf dem Bild, nicht Dunst. Der Hangnebel ist es nicht (Aufnahme mit
`mist_opacity` 0 unverändert), ohne Talnebel ist das Tal klar
(`img/talnebel-luft-ab.jpg`, links E2, rechts ohne Talnebel). Mit
`RS_EXPERIMENT=1` trägt die Luftperspektive die Tiefe; dort ist der
Talnebel jetzt aus (`Atmosphere._valley_fog_gain`, `RS_LOOK_SET` mit
`valley_fog` stellt ihn für Vergleiche wieder ein). Ohne den Schalter
bleibt er wie in E1.

## Säule Küste und Meer (Branch `t3/realistic-coast-ocean-rendering`)

Basis E1 (`c7b842f5`). Nur Darstellung: `SimCore/Sources` unberührt,
SimRender unberührt. `RS_COAST=0` zeigt den alten Weg im selben Build
(Abweichung zu E1 im Rauschen der Wellenanimation, mittlere
Pixelabweichung 0,02 bis 0,4 von 255 je Ansicht).

**Was neu ist:**

- **Abstandsfeld der Küste** (`scripts/CoastField.gd`,
  `shaders/coast/field.glsl`): Jump Flooding (Rong und Tan 2006, JFA+1) als
  Compute auf 2048² über dem Gelände-Quadrat, einmal je Gelände-Update,
  mit Blende im Zeitraffer wie `SunBake`. Die Saatpunkte liegen
  subtexelgenau auf der Nullstelle der bilinearen Höhe (Kantenschnitt plus
  Newton-Schritt), daher folgt die Küstenlinie nicht dem Sim-Raster.
  Ergebnis: vorzeichenbehafteter Abstand in Welteinheiten (+ Meer, − Land),
  gekappt auf 16. Außerhalb des Quadrats setzt `coast_distance` stetig fort.
  Ohne `RenderingDevice` (Compatibility) bleibt der alte Weg.
- **Brandung auf den Isolinien** (`shaders/ocean_coast.gdshaderinc`): die
  Dünung läuft als Phase über den gestauchten Abstand auf die Küste zu,
  längs der Küste verrauscht. Brecher bestehen aus Walze und Schleppe mit
  Schaumgeflecht (Worley F2−F1, Flow-Map entlang der Laufrichtung). Sie
  brechen abschnittsweise, abhängig von Exposition, Schelfneigung und
  Untiefen. Aus der Ferne (Kammabstand unter ~30 px) zeichnet der Shader
  jede Brecherlinie als kurze, verschieden breite Schaumstriche statt eines
  grauen Mittelwerts. Spülsaum und Wasserfilm am Strand laufen im selben
  Takt wie die Kämme (`coast_surge`, auch in `terrain.gdshader`).
- **Wasserkörper über sichtbarem Grund:** Beer-Lambert mit roter, dann
  grüner Absorption über Sand, Schlamm, Seegras und Fels, Sandbänke vor
  Stränden; das Sandgewicht kommt aus der Küste an Land (`color_tex.a`).
  Übergang ins offene Meer ab der Tiefe außerhalb des Quadrats.
- **Robustheit auf der Mittelachse des Feldes** (vor Landspitzen, in
  schmalen Buchten springt die Richtung zur Küste): die Exposition ist das
  Maximum über sechs feste Richtungen statt eines Abgriffs entlang dieser
  Richtung; Kämme und der Strand-Abgriff blenden aus, wo die Richtung nicht
  trägt (`ridge_clean`, `soft_conf`).

Schalter: `RS_COAST=0` (alter Weg), `RS_COAST_DEBUG=1…6` (Abstand;
Brechen; Schaum; Tiefe und Exposition; Mittelachse und Strand-Abgriff;
Normale).

**Bildzeit** (Zeitraffer, `scripts/timelapse-timing.sh`, je 3 Läufe
interleaved, M4 Max, 3456×2104 maximiert, `balanced` 0,67 MetalFX, Median
über die Läufe, Stand `06afbca9`):

| Stand | Mittel | p95 | p99 |
| --- | ---: | ---: | ---: |
| E1 (`c7b842f5`) | 16,3 ms | 18,4 ms | 23,7 ms |
| Küste und Meer | 18,1 ms | 20,5 ms | 26,9 ms |

Also +1,8 ms Mittel und +2,1 ms p95 (Budget der Säule: +3 ms). Eine
frühere Messung (`a61ce3dc`, ohne den Abgriff in sechs Richtungen) lag
bei 15,3/17,0 gegen 16,9/19,5 ms.

**Zeitraffer:** `scripts/look/zeitraffer-video.sh` (Tal, 20 s, 60 J./s),
`RS_COAST=0` gegen neu, `scripts/look/flimmern.py`: Feinstruktur 1,99
gegen 2,03, Grobform 0,62 gegen 0,64 (1/255): kein zusätzliches Flimmern,
kein Sprung beim Neubacken des Feldes.

**Bewerter** (`scripts/look/judge.sh`, DeepSeek V4.1 Flash, je Ansicht 10
Läufe, `LOOK_HAUPT=irgendeine`, E1 gegen Stand `ceab3582`): tal 2:8 für
neu, diorama 4:4 (2 gleich), nah 3:2 (5 gleich), Entscheidung
`B_BEHALTEN`. Für neu sprechen laut Begründungen der breite, abgestufte
Türkisverlauf, transparentes Flachwasser über Sand und der Schaum am Ufer;
gegen neu einzelne Brecherlinien, die als Höhenlinien gelesen werden.
Verlauf: v7 diorama 10:0 für E1 (Brandung aus der Ferne unsichtbar), v11
0:4 bzw. 5:2 für E1 (durchgehende Linien wie Höhenlinien), v13 Gleichstand.

**Tests** (Stand `ceab3582`): SimCore-Pflichtsuite grün (746 Tests,
0 Fehler; die Shader-Wächter für `fwidth`, `SUN_BAKE_FRAGMENT`, „kein
Sinus im Ozean“ und die gemeinsame Rauschquelle hält der Küstenweg ein),
Godot headless `smoke`, `water_uniforms`, `water_geometry`, `lighting`,
`terrain_tiles`, `canopy`, `relief` und mit Fenster `amplify`, `sun_bake`
grün. `SimCore/` und `Extension/` sind gegenüber E1 unverändert.

**Offene Punkte:**

- Die Brecherlinien bleiben in der Tal-Ansicht teils parallel zur Küste und
  werden dann als Höhenlinien gelesen; das Flachwasser direkt am Ufer
  wirkt dem Bewerter stellenweise milchig.
- In der Nahansicht zeichnen die Dünungskämme auf offenem Wasser dünne
  dunkle Bögen (Spiegelung an der steilen Kammfront).
- Dunkle Streifen in Buchten mit Flussmündung stammen vom Flussband bzw.
  Korridor, nicht vom Meer (auch in E1).
- An flachen Diagonalen folgt die Küste noch der bilinearen Sim-Höhe
  (leichte Treppen im Spülsaum aus der Nähe).
- Einmal (v12, Diorama) zeigte eine Aufnahme einen großen kahlen Kegel
  statt eines Bergs; nicht reproduzierbar (Neuaufnahme sauber), Ursache
  unbekannt, vermutlich nicht Küste (kein geteilter Pfad).

## Sonnenrichtung: Gegenlicht geprüft, geparkt (2026-12-21)

In allen drei Standardansichten steht die Sonne (Azimut −50°) hinter der
Kamera: Wasser kann dort nicht glitzern, Gegenlicht fehlt. Die drei
Zielbilder haben die Sonne dagegen hinten links. Die Sonne ist fest in der
Welt (#151), eine Richtung muss also für alle drei Ansichten tragen;
`RS_LOOK_SET` mit `sun_azimuth` dreht sie (Standard unverändert).

| Variante (unter `RS_EXPERIMENT=1`) | Fable gegen E3 | sipgate gegen E3 |
| --- | --- | --- |
| 180° | 10:20 (Tal 10:0, Totale 0:10, Nah 0:10) | 18:12 (Tal 10:0, Nah 3:7) |
| 130° | – | 7:19 |
| −100° plus Himmels- und Umgebungslicht, Belichtung 1,2 | 5:16 (Totale 0:10, Tal 9 GLEICH) | 13:14 |

Das Tal gewinnt im Gegenlicht klar, Totale und Nahansicht verlieren. Die
Begründungen sind über beide Bewerter gleich: Felswände im Gegenlicht
„versumpfen blaustichig", der Wald wird fast schwarz, und auf dem
Flachwasser liegen lange, gezackte Schatten der Küstenfelsen
(`img/sonne-gegenlicht.jpg`, Spalten E3, 180°, −100° mit Himmelslicht).

Was dabei gefunden und behoben ist:

- Die Lichtbündel des Luft-Passes (`shaders/air/pass.glsl`) entschieden je
  Abgriff hart „Sonne ja/nein" und brachen am Rand der Schattenkarte an
  einer Geraden ab. Jetzt weiche Kante, ein Rest Streulicht im Schatten
  (`AIR_SHADOW_FLOOR`) und Auslauf am Rand; dasselbe Auslaufen in
  `sun_bake.gdshaderinc`.
- Die Zacken auf dem Wasser stammen NICHT aus der Luft (Aufnahme mit
  `air_shaft_taps` 0 unverändert), sondern aus dem Sonnenschatten auf der
  Wasserfläche selbst: das Flachwasser ist fast nur vom Grund beleuchtet,
  im Schatten wird es dunkelblau. Bei −50° fallen diese Schatten von der
  Kamera weg und sind kaum zu sehen.

Neue Entwurfsschlüssel für weitere Versuche: `sun_azimuth`,
`air_exposure`, `air_ambient`, `air_bounce` (Himmelslicht der Hänge),
`air_shaft_taps`. Bevor Gegenlicht wieder antritt, braucht es warmes
Streulicht in den Schattenseiten statt nur des blauen Himmels und einen
Wasserschatten, der Spiegelung und Streuung im Wasser getrennt behandelt.

## Flachwasser ruhiger: verworfen (2026-12-21)

sipgate las das breite Türkis im Tal als „gleichmäßig milchig". Zwei
Fassungen: mehr Seegras und weniger Sand weiter draußen, dann das von der
Tiefe allein abhängige Streulicht (`SEA_SHALLOW_TINT`) auf ein Drittel,
damit der Grund das Türkis trägt. Gegen E3: sipgate 30 GLEICH, Fable 4:11
(tal 0:5, die Stimmen für E3 nennen den breiten, weich auslaufenden
Flachwasser-Saum der Referenz). Die Bewerter widersprechen sich; die Küste
bleibt, wie sie ist.

## Fels als Geometrie (Branch `t3/rock-crag-geometry`, 2026-12-21)

Befund des Art Directors auf E3: Wände sind „riesige glatte Laken, bemalt
mit Bänken und Blöcken", Gipfel glatte Kegel (Hexenhüte), Grate glatte
Messerschneiden; keine Pfeiler, Couloirs mit Schatten, Felsköpfe,
bewachsene Absätze oder Schuttkegel. Nachgereicht (Bewerter E3 gegen E1,
nah): das Raster aus Bänken und je Bank versetzten Kluftblöcken liest sich
aus der Nähe als Mauerwerk.

Gemessen, woran es lag:

- **Die Form fehlte in der Verfeinerung, nicht in der Darstellung.** Das
  Netz liest die feine Fläche bei Dichte 4 auf Mip 0, Steigung und
  Rinne/Rippe kommen je Pixel aus der Backtextur, der Sonnenschatten
  (`SunBake`) aus derselben Verschiebung. Aber die Verfeinerung band ihre
  Abweichung mit der weichen Schranke (tanh, 0,30 WE nach unten, 0,20 nach
  oben): ein Pfeiler, der 30 m vor der Wand steht, ist bei Gefälle 1,5 schon
  45 m Höhe, die Schranke drückte ihn platt.
- **Die Sim-Wände sind flacher, als sie aussehen.** Gefälle der geglätteten
  Sim-Fläche über Land: p50 0,47, p75 0,90, p90 1,46, p99 2,84. Eine
  Wandschwelle ab 0,8 ließ die meisten Wände ohne Stufen (jetzt Rampe
  0,45 bis 1,1, `crag_wall_lo`/`crag_wall_hi`), und die sichtbare
  Neigung (`world_slope`) lag an Wänden nirgends unter 0,85: keine Fläche,
  auf der Bewuchs oder Schnee liegen bleibt (Debug-Bild der Neigung).

Umbau: ein eigener Kanal der Verfeinerung, die **Felsform**, vier
Compute-Pässe in `game/shaders/amplify/` (`RS_CRAGS=0` setzt ihre Stärke auf
null und zeigt E3, A/B im selben Build):

1. `crag_dir.glsl` (n²): Gefälle und Wölbung der Sim-Fläche.
2. `crag_noise.glsl` (2n², einmal je Welt): Schwäche des Gesteins aus
   Hauptklüften (240 m, `GEO_MAJOR`), Pfeilerklüften (90 m) und Bändern.
3. `crag_lic.glsl` (2n²): Linienintegral der Schwäche entlang der Falllinie
   (32 Schritte je Richtung): Rinnen laufen die ganze Wand hinab statt als
   Flecken; dazu „oberhalb liegt Wand" für den Wandfuß.
4. `crag_form.glsl` (4n² = 2880²): Rinnen und Pfeiler als waagrechter
   Rückversatz mal Gefälle (harte Pakete tiefer); Stufen je Schichtpaket der
   gemeinsamen Gesteinsgeometrie, weiche Pakete als Absatz (Neigung dort
   5 % der Wand, die vorhandene Absatz-Regel des Terrain-Shaders begrünt
   sie unter der Waldgrenze, darüber bleibt Schnee); Pfeilerblöcke je Paket;
   Schuttkegel unter Rinnen, Mulden unter Pfeilern; Felsköpfe und Zacken
   (Voronoi-Kegel mit Scharten) auf konvexen Graten mit steilen Flanken.
   Jeder Baustein ist für sich nullmittelnd, das Ganze weich gedeckelt
   (±1,6 WE).

Bindung: `mean.glsl` zählt die Felsform in einen zweiten Kanal des
Zellmittels, `mean_solve.glsl` glättet beide im selben Fenster,
`bind.glsl` zieht das Mittel ab und addiert die Form NACH der weichen
Schranke (linear, Deckel nur als Sicherung), danach Schutzmaske,
Küstensaum und Wasserspiegel wie bisher. `encode.glsl` nimmt Rinne/Rippe
aus der Krümmung der Felsform, der Schutt geht in die Karte. Mit Felsform
entfallen Stufen und Pfeiler-Rückversatz von `rock_geo_form`.

Zwei Fehlversuche auf dem Weg, beide an `tests/amplify.gd` (Mittel über
freiem Land höchstens 0,003 WE):

- Ein eigenes, doppelt so breites Fenster für das Mittel der Felsform
  (damit es die Pfeiler nicht abträgt) und rein aufgeschüttete
  Schuttkegel: 0,0050 WE. Die Kegel lagen am Wandfuß neben der Schutzmaske
  der Täler, das breite Fenster trug ihr Mittel ins freie Land. Nullmittelnde
  Bausteine plus das gewöhnliche Fenster: 0,0024 WE, im Bild kein
  Unterschied (Vergleich Fensterbreite 2,0 gegen 1,0); das eigene Fenster
  ist entfernt.
- Der harte Deckel erst in `bind.glsl` schnitt tiefe Rinnen ab; er sitzt
  jetzt weich vor dem Mittel.

Wandbild (`terrain.gdshader` `rock_wall`, nur mit Felsform, Uniform
`rock_crags`, das `Main.gd` aus `crag_gain` setzt): gegen das Mauerwerk
Bänke ungleich mächtig (0,6- bis 3-fach) mit wandernden, unterbrochenen
Fugen, Klüfte durch ein ganzes Paket (nicht im Verband), Bänke voll nur in
der Steilstufe eines Pakets, an derselben Stelle wie die Stufe der
Felsform, sonst halb, auf Rücken und Platten schwach. Die Sim-Höhe dafür
kommt aus `material_pos` (ohne Dachanhebung), nicht aus einem zweiten
`hscale`-Produkt (Wächter `testHeightScaleIsTheSameInEveryLayer`).

Zwei Zwischenstände nach dem ersten Urteil von deepseek (s. u.), der die
neuen Wände „vertikal verschmiert wie Knete" nannte und an E3 die
„klaren horizontalen Gesteinsschichten" lobte: Rinnen je Paket
unterschiedlich tief (c5) änderte im Bild nichts und ist verworfen; die
Bänke außerhalb der Stufen von 0,12 auf 0,55 Sichtbarkeit (c6) bringen
einen Teil der waagrechten Gliederung zurück, ohne Verband (deepseek über
opencode, je unvollständig: c4 A 4 / B 1 / gleich 2, c6 A 1 / B 5 /
gleich 5). c6 ist der Endstand.

Kacheln: die Schürze (`TILE_SKIRT_DEPTH`) von 0,6 auf 0,8 WE; gemessen
weichen benachbarte Mip-Stufen der Verschiebung an Kachelgrenzen höchstens
0,36 (0|1) bzw. 0,46 WE (1|2) ab, über zwei Stufen 0,62 WE.

Messung (M4 Max, 3456×2104, `balanced` 0,67, `RS_EXPERIMENT=1`; E3 =
`RS_CRAGS=0` aus demselben Build bzw. für die Bildzeit die Kopie von
`defe2d1f`):

Bildzeit, interleaved, `scripts/timelapse-timing.sh`, je 3 Läufe,
Flusstal-Bühne im Zeitraffer (Stand `1862f159`; c6 ändert nur eine
Konstante im Shader):

| Stand | Mittel | p95 | p99 | Max | > 33,3 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| E3 | 18,8 ms | 22,1 ms | 25,5 ms | 29,1 ms | 0 |
| Felsform | 19,5 ms | 23,2 ms | 27,9 ms | 31,1 ms | 0 |

(Median der drei Läufe, Max das größte.)

Die vier Compute-Pässe laufen nur je Gelände-Update mit der übrigen
Verfeinerung; zusammen mit dem Wandbild im Terrain-Shader steigt die
Bildzeit um 0,7 ms im Mittel und 1,1 ms p95, im Budget (+5 ms).

Flimmern (`scripts/look/zeitraffer-video.sh`, 20 s, `flimmern.py`,
Änderung fein Mittel / Anteil > 8/255, dazu das Niveau der Feinstruktur):

| Ansicht | E3 Niveau | E3 fein / > 8/255 | neu Niveau | neu fein / > 8/255 |
| --- | ---: | ---: | ---: | ---: |
| Tal | 15,63 | 2,02 / 3,53 % | 16,12 | 2,04 / 3,63 % |
| Nah | 14,69 | 1,88 / 3,18 % | 14,74 | 1,88 / 3,17 % |

Im Tal steigt die Änderung um 1 %, die Feinstruktur selbst um 3 %: je
Struktur nicht unruhiger. Die grobe Änderung sinkt leicht (0,67 → 0,65).

Bewerter (`scripts/look/judge.sh`, 10 je Ansicht, A = E3, B = Felsform,
Aufnahmen `scripts/look/shots.sh`, Bedingungen gleich):

| Stand, Bewerter | Diorama A/B/gleich | Tal A/B/gleich | Nah A/B/gleich |
| --- | --- | --- | --- |
| c4, Fable | 0 / 10 / 0 | 0 / 10 / 0 | 0 / 10 / 0 |
| c4, deepseek über opencode (7 von 30) | 1 / 1 / 1 | 2 / 0 / 1 | 1 / 0 / 0 |
| c6, Fable | 0 / 10 / 0 | 0 / 10 / 0 | 2 / 8 / 0 |
| c6, deepseek über opencode (11 von 30) | 0 / 2 / 4 | 1 / 0 / 0 | 0 / 3 / 1 |
| c6, `sipgate` (direkt, 1536 px) | 0 / 0 / 10 | 0 / 0 / 10 | 0 / 2 / 8 |
| c6, `sipgate`, Ausschnitt Tal-Wände (Diagnose) | | 4 / 2 / 4 | |

Fable sieht den Sprung in jeder Ansicht („vertikal zerklüfteter Fels mit
Rinnen und Graten" gegen „gleichmäßig gebänderte Wände"). DeepSeek V4.1
Flash über `sipgate` (`judge.sh` des Orchestrator-Stands) sieht im ganzen
Bild keinen Unterschied: der Fels füllt im Tal und
im Diorama nur das obere Drittel, die Begründungen sprechen fast nur über
Wasser, Küste und Wald. Im Ausschnitt der Wände (`LOOK_AUSSCHNITT=tal:0.33,0.05,1.0,0.5`)
zieht er E3 vor, mit derselben Begründung wie deepseek an c4: die neue
Wand „senkrecht verschmiert wie Knetmasse", E3 „gegliederte Felsbänder".
Ein klarer Sprung nach DeepSeek ist das nicht. Die Läufe
über opencode fielen zu zwei Dritteln aus (2048-px-Bilder, „500 ext_proc
failed"); der direkte Bewerter `sipgate` lieferte alle 30.

Tests: `tests/amplify.gd` und `tests/sun_bake.gd` mit Fenster grün (Mittel
über freiem Land 0,00244 WE, Schranke 0,003; strenges Zellmittel p99
0,00244, größte 0,0269 < 0,03), `relief.gd`, `terrain_tiles.gd`,
`smoke.gd`, `canopy.gd` headless grün, SimCore-Pflichtsuite 746 Tests,
0 Fehler (85 Mess-Läufe übersprungen). Unter `SimCore/Sources` nichts
geändert, die Sim bleibt bit-gleich.

Offen:

- Die Himmelskarte (`SkyBake.gd`, 720², nur Sim-Höhe) kennt die Felsform
  nicht: Couloirs bekommen kein zusätzliches Himmelslicht-Defizit, nur den
  Sonnenschatten aus `SunBake` und die Krümmung aus der Backtextur.
- Schuttkegel unter den Rinnen sind im Bild kaum zu sehen (nullmittelnd,
  auf dem 4-m-Texel flach). Nächster Versuch: die Schutt-Karte im
  Terrain-Shader heller färben, statt die Kegel höher zu machen.
- Einige große Monolithwände bleiben aus dem Diorama glatt; Ursache nicht
  untersucht (Verdacht: weicher Deckel ±1,6 WE bzw. `crag_slope_cap`).
- Die Form ist auf dem 3,9-m-Texel gerundet; scharfe Kanten unter ~10 m
  zeichnet nur der Shader.
- Bewaldete Hänge mit Gefälle 0,45–1,1 bekommen Stufen und Absätze; unter
  dem Wald fällt das nicht auf, auf Grashängen könnte es zu viel sein.
- Die Bewerter sind sich uneinig (s. Tabelle): Fable lobt Pfeiler und
  Rinnen, DeepSeek liest dieselben Rinnen als senkrecht verschmiert und
  bevorzugt die waagrechte Schichtung von E3. Wahrscheinliche Quelle ist
  das Linienintegral entlang der Falllinie (`crag_lic.glsl`, 32 Schritte):
  es zieht jede Schwäche zu einem langen, gleichmäßigen Streifen. Nächster
  Versuch: Rinnen je Schichtpaket abbrechen und versetzen (kürzeres
  Integral, Kante an der Stufe), damit sie aussehen wie Kamine zwischen
  Bänken statt wie Kratzer über die ganze Wand. Nicht mehr gemessen, weil
  die GPU zum Schluss für den Eigner gesperrt war.

## Experiment „Wald" (`RS_EXPERIMENT=1`, Branch `t3/forest-canopy-render`, 2026-12-21)

**Seit dem Urteil des Eigners Standard** (2026-12-21, Vorher/Nachher in voller
Auflösung: „viel detaillierter, die alte kannst du wegschmeißen"). Der
Schalter ist entfernt, ebenso der alte Laubbaum der Nahsicht
(`TreeMesh.build_broadleaf`, Büschel-Verschiebung in `tree.gdshader`). Die
Bewerter sahen den Unterschied auf 2048 px kaum (Fable nah 4:0, sipgate 30
GLEICH); unten der Stand als Experiment.

Befund auf E3 aus der Nahansicht: der Wald wirkt wie Spielzeug. Laubkronen
sind glatte Kugeln mit Kugel-Schattierung und harter Silhouette, ähnlich
groß, stehen vereinzelt auf hellem Rasen; Gold-Laubbäume sind gelbe Kleckse.
Ein Wald aus rund 2 km Höhe ist ein Kronendach aus Blattbüscheln mit dunklen
Lücken, ausgefranstem Umriss und viel Tonvariation.

Ohne den Schalter rendert alles wie E3 (Aufnahmen vor und nach dem Umbau:
diorama 0,13, tal 0,23, nah 0,11 von 255 mittlere Abweichung; zwei Läufe
desselben Stands liegen bei 0,3 bis 0,4). `SimCore/` und `Extension/` sind
unverändert, `simperf --hash` damit auch.

Was ersetzt ist (nur mit RenderingDevice, wie die Einzelbäume selbst):

| E3 | Experiment | Warum |
| --- | --- | --- |
| Nahe Laubkrone: 9 Ikosaeder-Ballen, glatte Normalen zur Kronenmitte (`TreeMesh.build_broadleaf`) | 64 Laubbüschel als Scheiben zur Kamera (`TreeMesh.build_broadleaf_clumps`, `shaders/tree_wood.gdshader`), je Baum verwackelt, gestreut, einzelne fehlen | Die Krone war eine Kugel mit einem Verlauf. Büschel haben je eine Licht- und Schattenseite, dazwischen sieht man in die Krone. Die Scheiben liegen alle parallel zur Bildebene, schneiden sich also nie. |
| Harte Silhouette | Büschel aus Kern und sechs Blattballen, Rand mit Rauschen in Blattgröße ausgefranst (Alpha-Schnitt) | Kein glatter Umriss mehr, auch nicht am Kronenrand. |
| Gold-Laubbäume als gelbe Bälle | Gold als Stich ins Laub (`mix` 0,75 zum Grün), Anteil × 0,8; Ton je Baum zwischen Gelb- und Blaugrün, je Krone ± 13 %, je Büschel gestreut | Die Bewerter wollten Herbsttupfer behalten, aber keine Kleckse. |
| Bestand: Maske plus lichte Stellen auf ein Fünftel | Horste: wo die Waldmaske nur mittel trägt, öffnen sich Wiesen (~40 m) ganz, dazwischen schließt der Bestand (Kronen ×1,06); der volle Wald bleibt geschlossen | Mit gleichmäßig verbreiterten Kronen las der Bewerter „gleichförmigen Klumpenteppich". |
| Nadelbäume einzeln nach Zufall | in Gruppen (~40 m): Rauschen verschiebt den Zufall symmetrisch, der Anteil bleibt | Vorbild f: Nadelholz in dunklen Gruppen. |
| Höhe und Breite gekoppelt | Höhe (0,50 … 1,18) und Kronenbreite (0,78 … 1,32) streuen unabhängig | Ähnliche Größen verrieten das Raster. |
| Waldboden ×(0,50; 0,60; 0,44) nach Bestandsdichte | derselbe Faktor dunkler (0,42; 0,50; 0,34), folgt den Horsten (`tree_wood` in `terrain.gdshader`) | Lücken zwischen den Kronen liegen im Schatten des Dachs, die Wiesen dazwischen bleiben hell. |

Nadelbäume, ferne Mischform (ab `LOD_DIST`) und die Schattenkarte zeichnen
weiter mit `tree.gdshader`; der Alpha-Schnitt kostet nur dort, wo er wirkt.
Das Kartensymbol bleibt: der frühere Versuch mit maßstäblichen Bäumen
(`t3/rethink-forest-ground`) verlor die Totale 0:10, weil der Bewerter dort
erkennbare Baumgruppen belohnt. Die Totale ändert sich hier fast nicht (alle
Bäume dort sind fern), das Tal nur im nahen Band.

![E3 gegen Wald, Nahansicht: links Kronen in voller Auflösung, rechts Bestand in Bewerter-Auflösung](img/wald-e3-ab.jpg)

### Verlauf und Bewerter

Basis E3 (`q-e3c`), je Ansicht zehn Urteile, Reihenfolge ausgeglichen,
`LOOK_HAUPT=irgendeine`. A = E3, B = Wald.

| Stand | Bewerter | diorama A/B/gleich | tal A/B/gleich | nah A/B/gleich |
| --- | --- | --- | --- | --- |
| w4: Büschel als Scheiben, Kronen ×1,32, Boden dunkel | Fable | 0/0/10 | 3/3/4 | 5/5/0 |
| w7: Horste, Nadelgruppen, Gold zurück, Kronen ×1,10 | Fable | 0/0/10 | 2/5/3 | 4/6/0 |
| w9: Kronen so groß wie E3, Anteil Nadelholz gehalten, Boden heller | Fable | 0/0/10 | 0/0/10 | 0/5/5 |
| w9 | sipgate | 0/0/10 | 1/0/9 | 1/0/9 |
| w10 (Endstand: Nadelbäume wieder mit `tree.gdshader`, Büschel günstiger) | Fable | 0/0/10 | 0/0/10 | 0/4/6 |
| w10 | sipgate | 0/0/10 | 0/0/10 | 0/0/10 |

Fable wählt bei knappen Paaren fast immer das zweite Bild. In w4 und w7
stimmte es 10-mal bzw. 9-mal für die Position Y, die Begründungen kehrten
sich mit der Reihenfolge um. Gegen den neuen Wald hieß es „dichter,
gleichförmiger dunkelgrüner Klumpenteppich, der die Wiesen zudeckt", für
ihn „geschlossene Waldflächen mit klar abgesetzten Lichtungen". In w9
stimmte Fable nie mehr für E3: stand der neue Wald an zweiter Stelle,
gewann er (5-mal, „Gruppen mit offenen Wiesen statt gleichmäßig dichtem
Baumteppich"), stand er an erster, hieß es GLEICH. Im Endstand w10 gleich:
vier Stimmen für den Wald, keine für E3; jetzt heißt E3 dort „dichter,
gleichförmiger Teppich aus runden Kronen". sipgate sieht kaum einen
Unterschied (w10: 30-mal GLEICH); seine zwei Stimmen für E3 in w9 nennen
„herbstliche Gelbtöne und Lichtungen" (nah) und eine „gleichförmig dunkle
Nadelteppich-Fläche" im Tal (die Nadelgruppen).

Lehre: Die Bewerter sehen 2048 px breite Bilder; die Büschelstruktur der
Kronen ist dort zwei bis vier Bildpunkte groß und geht in die Urteile nicht
ein. Sie entscheiden nach dem Bestandsbild (Gruppen, Lichtungen,
Nadelholz, Herbsttupfer). Breitere Kronen und ein dunkler Boden lesen sich
dort als Teppich, auch wenn sie aus der Nähe echter wirken.

### Bildzeit

Zeitraffer, `scripts/timelapse-timing.sh` je Lauf über
`look-tools/shots-locked.sh`, abwechselnd ohne und mit Schalter (A B, B A,
A B), 3456×2104 maximiert, `balanced` 0,67 MetalFX, M4 Max, kein fremdes
Godot im Lauf, Median über 3 Läufe (Mittel / p95 / p99 / Bilder über
33,3 ms von rund 500):

| Kamera | ohne Schalter | mit Schalter |
| --- | --- | --- |
| `detail` (Standard des Skripts, Abstand 42) | 18,8 / 22,0 / 25,8 ms / 0 | 18,8 / 22,1 / 25,6 ms / 0 |
| `nah` (`17,10;16;0;0,55`, wie die Aufnahme) | 26,6 / 32,0 / 34,7 ms / 7 | 28,1 / 33,5 / 37,4 ms / 20 |

In der Nahansicht kostet der Wald +1,5 ms im Mittel und im p95; dort liegt
schon E3 knapp unter dem Budget, mit Schalter 0,2 ms darüber. Im Standard-
Messpunkt (die meisten Bäume jenseits von `LOD_DIST`) kostet er nichts.
Verlauf: Mit der Zellstruktur (Worley, 27 Zellen) auch auf Nadelbäumen und
ferner Mischform und einem Material mit Alpha-Schnitt für alle Listen (w9)
waren es in `nah` 27,7 / 32,7 gegen 32,9 / 38,1 ms (+5,2 / +5,4), im
`detail` +1,8 / +1,9. Erst die Beschränkung auf die nahen Laubbäume und
2D- statt 3D-Rauschen brachten den Endstand.

### Offen

- Ziel 30:0 nicht erreicht. Die Nahansicht gewinnt bei Fable ohne
  Gegenstimme (0:4, 6 GLEICH), sipgate sieht keinen Unterschied.
- Bildzeit in `nah` p95 33,5 ms, 0,2 ms über dem Budget (E3 dort 32,0).
  Nächste Hebel: weniger Büschel je Krone (64), Büschel unter ~2 px
  Durchmesser ohne Alpha-Schnitt.
- Die Büschel sind aus der Nähe (Kamera unter ~10 Welteinheiten) flache
  Scheiben ohne Tiefe in sich; der Schnitt mit dem Gelände an Hängen ist
  gerade (Scheibe statt Krone).
- Nadelbäume sind unverändert (Drehkörper mit Sternetagen); sie lesen sich
  gut, haben aber keine eigene Büschelstruktur.
- Die Kronen werfen weiter den Schatten der groben Mischform, nicht ihrer
  Büschel.
- Die Ränder der Büschel sind alpha-geschnitten ohne Kantenglättung
  (`alpha_to_coverage` nicht versucht); im Zeitraffer und bei Kamerafahrt
  ungeprüft.
- Werte stehen als Konstanten in `TreeMesh.gd`, `tree_wood.gdshader` und
  den `wood`-Zweigen von `tree_place.glsl`, nicht im Kalibrier-Register.

## Wolken und offenes Meer (Branch `t3/clouds-open-sea`, 2026-12-21)

**Seit dem Urteil des Eigners Standard** (2026-12-21, Vorher/Nachher in voller
Auflösung: „die neuen Wolken sind besser"). `RS_SKYSEA=0` nimmt Wolken und
Meer von E3 (A/B im selben Build). Die Bewerter rechneten Wolken laut ihrer
Vorgabe heraus; unten der Stand als Schalter.

Befund auf E3 (`d2fa2888`): In der Totalen lagen die Kumuli als glatte,
runde Watte-Tupfen über dem Meer, alle ähnlich groß, ohne Fransen und ohne
Binnenstruktur; ihre Schatten sah man kaum, die Wolken wirkten aufgeklebt.
Das offene Meer trug bis zum Horizont dasselbe feine Rippelmuster in einer
Richtung. Nur Darstellung: `SimCore/` und `Extension/` unberührt, Küste
(Brandung, Flachwasser, Schaum) unverändert.

**Schalter `RS_SKYSEA=1`** (`Lighting.skysea()`): Die Totale gewinnt nach
der Regel nicht klar (s. Bewerter), deshalb bleibt E3 Standard und rendert
ohne den Schalter unverändert (Aufnahmen gegen `q-e3c`: im Rauschen der
Wellenanimation, dasselbe Ortsmuster wie zwei E3-Läufe untereinander). Mit
dem Schalter laufen `shaders/air/pass_skysea.glsl` und
`cloud_map_skysea.glsl` statt `pass.glsl` und `cloud_map.glsl`, die Werte
`SKYSEA_*` in `Lighting.gd`, der zweite Zweig von `air_cloud_lit`
(`air_cloud_v2`) und das offene Meer (`sea_open_enabled` in
`ocean_coast.gdshaderinc`). Ohne RenderingDevice bleibt alles wie bisher.

![links E3, rechts RS_SKYSEA=1: Totale oben, Meer der Nahansicht unten](img/wolken-meer.jpg)

**Wolken** (`shaders/air/cloud_map_skysea.glsl`,
`shaders/air/pass_skysea.glsl`, `shaders/air_cloud_cover.gdshaderinc`,
`SKYSEA_CLOUD_*` in `Lighting.gd`):

| Ursache in E3 | Jetzt |
| --- | --- |
| Die Wolkenkarte war Zellrauschen EINER Zellgröße (ein Zweiunddreißigstel der Kachel): jede Wolke ein Tupfen gleicher Größe. | Ein grobes, verzogenes Wertrauschen (fünf Oktaven) entscheidet Lage und Größe: geschwellt ergibt es Felder von wenigen Zellen bis zu Haufen über einige Kilometer, dazwischen Fetzen. Zellrauschen in vier Oktaven frisst nur den Rand an (Perlin-Worley). Karte 2048² über 480 Einheiten, zwei Kanäle (Deckung, Zellen der Türme), längs gestreckt und in den Wind gedreht (`AIR_CLOUD_AXIS`, Wolkenstraßen). |
| Dichte 0,6 je Einheit, die Deckung blendete über ein Viertel ihres Bereichs ein: halb durchsichtige Watte mit weichem Rand. | Dichte 3 (Kumulus ist nach wenigen Dutzend Metern undurchsichtig). Die Form ist ein Abstand: wie tief ein Punkt unter Kuppe, über Basis und im Grundriss steckt. Ein 3D-Rauschen (128³, R Quellkuppen, G Fransen) frisst ihn nur nach innen an; flache Basis, eingezogen, darüber wölben sich die Flanken vor. Die Kuppe steigt mit der Deckung steil an, die Zellen heben einzelne Türme. |
| Licht nur aus der groben Form: keine Kuppe beschattete die nächste. | Fünf Abgriffe zur Sonne, die ersten zwei mit Detail (Blumenkohl), Beer plus zwei flachere Oktaven für die Mehrfachstreuung; Himmelslicht von oben, die Basis sieht das dunkle Meer; Wolken im Bergschatten bekommen keine Sonne. |
| Schatten aus einer groben Mip-Stufe, nur das Sonnenlicht; auf dem Meer trägt die Himmelsspiegelung das Bild. | Schatten folgt dem Körper (feinere Mip-Stufe, beginnt erst bei etwas Deckung), nimmt auf Wasser auch einen Teil der Spiegelung (`SKYSEA_CLOUD_SHADOW_SKY` 0,45), und die Luft unter der Wolke streut weniger Sonne (`cloud_shadow` im Luft-Pass, ein Drittel der Stärke). |

Dazu drei Regeln, die mit dichten Wolken nötig wurden: Wo das Gelände bis
an die Wolkenbasis reicht (Schattenhöhe von SunBake, über 8 Einheiten
gemittelt), löst sich die Wolke samt Schatten auf; sonst klebten weiße
Keile an den Hängen. Das Inselinnere bleibt frei (`SKYSEA_CLOUD_KEEP` 0).
Wolken näher als 18 bis 45 Einheiten an der Kamera blenden aus, ihr
Schatten mit (`AIR_CLOUD_NEAR`); die Tal-Kamera steht in der Wolkenschicht,
dort stand eine Wand aus Watte vor der Küste, und ein Schatten ohne
sichtbare Wolke las sich als Schmutz.

**Offenes Meer** (`shaders/ocean_coast.gdshaderinc`, alles mit `open_w`
erst ab 2,5 bis 6 Einheiten vor der Küste):

- Windfeld: Felder von einigen Kilometern plus Böenflecken, die mit dem
  Wind ziehen. Die Stärke der Riffel folgt ihm (0,65 bis 1,3), dazu schmale,
  gewundene Slicks (Isolinien eines verzogenen Rauschens) und eine leicht
  windabhängige Rauheit. Streifend bleibt die glatte Rauheit, dort trägt die
  helle Spiegelung den Dunst am Horizont.
- Schaumkronen: je Zelle eines Rasters längs des Winds höchstens eine,
  quer zum Wind gestreckt, viele kleine und wenige große, mit Lebenszyklus
  (bricht auf, dünnt aus, taucht woanders auf). Unter einem Pixel bleibt
  sie 0,9 Pixel groß und wird blasser; liegen mehrere Zellen in einem
  Pixel, blendet sie aus (sonst Schneegestöber am Horizont). Aus der Nähe
  frisst Rauschen den Umriss an, hinter dem Kamm zieht ein Streifen.
- Spiegelung der offenen See etwas schwächer (F0 0,026 statt 0,04), zum
  Horizont voller Glanz: dunkleres Blau ohne Kante am Horizont.

Verworfen: physikalische Rauheit nach Cox und Munk (GGX-Alpha 0,2 bis 0,3
gegen 0,02 der Windsee). Das Meer wurde dunkler, aber die Riffel
verschwanden, Flauten standen als „ölige Schlieren" im Bild, und im Tal
entstand eine harte dunkle Horizontkante (Runde 1). Ebenso verworfen:
weniger Glanz bei Wind (Abschattung der Facetten, f90 0,45 bis 0,8, Runden 3
und 4). Die Windfelder lasen sich als große, verwaschene Hell-Dunkel-Zonen.

**Bewerter** (`scripts/look/judge.sh`, `LOOK_HAUPT=irgendeine`, A = E3
`q-e3c`, B = neu; je Zeile A : B : GLEICH):

| Runde | Stand | Bewerter | Totale | Tal | Nah | Regel |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `ff43368c` | Fable | 5 : 5 : 0 | 8 : 2 : 0 | 5 : 5 : 0 | verwerfen |
| 2 | `4c0de600` | Fable | 0 : 5 : 5 | 0 : 0 : 10 | 0 : 0 : 10 | B behalten |
| 3 | `fc48356a` | Fable | 3 : 5 : 2 | 0 : 0 : 10 | 0 : 3 : 7 | verwerfen |
| 3 | `fc48356a` | sipgate | 0 : 0 : 10 | 0 : 0 : 10 | 0 : 0 : 10 | verwerfen |
| 4 | `517eed67` | Fable | 3 : 4 : 3 | 0 : 0 : 10 | 0 : 0 : 10 | verwerfen |
| 4 | `517eed67` | sipgate | 0 : 0 : 10 | 1 : 0 : 9 | 0 : 0 : 10 | verwerfen |
| 5 | `1da25f02` | Fable (4 je Ansicht) | 0 : 0 : 4 | 0 : 0 : 4 | 0 : 0 : 4 | verwerfen |
| 5 | `1da25f02` | sipgate | 0 : 0 : 10 | 0 : 1 : 9 | 0 : 0 : 10 | verwerfen |

Runde 5 ist der Endstand (mit dem Schalter, Aufnahmen bit-nah gleich); sie
ist als Kurzprüfung über das Budget von drei Runden hinaus gelaufen, weil
Runde 4 den Grund der Gegenstimmen eingegrenzt hatte. In Runde 5 rechnet
Fable alle vier Totalen als „Wolkenpositionen" heraus.

Die Bewerter-Vorgabe sagt „Bewerte nicht … Wolkenpositionen". Beide
Bewerter rechnen damit fast jeden Wolkenunterschied heraus („Das sind
Wolkenpositionen, die nicht bewertet werden sollen"), sipgate ausnahmslos.
Was zählt, ist das Meer. Für neu sprechen bei Fable das dunklere,
tiefere Blau, die Schaumkronen, „voluminöse, plastische Wolken mit
Schlagschatten" und die Tiefenstaffelung; gegen neu sprachen
nacheinander: großflächige ölige Schlieren statt Riffeln und eine harte
dunkle Horizontkante (Runde 1), ein schwerer Schatten auf der Landzunge im
Tal von einer ausgeblendeten Nahwolke (Runde 1), große verwaschene dunkle
Flecken (Runden 3 und 4), im Tal „helle Sprenkel" (sipgate, Runde 4).
Das Ziel 30 : 0 ist nicht erreicht.

**Bildzeit** (`scripts/timelapse-timing.sh`, interleaved, je 3 Läufe,
M4 Max, 3456×2104 maximiert, `balanced` 0,67 MetalFX, Median über die
Läufe):

| Kamera | Stand | Mittel | p95 | p99 | Max | > 33,3 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Detail (Standard) | E3 | 18,8 ms | 21,8 ms | 25,7 ms | 30,0 ms | 0 |
| Detail (Standard) | neu | 20,1 ms | 23,9 ms | 27,5 ms | 31,4 ms | 0 |
| Totale `0,0;150;0,7;0,6` | E3 | 16,3 ms | 19,1 ms | 23,1 ms | 26,5 ms | 0 |
| Totale `0,0;150;0,7;0,6` | neu | 18,1 ms | 20,7 ms | 25,5 ms | 28,4 ms | 0 |

Gemessen mit den neuen Wolken als Standard (Stand `517eed67`/`1da25f02`,
dazwischen nur die Spiegelung der See); eine erste Messung (`98b5ac4c`)
ergab dieselben Zahlen auf 0,2 ms. Mehrkosten +1,3 bis +1,9 ms im Mittel,
+1,6 bis +2,1 ms p95; das Budget (p95 ≤ 33,3 ms) bleibt weit.

Die Wolken kosten vor allem dort, wo Strahlen lange in der Schicht laufen
(dichtere Abgriffe, Bodenprüfung je Abgriff); `AIR_CLOUD_STEPS` 192 statt
160, damit die Wolkenbank am Horizont des Tals erreicht wird.

**Ruhe im Zeitraffer** (`scripts/look/zeitraffer-video.sh`, 20 s, 60 J./s,
`flimmern.py`; Feinstruktur Mittel / Anteil > 8/255):

| Ansicht | E3 | neu |
| --- | --- | --- |
| Totale | 1,384 / 1,60 % | 1,385 / 1,62 % |
| Tal | 1,993 / 3,45 % | 2,060 / 3,66 % |

Eine erste Aufnahme (`98b5ac4c`/`fc48356a`) ergab Tal 2,015 gegen 2,028:
der Unterschied im Tal liegt im Bereich zweier Läufe.

Über dem Messfenster (obere 16 % des Bilds, dort liegen die Wolken der
Totalen) ändert sich das Bild von Bild zu Bild im Mittel um 0,67 statt
0,30 (von 255), im ungünstigsten Bild um 1,11 statt 0,67: die größeren,
kontrastreicheren Wolken driften, die Spitze liegt nicht höher über dem
Mittel als bei E3 (kein Springen). Tal 0,27 gegen 0,25.

**Prüfungen:** SimCore-Pflichtsuite grün (746 Tests, 0 Fehler, Stand
`e472a87d`). Godot headless `smoke`, `water_uniforms`, `water_geometry`,
`lighting` grün, mit Fenster `sun_bake` und `amplify` mit und ohne
Schalter grün. Die vier verdeckten
Prüfwelten (`LOOK_SATZ=matrix`) sind aufgenommen und angesehen, nicht
bewertet: Kumuli mit Schatten über dem Meer, Inseln frei, keine Fehler.

**Offen:**

- Die Bewerter-Vorgabe lässt Wolken kaum zählen; ob die Wolken Standard
  werden, muss der Eigner entscheiden (Bild oben, Schalter `RS_SKYSEA=1`).
- Die Tiefenschärfe liest weiter die Tiefe hinter der Wolke: Wolken vor
  fernem Meer oder vor Bergen werden mit dem Hintergrund unscharf.
- Eine Kamera in der Wolkenschicht durchfliegt keine Wolke, nahe Wolken
  blenden aus.
- Schaumkronen sind aus mittlerer Entfernung gleich große helle Punkte;
  sipgate las sie im Tal einmal als „Sprenkel".
- Über dem Inselinneren keine Wolken und damit keine Wolkenschatten auf
  dem Bergland.
- Alle Werte sind Konstanten (`AIR_CLOUD_*` in `Lighting.gd`, Shader-
  Konstanten in `pass.glsl` und `ocean_coast.gdshaderinc`), nicht im
  Kalibrier-Register; `RS_LOOK_SET` kennt `air_cloud_edge`,
  `air_cloud_billow`, `air_cloud_wisp`, `air_cloud_shadow`,
  `air_cloud_density`.

## Experiment „Wiese und Boden" (`RS_EXPERIMENT=1`, Branch `t3/experiment-wiese-boden`, 2026-12-21)

**Seit dem Urteil des Eigners Standard** (2026-12-21). Erste Fassung: „sieht
überall besser aus als im Tal, das Muster wiederholt sich zu oft". Ursache:
die Variante las den Wiesen-Scan in einer Lage mit verstärktem Kontrast;
seit `b93cd84b` mischt sie zwei gedrehte Lagen wie der Standardweg, Kontrast
0,9 statt 1,15 (`img`: `.tools/look/boden-vergleich/4-talboden-kachel-fix.jpg`).
Danach: „sieht jetzt viel besser aus". `RS_GROUND=0` nimmt die Wiese davor.

Befund auf dem Standard (`e6`, Wald, Fels, Küste, Wolken und Meer aus
#341): Wiesen und Talböden außerhalb des Waldes sind eine gleichmäßige,
satt gelbgrüne Fläche. Sie entsteht aus dem Wiesen-Scan (15 m echt, auf 50
und 190 m gestreckt) mal einer starken Tönung (`vec3(0.50, 1.0, 0.24)`,
Blau fast null) und liest sich aus der Nähe wie Filz: überall derselbe Ton,
dasselbe gestreckte Korn. Gemessen (sRGB, sonnige Wiese der Nahansicht):
Sättigung 0,68 bis 0,81, im Zielbild f 0,40 bis 0,48 bei weiterer
Helligkeitsspreizung.

Die Variante kompiliert nur mit `#define GROUND_V2`, den `Main.terrain_shader()` bei
`RS_EXPERIMENT=1` vor die Quelle von `terrain.gdshader` stellt (wie die
Flusstal-Studie). Der Standard-Shader bleibt damit Zeichen für Zeichen
gleich, auch im Registerdruck. Nur mit RenderingDevice (die Rauschkarte ist
ein Compute-Pass). `SimCore/` und `Extension/` sind unberührt.

Was ersetzt ist (`shaders/ground_cover.gdshaderinc`):

| Standard | Experiment | Warum |
| --- | --- | --- |
| Wiese = Scan × eine Tönung nach „Trockenheit" (gleitend) | Bestände mit scharfen Grenzen: Trockenrasen, Fettwiese in drei Spielarten (bläulich, frisch, kräuterreich), Feuchtwiese, Ried; im oberen Band alpiner Rasen und Zwergstrauchheide; selten offener Boden | Ein Flickenteppich statt einer Fläche. Die Feuchtezahl folgt Abfluss (`flow_tex`), Mulde/Rücken (`cavity`), Sonnenlage, Neigung und Talboden, dazu Flecken in drei Maßstäben (~150, ~45, ~14 m). |
| Zwei Wiesen-Scans, Farbe aus dem Scan | ein Scan, nur als Korn (Helligkeit, Farbwechsel begrenzt) | Die gelbe Grundfarbe des Scans trug die Sättigung; die Farbe kommt jetzt aus dem Bestand. Das Korn franst die Bestandsgrenzen im Meter-Maßstab aus. |
| Gemalte Gebüschflecken (zwei Rauschmaßstäbe, ~5 und ~2 m) | Gestrüpp in Gruppen (~60 m) mit ausgefranstem Rand nach Hang, Nässe und Höhe, Schlagschatten zur sonnenabgewandten Seite | Gruppen statt gleichmäßig gestreuter Tupfen. Einzelbüsche setzt weiter `tree_place.glsl`. |
| – | Blöcke (0,6 … 1,7 m) je 6-m-Zelle, gehäuft nach Hang, Rücken und Höhe, mit Schatten | Geröll und Blöcke auf Hängen. |
| – | weltfeste Rauschkarte 4096² (`scripts/GroundNoise.gd`, `shaders/ground/noise.glsl`), einmal beim Start, mit Mips | In der ersten Fassung je Pixel gerechnet kostete das Rauschen in der Nahansicht ~4 ms je Bild (s. Bildzeit). |

Ohne den Schalter rendern alle drei Ansichten wie der Standard (gegen `e6`:
diorama 0,39, tal 0,12, nah 0,24 von 255 mittlere Abweichung, das Rauschen
zweier Läufe); mit dem Schalter diorama 1,85, tal 2,16, nah 4,47.

Die Schatten von Gestrüpp und Block dunkeln den Boden als Albedo-Faktor ab
(`terr *= mix(1, lit, 0,65)`). Als Sonnenschatten über `v_sun_lit` hätten
sie nur die Sonne genommen, doch `SUN_BAKE_FRAGMENT` muss die letzte
Anweisung von `fragment()` bleiben und setzt den Wert selbst
(`SunBakeContractTests`).

![Nahansicht, Wiese in der Flussschlinge: oben Standard, unten Wiese und Boden (volle Auflösung)](img/wiese-boden-ab.jpg)

### Verlauf und Bewerter

A = Standard (`e6`), B = Wiese und Boden, je Ansicht zehn Urteile,
`LOOK_HAUPT=irgendeine`; je Zelle A : B : GLEICH.

| Runde | Stand | Bewerter | Totale | Tal | Nah | Regel |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | g2: Bestände in Oliv, Stroh und Braun, Sättigung wie Zielbild f | Fable | 4 : 0 : 6 | 5 : 0 : 5 | 5 : 4 : 1 | verwerfen |
| 2 | g6: alle Bestände in sonnigen Grüntönen, Ried selten, Korn ohne Rotanhebung | Fable | 0 : 0 : 10 | 0 : 0 : 10 | 0 : 1 : 9 | verwerfen |
| 3 | g7: Blöcke gehäuft, Flecken kräftiger | Fable | 0 : 0 : 10 | 0 : 0 : 10 | 1 : 0 : 9 | verwerfen |
| 3 | g7 | sipgate | 0 : 0 : 10 | 0 : 0 : 10 | 0 : 0 : 10 | verwerfen |

Der Endstand g8 unterscheidet sich von g7 nur im Weg des Schattens (s. o.)
und in aufgeräumten Feldern: Aufnahmen g8 gegen g7 0,31 / 0,40 / 0,68 von
255 (diorama / tal / nah), nicht neu bewertet.

Runde 1 kippte an der Farbe, nicht an den Flecken: gegen die Variante hieß
es in Totale und Tal „Wiesen oliv-bräunlich, fleckig, stumpf", für den
Standard „satt frischgrün wie in der Referenz". In der Nahansicht dagegen
lobten vier Stimmen genau die Flecken („fleckige, gebrochene Gras- und
Felstöne statt gleichmäßig gelbgrün und glatt, eher wie Knete"). Die erste
Fassung hatte die Sättigung auf die gemessenen Werte des Zielbilds f
gesenkt (0,50 statt 0,68); auf 2048 px liest sich das als welkes Gras.

Ab Runde 2 bleiben alle Bestände in der Familie sonniger Grüntöne; die
Flecken unterscheiden sich in Ton und Helligkeit, nicht mehr im Farbton.
Damit wertet Fable fast alles als GLEICH („die Wiesen in Y etwas fleckiger,
das ist zu subtil"). Die eine Stimme für den Standard in Runde 3 begründet
mit dem Wald am See, der in beiden Bildern derselbe ist. sipgate sieht
keinen Unterschied. Das Ziel 30 : 0 ist nicht erreicht: die Bewerter
belohnen auf 2048 px einen satten, gleichmäßigen Ton und sehen die
Meter-Struktur (Gestrüpp, Blöcke, Korn an Bestandsgrenzen) nicht. Ob der
Boden gewinnt, entscheidet der Blick in voller Auflösung
(`.tools/look/boden-vergleich/`, lokal).

Fehlschläge unterwegs:
- Abfluss der Verfeinerung (`amplify_tex` B) als Feuchtezeiger: auf Land
  fast überall gesättigt, jeder Talboden wurde Ried. Jetzt `flow_tex`.
- Gebüsch als Einzelobjekte je 5-m-Zelle (vier Nachbarzellen plus vier
  zur Sonne): neben den vergrößerten Kartensymbol-Bäumen nur Pünktchen,
  dazu ein großer Teil der Kosten. Jetzt Gestrüpp als Fleckenfeld.
- Korn als Farbe des Scans geteilt durch seine gelbe Mittelfarbe: Kies
  und Steine im Scan wurden blau, ein Schleier über der Wiese.
- Mikrorelief (Bulten, Buckel) als Normale aus Rauschableitungen je
  Pixel: zog Schlieren und kostete mit dem übrigen Rauschen je Pixel
  ~3 ms; entfallen.

### Bildzeit

Zeitraffer, `scripts/timelapse-timing.sh` je Lauf über
`look-tools/shots-locked.sh`, abwechselnd ohne und mit Schalter (A B, B A,
A B), 3456×2104 maximiert, `balanced` 0,67 MetalFX, M4 Max, kein fremdes
Godot im Lauf, Median über 3 Läufe (Mittel / p95 / p99 / Bilder über
33,3 ms von rund 330 bzw. 480), Endstand g8:

| Kamera | ohne Schalter | mit Schalter |
| --- | --- | --- |
| `nah` (`17,10;16;0;0,55`, wie die Aufnahme), Satz 1 | 30,6 / 35,7 / 38,5 ms / 38 | 32,0 / 37,4 / 40,2 ms / 67 |
| `nah`, Satz 2 | 30,6 / 35,5 / 39,1 ms / 36 | 31,8 / 37,2 / 39,8 ms / 59 |
| `detail` (Standard des Skripts) | 22,4 / 26,5 / 30,3 ms / 1 | 23,0 / 27,6 / 30,5 ms / 1 |

In der Nahansicht kostet die Variante +1,2 bis +1,4 ms im Mittel und
+1,7 ms im p95; im Standard-Messpunkt +0,6 / +1,1 ms. Die Rechner-Last lag
bei diesen Läufen bei 5 bis 9 (andere Agenten); g7 kostete unter Last 4 bis
6 in `nah` +0,8 / +1,0 ms (29,0 / 34,0 gegen 29,8 / 35,0 ms) und im
`detail` +0,5 / −0,1 ms. Ob g8 wirklich teurer ist oder die Last den
Abstand streckt, ist offen. Schon der Standard liegt in `nah` über dem
Budget (p95 34,0 bis 35,7 ms; im Abschnitt „Wald" stand er bei 32,0 ms,
seitdem kamen Wolken und Meer dazu), mit Schalter 35,0 bis 37,4 ms.

Verlauf: Mit dem Rauschen je Pixel (drei Fleckenmaßstäbe, Verzug, Spielart,
Gestrüpp, Mikrorelief aus Rauschableitungen) waren es in `nah` +4,6 ms im
Mittel und +5,3 ms im p95 (p95 40,6 ms). Die Rauschkarte brachte das auf
+0,7 / +0,8 ms. Zerlegung des Rests (je zwei Läufe, abgeschaltet gegen
an): Sonnenhaken über `v_sun_lit` 0,2 ms, Blöcke als Verzweigung 0,6 ms,
zweiter Abgriff der Karte für den Gestrüpp-Schatten 0,2 ms. Die Blöcke
rechnen seitdem ohne Zweig je Zelle; messbar billiger wurde es dadurch
nicht (Streuung der Messung ±0,2 ms).

### Ruhe im Zeitraffer

`scripts/look/zeitraffer-video.sh` (12 s, 60 J./s) und `flimmern.py`,
je Ansicht ohne und mit Schalter, Endstand g8 (Feinstruktur: Änderung
Mittel / p99 / Anteil über 8/255):

| Ansicht | ohne Schalter | mit Schalter |
| --- | --- | --- |
| Tal | 2,136 / 24 / 4,03 % | 2,147 / 24 / 4,04 % |
| Nah | 2,038 / 24 / 3,79 % | 2,029 / 24 / 3,81 % |

Gleich auf die dritte Stelle: die Rauschkarte ist weltfest und ändert sich
nie, Bestände wechseln nur, wo die Sim Abfluss, Form oder Höhe ändert, und
gleiten dort mit der Blende von Farbe und Relief. (Eine erste Aufnahme mit
g7 lief mit verschiedenen Bildraten, 34 gegen 41 Bilder je Sekunde, und
ergab Tal 2,14 gegen 1,64; die g8-Aufnahmen liefen alle mit 31.)

### Prüfungen

SimCore-Pflichtsuite auf g7: 746 Tests, 1 Fehler
(`SunBakeContractTests.testEveryLitSpatialShaderReadsTheShadowMap`: der
Schatten über `v_sun_lit` stand nach `SUN_BAKE_FRAGMENT`); behoben in g8,
danach die Quelltext-Wächter (`SunBake`, `CompatSamplerBudget`,
`WaterUniforms`, `CalibrationRegistry`, `RenderContract`, `Material`,
`Canopy`, `ReliefUniforms`, `WaterRender`, `TimelapseFade`,
`BarMaterial`, 158 Tests) grün. Godot headless `smoke`, `lighting`,
`terrain_tiles`, `canopy`, `relief`, `water_uniforms` mit und ohne
Schalter grün (headless ohne RenderingDevice, dort ist die Variante aus);
mit Fenster und Schalter `water_uniforms`, `sun_bake`, `amplify`, `canopy`
grün. `simperf --hash` ist unverändert, weil `SimCore/` und `Extension/`
nicht berührt sind.

### Offen

- Ziel 30 : 0 nicht erreicht; die Bewerter sehen Bestände nur als
  Farbtonunterschied und belohnen den satten Ton. Entscheidung durch den
  Eigner nach den Ausschnitten in voller Auflösung.
- Innerhalb eines Bestands bleibt die Fläche glatt: Mikrorelief als
  Normale (Bulten, Buckel) kostete mit Rauschen je Pixel zu viel und ist
  entfallen; es könnte als vierter Kanal in die Rauschkarte (Ableitung
  vorgerechnet).
- Gebüsch als echte Instanzen mit Silhouette und Schatten (wie die Bäume,
  `tree_place.glsl`) ist nicht versucht; das Gestrüpp hier ist gemalt.
- Die Nahansicht liegt mit und ohne Schalter über dem Budget von 33,3 ms
  p95 (Standard 34,0 bis 35,7 ms, mit Schalter 35,0 bis 37,4 ms); die
  Variante kostet dort +1 bis +1,7 ms im p95.
- Werte stehen als Konstanten in `ground_cover.gdshaderinc`, nicht im
  Kalibrier-Register.
- `performance` und `gl_compatibility` (kein RenderingDevice) bleiben ohne
  Variante.

## Bildzeit-Budget: SMAA statt MSAA (2026-12-21)

Vor der Übernahme gemessen: `scripts/timelapse-timing.sh` mit `main`
(`1894853f`, eigener Build) gegen den Stand mit Wald, Felsform, Wolken und
Meer, interleaved, 3456×2104, `balanced` 0,67 MetalFX, ohne fremdes Godot,
Median über die Läufe:

| Kamera | `main` Mittel / p95 | Stand mit MSAA 2× | Stand mit SMAA |
| --- | ---: | ---: | ---: |
| nah (`17,10;16;0;0.55`, wie die Aufnahme) | 11,8 / 13,9 ms | 29,1 / 34,3 ms | 20,6 / 23,5 ms |
| detail (Standard des Skripts) | 11,9 / 13,5 ms | 24,8 / 29,5 ms | – |

Mit MSAA lag `nah` über dem Budget (33,3 ms p95). Zerlegung in der
Messbühne (`BudgetProbe`, `nah`, Ruhebild, Grundwert 29,6 ms), Ersparnis
beim Abschalten: Gelände 17,5 ms (davon Material 5,8, Erosionsdetail 1,7),
MSAA 9,6, SSAO 5,9, Bäume 2,2, Schatten 1,6, Korridor 1,0, Tiefenschärfe
0,9; Wolken, Meer, Fluss, Gischt, Hangnebel je unter 1 ms. Die einzelnen
Schalter (`RS_SKYSEA=0`, `RS_CRAGS=0`, `RS_ROCK=0`, `RS_COAST=0`,
`RS_AIR=0`) sparen je 1 bis 1,5 ms: kein einzelner Teil der neuen Optik
trägt den Zuwachs.

MSAA ist bei diesem Gelände teuer, weil das dichte Netz viele kleine
Dreiecke hat, deren Kanten MSAA mehrfach schattiert, und weil der Luft-Pass
Farbe und Tiefe zusätzlich auflösen muss. Seitdem glättet SMAA
(`project.godot`, `RenderScale.apply`); `RS_AA=msaa` nimmt MSAA 2× zurück.
Im 1:1-Ausschnitt sind Ufer, Fels und Bäume gleich sauber.

Ein zweiter Durchgang `main` gegen den Stand mit SMAA lief unter fremder
Last (ein Rust-Build auf 12 Kernen, Last bis 25, Ausreißer bis 978 ms auch
in `main`) und taugt nur bedingt: die ungestörten Läufe zeigen `nah`
22,9 bis 25,9 ms p95 gegen 12,8 in `main`, `detail` 21,6 gegen 12,3. Die
Wiederholung auf ruhigem Rechner gehört zur Übernahmeprüfung.

## Offene Punkte

- Werte der Fluss- und Waldsäule stehen noch als Shader-Konstanten, nicht im
  Kalibrier-Register.
- Gischt an Stufen liest sich als weiße Watte.
- Kamerasprung (F1–F3): die Dichte zieht eine Kachel je Bild nach, ein
  Neubau bei Dichte 4 kostet ~9 ms (im Prüfpunkt „Im Spiel geprüft" auf
  Ruckler ansehen).
- Zeitraffer im Spiel ist noch nicht im Spiel selbst geprüft (nur die
  Flimmer-Messungen je Säule).
- Bildzeit gegen `main` auf ruhigem Rechner wiederholen (der letzte
  Durchgang lief unter fremder Last, s. Bildzeit-Budget).
- Gelände kostet in `nah` 17,5 ms (Material 5,8, Erosionsdetail 1,7): der
  nächste Hebel, falls das Budget enger wird.
- Gegenlicht braucht warmes Streulicht in den Schattenseiten und einen
  Wasserschatten, der Spiegelung und Streuung trennt.
