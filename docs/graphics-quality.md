# Landschaftsqualität: Flusstal-Studie #116

Stand: 10. Oktober 2026. Die Studie (Teil 1, #116) ist mit PR #121
abgenommen; Teil 2 (#117, Spec #156) hat alle vier Hebel in die normale
Anwendung übernommen (#150, #151, #152, #153, #154, #155; s.
[Abschluss Spec #156](#abschluss-spec-156)). Die Kapitel bis „Verifikation und
Übergabe" sind das Protokoll der Studie und bleiben als historische Referenz
stehen; wo sie vom heutigen Stand abweichen, steht es dort.

## Abgestimmtes Ziel

Der Projekteigner hat ein felsiges, dramatisches Tal nach dem Vorbild der Soča
gewählt. Helle gebrochene Felsflächen sollen sich von dunkleren Waldgruppen
absetzen, der Fluss muss auch aus der normalen Übersicht lesbar sein. Das ist
eine Bildstudie auf einer unveränderten Simulationswelt.

Zielmaschine ist der Apple M4 Max mit 40 GPU-Kernen und 64 GB RAM. Verbindlich
sind **3456×2104 Viewport-Pixel im maximierten Fenster** (internes Display,
Panel 3456×2234 abzüglich Fensterrahmen und Menüleiste), bei höchstens
**33,3 ms pro gerendertem Frame**.

## Warum eine zweite Runde

Die erste Runde (Commits bis `6c62e26`) tauschte im Wesentlichen die
Oberflächenfarbe: zwei PBR-Texturen, mehrteilige Kronen, handgesetzte Wald- und
Felsgruppen, etwas seitlicheres Licht. Der Projekteigner fand die Richtung gut,
den Unterschied aber zu klein. Die Analyse der A/B-Bilder ergab drei Ursachen,
die alle außerhalb der Oberflächenfarbe liegen:

1. **Form.** Das Mesh verschob ein 384er-Gitter (`balanced`) bilinear aus dem
   720er-Sim-Raster. Das feine Erosionsdetail wirkte nur auf Normalen, warf
   weder Silhouette noch Schatten und blendete ab ~120 Einheiten Abstand aus,
   in der Übersicht also fast ganz. Die Berge sahen aus wie Knete.
2. **Maßstab.** Eine Baumkrone war ~1 Einheit breit, das sind 7 Sim-Zellen oder
   bei einem Alpenrelief rund 90 m. Zusammen mit dem gestreiften Ozean las sich
   die Insel als Modell auf einem Tisch.
3. **Licht.** Hohe Sonne, kaum Luftperspektive, wenig Hell-Dunkel-Struktur.

Die zweite Runde setzt genau dort an, mit vier einzeln schaltbaren Hebeln.
Alle sind prozedural aus den Sim-Feldern abgeleitet. Die Handplatzierung der
ersten Runde ist entfallen, deshalb gilt die Studie für jeden Seed und bleibt
im Zeitraffer, nach Pinselstrichen und nach dem Laden aktiv.

## Die vier Hebel

`RS_STUDY_LEVERS` (Komma-Liste, Standard: alle) schaltete sie für die
Wirkungsleiter einzeln. Seit #152 sind alle vier Produktion; die Studie hat
keinen Hebel mehr, ein gesetztes `RS_STUDY_LEVERS` bricht ab.

| Hebel | Was er tut | Wo |
| --- | --- | --- |
| `geometry` | Render-Gitter in Sim-Auflösung (720 statt 384). Grobe Erosionsrinnen (dieselbe runevision-Funktion wie das feine Detail, Skala 0.022 UV ≈ 2,5 km Wellenlänge) und einseitig geschärfte Grate als **echte Verschiebung**. Einmal je Terrain-Update in eine 1440²-Float-Textur gebacken; der Vertex-Shader liest die Höhe, der Fragment-Shader Steigung und Rinnen-Schattierung. **Seit #153 Produktion** (s. [Render-Verschiebung](#render-verschiebung-von-rinnen-und-graten-in-der-anwendung-153)); die Studie hat den Schalter nicht mehr. | `game/shaders/relief_bake.gdshader`, `game/shaders/terrain.gdshader` |
| `canopy` | Weltmaßstab 1 Einheit ≈ 100 m. Wald als **Kronendach im Terrain-Shader**: ~20 m angehobenes Volumen (Waldkanten werfen Schatten), Voronoi-Kronen von ~11 m (Laubbaum als Kuppel, Nadelbaum als Kegel, Anteil nach Höhenband), dunkle Lücken, Selbstschatten zum Kronenrand. Lichtungen aus Rauschen, kein Wald in Wänden, auf Schnee oder an Wasser. Ersetzt die Instanzbäume. **Seit #152 Produktion** (s. [Kronendach](#kronendach-in-der-anwendung-152)); die Studie hat den Schalter nicht mehr. | `game/shaders/terrain.gdshader`, `SimRender.ForestCanopyMask` |
| `light` | Seitenlicht von links quer zur Studienkamera (Azimut −50°, Höhe 28°, warm), 8192er-Schattenatlas mit vier Kaskaden, AgX-Tonemapping, Luftperspektive (exponentieller Nebel mit Himmelsanteil), Talnebel über dem Meer, Wolkenschatten über Land, Bändern und Meer, ein Drittel neutral-warmes Umgebungslicht gegen blaue Schattenseiten. **Seit #151 Produktion** (Sonnenhöhe dort 38°, seit Look-Iteration 10 30°, s. [Licht und Atmosphäre](#licht-und-atmosphäre-in-der-anwendung-151)); die Studie hat den Schalter nicht mehr. | `game/scripts/Lighting.gd`, `game/shaders/clouds.gdshaderinc` |
| `frame` | Ozean ohne Streifenmuster: Rausch-Wellen, die mit ihrer Pixelgröße ausblenden, statt drei Sinuswellen. Farbe aus der echten Wassertiefe über dem Sim-Schelf (türkis → tiefblau), gebrochener Brandungssaum. **Seit #155 Produktion** (s. u.), kein Studien-Schalter mehr. | `shaders/ocean.gdshader` |

Außerdem ist der Kalkstein der ersten Runde dunkler und strukturierter: er lag
mit ~0,5–0,6 Albedo bei Schneeweiß und las sich unter Himmelslicht als Schnee.
Jetzt zwei Texturskalen und Verwitterungsstreifen in Fallrichtung
(`materials.gdshaderinc`).

**Wasser bleibt unangetastet.** Verschiebung und Kronendach enden an einer
Schutzmaske: godot-freie Render-Ableitung in `SimRender`
(`WaterProtectMask`, Issue #154) aus dem zuletzt ausgelieferten Rasterwasser
plus der tatsächlichen Abdeckung der Flussbänder (der Raster-Deckel entfernt
Wasser unter Bändern), um einen Saum von `WaterRender.protectSeamCells` (2)
Zellen ausgedehnt. Der Saum steckt vollständig in der Maske; der Shader
(`game/shaders/protect.gdshaderinc`) filtert sie nur linear, die Kante wird also über eine
Zelle weich. Vor #154 entstand derselbe Saum von etwa zwei Zellen über eine
Mip-Stufe im Shader. Die Gratschärfung hebt nur, senkt nie: kein Talboden sinkt
unter ein Band. Seen hebt der Vertex-Shader wie bisher auf den Spiegel, dort
gibt es keine Verschiebung. Die Bänder sampeln die sichtbare Oberfläche des
vollen Sim-Gitters (`setRenderGrid(N)`). Die Sim-Felder ändern sich nicht.

**Produktion bleibt unverändert.** Alle Studien-Hooks stehen hinter
`#ifdef FLUSSTAL_STUDY`; `Flusstal.gd` stellt das Define zur Laufzeit vor die
Quelle. (Damals in `terrain.gdshader`, `ocean.gdshader` und `water.gdshader`;
seit #155/#151 nur noch in `terrain.gdshader`, für die PBR-Materialien und die
Debug-Ansichten.) Einzige
Strukturänderung am Produktions-Shader: der runevision-Filter liegt jetzt in
`game/shaders/erosion_filter.gdshaderinc` (gleicher Code, Skala als Parameter),
damit der Back-Pass ihn mitbenutzt statt ihn zu kopieren. `NOTICE` führt die
Datei als MPL-2.0.

## Bildvergleich

Wirkungsleiter, jeweils kumulativ (Ausgangsstand → + Geometrie → +
Kronendach → + Licht/Atmosphäre → + Rahmen):

![Leiter Übersicht](screenshots/graphics-quality/ladder-overview.jpg)

![Leiter Ausschnitt](screenshots/graphics-quality/ladder-detail.jpg)

| Ausgangsstand | Prototyp, alle Hebel |
| --- | --- |
| ![Übersicht vorher](screenshots/graphics-quality/baseline-overview.png) | ![Übersicht nachher](screenshots/graphics-quality/prototype-overview.png) |
| ![Ausschnitt vorher](screenshots/graphics-quality/baseline-detail.png) | ![Ausschnitt nachher](screenshots/graphics-quality/prototype-detail.png) |

Verworfene Zwischenstände dieser Runde:

- **1440er-Render-Gitter.** Gleiche Bildwirkung wie 720, sobald Normalen und
  Rinnen aus der Backtextur kommen, aber doppelte Framezeit (s. Leistung).
- **Filter pro Vertex statt gebacken.** Tiefen-Vorpass, Farbpass und vier
  Schattenkaskaden werteten ihn je erneut aus: 35,6 ms je Bild.
- **Gegenlicht (Azimut −130°).** Dramatischer, mit Glanz auf dem Meer, legte
  aber alle der Kamera zugewandten Wände in den Schatten; dort verschwand das
  Relief.
- **Breite Schutzmaske** (Mip 3,5, Faktor 6): sperrte ganze Talböden für
  Verschiebung und Wald.

## Reproduktion

Ausgangscommit (main): `e56fb18074e6faed0c3eb5a600a4188dfabdbe06`, der Branch
ist darauf rebased. Godot 4.7.2 (Steam-Build, Metal Forward+); CI pinnt dieselbe
Version über `scripts/fetch-godot.sh`. Extension lokal mit
`scripts/build.sh release` gebaut, Build-Stempel geprüft.

`scripts/graphics-study.sh` legt Seed 1337, 20.000 Vorlaufjahre in Schritten von
1000 Jahren und `balanced` fest. Beide Varianten starten eine neue,
deterministisch identische Welt.

| Kamera | Ziel X/Z | Distanz | Yaw | Pitch |
| --- | --- | ---: | ---: | ---: |
| `overview` | 0 / 0 | 151.846515 | 0.7 | 0.85 |
| `detail` | -12 / -25 | 42 | 0.7 | 0.85 |

Die Variante `prototype` (PBR-Materialien der ersten Runde) gibt es seit
#174 D nicht mehr: die prozedurale Materialverteilung ersetzt sie (s.
[Material, Schnee, Wolken](#material-schnee-wolken-174-d)). Die Prototyp-Bilder
und -Filme in diesem Kapitel sind damit historische Belege; reproduzierbar
bleibt `baseline`, die Debug-Ansichten schaltet `RS_STUDY_DEBUG`.

```sh
export GODOT=/pfad/Godot.app/Contents/MacOS/Godot
scripts/build-stamp.sh --check
"$GODOT" --headless --path game --import
scripts/graphics-study.sh baseline detail interactive

# Der letzte Parameter ist ein absoluter Ausgabepfad ohne .png.
scripts/graphics-study.sh baseline overview shot /tmp/baseline-overview

# Getrennte Echtzeitmessungen, immer maximiert.
scripts/graphics-study.sh baseline overview still /tmp/still
scripts/graphics-study.sh baseline overview orbit /tmp/orbit
scripts/graphics-study.sh baseline overview simulation /tmp/simulation
```

Weitere Schalter, alle in `Flusstal.gd`:
`RS_STUDY_DEBUG=protect|forest|cavity`
(Schutzmaske, Waldmaske, Rinnen/Rippen als Falschfarbe). `RS_STUDY_GRID` und
`RS_STUDY_RELIEF` sind mit #153 entfallen: das Render-Gitter misst man über
`RS_RENDER_GRID`, die Kalibrierung steht in `SimCore.ReliefRender`. Ein unbekannter
Hebelname bricht wie eine ungültige Variante mit Fehler ab.

`shot` friert die Wasser-Animationsphase ein und speichert nach 60 gerenderten
Bildern. Ein normal gestartetes Spiel aktiviert die Studie nicht.

## Bewegung

Bewegungsaufnahmen mit Godots MovieWriter bei festen 30 Bildern pro Sekunde,
maximiert. Reproduzierbare Bewegungsbelege, keine FPS-Messungen. Der Befehl
ist der historische aus der Studienzeit: die Variante `prototype` gibt es
seit #174 D nicht mehr (s. [Reproduktion](#reproduktion)), die Filme der
Tabelle entstanden so; heutige Aufnahmen laufen mit `baseline`.

```sh
RS_STUDY_MOVIE=/tmp/prototype-orbit.avi \
  scripts/graphics-study.sh prototype detail orbit /tmp/prototype-orbit
ffmpeg -i /tmp/prototype-orbit.avi -c:v libx264 -preset fast -crf 22 \
  -maxrate 20M -bufsize 40M -pix_fmt yuv420p \
  -an -movflags +faststart /tmp/prototype-orbit.mp4
```

| Aufnahme, jeweils 12 Sekunden bei 3456×2104 | Baseline | Prototyp |
| --- | --- | --- |
| Kamerafahrt im Ausschnitt | [MP4](screenshots/graphics-quality/baseline-orbit.mp4) | [MP4](screenshots/graphics-quality/prototype-orbit.mp4) |
| Simulationsfortschritt im Ausschnitt | [MP4](screenshots/graphics-quality/baseline-simulation.mp4) | [MP4](screenshots/graphics-quality/prototype-simulation.mp4) |

Die Kamerafahrt beginnt nach zwei Sekunden und dreht mit 0,08 rad/s. Im
Zeitraffer läuft stattdessen die Simulation mit 60 Jahren/s. Anders als in der
ersten Runde bleibt der Prototyp im Zeitraffer vollständig: Verschiebung,
Schutzmaske und Kronendach folgen jedem Terrain-Update. Die Encoderauflösung
legen die `movie`-Viewport-Einträge in `project.godot` fest (der MovieWriter
öffnet den Encoder vor dem Maximieren und ignoriert `--resolution` dafür).

## Leistung

`STUDY_TIMING` misst Intervalle zwischen tatsächlichen `frame_post_draw`-
Signalen, nach zwei Sekunden Einlauf für weitere zehn Sekunden, VSync und
FPS-Deckel aus, Renderloop auch bei stehender Kamera an. Mittelwert und
Perzentile sind Frameintervalle einschließlich CPU-Arbeit, keine
GPU-Zeitstempel.

Normale Übersicht, je ein sequenzieller Lauf ohne parallele Last, 8. Oktober
2026. Millisekunden; Rohdaten in
[measurements.json](screenshots/graphics-quality/measurements.json).

| Variante / Betrieb | Mittel | p95 | p99 | Maximum | Frames über 33,3 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline, Standbild | 8,73 | 9,12 | 9,39 | 10,49 | 0 / 1147 |
| Prototyp, Standbild | 16,52 | 17,16 | 17,44 | 17,93 | 0 / 607 |
| Baseline, Kamerafahrt | 8,70 | 9,12 | 9,29 | 9,83 | 0 / 1150 |
| Prototyp, Kamerafahrt | 19,40 | 21,05 | 21,42 | 23,02 | 0 / 517 |
| Baseline, Zeitraffer | 10,96 | 11,21 | 70,08 | 79,35 | 39 / 913 |
| Prototyp, Zeitraffer | 22,11 | 51,86 | 98,49 | 105,90 | 38 / 453 |

Standbild und Kamerafahrt bleiben vollständig unter dem Budget, mit rund 40 %
Reserve. Der Zeitraffer überschreitet es in beiden Varianten bei derselben
Zahl von Frames (38 bzw. 39, die Simulationsschritte). Beim Prototyp sind diese
Spitzen höher, und weil insgesamt weniger Frames entstehen, ist ihr Anteil
doppelt so groß (p95 51,9 statt 11,2 ms). Ein durchgehend eingehaltenes
33,3-ms-Budget ist im Zeitraffer damit **nicht** nachgewiesen, in keiner
Variante.

Woher die Mehrkosten kommen (gemessen):

| Messung | ms/Bild, Standbild |
| --- | ---: |
| Render-Gitter 720 / 1080 / 1440, alle Hebel | 16,1 / 23,7 / 32,3 |
| Filter pro Vertex statt gebacken, 1440er-Gitter | 35,6 |
| nur `canopy` / nur `light` / nur `frame` (384er-Gitter; `frame` seit #155 nicht mehr schaltbar, Wert historisch) | 10,0 / 10,7 / 11,7 |

Die Kosten folgen der Vertexzahl. (Nachtrag #235, November 2026: Das galt
für diesen Stand und für dichtere Gitter. Auf dem Stand nach #174 und dem
Look-Hill-Climber ist die Bildzeit zu rund drei Vierteln pixelgebunden, ein
Viertel der Vertices spart nur 3 bis 6 ms von 31 bis 41 ms bei 6016×3260;
Messreihe `docs/perf-measurements.md` § V.) Die Hebel `canopy`, `light` und `frame` sind
im Vergleich billig.

Bis Issue #154 rasterte die Studie je Fluss-Rebuild jedes Band-Dreieck in
GDScript (~20 ms), seitdem kommt die Schutzmaske fertig aus `SimRender`.
Gemessen im Zeitraffer wie oben (Übersicht, Prototyp, maximiert,
Viewport 3456×2104, M4 Max, 9. Oktober 2026), je zwei Läufe abwechselnd mit
eigenem Build:

| Stand | Mittel | p95 | p99 | Maximum | Frames über 33,3 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| vor #154 (`main` d5e73e2) | 20,65 / 20,91 | 50,70 / 52,92 | 102,08 / 102,46 | 113,08 / 110,59 | 39 / 485, 39 / 478 |
| mit #154 | 20,25 / 20,35 | 52,63 / 51,64 | 78,70 / 75,80 | 84,10 / 82,82 | 40 / 494, 39 / 492 |

Die höchsten Spitzen, also die Ticks mit Fluss-Rebuild, fallen um rund 28 ms.
Die Zahl der Frames über dem Budget bleibt: das sind die Simulationsschritte
selbst (s. o.), nicht die Maske.

## Grenzen dieser Studie

- Die Verschiebung ist kosmetisch und nicht Teil der Sim-Höhe: alles, was
  `heightsBytes()` liest, sieht die glatte Sim-Fläche. (In der Studie galt das
  auch für Pinsel-Picking und Baum-Instanzen; seit #153 liegen Pinselring und
  Kameraziel auf der sichtbaren Fläche, seit #152 gibt es keine Instanzbäume
  mehr.) Gemessen reicht der Zuschlag von −0,25 bis
  +1,0 Einheiten (Grate), meist deutlich weniger.
- Das Kronendach ist eine Oberfläche, keine Geometrie. Bei sehr flachem Blick
  fehlt ihm die Parallaxe einzelner Bäume. #152 hat die Frage, ob an
  Waldrändern Instanzen für die Nahsicht bleiben, gegen sie entschieden
  (angehobenes Volumen und Selbstschatten tragen die Nahsicht, s. u.).
- Wolkenschatten wirken als Albedo-Faktor und dunkeln damit auch etwas
  Umgebungslicht ab.
- Die Lichtstimmung war auf die Studienkamera abgestimmt. Die kamera-
  unabhängige Wahl für die Anwendung hat #151 getroffen (feste Welt-Sonne,
  s. u.).
- Großräumige Geländeformen ändert die Studie nicht. Die Frage aus #116, ob sie
  den Realismus begrenzen, beantwortet die Leiter teilweise: die gerenderte
  Verfeinerung trägt bereits den größten Einzelschritt.

## Assets und Lizenzen

Die sechs 1K-JPEGs lagen bis #174 D unter `game/studies/flusstal/assets/`
(mit `manifest.json`: Downloadadressen, MD5 des Anbieters, SHA-256 der
eingecheckten Dateien); mit der Variante `prototype` sind sie entfernt. Die
Nennung bleibt als Herkunftsnachweis der historischen Bilder.

| Asset | Urheber | Nutzung |
| --- | --- | --- |
| [Rock Boulder Cracked](https://polyhaven.com/a/rock_boulder_cracked) | Dario Barresi, Dimitrios Savva | Farbe, OpenGL-Normale, Rauheit; Entsättigung im Shader |
| [Forest Ground 01](https://polyhaven.com/a/forrest_ground_01) | Rob Tuytel | Farbe, OpenGL-Normale, Rauheit |

Beide stehen unter [CC0](https://polyhaven.com/license); die freiwillige
Nennung steht hier. Kronen, Wolken, Ozean und Verschiebung sind vollständig
prozedural. Die Referenzfotos der Bildrichtung (Soča-Luftbild,
[soca-valley.com](https://www.soca-valley.com/en/accommodation/); Große
Soča-Schlucht, [pristava-lepena.com](https://pristava-lepena.com/en/attraction/velika-korita);
Isar im Vorkarwendel, [LBV](https://bad-toelz.lbv.de/unsere-arbeit/gebietsbetreuung-moore-und-isar/projektgebiet-isar/))
sind nur verlinkt, keine Spielassets.

## Verifikation und Übergabe

- `graphics_study.gd` (CI-Marke `GRAPHICS_STUDY_OK`) prüft: die Schutzmaske
  kommt über Brücke und Studie als R8 in Gittergröße an, sperrt voll
  sichtbares Wasser, lässt trockenes Land frei und verändert das
  Render-Wasserfeld nicht (Inhalt im Einzelnen: `WaterProtectMaskTests`);
  die Hebel-Liste schaltet einzeln und ein Tippfehler bricht ab; die
  Studien-Fassungen von Terrain-, Ozean- und Band-Shader kompilieren und
  liefern ihre Uniforms, die Produktionsfassungen kennen sie nicht; der
  Back-Pass kompiliert. Heute (seit #152): ein gesetztes `RS_STUDY_LEVERS`
  bricht ab, und nur noch die Studien-Fassung des Terrain-Shaders wird geprüft.
- Damals lokal grün (8. Oktober 2026, macOS): SimCore-Pflichtsuite (392 Tests, 32
  übersprungene Messläufe, 0 Fehler), `smoke.gd`, `water_uniforms.gd`,
  `water_geometry.gd`, `river_ribbons.gd`, `graphics_study.gd`.
- Merge-Gate bleiben `test` und `godot-contract` in CI.
- Die visuelle Bestätigung des Projekteigners kam mit PR #121.

Für #117 übertragbar (Stand der Studie; was daraus wurde:
[Abschluss Spec #156](#abschluss-spec-156)): Verschiebung als gebackene Render-Ableitung (gehört nach
SimRender oder als GPU-Pass in die Brücke), Kronendach statt Einzelbäumen in
der Übersicht, Schutzmaske aus Wasserfeld und Bändern, Ozean nach Wassertiefe.
Offen: Kosten der Maske im Zeitraffer, Detailstufen jenseits eines festen
720er-Gitters. Instanzbäume an Waldrändern für die Nahsicht sind mit dem
Kronendach #152 entfallen (s. [Kronendach](#kronendach-in-der-anwendung-152)).

## Übernahme in die Produktion

### Ozean (#155, Hebel `frame`)

Der Hebel `frame` ist die normale Darstellung des offenen Meers
(`game/shaders/ocean.gdshader`); `ocean.gdshaderinc` und der Schalter
`study_ocean` sind entfallen, die Studie zeigt den neuen Ozean damit in beiden
Varianten. Die Studien-Zahlen stehen jetzt als `WaterRender.ocean*` im
Kalibrier-Vertrag und reisen als `water_ocean_*`-Uniforms über denselben
Brücken-Weg wie die übrige Wasser-Optik (`SimRender.WaterUniforms`). Wächter:
`WaterUniformsTests` (Spiegel, default-freie Deklarationen),
`WaterRenderTests` (Tiefen-Rampe, Brandungs- und Ausblende-Fenster, kein
`sin`/`cos` im Ozean-Shader) und End-to-End `game/tests/water_uniforms.gd`.

Gegenüber der Studie geändert: das Rauschen ist das `noise2` des
Ozean-Shaders statt des Wolken-Rauschens (gleiche Bauform, andere
Hash-Konstanten), außerhalb des Sim-Quadrats gilt volle Tiefe über denselben
Ausdruck wie innen. Fresnel, Himmels-Spiegelung, Rauheit und Glanz bleiben die
gemeinsame Optik aller drei Wasser-Shader; Seicht/Tief-Farbe und
Strömungs-Schimmer des Binnenwassers liest das Meer nicht mehr.

Abnahme (9. Oktober 2026, M4 Max, maximiert 3456×2104, `balanced`, Variante
`baseline`, Jahr 20.000): Übersicht und Küste je Seed 1337/42/20 aus der
Matrix, vorher/nachher im selben Build (nur `ocean.gdshader` getauscht, die
Brücke liefert beide Uniform-Sätze). Vorher in jeder Übersicht das
Streifenmuster bis zum Horizont, nachher keines; die Küste zeigt einen
türkisen Schelf mit gebrochenem Brandungssaum. `graphics-matrix.sh` brauchte
damals Bash 4 (`declare -A`) und lief mit dem macOS-Bash 3.2 nicht; die Bilder
entstanden mit denselben Umgebungsvariablen von Hand. Das Skript braucht seit
#151 keine assoziativen Arrays mehr (s. [Vergleichsmatrix vorher/nachher](#vergleichsmatrix-vorhernachher)).

Framezeiten, Übersicht Seed 1337, je vier Läufe interleaved A/B. Parallel lief
eine zweite Godot-Instanz aus einem anderen Worktree auf derselben GPU; die
Ausreißer treffen beide Varianten und sind deshalb kein Ozean-Effekt:

| Messung (ms) | vorher Mittel / p95 | nachher Mittel / p95 |
| --- | --- | --- |
| Standbild | 9,3–10,1 / 10,3–16,0 | 10,8–11,8 / 16,6–28,9 |
| Kamerafahrt | 9,9–12,1 / 20,8–26,6 | 9,6–11,1 / 10,1–20,2 |

Der neue Ozean kostet im Standbild gut 1 ms im Mittel (vier Rausch-Oktaven
mit je drei Abfragen je Pixel). Das Mittel bleibt in allen Läufen weit unter
33,3 ms. Einzelne Bilder über Budget gab es in beiden Varianten, nur unter der
Fremdlast. Eine Messung ohne Fremdlast steht noch aus.

## Abnahmematrix für Folge-Tickets (#150, Spec #156, Parent #117)

Als verbindliche Arbeits- und Vergleichsgrundlage für alle nachfolgenden Tickets
von #117 („Landschaftsqualität") dient eine standardisierte Matrix aus drei
Seeds, drei Entwicklungsstadien und sechs Kameraperspektiven (insgesamt 54
Einzelansichten je Variante). Seit #174 kommen drei Vorlagen-Kameras dazu
(`diorama`, `valley`, `close`, zusammen 81 Ansichten). Jedes Folge-Ticket erbringt seine Vorher/Nachher-Bilder
und Leistungsmessungen reproduzierbar gegen diese Matrix.

### Auswahl der Seeds und Begründung

Die drei Seeds wurden so gewählt, dass sie in Kombination das gesamte Spektrum
der in Flusslandschaften relevanten Geomorphologie und Biome abdecken:

1. **Seed 1337 („Flusstal Soča", Referenzwelt aus #116):**
   - *Charakter:* Felsiges Kerbtal mit tief eingeschnittenem Hauptfluss,
     dendritischem Zuflussnetz, starkem Relief (~4,4 m) und Meeresmündung.
   - *Fokus:* Bewaldete Talböden, steile Felswände, Fluss- und Auenstrukturen,
     Schluchtgeometrie und Mündungsdelta ins offene Meer.
2. **Seed 42 („Seen- und Beckenplateau"):**
   - *Charakter:* Ausgeprägte Binnenbecken- und Seenlandschaft (dokumentiert in
     `docs/nickmcd-behavior-verification.md` und `docs/endorheic-evaporation-measurements.md`).
   - *Fokus:* Große stehende Gewässer, dynamische Seespiegel und Auslass-Inzision,
     Verlandungszonen, Strand- und Uferlinien, Flachlandflüsse ohne extreme Steilwände,
     niedrige Schneegrenzen-Aktivität.
3. **Seed 20 („Hochalpines Massiv"):**
   - *Charakter:* Hochgebirge mit maximalem Relief (Spitzenhöhe 16,7 m, robustes
     Relief 4,9 m) und stärkstem Kaltklima (dokumentiert in `docs/melt-runoff-measurements.md` §A).
   - *Fokus:* Großflächige ganzjährige Firn- und Schneefelder (über 4400 Zellen im
     Frühstadium), scharfe kahle Felsgrate, Karenbecken, Moränen und eiszeitliche
     Trogtäler, Übergang von spärlicher alpiner Vegetation zu ewigem Schnee.

### Entwicklungsstadien (Jahre)

Jeder Seed wird in drei definierten Zeitschritten abgenommen:

- **Jahr 0 (nach Einlauf):** Zustand direkt nach Abschluss der 3000
  Einlaufjahre (`SimConfig.productionSettleYears`). Zeigt das tektonisch frische,
  ungealterte Relief mit steilen Bruchkanten, initialem Flussnetz und beginnender
  Pflanzensukzession.
- **Jahr 20.000 (mittlere Reife):** Ausgewogenes Stadium mit voll ausgebildeter
  Erosionsmorphologie, tief eingeschnittenen Haupttälern, stabilen Flussbetten
  und reifem Vegetationssaum. Entspricht dem Referenzstadium der Flusstal-Studie.
- **Jahr 100.000 (Altersstadium):** Gealterte Landschaft nach post-orogenem
  Zerfall (`upliftDecay`). Grate durch lineare Hangdiffusion gerundet, Talböden
  verbreitert, weitreichende Mäander- und Zopfstromsysteme, maximal dichter
  Baumbestand durch langjährige Sukzession.

### Kameraperspektiven je Welt

Um optische Mängel nicht hinter gefälligen Schönansichten zu verbergen, umfasst
jede Welt neben Übersicht und Nahansicht vier gezielte Stresstests:

| Kamera-ID | Typ | Parameter (Target X/Z, Dist, Yaw, Pitch) | Prüfzweck / Stresstest |
| :--- | :--- | :--- | :--- |
| `overview` | Übersicht | `(0, 0)`, Dist 151.85, Yaw 0.70, Pitch 0.85 | Gesamtsilhouette der Insel, Großrelief, Maßstabslesbarkeit gegen Ozean und Himmel. |
| `detail` | Nahansicht | Seed 1337: `(-12, -25)`, Dist 42, Yaw 0.70, Pitch 0.85<br>Seed 42: `(4, -6)`, Dist 45, Yaw 0.50, Pitch 0.80<br>Seed 20: `(-8, 10)`, Dist 42, Yaw 0.60, Pitch 0.80 | Charakteristisches Hauptmerkmal: Talsohle, Seebucht oder Karenbecken; Kronendach und Felsstrukturen. |
| `grazing` | Flacher Blick | Seed 1337: `(-10, -20)`, Dist 38, Yaw 0.70, Pitch 1.35<br>Seed 42: `(6, -4)`, Dist 40, Yaw 0.40, Pitch 1.35<br>Seed 20: `(-6, 12)`, Dist 38, Yaw 0.50, Pitch 1.35 | **Stresstest Parallaxe:** Pitch 1.35 (~13° über Horizont). Deckt Flachheit von Kronendach, fehlende Baum-Parallaxe und Texturstreckung an Hangflanken auf. |
| `backlight` | Gegenlicht | Seed 1337: `(-12, -25)`, Dist 45, Yaw 2.269, Pitch 0.85<br>Seed 42: `(4, -6)`, Dist 48, Yaw 2.269, Pitch 0.85<br>Seed 20: `(-8, 10)`, Dist 46, Yaw 2.269, Pitch 0.85<br>*(feste Welt-Sonne Azimut -50°; Yaw = Azimut + 180°)* | **Stresstest Beleuchtung:** Blick direkt gegen die Sonne. Alle kamerazugewandten Flanken liegen im Eigenschatten; prüft Relieflesbarkeit im Schatten, Tonemapping und Streulicht. |
| `coast` | Küste / Ufer | Seed 1337: `(-36, -32)`, Dist 45, Yaw 0.90, Pitch 0.85<br>Seed 42: `(12, -10)`, Dist 38, Yaw 1.10, Pitch 0.85<br>Seed 20: `(30, -28)`, Dist 48, Yaw 0.80, Pitch 0.85 | **Stresstest Wasser-Land:** Mündungsdelta, Binnensee-Ufer oder Steilküste. Prüft Schutzmaske, Übergang von Flussband zu Ozean/See, Brandung und Tiefenfarbe. |
| `snow` | Schnee / Grate | Seed 1337: `(18, 14)`, Dist 48, Yaw 0.60, Pitch 0.75<br>Seed 42: `(-22, 20)`, Dist 50, Yaw 0.70, Pitch 0.75<br>Seed 20: `(-10, 14)`, Dist 40, Yaw 0.60, Pitch 0.70 | **Stresstest Schneegrenze:** Felsrippen, Firnfelder und Gipfel. Prüft Gratschärfung, Schnee-Albedo und Übergang von Wald/Fels zu Schnee. |
| `diorama` | Vorlage C (#174) | `(0, 0)`, Dist 115, Yaw 0.70, Pitch 0.62 | Ganze Insel schräg als Diorama: Gebirgskamm, Tieflandflüsse, Küste. Im Spiel Taste F1 (adaptiv: rahmt die Landfläche). |
| `valley` | Vorlage B (#174) | Ziel und Yaw wie `detail`, Dist 30, Pitch 0.40 | Flacher Blick über Tal und Aue bis zum Horizont: Mäander, Bänke, Delta. Im Spiel Taste F2 (adaptiv: größter Lauf, s. u.). |
| `close` | Vorlage A (#174) | Ziel und Yaw wie `coast`, Dist 22, Pitch 0.52 | Schrägsicht auf Hang, Fluss und Küste: Fels, Wald, Kiesbänke, Brandung. Im Spiel Taste F3 (adaptiv: Mündung des größten Laufs, s. u.). |

Die drei Vorlagen-Kameras (Issue #174, Paket E) gibt es auch als
Tasten-Presets im Spiel (`CAMERA_PRESETS` in `game/scripts/Main.gd`). Die
Matrix hält Ziel, Distanz und Yaw je Seed FEST (reproduzierbare Abnahmebilder),
die Tasten rechnen sie beim Drücken aus der laufenden Welt:

- **Diorama (F1):** Kamera so, dass die Landzellen mittig im Bild liegen und
  es in der knapperen Richtung zu 85 % füllen (`Main.frame_land`, geschlossen
  aus FOV und Seitenverhältnis über die konvexe Hülle der Landzellen); Yaw
  bleibt. Mit der Insel ganz im Gitter (#175) war die feste Distanz 115 zu
  weit, die Insel
  füllte rund ein Drittel des Bildes. Die erste adaptive Fassung zielte auf
  die Mitte der Land-Box; in Schrägsicht projiziert die nahe Kante größer, die
  Insel saß unten und füllte nur ~60 % der Höhe (Seed 42, maximiert).
- **Tal (F2) / Nah (F3):** größter Lauf auf dem D8-Netz (`flowArea`,
  `receivers`), Ziel 12 bzw. 4 Welteinheiten oberhalb seiner Küstenmündung,
  Kamera auf der Meerseite mit Blick talaufwärts (`Main.river_view`); verdeckt
  Gelände die Sichtlinie, steigt der Pitch. Das Ziel ist immer eine Landzelle;
  vorher behielten beide den aktuellen Blickpunkt und zeigten je nach Seed fast
  nur Meer. Aus Distanz 60 zeigte „Tal" die ganze Insel statt des Tals; seit
  dem Folgebefund steht es auf 30 (Ziel 12 Einheiten oberhalb der Mündung),
  „Nah" auf 22 (4 Einheiten); der kleinste Zoom-Abstand `CAM_DIST_MIN` sank
  dafür von 30 auf 20.

Gleich bleiben Pitch (alle drei) und Distanz (Tal, Nah), Wächter
`GraphicsMatrixTests.testCameraPresetsMatchTheMatrix`; die adaptive Rechnung
misst `game/tests/ui_layout.gd` mit Godots eigener Projektion nach. Die
adaptive Ansicht einer Welt zeigt `RS_CAMERA=diorama|valley|close`.

### Physikalische Baseline-Kennzahlen der Matrixwelten

Gemessen mit dem headless SimCore-Harness (`GraphicsMatrixTests.testMatrixBaselineMetricsDiagnostic()`,
Produktions-Grid $n = 720$, 112,48 m Weltbreite, $HSCALE = 24.0$):

| Seed | Name | Stadium | max_y | Relief (p95-med) | See-Zellen | Ozean-Zellen | Schnee-Zellen | Wald-Zellen | Kanal-Knoten |
| ---: | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | Flusstal Soča | Jahr 0 (Einlauf) | 16,28 m | 4,42 m | 29.587 | 159.754 | 4.233 | 197.057 | 17.465 |
| 1337 | Flusstal Soča | Jahr 20k | 14,41 m | 4,07 m | 26.780 | 158.237 | 2.722 | 240.319 | 22.779 |
| 1337 | Flusstal Soča | Jahr 100k | 13,89 m | 3,08 m | 31.079 | 157.412 | 793 | 287.707 | 27.426 |
| 42 | Seen- und Beckenplateau | Jahr 0 (Einlauf) | 14,71 m | 4,12 m | 3.606 | 369.113 | 288 | 125.982 | 7.532 |
| 42 | Seen- und Beckenplateau | Jahr 20k | 13,80 m | 3,93 m | 1.183 | 369.046 | 123 | 133.792 | 9.146 |
| 42 | Seen- und Beckenplateau | Jahr 100k | 13,35 m | 3,06 m | 224 | 370.325 | 0 | 135.434 | 11.201 |
| 20 | Hochalpines Massiv | Jahr 0 (Einlauf) | 16,67 m | 4,89 m | 18.533 | 260.497 | 4.410 | 158.644 | 13.343 |
| 20 | Hochalpines Massiv | Jahr 20k | 14,38 m | 4,63 m | 11.188 | 259.669 | 3.311 | 189.860 | 16.184 |
| 20 | Hochalpines Massiv | Jahr 100k | 13,86 m | 3,41 m | 173 | 260.287 | 1.430 | 220.397 | 19.511 |

*Befund der Physik:*
- Der post-orogene Zerfall senkt das Relief über 100.000 Jahre messbar von ~4,4–4,9 m
  auf ~3,1–3,4 m.
- Die Sukzession lässt das Waldfeld kontinuierlich anwachsen (Seed 1337 von 197k auf
  288k Zellen).
- Das hydrographische Netzwerk verzweigt sich stetig (Kanal-Knoten steigen auf allen
  Seeds um 40–60 %).
- Auf Seed 20 bleibt selbst nach 100k Jahren ein substanzielles Schneefeld (1.430
  Zellen) erhalten, während Seed 42 weitgehend schneefrei altert.

### Ausführung und Reproduktion

Das Skript `scripts/graphics-matrix.sh` automatisiert den vollständigen Durchlauf:

```sh
# 1. Alle Aufnahmen für eine Variante erzeugen (seit #174 81):
scripts/graphics-matrix.sh baseline docs/screenshots/graphics-matrix/baseline shot

# 2. Übersicht aller Permutationen auflisten:
scripts/graphics-matrix.sh baseline "" list

# 3. Einzelne Welten oder Kameras filtern:
RS_MATRIX_SEED=1337 RS_MATRIX_YEAR=20000 scripts/graphics-matrix.sh baseline docs/screenshots/graphics-matrix/baseline shot

# 4. Leistungsmessungen (Standbild, Kamerafahrt, Zeitraffer) je Welt durchführen:
scripts/graphics-matrix.sh baseline docs/screenshots/graphics-matrix/baseline timing
```

Seit Spec #156 schreibt der Timing-Modus jedes Ergebnis zusätzlich als Datei
`<ordner>/timing/seed<seed>_<stadium>_<kamera>_<stufe>_<betrieb>.json`
(`betrieb` = `still|orbit|simulation`). Sie enthält die `STUDY_TIMING`-Zeile
(Kennzahlen plus Viewport-Größe, Qualitätsstufe und Render-Gitter; Felder
s. `Flusstal.gd`). Ein Lauf ohne diese Zeile (Absturz vor dem
Messende) bricht das Skript ab.

### Baseline-Bilder und Messungen (Status)

- **Vorhandene Baseline-Bilder:** Die M4-Max-Originalaufnahmen aus `main` für die Referenzwelt
  liegen unter `docs/screenshots/graphics-quality/` vor und entsprechen den Matrix-Kameras:
  - `baseline-overview.png` (entspricht `seed1337_20k_overview.png`)
  - `baseline-detail.png` (entspricht `seed1337_20k_detail.png`)
  (Keine redundanten Binärduplikate im Repo; `scripts/graphics-matrix.sh` exportiert den
  vollständigen Satz, seit #174 81 Ansichten).
- **Baseline-Messwerte der Referenzwelt (M4 Max, 3456×2104, Seed 1337, Jahr 20k):**
  - Standbild: Mittel 8,73 ms, p95 9,12 ms, p99 9,39 ms, Max 10,49 ms (0 Überschreitungen / 1147 Frames)
  - Kamerafahrt: Mittel 8,70 ms, p95 9,12 ms, p99 9,29 ms, Max 9,83 ms (0 Überschreitungen / 1150 Frames)
  - Zeitraffer: Mittel 10,96 ms, p95 11,21 ms, p99 70,08 ms, Max 79,35 ms (39 Überschreitungen / 913 Frames)
- **Offener Punkt:** Die Ausführung der verbleibenden Matrixaufnahmen und
  Frameintervall-Messreihen im maximierten 3456×2104-Fenster erfordert Zugriff auf
  die Zielmaschine (Apple M4 Max). Der Ablauf ist über `scripts/graphics-matrix.sh`
  vollständig automatisiert und vorbereitet.

## Licht und Atmosphäre in der Anwendung (#151)

Stand 9. Oktober 2026. Der Hebel `light` der Studie ist die normale
Darstellung, für jede Welt und jede Kamerarichtung. Einzige Quelle ist
`game/scripts/Lighting.gd`: Sonne, Himmel, Umgebungslicht, AgX, Luftperspektive,
Talnebel, Schattenatlas und Wolkenschatten. Die Wolkenschatten sind eine
gemeinsame Funktion in `game/shaders/clouds.gdshaderinc`, eingebunden in
Terrain-, Band- und Ozean-Shader mit denselben Weltkoordinaten, damit sie ohne
Kante über Ufer und Küste laufen. Ihre Uniforms sind default-frei, die Werte
setzt nur `Lighting.gd`. Die Wasser-Optik reist unverändert über die Brücke
(`SimRender.WaterUniforms`); `Lighting.gd` setzt keine `water_*`-Uniform. Der
neue Himmel ändert nur, was das Wasser spiegelt. Wächter:
`game/tests/lighting.gd` (CI-Marke `LIGHTING_OK`), die Wasserverträge sind
unverändert grün.

### Feste Welt-Sonne

Entschieden am 8. Oktober 2026: eine feste Richtung. Azimut −50° hält die
Startkamera (Yaw 0.7) im Seitenlicht wie in der Studie. Die Höhe stammt aus
einem Vergleich von 28°, 38° und 48° auf Seed 1337, Jahr 20.000, Kamera
`detail` aus vier Richtungen: Sonne im Rücken (Yaw −0.87), Seitenlicht von
beiden Seiten (0.70 und −2.44) und Gegenlicht (2.27).

![Sonnenhöhe aus vier Richtungen](screenshots/graphics-quality/light-sun-elevation.jpg)

- **28°** (Wert der Studie): Im Gegenlicht liegt fast jede der Kamera
  zugewandte Flanke im Schatten, das Relief zerfällt in dunkle Flächen. Genau
  diese Schwäche hatte die Studie bei ihrer Gegenlicht-Variante beobachtet.
- **48°**: alle Richtungen hell, aber die Schatten werden kurz, und das
  Seitenlicht verliert die Modellierung der Grate.
- **38°, gewählt**: Das Gegenlicht bleibt lesbar (Flanken dunkel, aber nicht
  schwarz, Grate mit Lichtkante), im Seitenlicht werfen die Grate noch lange
  Schatten.

Nachtrag Look-Hill-Climber, Iteration 10 (November 2026): Die Höhe steht
jetzt auf **30°**, wärmer (`SUN_COLOR` 1,0/0,85/0,66) und kräftiger
(Energie 2,4). Die lange Schattenwirkung modelliert das Relief auch in der
Totalen, wie es die Referenz `docs/references/zielbild/d-insel-diorama-schoen.jpg`
zeigt. Die Gegenlicht-Schwäche der 28° fängt ein kühleres Himmelslicht ab
(Himmelsanteil 0,80), dazu mehr AgX-Kontrast (1,45) und Sättigung (1,15).
Bewertet mit dem blinden Paarvergleich (`docs/look-hillclimb.md`); Werte und
Begründung stehen in `game/scripts/Lighting.gd`.

Belegt für alle Matrixwelten aus denselben vier Richtungen, je vorher und
nachher (Kamera `detail` je Seed, Jahr 0, 20.000 und 100.000). Das Relief
bleibt in allen Ansichten lesbar:

- [Seed 1337](screenshots/graphics-quality/light-directions-seed1337.jpg)
- [Seed 42](screenshots/graphics-quality/light-directions-seed42.jpg)
- [Seed 20](screenshots/graphics-quality/light-directions-seed20.jpg)

### Vergleichsmatrix vorher/nachher

Alle 54 Matrixansichten, je Seed ein Bogen (Zeilen: Jahr × vorher/nachher,
Spalten: die sechs Kameras):
[Seed 1337](screenshots/graphics-quality/light-matrix-seed1337.jpg),
[Seed 42](screenshots/graphics-quality/light-matrix-seed42.jpg),
[Seed 20](screenshots/graphics-quality/light-matrix-seed20.jpg).

Korrektur an der Matrix aus #150: Die Kamera `backlight` stand bei Yaw −0.87,
also auf dem Sonnenazimut. Damit stand die Sonne im Rücken, es war kein
Gegenlicht. Seit #151 gilt Yaw = Azimut + 180° = 2.269, und zwar in beiden
Spalten des Vergleichs. Die Vorher-Bilder entstanden auf
`e432f18` mit der korrigierten Matrix (dort hat die Studien-Variante `baseline`
noch das alte Licht). Reproduktion auf der Zielmaschine:

```sh
scripts/graphics-matrix.sh baseline /tmp/after shot
RS_MATRIX_CAMERA=detail RS_MATRIX_YAWS=-0.873,0.698,2.269,-2.443 \
  scripts/graphics-matrix.sh baseline /tmp/after-dirs shot
# vorher: dasselbe in einem Worktree auf e432f18 (graphics-matrix.sh von hier kopieren)
```

`graphics-matrix.sh` lief vorher auf macOS nicht (bash 3.2 kennt `declare -A`).
Es braucht jetzt keine assoziativen Arrays mehr. `RS_MATRIX_YAWS` rendert eine
Kamera aus mehreren Richtungen, `RS_MATRIX_QUALITY` legt die Qualitätsstufe der
Messläufe fest. `RS_MATRIX_GAME=<absoluter game-Ordner>` nimmt im Modus `shot`
einen gesicherten Stand statt `game/` auf (Abschluss des visuellen
Hill-Climbers, #341, `LOOK_SATZ=matrix scripts/look/shots.sh`).

### Qualitätsstufen und Leistung

Was `performance` am Licht spart (`Lighting.QUALITY`): 4096er- statt 8192er-
Schattenatlas, zwei statt vier Kaskaden, keine Wolkenschatten; SSAO war dort
schon aus. `balanced` und `quality` tragen dasselbe Licht. `quality`
unterscheidet sich weiter nur im Render-Gitter, und dort dominiert die
Vertexzahl.

M4 Max, maximiert, Viewport 3456×2104, Seed 1337, Jahr 20.000, Kamera `detail`,
`scripts/graphics-matrix.sh … timing` (Flusstal-Szene, Variante `baseline` =
normale Darstellung). Ein sequenzieller Lauf je Zeile ohne parallele Last.
Millisekunden je Frame:

| Stufe | Betrieb | vorher Mittel / p95 / max | nachher Mittel / p95 / max | über 33,3 ms vorher → nachher |
| --- | --- | ---: | ---: | ---: |
| performance | Standbild | 4,09 / 4,07 / 12,03 | 4,69 / 4,73 / 12,31 | 0 → 0 |
| performance | Kamerafahrt | 4,17 / 4,21 / 9,18 | 4,80 / 4,93 / 8,83 | 0 → 0 |
| performance | Zeitraffer | 5,45 / 8,34 / 99,79 | 6,11 / 8,44 / 98,17 | 39 → 39 |
| balanced | Standbild | 13,16 / 13,42 / 13,60 | 16,27 / 17,76 / 18,06 | 0 → 0 |
| balanced | Kamerafahrt | 13,47 / 15,05 / 15,28 | 17,72 / 19,14 / 19,46 | 0 → 0 |
| balanced | Zeitraffer | 16,27 / 48,92 / 80,53 | 20,30 / 48,21 / 79,55 | 39 → 38 |
| quality | Standbild | 21,03 / 21,89 / 22,23 | 21,21 / 21,89 / 22,03 | 0 → 0 |
| quality | Kamerafahrt | 21,31 / 22,62 / 23,14 | 21,26 / 22,78 / 23,00 | 0 → 0 |
| quality | Zeitraffer | 23,08 / 50,84 / 77,18 | 23,00 / 50,08 / 78,23 | 38 → 40 |

Standbild und Kamerafahrt halten das Budget von 33,3 ms in jeder Stufe, auch
im schlechtesten Einzelframe. Das Licht kostet in `balanced` rund 3–4 ms, in
`performance` rund 0,6 ms. In `quality` ist der Unterschied nicht messbar, weil
dort das Render-Gitter die Framezeit bestimmt. Im Zeitraffer überschreiten wie
bisher nur die Sim-Schritte das Budget, gleich oft wie vorher (38–40 Frames je
Lauf). Das ist der bekannte Befund aus der Studie, das Licht erhöht weder ihre
Zahl noch ihre Höhe.

Begründung der `performance`-Einsparung: dieselbe Szene in `performance`,
Kamerafahrt, mit einzeln zurückgedrehten Sparmaßnahmen. Volle Studien-Schatten
mit Wolken 5,53 ms, nur die Wolken aus 5,23 ms, nur Atlas und Kaskaden reduziert
4,96 ms, beides reduziert (gewählt) 4,80 ms. Die Ersparnis von rund 0,7 ms
(~13 %) bleibt in der billigsten Stufe. Die Standbild-Werte dieser Reihe
streuten stärker (5,5–6,6 ms) und sind deshalb nicht aufgeführt.

## Render-Verschiebung von Rinnen und Graten in der Anwendung (#153)

Stand 10. Oktober 2026. Der Hebel `geometry` der Studie ist die normale
Darstellung, für jede Welt, jedes Stadium und jede Kamera. Grobe
Erosionsrinnen (~2,5 km Wellenlänge) und einseitig geschärfte Grate sind eine
echte Verschiebung mit Silhouette und Schattenwurf.

- **Gebacken, nicht pro Vertex.** `game/shaders/relief_bake.gdshader` rechnet
  die Verschiebung in einem Float-SubViewport mit doppelter Sim-Auflösung
  (1440²). `Main.gd` stößt den Pass nur bei einem Terrain-Update an
  (Höhen-Upload, neue Schutzmaske, Band-Bau). Der Terrain-Shader liest nur:
  die Vertex-Stufe die Höhe, die Pixel-Stufe Steigung und Rinnen-Schattierung.
- **Wasser bleibt, wo es ist.** Die Verschiebung ist an der Schutzmaske (#154)
  null, Seen bleiben flach auf ihrem Spiegel (`× (1 − lift)`). Die Bänder
  sampeln weiter die unverschobene Sim-Fläche. Die Gratschärfung hebt nur. Die
  Rinnen graben wie in der Studie auch ein (bis ~0,3 Einheiten), aber nie
  innerhalb der Maske samt Saum. Ein Band liegt also nie über einem gesenkten
  Talboden.
- **Kalibrierung als Vertrag.** Rinnenskala 0.022, Stärke 0.55, Gratschärfung
  2.2 auf 2,5 Zellen Ringradius (weich gedeckelt bei 0,8 Einheiten), das
  Einblendalter der Verformung (20.000 Jahre), Kodierung und Hell-Dunkel der Rinnen (samt den
  Gewichten, mit denen Rinnen und Grate darin eingehen) stehen in
  `SimCore.ReliefRender`. Sie reisen über `SimRender.ReliefUniforms` → `SimNode`
  → `Main.gd` auf Back-Pass und Terrain-Material (Muster der Wasser-Uniforms,
  default-freie Deklarationen). Die Werte sind die abgenommenen Studienwerte,
  plus der Deckel aus der Abnahme (s. u.).
- **Zeitraffer gleitet.** Ein Back-Stand gilt einen Sim-Takt (0,25 s). Statt
  viermal je Sekunde zu springen, backt `Main.gd` abwechselnd in zwei Ziele, und
  der Terrain-Shader blendet über einen Takt vom alten zum neuen Stand
  (`bake_blend`). Pinsel, Zeitsprung und Laden zeigen den neuen Stand sofort.
  Kosten: im A/B-Wechsel (alter gegen neuen Terrain-Shader, je zwei Läufe,
  `balanced`) kein messbarer Unterschied.
- **Pinsel und Kamera** (Entscheidung vom 8. Oktober 2026): Der Raycast
  (`_raycast_surface`) läuft gegen Sim-Höhe plus Verschiebung. Pinselring und
  Kameraziel (`RS_TARGET`) liegen damit auf der sichtbaren Fläche, der Pinsel
  ändert die Sim-Zelle unter dem Treffer. Für die CPU-Seite liest `Main.gd`
  die Backtextur zurück (22 ms GPU-Sync bei n = 720), aber lazy: nur wenn ein
  Raycast sie braucht und ein neuer Back-Pass vorliegt, nie während eines
  Strichs. Im Zeitraffer wird nichts zurückgelesen. Die Orientierung des
  Rückwegs ist gegen die Höhen geprüft (Korrelation mit dem Gratanteil 0,66,
  gespiegelt 0,04, transponiert 0,03).
- **Physik unverändert:** `simperf --hash` vorher und nachher
  `c5f16bebbb66a860` (M4 Max).

Wächter: `SimCoreTests/ReliefUniformsTests.swift` (Tabelle, Deklarationen,
Brücke, nur Lesen im Terrain-Shader), `RenderContractTests` (vollständige Liste
der Überhöhungs-Anwendungen inklusive Back-Pass) und `game/tests/relief.gd`
(CI-Marke `RELIEF_OK`). Dieser prüft: die Uniforms kommen an, im Standbild wird
nicht gebacken und je Sim-Schritt einmal, im Zeitraffer übergeblendet, beim
Pinsel sofort. Auf junger Welt liegt die sichtbare Fläche auf der Sim-Höhe.
Pinselring und Kameraziel liegen auf
der sichtbaren Fläche, und der Pinsel hebt die Sim-Zelle unter dem Treffer.

### Vergleichsmatrix vorher/nachher

Alle 54 Matrixansichten, je Seed ein Bogen (Zeilen: Jahr × vorher/nachher,
Spalten: overview, detail, grazing, backlight, coast, snow; Qualität
`balanced`, maximiert 3456×2104). Vorher ist `64a3a4e`, nachher dieser Stand,
beide mit `scripts/graphics-matrix.sh baseline <ordner> shot`:
[Seed 1337](screenshots/graphics-quality/relief-matrix-seed1337.jpg),
[Seed 42](screenshots/graphics-quality/relief-matrix-seed42.jpg),
[Seed 20](screenshots/graphics-quality/relief-matrix-seed20.jpg).

Sichtprüfung an Steilstrecken: In den Kerbtälern von Seed 1337 (`detail`,
`coast`) und im flachen Blick auf Seed 20 (`grazing`) liegen Flussbänder und
Seeufer weiter sichtbar auf dem Gelände. Die Grate werfen Schatten in die Täler,
verdecken die Bänder aber nicht. Die Godot-Verträge `water_geometry.gd` und
`river_ribbons.gd` sind grün.

![Flacher Blick, Seed 20, Jahr 0: oben vorher, unten nachher](screenshots/graphics-quality/relief-grazing-seed20-0k.jpg)

**Abnahme (10. Oktober 2026), zwei Korrekturen:**

- *„Am Anfang viel zu spiky".* Auf jungem, steilem Relief hob die
  Gratschärfung einzelne Gipfel um bis zu 3,6 Einheiten an. Sie ist jetzt weich
  gedeckelt (`ReliefRender.ridgeCap`, `0.8 · tanh(x / 0.8)`). Gemessen auf
  Seed 1337 (Anhebung in Welteinheiten, Landzellen):

  | Jahr | ohne Deckel p99 / max | Deckel 0,8 p99 / max | Deckel 0,5 p99 / max |
  | --- | ---: | ---: | ---: |
  | 0 | 0,93 / 3,57 | 0,69 / 0,99 | 0,56 / 0,74 |
  | 20.000 | 0,54 / 1,17 | 0,50 / 0,89 | 0,45 / 0,71 |

  0,8 nimmt die Nadeln und lässt das abgenommene Bild bei Jahr 20.000 fast
  unverändert. Verworfen: ein Differenzfilter statt „Höhe minus Ringmittel"
  (Maximum in Jahr 0 nur 3,57 → 2,96, die Spitzen sind mehrere Zellen breit).

  Der Deckel allein reichte nicht („immer noch zu spiky"). Mit Bildern an
  Seed 1337, Kamera `detail`, eingegrenzt: Gratdeckel 0,4 oder Grate ganz aus,
  Rinnenstärke 0,3 oder 0,15 und eine weichgezeichnete Vertex-Abtastung blieben
  in Jahr 0 alle zackig. Das 720er-Gitter ohne Verschiebung sah dagegen fast
  aus wie vorher, ebenso die Verschiebung nur in der Schattierung. Zacken
  entstehen also, sobald Rinnen oder Grate das junge Gelände wirklich
  verformen, und jeder Anteil allein reicht dafür. Gewählt (Projekteigner,
  aus drei Optionen live verglichen): die **Verformung blendet mit dem
  Geländealter ein** (`ReliefRender.geometryAgeYears` = 20.000, Smoothstep ab
  Jahr 0). Schattierung und Normalen wirken von Anfang an voll; bei 20.000
  Jahren steht das abgenommene Bild unverändert. Verworfen: nur die Grate als
  Geometrie (in Jahr 0 noch zackig) und gar keine Verformung (ohne Silhouette
  und Schattenwurf, das Ziel von #153).
- *„Bei 60 J/s springt das Gelände".* Je Back änderte sich die Verschiebung im
  p99 um 0,04 Einheiten, die Sim-Höhe darunter nur um 0,007–0,009: Rinnen und
  Grate verstärken jede Höhenänderung, dazu verschiebt jeder Band-Bau die
  Schutzmaske an Ufern um tausende Zellen. Beides ist Teil der Ableitung und
  bleibt. Die Antwort ist die Überblendung oben. Ein breiterer Steigungs-Stencil
  für die Rinnen änderte den Wert nicht messbar (0,040 → 0,037).

### Qualitätsstufen und Leistung

| Stufe | Render-Gitter vorher → nachher | Verschiebung |
| --- | --- | --- |
| performance | 256 → 256 | an |
| balanced | 384 → 720 (n) | an |
| quality | 720 (n) → 720 (n) | an |

`balanced` und `quality` sind damit gleich: Ein Gitter über n hinaus brachte
in der Studie doppelte Kosten ohne sichtbaren Gewinn, die Normalen kommen aus
der doppelt so feinen Backtextur. `quality` bleibt als Name gültig.
`performance` bleibt bei 256: mit 384 kostete es gemessen 5,25 statt 4,82 ms im
Standbild. Die Verschiebung ist dort trotzdem in Schattierung und Normalen
sichtbar, nur die Silhouette ist gröber.

M4 Max, maximiert, Viewport 3456×2104, Seed 1337, Jahr 20.000, Kamera `detail`,
ein sequenzieller Lauf je Zeile ohne parallele Last
(`RS_MATRIX_QUALITY=<stufe> RS_MATRIX_SEED=1337 RS_MATRIX_YEAR=20000
scripts/graphics-matrix.sh baseline <ordner> timing`). Millisekunden je Frame:

| Stufe | Betrieb | vorher Mittel / p95 / max | nachher Mittel / p95 / max | über 33,3 ms vorher → nachher |
| --- | --- | ---: | ---: | ---: |
| performance | Standbild | 4,62 / 4,60 / 8,68 | 4,82 / 4,78 / 12,54 | 0 → 0 |
| performance | Kamerafahrt | 4,77 / 4,94 / 8,61 | 4,92 / 4,96 / 11,19 | 0 → 0 |
| performance | Zeitraffer | 6,07 / 8,31 / 82,50 | 6,78 / 8,44 / 82,48 | 39 → 39 |
| balanced | Standbild | 14,36 / 15,11 / 15,17 | 17,26 / 17,52 / 18,03 | 0 → 0 |
| balanced | Kamerafahrt | 14,98 / 15,89 / 16,16 | 17,57 / 18,42 / 18,66 | 0 → 0 |
| balanced | Zeitraffer | 16,91 / 49,08 / 80,62 | 20,98 / 49,70 / 81,55 | 40 → 41 |
| quality | Standbild | 17,11 / 17,34 / 17,54 | 17,04 / 17,21 / 17,36 | 0 → 0 |
| quality | Kamerafahrt | 17,59 / 18,34 / 18,50 | 17,57 / 18,44 / 18,74 | 0 → 0 |
| quality | Zeitraffer | 20,91 / 50,51 / 80,24 | 21,60 / 56,08 / 84,81 | 39 → 41 |

Standbild und Kamerafahrt halten das Budget in jeder Stufe, auch im
schlechtesten Einzelframe (max. 18,7 ms). Die Verschiebung selbst kostet kaum
etwas: `quality` hatte schon vorher das 720er-Gitter und bleibt gleich. Die
rund 3 ms in `balanced` sind das dichtere Gitter. Im Zeitraffer überschreiten
wie bisher die Sim-Schritte das Budget, gleich oft (39–41 Frames je Lauf) und
gleich hoch (max. 80–85 ms). Der Back-Pass je Sim-Schritt erhöht weder ihre Zahl
noch ihre Höhe messbar.

## Kronendach in der Anwendung (#152)

Stand 10. Oktober 2026. Der Hebel `canopy` der Studie ist die normale
Darstellung, für jede Welt, jedes Stadium und jede Kamera. Damit hat die
Studie keinen Hebel mehr.

- **Zwei Hälften.** WO Wald steht, rechnet `SimRender.ForestCanopyMask` auf
  der CPU, einmal je Terrain-Update, als R8-Maske in Sim-Auflösung:
  Vegetationsgewicht mit Lichtungs-Rauschen, ohne Wände (Weltsteigung ab 1,2
  dünner, ab 1,8 kein Wald, gemessen über `Terrain.macroSlope` statt der
  Per-Zell-Steigung der Studie, die Rinnen-Textur als Löcher in den Wald
  stanzte), ohne Schnee und Eis, ohne Ufersaum über dem Meer
  und ohne alles, was die Schutzmaske (#154) sperrt. Die Studie rechnete das im
  Shader; als Render-Ableitung ist es deterministisch und headless prüfbar.
  WIE der Wald aussieht, rechnet der Terrain-Shader je Pixel: das Dach ist um
  0,20 Einheiten (≈ 20 m) angehoben und wirft Schatten, darauf Voronoi-Kronen
  von 0,11 Einheiten (≈ 11 m), Laubbaum als Kuppel, Nadelbaum als Kegel,
  dunkle Lücken, Ausdünnen am Rand, und ab etwa einer Krone je Pixel nur noch
  der Mittelwert (kein Flimmern in der Übersicht).
- **Nadelbaum-Anteil nach Höhenband.** Die Studie leitete ihn aus dem
  Vegetationsband ab (`veg_alt_lo − 0.08 … veg_alt_hi`). Produktion nimmt das
  dafür vorgesehene Band `HeightBands.coniferLow/High` mit derselben Formel wie
  `coniferShare` (10–90 %), das bisher nur die Instanzbäume lasen.
- **Kronen-Zufall als Ganzzahl-Hash.** Die Studie würfelte Versatz, Radius
  und Typ jeder Krone mit `ehash`. Dessen Float-Produkt liegt bei
  Kronen-Indizes um 1000 bei ~1e9, und `fract` liefert dort nur noch 0. Im
  Nahzoom standen alle Kronen gleich groß und gleichartig in einem
  regelmäßigen Raster (Projekteigner, 10. Oktober 2026: „viel zu
  gleichmäßig"). Jetzt `crown_hash` (pcg3d auf den Zellindizes). Aus der
  Matrix-Distanz fiel das nicht auf; die Bögen unten stammen noch vom Stand
  davor.
- **Lichtungs-Rauschen.** Das Value-Noise-fBm der Studie, nach Swift portiert.
  Ein erster Versuch mit `SimplexNoise` gleicher Frequenz streute auf mageren
  Hängen sichtbar mehr kleine Waldflecken als das abgenommene Bild; mit dem
  portierten Rauschen liegen die Bestände an denselben Stellen wie in der
  Studie.
- **Kalibrierung als Vertrag.** Alle Schwellen auf der Waldmaske (Anhebung,
  Deckung, dunkle Lücken, Ausdünnen der Kronen), Kronenraster und -radius
  sowie die Dachhöhe stehen in `SimCore.CanopyRender`. Was der Shader braucht,
  reist über `SimRender.CanopyUniforms` → `SimNode` → `Main.gd`
  (default-freie Uniforms). Farben und Kronenneigungen bleiben Optik des
  Shaders wie die Ufer- und Kiesfarben.
- **Zeitraffer gleitet.** Die Waldmaske wird mit jedem Overlay-Upload neu
  hochgeladen; im Zeitraffer blendet der Terrain-Shader vom alten zum neuen
  Stand, statt Kronen an Ufern und Waldrändern umspringen zu lassen. Seit #170
  NICHT mehr mit der Blende der Verschiebung (`bake_blend`): die startet jeden
  Sim-Takt neu, und der Wald sprang an jedem Takt ohne neue Maske
  (Overlay-Drossel 0,30 s, Takt 0,25 s) für ein Bild auf den alten Stand
  zurück. Im Bildschirmvideo des Projekteigners (11. Oktober 2026, 60 J/s) war
  das ein Sprung etwa alle 0,3 s an Lichtungsrändern und in der
  Kronenschattierung. Seit #172 gleitet der Wald mit den übrigen Overlays
  (s. [Zeitraffer-Überblenden](#zeitraffer-überblenden-172)).
- **Wald wächst nach (#167).** Im Zeitraffer wanderten sandfarbene
  Kahlflächen mit den Mäandern: die Schutzmaske stanzte den Wald in jedem
  Bild dort aus, wo gerade ein Band lag, und er sprang sofort zurück, sobald
  es weiterzog. Jetzt hält `RenderState` ein Gedächtnis in Sim-Jahren
  (`ForestCanopyMask.regrow`): Kommt Wasser, ist der Wald sofort weg; zieht
  es sich zurück, wächst er mit `CanopyRender.regrowYears` = 800 J.
  exponentiell nach (`Terrain.relaxFraction`, Zeitraffer und Sprung ergeben
  dasselbe). Wegen der je Krone zufälligen Schwelle kommt er Krone für
  Krone zurück, wandernde Mäander hinterlassen einen offenen Auengürtel.
  Pinsel, Neugenerieren und Laden setzen das Gedächtnis zurück
  (`TerrainChange.edited`/`.replaced`). Messlauf
  `testCanopyChurnDiagnostic` (Seed 1337, Jahr 100.000, Schwellen nach
  #168, Maske alle 25 J.), Anteil der Landfläche, deren Wald je
  100-Jahr-Takt über 0,5 kippt:

  | Fassung | Umkippen je Takt | Waldanteil |
  | --- | ---: | ---: |
  | ohne Gedächtnis (vor #167) | 0,64 % | 19,2 % |
  | τ = 300 J. | 0,38 % | 18,6 % |
  | τ = 500 J. | 0,32 % | 18,3 % |
  | **τ = 800 J. (Produktion)** | **0,26 %** | **17,9 %** |
  | τ = 1200 J. | 0,23 % | 17,6 % |
  | ganz ohne Schutzmaske, ohne Gedächtnis | 0,30 % | 28,9 % |

  Die letzte Zeile ist das Umkippen der Sim-Vegetation allein; das
  Gedächtnis dämpft auch deren Nachwachsen und landet deshalb darunter.
  Zielwert war höchstens die Hälfte von heute (≤ 0,32 %); längere τ machen
  den Auengürtel nur breiter. Vor #168 (mehr Wald) lag der Lauf bei
  0,91 % → 0,40 %. Die Werte weichen von der Tabelle im Ticket ab (1,06 %
  heute), weil der Lauf hier wie der Zeitraffer alle 25 J. eine Maske baut,
  das Wasser mit 0,15 blendet und die Bänder nur im Produktionsdeckel
  (≈ alle 75 J., ab `ribbonRebuildDelta`) neu baut.

  **Nachtrag #273 (2026-12-19): der Messlauf fährt den echten Frame.** Bis
  dahin baute er den Render-Takt von Hand nach und rechnete dabei das Ziel
  von #167 (Grundwald an der Schutzmaske, Gedächtnis nur mit τ). Die
  Produktion hat seit dem Look-Hill-Climber (Nr. 12–14) ein anderes Ziel
  (Galeriewald am Wasser) und ein anderes Gedächtnis (Auwald wächst über
  `CanopyRender.riparianRegrowYears` = 150 J. nach, Rückzug über
  `retreatYears`). Jetzt ruft der Lauf `RenderState.frame(.timelapse)` und
  variiert über `RenderState.forestTarget` τ (`regrowYears`); Auwald und
  Rückzug bleiben die der Produktion. Ausnahme ist die Zeile τ = 0:
  `ForestCanopyMask.regrow` bricht bei τ ≤ 0 sofort ab, dort fehlen also auch
  Auwald-Nachwachsen und Rückzug. Heutige Produktionswelt,
  Seed 1337, M4 Max, Umkippen je Takt / Waldanteil:

  | Fassung | alter Messlauf | echter Frame |
  | --- | ---: | ---: |
  | ohne Gedächtnis (τ = 0, auch ohne Auwald und Rückzug) | 1,45 % / 12,7 % | 3,99 % / 19,1 % |
  | τ = 100 J. | 1,24 % / 12,1 % | 2,81 % / 17,5 % |
  | τ = 200 J. | 1,00 % / 11,6 % | 2,73 % / 17,3 % |
  | τ = 300 J. | 0,88 % / 11,2 % | 2,68 % / 17,2 % |
  | τ = 500 J. | 0,70 % / 10,6 % | 2,63 % / 17,0 % |
  | **τ = 800 J. (Produktion)** | 0,51 % / 9,8 % | **2,58 % / 16,8 %** |
  | τ = 1200 J. | 0,35 % / 9,2 % | 2,55 % / 16,7 % |
  | ganz ohne Schutzmaske, ohne Gedächtnis | 1,01 % / 19,6 % | 1,01 % / 19,6 % |

  Die Reihenfolge und die Drosseln des Handbaus stimmten: das alte Ziel mit
  dem alten Gedächtnis, auf den Puffern des echten Frames gerechnet, gibt
  dieselben Zahlen wie der alte Lauf (τ = 0: 1,45 % / 12,7 %, τ = 800:
  0,51 % / 9,8 %). Der Unterschied liegt in Ziel und Gedächtnis, bei
  τ = 800 zerlegt (einmaliger Lauf, nicht im Repo):

  | Ziel und Gedächtnis | Umkippen je Takt | Waldanteil |
  | --- | ---: | ---: |
  | altes Ziel, nur τ | 0,51 % | 9,8 % |
  | Produktions-Ziel (Galeriewald), nur τ | 1,01 % | 12,9 % |
  | dazu Rückzug über `retreatYears` | 1,03 % | 13,1 % |
  | dazu Auwald über 150 J. statt Rückzug | 2,59 % | 16,4 % |
  | Produktion (beides) | 2,58 % | 16,8 % |

  Das Umkippen im Spiel liegt damit beim Fünffachen dessen, was der alte
  Messlauf auf derselben Welt zeigte, und weit über dem Zielwert von #167
  (≤ 0,32 %, damals auf einer anderen Welt gemessen); der größte Teil kommt
  vom schnellen Nachwachsen des Auwalds. `regrowYears` ist kaum noch ein Hebel
  (2,81 % bei 100 J., 2,55 % bei 1200 J.); der Sprung von τ = 0 auf τ = 100
  (3,99 % → 2,81 %) ist kein reiner τ-Effekt, weil bei τ = 0 auch Auwald und
  Rückzug wegfallen.
  Ob das so bleiben soll, ist offen; die Zahlen der Tabelle oben sind der
  Stand von #167 und mit heutigen nicht vergleichbar.

  Grenzen: Die dt-Invarianz gilt für das Nachwachsen gegen ein festes Ziel.
  Ein Zeitsprung baut die Maske nur je 2000-Jahre-Chunk und sieht die
  Zwischenlagen der Flüsse nicht; nach einem Sprung stehen die Auen deshalb
  grüner als nach demselben Zeitraum im Zeitraffer. Der Pinsel setzt das
  Gedächtnis der ganzen Karte zurück, nicht nur unter dem Strich: nach einem
  Strich stehen alle nachwachsenden Auengürtel sofort wieder voll.
- **Verschiebung im selben Bild.** Tauscht Main die Backtextur der
Verschiebung (`_bake_relief`), rendert die neue erst nach dem Pass. Der Pass
liest in diesem Bild deshalb den zuletzt gerenderten Stand
(`relief_prev_tex`), sonst sprängen die Bäume beim Pinseln um einen
veralteten Bake. Bei angehaltenem Renderloop (Leerlauf) läuft kein Pass.

**Pinsel und Kamera.** Pinselring und Kameraziel liegen auf dem Dach
  (`_surface_y` addiert den Dachzuschlag), der Pinsel ändert weiter die
  Sim-Zelle darunter.
- **Physik unverändert:** `simperf --hash` vorher und nachher
  `c5f16bebbb66a860` (M4 Max).

**Instanzbäume entfallen ganz** (seit #236 wieder zurück, s.
[Einzelbäume](#einzelbäume-236)), samt Auswahl „Vegetation" und Taste V
(`TreeInstanceRenderer`, `treeInstanceBuffer`, `game/tests/tree_count.gd`,
`HeightBands.bearsTrees`). Begründung aus der Matrix: Im richtigen Maßstab
ist ein Baum 0,11 Einheiten breit, in der nächsten Matrixkamera (`grazing`,
Distanz 38) also wenige Pixel; echte Instanzen an Waldrändern brächten dort
keine sichtbare Parallaxe, kosteten aber Drawcalls und einen eigenen
Rebuild-Takt. Im alten Maßstab (≈ 90 m) waren sie genau der Fehler, den #117
behebt. Grenze bleibt: Bei sehr flachem Blick ist das Dach eine Fläche mit
angehobener Kante, keine Silhouette einzelner Bäume.

Wächter: `SimCoreTests/CanopyTests.swift` (kein Wald über Flüssen, Seen und
Bändern samt Nachbarzelle, keiner in Wänden, auf Schnee, im Ufersaum;
Determinismus; Pinsel, Neugenerieren und Laden ohne veralteten Wald;
Nachwachsen dt-invariant, sofortiges Verschwinden bei Wasser;
Vertrag und Uniform-Weg) und `game/tests/canopy.gd` (CI-Marke `CANOPY_OK`:
Uniforms gesetzt, Waldtextur am Material, keine Instanzbäume, Fläche auf dem
Dach; Pinselstrich, Neugenerieren und Laden über die Pfade von `Main.gd`).

### Vergleichsmatrix vorher/nachher

Alle 54 Matrixansichten, je Seed ein Bogen (Zeilen: Jahr × vorher/nachher,
Spalten: overview, detail, grazing, backlight, coast, snow; Qualität
`balanced`, maximiert 3456×2104). Vorher ist `2d9ce40`, nachher dieser Stand,
beide mit `scripts/graphics-matrix.sh baseline <ordner> shot`:
[Seed 1337](screenshots/graphics-quality/canopy-matrix-seed1337.jpg),
[Seed 42](screenshots/graphics-quality/canopy-matrix-seed42.jpg),
[Seed 20](screenshots/graphics-quality/canopy-matrix-seed20.jpg).

Befund: Der Wald folgt der Sim-Vegetation. Bei Jahr 100.000 ist er
entsprechend dicht (Seed 1337 288.000 Waldzellen, s. Baseline-Kennzahlen), und
die Auen um die Flüsse bleiben als offene Wiesenbänder stehen: dort hält die
Sim die Vegetation über Flut- und Ufer-Kill niedrig, dazu kommt der Saum der
Schutzmaske. Flussbänder und Seeufer liegen in allen Ansichten frei.

### Leistung

M4 Max, maximiert, Viewport 3456×2104, Seed 1337, Jahr 20.000, Kamera
`detail`, je Zeile ein sequenzieller Lauf ohne parallele Last (`RS_MATRIX_QUALITY=<stufe> RS_MATRIX_SEED=1337
RS_MATRIX_YEAR=20000 scripts/graphics-matrix.sh baseline <ordner> timing`).
Millisekunden je Frame:

| Stufe | Betrieb | vorher Mittel / p95 / max | nachher Mittel / p95 / max | über 33,3 ms vorher → nachher |
| --- | --- | ---: | ---: | ---: |
| performance | Standbild | 4,97 / 4,95 / 17,19 | 5,32 / 5,30 / 8,86 | 0 → 0 |
| performance | Kamerafahrt | 5,03 / 5,07 / 9,68 | 5,40 / 5,48 / 8,88 | 0 → 0 |
| performance | Zeitraffer | 6,71 / 8,43 / 100,36 | 7,28 / 8,86 / 98,48 | 39 → 39 |
| balanced | Standbild | 17,99 / 18,32 / 18,52 | 19,77 / 20,71 / 20,84 | 0 → 0 |
| balanced | Kamerafahrt | 18,51 / 19,55 / 19,88 | 20,13 / 21,16 / 21,52 | 0 → 0 |
| balanced | Zeitraffer | 21,45 / 49,46 / 79,49 | 22,78 / 52,71 / 79,92 | 44 → 46 |
| quality | Standbild | 19,11 / 20,12 / 20,43 | 18,72 / 19,08 / 19,21 | 0 → 0 |
| quality | Kamerafahrt | 19,67 / 21,50 / 21,72 | 19,37 / 20,57 / 20,87 | 0 → 0 |
| quality | Zeitraffer | 22,38 / 52,54 / 81,27 | 22,61 / 50,92 / 80,55 | 41 → 46 |

Das Kronendach kostet je nach Lauf zwischen nichts und knapp 2 ms je Bild
(neun Kronenzellen je Waldpixel); die Streuung zwischen zwei Läufen derselben
Fassung lag hier bei rund 1 ms (`balanced` nachher in einem früheren Lauf
18,6 statt 19,8 ms, `quality` nachher unter vorher). Standbild und
Kamerafahrt halten das Budget in jeder Stufe, auch im schlechtesten
Einzelframe (max. 21,5 ms). Die Instanzbäume fallen dafür weg. `performance`
bleibt mit rund 5 ms die billige Stufe; das Kronendach ist dort nicht
abgestuft, weil es weniger als 0,5 ms kostet. Im Zeitraffer überschreiten wie
bisher die Sim-Schritte das Budget, gleich hoch (max. 80–100 ms) und
ähnlich oft (39–46 Frames je Lauf, vorher 39–44); die Waldmaske je
Overlay-Upload erhöht die Spitzen nicht messbar.

Nachgemessen auf `overview` (ganze Karte, die meisten Waldpixel) und `grazing`
(flachster Blick, größte Kronen im Bild), Stand mit `crown_hash`, gleiche
Bedingungen, Kamera per `RS_MATRIX_CAMERA=<kamera>` (der Timing-Modus nahm bis
dahin stets `detail`). Nur nachher, Millisekunden je Frame:

| Stufe | Kamera | Standbild Mittel / p95 / max | Kamerafahrt Mittel / p95 / max | Zeitraffer max, über 33,3 ms |
| --- | --- | ---: | ---: | ---: |
| balanced | overview | 15,41 / 15,96 / 16,90 | 15,79 / 16,43 / 17,43 | 96,64, 39 |
| balanced | grazing | 22,44 / 22,87 / 23,24 | 22,08 / 22,46 / 22,85 | 83,20, 41 |
| quality | overview | 15,40 / 15,94 / 16,60 | 15,39 / 15,89 / 16,79 | 81,70, 39 |
| quality | grazing | 21,87 / 22,13 / 22,49 | 22,09 / 22,68 / 22,96 | 85,11, 42 |

Standbild und Kamerafahrt bleiben auch dort im Budget, schlechtester
Einzelframe 23,2 ms (`grazing`); der Zeitraffer liegt im selben Bereich wie
bei `detail`.

### Wald und Wiese (#168)

Stand 11. Oktober 2026. Projekteigner am 10. Oktober zu einem Screenshot um
Jahr 1.800: „Das ist zuviel Wald." Die Schwellen der Waldmaske stammten aus der
Studie (`vegetationLo/Hi` 0,14/0,32) und lagen tief im unteren Teil des
Vegetationsgewichts (bis 0,78); fast jede bewachsene Zelle wurde Wald, in alten
Welten bis 43 % des Landes.

- **Schwellen 0,35/0,55.** Nur dichte Vegetation wird Wald, dazwischen bleibt
  Wiese. Das Lichtungs-Rauschen (`clumpGain` 0,45) bleibt: 0,60 änderte den
  Waldanteil um höchstens 0,6 Punkte, und die Bestände stehen auch so als
  Gruppen.
- **Wiese statt Sand.** Mit dem Wald fiel auf, dass bewachsener Boden ohne Wald
  braun blieb: der Terrain-Shader mischte die Vegetationsfarbe linear mit dem
  Gewicht, 0,3 hieß 30 % Grün auf 70 % Boden. Jetzt wird ein Teil des
  Bodenanteils Gras (`CanopyRender.meadowLo/Hi/Share` 0,08/0,35/0,75, über
  `canopy_meadow_*` an den Shader); Fels und Schnee behalten ihren Anteil.
- **Physik unverändert:** Die Änderung liegt in Render-Vertrag und Shader
  (`CanopyRender`, `CanopyUniforms`, `terrain.gdshader`), kein Sim-Code.

Waldanteil über die Matrix-Seeds, Produktions-Config (`RS_MEASURE=1 … --filter
testCanopyCoverageDiagnostic`). Wald = Waldmaske ≥ 0,5; Wiese = Vegetation
≥ 0,14 ohne Wald (die alte Wald-Schwelle, vergleichbar mit der Ticket-Tabelle;
der Shader tönt schon ab 0,08 leicht grün); Prozent der Landzellen:

| Seed | Jahr | Vegetation ≥ 0,14 | vegW p50 / p90 | Wald vorher | Wald nachher | Wiese vorher | Wiese nachher |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 2.000 | 63,9 | 0,20 / 0,72 | 16,2 | 8,6 | 48,1 | 55,3 |
| 1337 | 20.000 | 76,0 | 0,26 / 0,78 | 21,2 | 11,0 | 55,1 | 65,0 |
| 1337 | 100.000 | 89,4 | 0,33 / 0,78 | 38,3 | 19,2 | 51,1 | 70,2 |
| 42 | 2.000 | 89,5 | 0,34 / 0,73 | 35,7 | 17,5 | 53,8 | 71,9 |
| 42 | 20.000 | 91,6 | 0,36 / 0,76 | 40,0 | 19,9 | 51,5 | 71,6 |
| 42 | 100.000 | 91,9 | 0,38 / 0,78 | 42,7 | 18,6 | 49,2 | 73,2 |
| 20 | 2.000 | 71,9 | 0,25 / 0,65 | 21,7 | 9,9 | 50,6 | 62,0 |
| 20 | 20.000 | 78,6 | 0,29 / 0,71 | 28,4 | 12,8 | 50,5 | 65,7 |
| 20 | 100.000 | 87,3 | 0,38 / 0,78 | 43,4 | 22,0 | 44,0 | 65,4 |

Mitgemessen und nicht genommen: 0,40/0,60 und 0,45/0,65 nehmen nur 1–6 Punkte
mehr weg (Seed 42 bei 100.000 Jahren: 15,2 bzw. 12,7 statt 18,6 %). Der Wald wächst
weiter mit dem Alter, weil die Sim-Vegetation dichter wird, aber nur noch bis
rund ein Fünftel des Landes.

Vergleichsmatrix, je Seed ein Bogen (Zeilen: Jahr × vorher/nachher, Spalten:
overview, detail, grazing, backlight, coast, snow; `balanced`, maximiert
3456×2104, M4 Max). Vorher `f3725d5`, nachher dieser Stand, beide mit
`scripts/graphics-matrix.sh baseline <ordner> shot`:
[Seed 1337](screenshots/graphics-quality/canopy-meadow-matrix-seed1337.jpg),
[Seed 42](screenshots/graphics-quality/canopy-meadow-matrix-seed42.jpg),
[Seed 20](screenshots/graphics-quality/canopy-meadow-matrix-seed20.jpg).
Leistung nicht neu gemessen: Die Maske kostet dasselbe, der Shader rechnet je
Pixel eine Gewichtung mehr.

## Einzelbäume (#236)

Stand 21. November 2026. Der Wald besteht wieder aus Bäumen mit Stamm,
Silhouette und eigenem Schatten. Das nimmt die Entscheidung aus #152 zurück
(Abschnitt oben: „Instanzbäume entfallen ganz"). Deren Begründung stimmte für
maßstäbliche Bäume; die Vorbilder `d` bis `f` überhöhen ihre Bäume aber in
der Übersicht um ein Mehrfaches, und genau das tut jetzt das Kartensymbol.

**Was wo steht.**
- `game/scripts/ForestTrees.gd`: Knoten unter Main, legt einmal vier
  indirekte MultiMeshes an und startet jedes Bild den Platzierungs-Pass.
- `game/shaders/tree_place.glsl`: Compute-Shader, platziert die Bäume.
- `game/shaders/tree.gdshader`: zeichnet sie (Form, Farbe, Gegenlicht).
- `game/scripts/TreeMesh.gd`: die Baumformen, im Code erzeugt, kein Asset.
- Einhängepunkte: `Main._setup_canopy` (anlegen, `tree_instances` am
  Terrain-Material), `Main._forest_lift_at` (ohne Dach-Anhebung), im
  Terrain-Shader `tree_instances` (keine Anhebung, keine gemalten Kronen,
  übrig bleibt der dunkle Waldboden aus dem Fern-Mittelwert des Dachs).

**Platzierung auf der GPU.** Jedes Bild geht `tree_place.glsl` ein festes,
verwackeltes Gitter je Stufe um die Kamera ab. Je Gitterpunkt: Zufall aus
einem Ganzzahl-Hash, Höhe und Render-Verschiebung aus denselben Texturen und
Blenden wie `terrain.gdshader` (`height_tex`, `relief_tex`, je mit Vorgänger),
Waldmaske `forest_tex` mit Vorgänger. Ein Baum steht, wo die Maske unter
seiner ganzen Krone (Mitte, acht Randpunkte, vier auf halbem Weg: so
überspannt auch ein überhöhter Baum keinen schmalen Fluss und keine Wand)
seine eigene Schwelle übertrifft, und wächst über ein Fenster von 0,15 weich mit. Was steht und im
Kamera-Frustum liegt, schreibt der Pass per `atomicAdd` in den Instanzpuffer
eines von vier MultiMeshes und am Ende die Zahl in deren Kommando-Puffer
(`RenderingServer.multimesh_allocate_data(…, use_indirect = true)`):

| Liste | Form | Dreiecke | wofür |
| --- | --- | ---: | --- |
| Nadelbaum nah | Drehkörper, 4 Etagen, Astspitzen | 190 | im Bild, Abstand < 45 (je Baum ±15 %) |
| Laubbaum nah | 6 Laubbüschel (Ikosaeder) | 490 | ebenso |
| fern | Mischform grob | 54 | im Bild, weiter weg |
| Schatten | Mischform grob, nur Schattenkarte | 54 | Abstand < 400, Frustum + 3 Einheiten |

Die CPU schreibt keinen Transform. Sie lädt im Zeitraffer weiter nur die
Waldmaske hoch und gibt dem Pass Kamera, Frustum und Blenden (224 Byte).
Wald weicht Wasser und wächst nach, wie die Maske es vorgibt
(`ForestCanopyMask.regrow`); die Bäume folgen mit der Overlay-Blende weich.

**Kartensymbol.** Die Baumgröße wächst mit dem Abstand d zur Kamera:
k(d) = 1,2 · (d / 16)^0,64, mindestens 1, höchstens 12. In `nah` (Abstand
16) etwa maßstäblich (Baum ≈ 22 m hoch), im Diorama (≈ 150) gut fünffach.
Damit der Wald nicht zuwächst, dünnt er mit 1/k^1,7 aus: Jeder Baum hat einen
Rang und schrumpft weg, sobald Rang · k^1,7 gegen 1 geht (Fenster 0,7 … 1).
Mit dem Exponenten 2 bliebe die Deckung genau gleich; 1,7 lässt die Kronen in
der Ferne leicht überlappen, der Wald wirkt geschlossen. Die Ränge sind auf
sieben Stufen verteilt (Stufe L: [2^−(L+1), 2^−L), Gitterabstand
0,1 · 2^((L+1)/2)); eine Stufe wird nur in ihrem Fenster um die Kamera
abgegangen, außerhalb zeigt sie keinen Baum. Weil die Größe stetig mit dem
Abstand wächst und die Ausdünnung je Baum weich ist, gibt es keine Ringe,
zwischen denen etwas springt. Der Formwechsel nah ↔ grob liegt je Baum
gestreut zwischen 38 und 52 Einheiten; dort ist ein Baum rund 20 Bildpunkte
hoch.

**Arten.** Nadelbaum-Anteil wie im Kronendach (Höhenband `conifer_lo/hi`
plus zwei Bestands-Rauschskalen), um 0,2 zum Nadelbaum verschoben, weil die
Vorbilder `e` und `f` viel Nadelwald zeigen. Laubfarbe mit gelbgrünen
Inseln, Größe 0,75 … 1,2 und Helligkeit ±25 % je Baum.

**Drei Ringe aus dem Ticket, wie umgesetzt.** Nah echte Bäume (190 bzw. 490
Dreiecke), in der Mitte und Ferne die grobe Mischform (54 Dreiecke, opak,
ohne Alpha) statt Impostoren: bei 20 Bildpunkten trägt sie die Silhouette,
kostet kaum mehr als zwei Dreiecke mit Alpha-Test und sortiert nicht. Das
Kronendach bleibt als Waldboden unter allem, auch in der Ferne.

**Schatten.** Nur die Schatten-Liste wirft Schatten, die sichtbaren Bäume
nicht. So zeichnet jede Kaskade einen Baum mit 54 statt bis zu 490
Dreiecken, und Werfer knapp außerhalb des Bilds sind trotzdem dabei.

**Verworfen: Kacheln mit festen Instanzen** (erster Wurf, wie im Ticket
beschrieben). MultiMesh je Kachel und Stufe, Standort und Größe im
Vertex-Shader aus `INSTANCE_ID`, Kacheln ohne Wald per Hintergrund-Thread
ausgeblendet. Gemessen bei 3456×2104 `balanced`, interleaved, je 3 Läufe:
`nah` 19,0 → 68,2 ms Mittel, `tal` 18,6 → 50,0, `diorama` 13,5 → 25,5.
Der Zähler sagte warum: im Hauptpass von `nah` 42 Mio. Primitive für rund
20.000 sichtbare Bäume, mit Schatten 134 Mio. Jede Instanz läuft durch den
Vertex-Shader, auch wenn ihr Baum ausgedünnt ist oder auf Wiese stünde, und
jede Kaskade zeichnet sie noch einmal. Feinere Stufen, kleinere Kacheln,
engere AABBs und ein grobes Schattenmodell brachten `nah` nur auf 41 ms. Der
Compute-Pass verwirft diese Bäume, bevor gezeichnet wird.

**Verschiebung im selben Bild.** Tauscht Main die Backtextur der
Verschiebung (`_bake_relief`), rendert die neue erst nach dem Pass. Der Pass
liest in diesem Bild deshalb den zuletzt gerenderten Stand
(`relief_prev_tex`), sonst sprängen die Bäume beim Pinseln um einen
veralteten Bake. Bei angehaltenem Renderloop (Leerlauf) läuft kein Pass.

**Pinsel und Kamera.** Mit Bäumen hebt das Dach nicht mehr an; Pinselkuppel,
Raycast und Kameraziel liegen auf dem Boden (`_forest_lift_at` = 0), die
Bäume stehen durch die Kuppel hindurch.

**Ohne RenderingDevice** (Compatibility-Renderer, headless, also auch alle
Godot-Vertragstests in CI) gibt es keine Einzelbäume; Main zeigt dann das
Kronendach von #152 wie bisher. `RS_NO_TREES` erzwingt das für A/B im selben
Build. Diagnose: `RS_TREE_STATS=1` druckt alle 30 Bilder die Baumzahlen je
Liste (in `nah` rund 4.000 Nadel-, 6.500 Laub-, 3.700 ferne und 18.000
Schattenbäume, im Diorama 2.000, 700, 16.500 und 19.000).

**Leistung.** Vorläufig auf `origin/main` ohne #235 gemessen, M4 Max,
`balanced`, maximiert auf dem eingebauten Bildschirm (Viewport 3456×2104),
`scripts/timelapse-timing.sh` interleaved alt ↔ neu, je 3 Läufe, Zeitraffer
60 J./s, Median über die Läufe, 21. November 2026, Endfassung dieses Stands
(in `nah` lief bei einem Lauf von neu ein fremdes Godot mit):

| Kamera | alt Mittel / p95 | neu Mittel / p95 |
| --- | ---: | ---: |
| `nah` (17,10; 16; 0; 0,55) | 18,4 / 19,6 ms | 18,5 / 19,4 ms |
| `tal` (Matrix `detail`: −12,−25; 42; 0,7; 0,85) | 17,9 / 19,0 ms | 17,8 / 18,7 ms |
| `diorama` (0,0; 150; 0; 0,62) | 13,0 / 14,1 ms | 13,0 / 13,9 ms |

Der Unterschied liegt im Rauschen; bei 3456×2104 ist `nah` laut #235
GPU-gebunden, zusätzliche GPU-Arbeit wäre also zu sehen. Das Budget von
33,3 ms p95 hält mit Abstand. Die verbindliche Messung folgt auf #235.

**Bilder.** Kontaktbögen vorher | nachher | Vorbild:
[Diorama](look/b-trees/kontaktbogen-diorama.jpg),
[Tal](look/b-trees/kontaktbogen-tal.jpg),
[Nah](look/b-trees/kontaktbogen-nah.jpg); Ausschnitte in voller Auflösung
vorher | nachher: [Nah](look/b-trees/ausschnitt-nah.jpg),
[Diorama](look/b-trees/ausschnitt-diorama.jpg). Kamerafahrt vom Diorama in
die Nahsicht, Zeitraffer 60 J./s, Fahrt zurück:
[Video](look/b-trees/kamerafahrt-zeitraffer.mp4), aufgenommen mit
`scripts/look/tree-flight.sh <ausgabe.mp4>` (Ablauf in
`game/studies/trees/TreeFlight.gd`). Bild-zu-Bild-Differenz im Zeitraffer
(Mittel der Graustufen-Differenz bei 432 px Breite): mit Bäumen Median 0,48,
p95 1,27; derselbe Ablauf mit `RS_NO_TREES` 0,46 und 1,10. Die periodischen
Spitzen (alle 8 Bilder) kommen in beiden von den Flussbändern; während der
Fahrten keine Spitze über dem 2,5-Fachen des Medians.

## Zeitraffer-Überblenden (#172)

Stand 11. Oktober 2026. Im Zeitraffer gleiten alle Geländetexturen von Stand
zu Stand, statt hart zu tauschen (Projekteigner: „weiche Übergänge wie beim
Wald"). Vorher blendeten nur die Verschiebung (`bake_blend`, #153) und der
Wald (#170).

- **Zwei Blenden, je Upload-Takt eine** (`Crossfade` in `Main.gd`):
  `height_blend` für die Höhe (jeder Sim-Takt) und `overlay_blend` für alles,
  was mit den gedrosselten Overlays kommt: Makrofarbe, Materialgewichte,
  Rinnen-Detail, Seespiegel, Wald. Eine geteilte Blende über zwei Takte war
  der Fehler aus #170.
- **Dauer = Abstand zum vorigen Upload** (0,1–0,6 s). Die Overlays kommen
  im Zeitraffer nicht alle 0,30 s, sondern mit jedem zweiten Sim-Takt
  (≈ 0,5 s: die Drossel prüft nur, wenn ein Takt fällt); eine feste Blende
  von 0,25 s hätte die Fläche erst gleiten und dann stehen lassen. Bei
  gleichmäßigem Takt gleitet sie so ohne Halt von Stand zu Stand.
- **Vorgängerstand je Textur** (`*_prev_tex`, `FieldTexture` mit
  `keeps_previous`). Der Terrain-Shader liest die Felder nur über die Helfer
  `height_at`, `hf_at`, `color_at`, `surface_at`, `flow_at`, damit Form,
  Normalen und Farbe denselben Zwischenstand zeigen; das Meer blendet die
  Höhe mit (Küstenlinie). Ohne laufende Blende kostet das nichts, jeder Helfer
  liest dann genau eine Textur.
- **Sofort statt weich:** Pinsel, Zeitsprung, Laden und Neugenerieren.
  Geblendet wird nur ein Zeitraffer-TAKT (`FRAME_TIMELAPSE`), nicht jeder
  Upload bei laufendem Zeitraffer: Neugenerieren pausiert ihn nicht, und die
  neue Welt glitt sonst aus der alten herein (Review #173; gilt seitdem auch
  für die Verschiebung).
  Pinselring, Kameraziel und Raycast lesen die CPU-Höhe und springen weiter;
  das sieht man nur im Zeitraffer, und dort wird nicht gepinselt.
- **Wasser blieb zunächst außen vor** (Rasterwasser über die CPU-EWMA, Bänder
  höchstens einmal je Sekunde neu gebaut); seit #174 blendet es mit, s.
  [Flüsse im Zeitraffer](#flüsse-im-zeitraffer-174).

- **Kosten:** Im Zeitraffer läuft praktisch immer eine Blende, die Helfer
  lesen dann zwei Texturen. `RS_FPS` (Zeitraffer 60 J/s, `balanced`,
  maximiert, M4 Max, vier Paare im Wechsel): vorher 54,4 / 52,8 / 54,3 /
  52,5, nachher 51,0 / 51,8 / 52,7 / 52,2 FPS, Median 53,5 → 52,0
  (18,7 → 19,2 ms je Bild, +0,5 ms, knapp 3 % des Frames). Im Standbild
  läuft keine Blende und es kostet nichts.

Wächter: `SimCoreTests/TimelapseFadeTests.swift` (jede Textur liest über die
Blende ihres Uploads, Main startet jede Blende mit ihrem Upload) und
`game/tests/relief.gd` (Höhe und Overlays blenden im Zeitraffer, enden auf
dem neuen Stand, der Pinsel blendet nicht).

## Flüsse im Zeitraffer (#174)

Stand 13. Oktober 2026. Projekteigner: „Die Wälder haben immer noch das
verbesserte Blending, aber bei 60 J/s springen die Flussveränderungen, statt
dass sie auch blenden." Gemessen mit
`RiverFadeTests.testRiverJumpsPerUploadDiagnostic` (Produktionswelt Seed
1337, Takt wie `Main.gd` bei 60 FPS, 30 s Zeitraffer je Alter; Spannen über
Jahr 0 / 20.000 / 100.000):

| Ausgabe | Takt | Sprung je Upload | vorher |
| --- | --- | --- | --- |
| Flussbänder | Band-Bau alle 1,07 s | Lage Ø 0,23–0,28, p99 2,3–3,6 Zellen (Halbbreite ~2); Alpha p99 0,78–0,87; Halbbreite p99 2,2–2,6 Zellen; 2–3 % der Stützpunkte neu | hart |
| Rasterwasser | Overlays alle 0,53 s | Sichtbarkeit p99 0,36–0,41; 10–13 % der nassen Zellen > 0,1 | EWMA 0,15, dazwischen hart |
| Sedimentfahne | Overlays | 31–53 % der Masse auf Mip-Stufe 3 | hart |
| Bank-/Strand-Sand (A der Makrofarbe) | Overlays | p99 ~1 | `overlay_blend` |
| Schutzmaske | Overlays | ~2000 Zellen kippen | Verbraucher blenden (Verschiebung `bake_blend`, Wald `overlay_blend`) |

- **Rasterwasser und Fahne** hängen jetzt an `overlay_blend` (`water_at` im
  Terrain-Shader, `plume_at` im Meer); die EWMA bleibt, sie glättet den
  Wechsel zwischen den D8-Netzen, die Blende die Stufen dazwischen.
- **Bänder: eigene Blende `ribbon_blend`, Dauer = Band-Deckel**
  (`RIBBON_FADE_SECONDS` == `RenderState.ribbonRebuildSeconds`). Im
  Zeitraffer liegen zwei Bauten nie dichter, die Blende endet also vor dem
  nächsten Bau. Der vorige Bau bleibt als zweites Mesh stehen.
- **Geteilte optische Dicke statt Pixel-Aufteilung** (Nachtrag, Befund des
  Projekteigners Seed 1337 / Jahr 2.305, Retina): die erste Fassung zeigte je
  Pixel genau einen der beiden Stände (Interleaved Gradient Noise, ortsfest).
  Wo die Stände übereinanderliegen, ist das unsichtbar; wo der Lauf gewandert
  ist, zeigte jedes Pixel mal den einen, mal den anderen — körnige Bandränder
  an jedem gewanderten Ufer, im maximierten Fenster deutlich, im
  Zeitraffer praktisch dauernd (bei 1 Bau/s läuft fast immer eine Blende).
  Jetzt zeichnet der neue Stand mit `1 − (1 − a)^t`, der alte mit
  `1 − (1 − a)^(1−t)` (`WaterRender.ribbonFadeOpacity`, Deckel 0,99):
  übereinander lassen beide zusammen genau `1 − a` durch, der stehende Lauf
  deckt also wie ein Band (lineares Mischen: 0,95 → 0,72, pulste im
  Band-Takt); allein liegend blendet ein Stand stetig ein bzw. aus, ohne Korn.
  Ein Vertex-Morph scheidet weiter aus: der Mäander resampelt seine Knoten je
  Schritt, die Topologie zweier Bauten passt nicht zusammen.
- **Kosten nicht gemessen** (kein Godot im Agentenlauf): im Zeitraffer zeichnet
  fast immer das zweite Band-Mesh mit, das Rasterwasser liest zwei Texturen,
  die Fahne zwölf statt sechs Abgriffe. Messung steht aus (`RS_FPS`,
  Zeitraffer 60 J/s, maximiert, interleaved A/B).

Wächter: `SimCoreTests/RiverFadeTests.swift` (Dauer == Band-Deckel, kein
Band-Bau innerhalb der Blende, Verdrahtung in `Main.gd`, geteilte Deckkraft
im Shader, Fahne), `TimelapseFadeTests` (Rasterwasser über `water_at`) und
`game/tests/relief.gd` (Band-Bau im Zeitraffer blendet, endet auf dem neuen
Stand, Neugenerieren blendet nicht).

## Abschluss Spec #156

Stand 10. Oktober 2026. Die vier Hebel der Studie sind die normale Darstellung
für jede Welt, jedes Stadium, jede Kamerarichtung und -distanz; die
Schutzmaske ist ihr gemeinsamer Vorbau:

| Hebel | Ticket | Produktion | Kalibrier-Vertrag | Wächter |
| --- | --- | --- | --- | --- |
| Schutzmaske (Vorbau) | #154 | `SimRender.WaterProtectMask` | `WaterRender.protectSeamCells` | `WaterProtectMaskTests`, `graphics_study.gd` |
| Form | #153 | `relief_bake.gdshader`, `terrain.gdshader` | `ReliefRender` | `ReliefUniformsTests`, `relief.gd` |
| Maßstab | #152 | `SimRender.ForestCanopyMask`, `terrain.gdshader` | `CanopyRender` | `CanopyTests`, `canopy.gd` |
| Licht | #151 | `scripts/Lighting.gd`, `clouds.gdshaderinc` | Konstanten in `Lighting.gd` | `lighting.gd` |
| Rahmen | #155 | `ocean.gdshader` | `WaterRender.ocean*` | `WaterUniformsTests`, `WaterRenderTests` |

Die Physik ist unberührt: SimCore-seitig kamen Render-Verträge hinzu
(`WaterRender`, `ReliefRender`, `CanopyRender`, `RenderContract`); #152, das
als einziges auch Sim-Code anfasste (`Terrain.swift`, `HeightBands.swift`:
`bearsTrees` entfernt), belegte `simperf --hash` vorher und nachher gleich.
Vergleichsmatrix und Messläufe (#150): `scripts/graphics-matrix.sh`, Ergebnisse
je Ticket in den Kapiteln oben.

**Qualitätsstufen.** `performance` rendert ein 256er-Gitter ohne SSAO, Detail
und Material und bleibt mit rund 5 ms je Bild die billige Stufe; `balanced`
und `quality` rendern seit #153 beide in Sim-Auflösung und sind seit #151 auch
im Licht gleich (Begründung: [Qualitätsstufen und
Leistung](#qualitätsstufen-und-leistung-1)). Standbild und Kamerafahrt halten
33,3 ms in jeder Stufe auf den gemessenen Kameras (Seed 1337, Jahr 20.000,
`detail`, `overview`, `grazing`); im Zeitraffer überschreiten wie vor dem
Projekt die Sim-Schritte das Budget, gleich hoch und ähnlich oft (#152:
39–46 statt 39–44 Frames je Lauf). Die übrigen Seeds und Kameras sind nur als
Bild abgenommen, nicht gemessen.

**Status der Studie.** Die Studie ist kein Produktionsweg mehr, sondern Mess-
und Referenzbühne:

- `baseline` ist die Anwendung selbst (`Flusstal.gd` erbt `Main.gd`) und trägt
  die Vergleichsmatrix und die Messläufe.
- `prototype` legte bis #174 D die PBR-Materialien der ersten Runde
  (`materials.gdshaderinc`, sechs CC0-Texturen) darüber. #174 D hat sie durch
  die prozedurale, geomorphologische Materialverteilung ersetzt und mit ihren
  Texturen und dem Material-Hook in `terrain.gdshader` entfernt (s.
  [Material, Schnee, Wolken](#material-schnee-wolken-174-d)). Geblieben ist ein
  `FLUSSTAL_STUDY`-Hook für die Debug-Ansichten (`RS_STUDY_DEBUG`).
- Die Hebel-Schalter sind entfallen: ein gesetztes `RS_STUDY_LEVERS` bricht
  ab, `RS_STUDY_GRID` und `RS_STUDY_RELIEF` liest nichts mehr (s.
  [Reproduktion](#reproduktion)).

**Offen und bewusst nicht Teil von #156:** geomorphologische
Materialverteilung (Fels auf konvex-steil, Schutthalden, Kiesbänke; Fels und
Halden seit #174 D, Kiesbänke folgen mit #174 C), höhere Render-Gitter als n,
Detailstufen der Geometrie nach Kameradistanz.

## Material, Schnee, Wolken (#174 D)

Paket D des Zielbilds #174 (Vorlagen A–C unter `docs/references/zielbild/` auf
`claude/sim-appearance-functionality-643hwl`): der in #156 offen gelassene Punkt
„geomorphologische Materialverteilung" plus Wolkenkörper. Reine Render-Arbeit:
`simperf --hash` vorher (main `55323b5`) und nachher gleich (`c5f16bebbb66a860`,
M4 Max, Produktions-Config).

**Was wo entsteht.** WO ein Material liegt, rechnet
`SimRender.TerrainColorRenderer` je Sim-Zelle (headless, Kalibrierung
`SimCore.MaterialRender`, Wächter `SimCoreTests/MaterialTests.swift`); WIE es
aussieht, rechnet `terrain.gdshader` je Pixel (Uniform-Weg
`SimRender.MaterialUniforms` → `SimNode` → `Main.gd`, default-frei, Wächter
`MaterialTests` und `game/tests/canopy.gd`). Der neue Puffer `covers` reist als
`cover_tex` mit den Overlays (Frame-Schlüssel `cover`, Zeitraffer-Blende wie
`surface_tex`):

| Material | Wo (CPU) | Wie (Shader) |
| --- | --- | --- |
| Fels | Weltsteigung aus `Terrain.macroSlope` 1,50 → 2,60 (56° → 69°), auf Graten bis 0,5 früher, in Rinnen später (Konvexität ±2 Zellen); Bewuchs weicht erst ab 40 % Mineral | dunkelgrau (linear 0,07–0,15 seit „Fels und Wasser" in `docs/zielbild-measurements.md`, vorher 0,20–0,33), Blockton, Runsen auch als Normale, Klüftung triplanar aus Rauschen: Runsen in Fallrichtung (Abstand ~30–60 m, 1,5-fach gestreckt; zweite Oktave und feine Facetten um rund 37° gekreuzt, siehe „Felswände“ in `docs/zielbild-measurements.md`), gestückelte Fugen und Schichtfugen, Breite und Stärke moduliert, in Rinnen des Relief-Bakes (#153) 1,6-fach, auf Rippen 0,4-fach; Schichten aus der Lithologie nur stückweise; auf Rippen mehr Fels, in Rinnen rutscht er als Schutt nach. Die erste Fassung (zwei gerade Kluftscharen, 45 m, in der Waagerechten) las sich auf den Wänden als Drahtgitter (Review PR #177) |
| Schutthalde | Fels in 3 Zellen Reichweite, Steigung im Schüttwinkel (30°–39°), Hohlform | hell, grob gekörnt (5 m), rau |
| Schnee/Firn | Kältedeckung wie bisher (B von `surfaces`) | weiß mit Windverfrachtung |
| Gletschereis | blankes Eis nur im Zehrgebiet (`Terrain.temperature` über 0 °C, ±1 °C weich), darüber Firn | bläulich, Spalten quer zur Fließrichtung ab 22° Gefälle, Seiten- und Mittelmoränen |
| Rohboden (braun) | nur `Terrain.disturb` (Pinsel), klingt mit der Regeneration ab | der alte Bodenton |
| Grund | Rest ohne Bewuchs, Fels, Schutt, Eis, Rohboden | Trockenrasen, über der Vegetationsgrenze steinig; bis #174 war das brauner Boden |
| Talboden-Wiese | flach (unter 0,10 → 0,30) und unter dem Nadelwald-Band (#152) | Wiese, Bewuchs und Grund hell-saftig |

Anknüpfungspunkt Paket B: der A-Kanal von `covers` (Talboden) nimmt alte Bänke
(`barAge`) als zweite Quelle auf (`max`), sobald das Feld existiert; die Stelle
ist in `TerrainColorRenderer` markiert.

**Flächenanteile** (`testMaterialCoverageDiagnostic`, Produktions-Config,
% der Landzellen; „vorher" ist der Stand vor #174 D, im Messlauf als
`LegacyTerrainColor` mitgerechnet):

| Seed | Jahr | Fels vorher | Fels | Halde | Kälte | blankes Eis | Talboden | Grund ≥ 0,5 | Wald vorher | Wald |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1337 | 2.000 | 0,6 | 23,5 | 10,6 | 2,3 | 1,3 | 5,3 | 41,6 | 8,5 | 7,8 |
| 1337 | 20.000 | 0,4 | 16,1 | 5,0 | 1,0 | 0,3 | 12,3 | 48,4 | 10,9 | 10,4 |
| 1337 | 100.000 | 1,0 | 7,5 | 2,2 | 0,2 | 0,0 | 9,3 | 53,3 | 19,3 | 19,0 |
| 42 | 2.000 | 0,9 | 15,5 | 7,5 | 0,4 | 0,2 | 6,2 | 46,2 | 17,8 | 16,6 |
| 42 | 20.000 | 1,3 | 12,8 | 4,0 | 0,0 | 0,0 | 11,3 | 51,7 | 20,4 | 19,5 |
| 42 | 100.000 | 1,6 | 13,1 | 3,9 | 0,0 | 0,0 | 7,1 | 51,9 | 19,3 | 18,3 |
| 20 | 2.000 | 0,4 | 18,9 | 8,7 | 3,5 | 2,2 | 8,4 | 50,0 | 10,0 | 9,2 |
| 20 | 20.000 | 0,6 | 14,5 | 4,3 | 1,6 | 0,5 | 15,6 | 54,1 | 13,0 | 12,4 |
| 20 | 100.000 | 1,3 | 8,8 | 2,1 | 0,4 | 0,0 | 12,2 | 53,2 | 22,6 | 22,1 |

Fels, Halde und Talboden ≥ 0,5 Gewicht; blankes Eis ≥ 0,3 Anteil auf Zellen mit
Kälte ≥ 0,5; Wald = Waldmaske ≥ 0,5. Der Wald bleibt höchstens 22,1 % des
Landes (#168 nicht zurückgedreht); er verliert 0,3–1,2 Punkte an Wände und
Halden. Verworfen: Fels ab 0,70/1,20 (52–63 % Fels, Wald auf ein Viertel),
Halde ohne Hohlform-Bedingung (11–22 % Halde, Wald bis −24 %), Fels VOR dem
Bewuchs ohne Ausweich-Rampe (Wald 8,5 → 6,0 % auf 1337/2.000). Gletscher gibt
es auf den heutigen Welten nur jung und klein (Eisdeckung ≥ 0,1 auf 0,0–4,9 %
des Landes); Paket A hebt den Kamm über die Schneegrenze.

**Wolkenkörper.** `game/shaders/cloud_body.gdshader`: drei gestapelte,
weiche Impostor-Ebenen (Abstand 45 m, höhere nur im Wolkenkern) knapp über dem
oberen Felsband (`HeightBands.rockFull` + 0,6, Main.gd bei jedem Overlay-Upload),
sichtbar nur über Gelände zwischen `rockStart` und `rockFull` (dem Kamm).
Rauschen und Deckungsschwelle sind dieselben wie die der Wolkenschatten
(`clouds.gdshaderinc`, `cloud_cover`). Die Schatten projizieren seit #174 D
entlang der Sonne auf die Wolkenbasis (`cloud_sun_shift`, `cloud_height`) und
liegen damit unter ihrer Wolke; Gipfel über der Basis stehen in der Sonne.
In `performance` sind Körper und Schatten aus (Wächter `lighting.gd`).

**Studie aufgeräumt.** Die PBR-Variante `prototype` (sechs CC0-Texturen,
`materials.gdshaderinc`) ist entfernt; ihr Fels war Kalkstein-hell und
gekachelt, die prozedurale Verteilung ersetzt ihn. Der `FLUSSTAL_STUDY`-Hook
trägt nur noch die Debug-Ansichten (`RS_STUDY_DEBUG`).

**Leistung.** CPU (Material-Pass, interleavtes A/B, 9 Läufe, Median, M4 Max,
n = 720): vorher 0,59–0,80 ms, nachher 1,25–2,08 ms je Overlay-Upload (im
Zeitraffer höchstens alle 0,30 s). Die GPU-Kosten des Shaders (Abnahmepunkt 47:
Standbild und Kamerafahrt ≤ 33,3 ms in `balanced`, maximiert) sind NICHT
gemessen: die Agenten bauen die GDExtension nicht lokal, CI rendert headless.
Neu je Pixel: Klüftung und Körnung nur auf Fels- bzw. Haldenpixeln, Spalten und
Moränen nur auf Eis (alle hinter `material_enabled`, in `performance` aus); die
Wolkenkörper sind drei transparente Ebenen über dem Inselquadrat mit je drei
Rauschoktaven. Die Messung gehört vor das Mergen auf den Referenz-Mac
(`scripts/graphics-matrix.sh baseline … timing`).

**Abnahme (Bildpunkte 31–38).** Bewertet der Projekteigner auf den
Matrix-Bögen und den Vorlagen-Kameras; die Bilder dieses Pakets entstehen auf
dem Referenz-Mac mit `scripts/graphics-matrix.sh baseline`.

### Schnee und Eis an Steilflanken (2026-10-18)

**Befund** (Nahansicht des Kamms, Seed 1337, Jahr 20.000, nach dem
Lawinen-Abgang des Firns in der Sim): über der Schneegrenze war alles eine
gleichmäßig weiße Decke, auch Hörner, Grate und Karwände; Gletscherzungen
waren nicht vom Schnee zu unterscheiden (Abnahmepunkt 36). Zwei Ursachen in
`TerrainColorRenderer`:

1. Die Kältedeckung (`max(Schnee, Eis)`) hing nicht an der Steigung, und „Kälte
   deckt alles" (vor Fels). Gemessen auf den Zellen über 0,5: Schnee liegt mit
   einer mittleren Weltsteigung von 1,36 (44 % über 1,5), Eis mit 1,31 (42 %
   über 1,5).
2. Die Grenze Firn/blankes Eis lag fest bei 0 °C, die Gleichgewichtslinie des
   Gletschers aber seit der Entkopplung bei `iceFirnTemp` = −2 °C: die Zunge
   zwischen −2 und 0 °C lag als Firn unter dem Schnee.

**Fassung** (Kalibrierung `MaterialRender`, nur Render, Sim-Hash unverändert):
Schnee gleitet im Bild ab Weltsteigung 1,4 ab und ist ab 2,2 weg
(`snowShedSlopeLo/Hi`), Eis ab 1,6 bis 2,6 (`iceShedSlopeLo/Hi`, Hängegletscher
halten sich steiler als Schnee); dort bricht der Fels durch. Blankes Eis gilt
relativ zur Eis-Firn-Grenze (`firnTempLo/Hi` ±1 °C um `iceFirnTemp`), und im
Zehrgebiet deckt der Jahresmittel-Schnee der Sim die Zunge nicht mehr zu
(im Sommer schmilzt er dort ab). Verworfen: 0,8/1,5 für den Schnee — in der
Diorama-Kamera fast nur noch graue Gipfel (gegen Punkt 35); 1,2/2,0 ohne
Eis-Abstufung — die Wände blieben weiß, weil das Eis sie deckte; 1,2/2,0 mit
Eis 1,4/2,4 (erste Fassung) — im Vergleich mit den Vorlagen (Bildtafeln zu
Punkt 50) waren die Grate in der Diorama-Kamera grauer als dort; die Stufe
um 0,2 höher hält mehr Schnee auf dem Kamm, die Nahansicht zeigt die Wände
weiter als Fels.

Vorher/nachher: `docs/screenshots/zielbild-174/schnee-steilflanken_seed1337_nah_{vorher,nachher}.jpg`,
`…_seed1337_diorama_…`, `…_seed20_diorama_…`. Wald unverändert
(`testCanopyCoverageDiagnostic`: 12,6–23,2 % des Landes wie vorher). Wächter
`MaterialTests.testSteepFacesShedSnowAndIce`; `testBareIceOnlyBelowTheEquilibriumLine`
prüft jetzt auf flachen Zellen. Kosten: zwei `smoothstep` je Zelle auf der CPU,
im Shader nichts.

## Zielbild #174

Stand 16. Oktober 2026. Das Zielbild (Issue #174, Vorlagen A–C unter
`docs/references/zielbild/`, Abnahmebogen 50 × 2 %) baut auf Spec #156 auf.
Die Pakete A und B ändern die Physik absichtlich (`simperf --hash` ändert
sich), C–E sind Render- und UI-Arbeit. Kennzahlen, Kalibrier-Läufe und
Befunde: `docs/zielbild-measurements.md`.

- **A — Großform:** `generate()` legt die Grate entlang eines Gebirgskamms mit
  Seitenästen (`RangeSkeleton`) statt über die ganze Fläche; zwei bis vier
  Tieflandkorridore laufen vom Kamm zur Küste, kein Land am Gitterrand, und
  der Kamm reicht über die Schneegrenze (Gletscher ab Jahr 20.000). Wächter:
  `ZielbildLandformTests`.
- **B — Mäandergürtel:** `meanderBelt` ersetzt Migration und Ufer-Stempel —
  Kanalbreite als Sim-Größe, Migration nach Howard–Knutson, asymmetrisches
  Bett (Kolk außen, Gleithang innen), Gleithang-Bank auf bankfull mit
  `barAge` als Zustandsfeld, Hals- und Chute-Cutoff; die Aue entsteht aus
  der lateralen Planation. Abnahme der Punkte 9–13 im Zeitmittel je Seed
  (s. Messreihe).
- **C — Fluss, Delta, Küste:** Tiefenfarbe im Band nach Querprofil (UV2.y),
  Sand und Scroll-Rippen aus `barAge` (`SimRender.BarMaterial`), nasse Wiese
  statt Tümpel-Teppich (`WetMeadow`), Strände und Felsküste
  (`CoastMaterial`), Sedimentfahnen je Mündung (`SedimentPlume`) sowie die
  Render-Fixes an bergauf laufenden Bändern und Raster-Abkürzungen auf
  Gleithang-Bänken (s. Messreihe).
- **D — Material, Schnee, Wolken:** s. [Material, Schnee, Wolken
  (#174 D)](#material-schnee-wolken-174-d).
- **E — Bedienung:** Glas-Panels aus EINEM Theme, gezeichnete Icons statt
  Emoji, Pinsel als Gitterkuppel, Kamera-Presets Diorama/Tal/Nah auf F1–F3
  (Wächter `tests/ui_layout.gd`).

Vorher/Nachher-Bögen in `docs/screenshots/zielbild-174/`: je Seed und
Stadium alle neun Matrix-Kameras, oben `main` vor #174, unten der
Integrationsstand — [Seed 1337, Jahr 0](screenshots/zielbild-174/seed1337_0k.jpg),
[Jahr 20.000](screenshots/zielbild-174/seed1337_20k.jpg),
[Jahr 100.000](screenshots/zielbild-174/seed1337_100k.jpg);
[Seed 42, Jahr 0](screenshots/zielbild-174/seed42_0k.jpg),
[Jahr 20.000](screenshots/zielbild-174/seed42_20k.jpg),
[Jahr 100.000](screenshots/zielbild-174/seed42_100k.jpg);
[Seed 20, Jahr 0](screenshots/zielbild-174/seed20_0k.jpg),
[Jahr 20.000](screenshots/zielbild-174/seed20_20k.jpg),
[Jahr 100.000](screenshots/zielbild-174/seed20_100k.jpg).

Die drei Vorlagen-Ansichten über die Tasten-Presets F1–F3 (Diorama, Tal,
Nah; adaptiv, alle drei Seeds):

![Presets F1–F3, Jahr 20.000](screenshots/zielbild-174/presets_20k.jpg)

![Presets F1–F3, Jahr 100.000](screenshots/zielbild-174/presets_100k.jpg)

Die festen Matrix-Kameras sind für die Welten vor der Großform aus A gewählt
und zeigen auf der neuen Welt teils andere Ausschnitte; für das Urteil über
die Vorlagen sind die Preset-Bögen gedacht (s. Messreihe § Vorher/Nachher-Bögen).

**Frame-Zeiten (Abnahmepunkt 47):** Standbild und Kamerafahrt bleiben in
`balanced`, maximiert 3456×2104, im Budget — Zahlen, je Kamera und die
Nachmessung auf dem Endstand stehen in `docs/zielbild-measurements.md`
§ „Bildprüfung und Frame-Zeiten auf dem Referenz-Mac".

**Offene Bildpunkte** (großer See bei flachem Blick milchig, Fels hell und
glatt gegenüber den Vorlagen) und die offenen Sim-Reste: `docs/zielbild-measurements.md` § „Vorher/Nachher-Bögen" und `ROADMAP.md` § Offene Punkte.

## Scan-Materialien, Tilt-Shift und Talnebel (#237)

Look-Strang C. Reine Darstellung: `simperf --hash` vor und nach dem Umbau
`95cf93ca1b40985c` (M4 Max, Produktions-Config), SimCore-Pflichtsuite grün.
Kontaktbögen vorher | nachher | Vorbild: `docs/look/c-materials/`.

**Material.** Fels, Schutt, Kies und Sand kommen aus fünf gescannten
CC0-PBR-Sätzen (Poly Haven, ambientCG; Herkunft und SHA-256 in
`game/assets/materials/MANIFEST.md`, `NOTICE`), gepackt zu zwei
`Texture2DArray` mit je 1024² (`scripts/look/pack_scan_materials.py`, 25 MB im
Repo): Albedo samt Höhe im Alpha, Normale samt Rauheit. Der Packer normiert
die mittlere Helligkeit jeder Albedo auf 0,18 linear und entsättigt sie zur
Hälfte; die Grundfarben bleiben im Shader (Fels dunkelgrau wie seit #174 D).
Das Include `game/shaders/scan_material.gdshaderinc` fragt triplanar über
`textureGrad` ab (die Aufrufer verzweigen je Pixel, Ableitungen kommen einmal
aus `fragment()`):

| Material | Scan | Kachel (Welt) | Projektion |
| --- | --- | ---: | --- |
| Fels groß | `dark_rock_02` (Bänke und Klüfte) | 160 m | triplanar, Potenz 6 |
| Fels Detail | `Rock030` (zerklüftet) | 28 m | triplanar, nur nah (Pixel < 1,2 m) |
| Schutt | `Rocks006` | 55 m | triplanar |
| Kies (Flussbank) | `ganges_river_pebbles` | 30 m | Draufsicht |
| Sand (Strand) | `aerial_beach_02` | 45 m | Draufsicht |

Dazu Schichtbänder nach Welt-Y (35 m Abstand, leicht verbogen, Ton je Bank
und gestückelte Bankfugen mit Schattenstufe), nur auf Wänden. Übergänge
Fels ↔ Schutt und Kies ↔ Sand laufen nach der Scan-Höhe statt linear. Ersetzt
ist die Rausch-Klüftung aus #174 D (`rock_joints`, `scree_grain`, die
Kalibrierung `material_joint_*` und `material_scree_grain`, die Studien
`CliffsDiagnostic`/`CliffsTiming`) und das triplanare Feingran `tri_grain`
(trägt jetzt `top_grain`). Auf steilen Wänden ist das Erosions-Rinnendetail
um bis zu 75 % zurückgenommen: es zog die senkrechten Streifen. WO Fels,
Schutt und Sand liegen, rechnet unverändert `TerrainColorRenderer`.

Zusammenspiel mit #238 (Gelände-Verfeinerung): die Karten für Abtrag,
Ablagerung und Schutt (`amplify_tex`) verschieben in D's
`amplify_material` die Gewichte innerhalb der Zelle; die Scans hier
zeigen nur, wie Fels, Schutt, Kies und Sand dann aussehen. Ein eigener
Karten-Eingang in diesem Strang (`amplify_maps`, erste Fassung) ist
entfernt: er kollidierte im Namen mit D und hätte doppelt umverteilt.

**Tilt-Shift.** `game/scripts/Atmosphere.gd` setzt `CameraAttributesPractical`
mit Nah- und Fern-Unschärfe um den Fokuspunkt: Pinselkuppel, wenn sichtbar,
sonst das Kameraziel (geglättet über 0,15 s). Scharfe Schicht ±16 % (flach)
bis ±32 % (steil) des Fokusabstands, Unschärfe 0,025 (Nahsicht) bis 0,08
(Totale) nach Kameraabstand. Box-Bokeh, niedrige Qualität, ohne Jitter: die
erste Fassung (Hexagon, mittel, Jitter) kostete gemessen 3,2 ms je Bild.
In `performance` aus.

**Talnebel.** `game/shaders/valley_fog.gdshader`: zwei unbeleuchtete,
transparente Lagen, je 1,2 Welteinheiten über dem tiefsten Gelände im Umkreis
von ±22 Zellen (über dem Meer 0,55 über dem Spiegel), sichtbar, wo das
Gelände darunter liegt, in Schwaden gebrochen, in Sonnenfarbe. Stärke nach
Kameraabstand (aus unter 18, voll ab 60 Einheiten): `nah` bleibt klar, `tal`
bekommt einen Hauch, das Diorama Schwaden in den Tälern; hinter dem Fokus
dichter als davor (Tiefenstaffelung). Verworfen: Lage auf dem MITTEL der
Umgebung (auf breiten Talböden lag sie im Boden, Nebel nur als Saum an den
Flanken); beleuchtete Lage (las sich im Talschatten als brauner Schmutz);
volle Deckung bis 0,85 (flutete die Täler, Flüsse verschwanden darunter,
der Fehler der Look-Iterationen 9 und 17). Deckkraft auf Land 0,4: mit 0,65 urteilte der
Bewerter in `diorama` 5:1 gegen den Nebel („milchiger, graubrauner
Dunstschleier“), mit 0,4 noch 4:2; Abnahme am Bild durch den Eigner.

**Leistung** (Zeitraffer, Flusstal-Bühne, `balanced`, maximiert 3456×2104,
M4 Max, interleaved alt/neu nach `scripts/timelapse-timing.sh`, Mittel / p95):

| Stand | Kamera | Läufe | alt | neu |
| --- | --- | ---: | --- | --- |
| erste Fassung | Detail (42) | 6 | 18,0 / 19,1 ms | 20,7 / 22,2 ms |
| erste Fassung | nah (16) | 6 | 18,7 / 19,8 ms | 21,5 / 22,9 ms |
| Zerlegung erste Fassung | Detail | 4 | 18,7 / 20,5 ms | voll 21,5 / 24,0; ohne Tiefenschärfe 18,3 / 19,9; ohne Nebel 20,5 / 22,8 ms |
| Endstand | Detail (42) | 6 (B: 3 ohne fremdes Godot) | 18,8 / 20,7 ms | 19,5 / 22,4 ms |
| Endstand | nah (16) | 6 (4) | 18,8 / 21,2 ms | 18,7 / 20,8 ms |

Die Scans selbst sind billiger als die Rausch-Klüftung, die sie ersetzen
(ohne Tiefenschärfe lag die erste Fassung samt Nebel unter dem alten Stand).
Der Rest in der Detail-Kamera ist Tiefenschärfe und Nebel. Die verbindliche
Messung gegen das Budget kommt nach dem Rebase auf #235 (Render-Skalierung:
dann laufen Material und Bokeh auf 0,45 der Pixel).

**Tiefenschärfe mit MetalFX (#235).** Auf `look-a-budget` (1039909) mit
diesem Zweig obendrauf (Konflikt nur an den `preload`-Zeilen in `Main.gd`):
Fokusband und Unschärfe wie nativ, keine Säume am Wasser
(`docs/look/c-materials/ausschnitt-nah-metalfx.jpg`, links nativ, rechts
MetalFX Spatial 0,67).

**Bewerter** (`scripts/look/judge.sh`, Endstand gegen vorher, 30 Urteile, kein
Gate): A 5 · B 5 · GLEICH 20. `tal` 0:3 für den Endstand („Felsflanken zeigen
Riffelung und Schattierung statt glatter Tan-Flächen“), `nah` 1:0, `diorama`
4:2 gegen ihn, begründet mit dem Talnebel.
## Gelände-Verfeinerung auf der GPU (#238)

Seit November 2026 liefert, wo ein `RenderingDevice` da ist, die
Gelände-Verfeinerung die Render-Verschiebung: Compute-Shader rechnen aus der
Sim-Höhe eine Fläche in vierfacher Auflösung (2880²) und Karten für Abtrag,
Ablagerung, Abfluss und Schutt (`game/scripts/TerrainAmplifier.gd`,
`game/shaders/amplify/`). Sie schreibt in den Vertrag der Backtextur aus dem
Abschnitt „Render-Verschiebung von Rinnen und Graten“ oben, Terrain-Shader,
Pinselkuppel, Raycast und Kameraziel lesen unverändert. Der Back-Pass
(`relief_bake.gdshader`) bleibt der Rückfall für den Compatibility-Renderer,
headless und die Stufe `performance`; der Erosionsfilter je Pixel entfällt
mit Verfeinerung. Aufbau, Bindung an die Sim, Stabilität, Kosten und Bilder:
[docs/look/d-amplify/README.md](look/d-amplify/README.md).
