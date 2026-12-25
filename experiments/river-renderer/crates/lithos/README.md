# lithos

Prozedurale Gesteinskörper und Haufen für den River Renderer (Issue #344). Reine
CPU-Bibliothek: keine GPU, keine Assets, kein fremder Code. Der Renderer holt
beim Start einen festen Satz (aus dem Cache oder neu gerechnet) und instanziert ihn
auf der GPU.

## API

Einstieg ist `library_cached`; Signaturen: `cargo doc -p lithos --open`.

`rounding` läuft stetig von 0 (frisch gebrochen) bis 1 (vom Fluss gerundet). Welche
Arten, Rundungen und Haufen er braucht, gibt der Renderer an (`ROWS` und `PILES` in
`passes/boulders/library.rs`). `generate` leitet die Größenklasse aus Art und `seed`
ab; sie ändert die Form (kleine Stücke haben weniger Bänke), nicht den Maßstab. Gleiche Eingabe ergibt bytegleiche Ausgabe, unabhängig von der Zahl der
Kerne. Das gilt je Maschine: Sinus und Kosinus kommen aus der System-libm.

## Schneller Start

`library_cached` liest `cache_dir/lithos-<seed>.bin`: alle verlangten Meshes, gepackt.
Fehlt die Datei oder passt sie nicht, auch zur Auswahl, wird neu gerechnet und die
Datei still ersetzt. Der Ordner entsteht bei Bedarf, ohne Schreibrecht wird nur
gerechnet.

Die 30 Steine und 18 Haufen des Spiels sind gepackt 3,7 MB groß. Der Renderer braucht
dafür auf einem Linux-Host mit 8 Kernen kalt rund 3,5 s, warm rund 10 ms (release, je
ein Lauf bei fremder Last; warm aus dem Dateicache des Betriebssystems).

Den Schlüssel und den Aufbau der Datei beschreibt `crates/bake/src/store.rs`. Jede
Änderung an den Quellen des Crates oder von `bake` macht alte Dateien ungültig, auch ein
geänderter Kommentar.

## Arten

| Art | `RockKind` | Form |
| --- | --- | --- |
| Granit, Gneis | `Granite` | Quader aus wenigen Kluftblöcken, waagerecht gebankt, mit Abschalungen und Lösungsnäpfen; mit der Rundung zum Wollsack |
| Kalk, Sandstein | `Bedded` | Bänke wechselnder Dicke, treppig zurückspringend, weiche Lagen mit Fuge, oben Karren |
| Schiefer | `Slate` | 3 bis 9 dünne Lagen, jede mit eigenem splittrigem Umriss, schräg einfallend |
| Flussgeröll | `River` | Ellipsoid mit flachen Schliffen, bei kleiner Rundung noch kantig |
| Sturzschutt | `Talus` | Keile und Splitter mit gestuften und muscheligen Bruchflächen |
| Moränenblock | `Moraine` | Bügeleisen: Bug, geschliffene Facetten, parallele Kritzer |
| Küstenblock | `Coast` | Quader mit Brandungs-Hohlkehle, seewärts (+X) am tiefsten, Fuß gerundet |
| Strandgeröll | `Shingle` | flache Scheiben |

## Dreiecke

Die Budgets je Art und Stufe stehen in `budgets` (`lib.rs`), die der Körper im Haufen in
`BUDGETS` (`aggregate.rs`). Bei LOD1 gibt der Vereinfacher lieber das Budget auf, als ein
Dreieck umzustülpen (Testschranke 420; im Testsatz bleiben alle 192 Steine unter 150).
LOD0 der Haufen ist teuer, weil 23 bis 40 Körper darin stecken. Umgeschaltet wird in
`shaders/passes/boulders/cull.wgsl`.

## Vertex (52 Byte, 13 × `f32`)

| Attribut | Bedeutung |
| --- | --- |
| `position` | Schwerpunkt der Auflage im Ursprung, +Y oben, größte Ausdehnung 1. Kein Punkt eines Steins liegt unter y = 0. |
| `normal` | Einheitsnormale aus dem Feld. Ab 30° ist die Kante hart (doppelte Vertices), darunter weich. |
| `color` | Linearer Albedo-FAKTOR, im sichtbaren Mittel 1. Mit der Gesteinsfarbe des Geländes multiplizieren. |
| `ao` | Himmelslicht gegenüber einer freien Fläche gleicher Neigung, Boden eingeschlossen. Das Hemisphärenlicht des Renderers kommt also ohne Doppelzählung dazu. |
| `face` | Flächenart (`Surface`), je Dreieck konstant: 0 frischer Bruch, 1 verwittert (Flechten), 2 Schicht- oder Schlifffläche, 3 Unterseite (feucht), 5 Feinmaterial (Farbe vom Boden nehmen, nicht vom Gestein). |
| `up` | 1 = flach und nach oben offen: Schnee, Moos. |
| `edge` | Krümmung: 0 Fuge, 0,5 eben, 1 Grat. Für Kantenabrieb und Schmutz. |

Die Meshes sind geschlossen, Backface-Culling ist erlaubt.

## Setzen

- Lose Steine liegen in ihrer stabilsten Lage, die längste waagerechte Achse zeigt
  nach +X. Bei Schiefer ist +X die Einfallsrichtung.
- `waterline` (nur Körper und Haufen am Wasser): Wasserspiegel auf `level` legen,
  zwischen `level` und `splash` ist der Stein überspült, also dunkel und ohne Moos.
  `toward` zeigt vom Land zum Wasser. Wasser steht, wo `dot(p.xz, toward) >= shore`;
  `shore` = −1 heißt, der ganze Körper steht im Wasser.
- `scour` (nur Blockstufe): Mulde für den Kolk im Flussbett, als Ellipse mit Tiefe.
- **Dachziegellagerung:** Einzelnes Geröll am Fluss legt sich flach und fällt
  stromauf ein. Fluss nach +X heißt: die Hochachse um 15 bis 30° nach −X kippen, die
  lange Achse quer zur Strömung (also um Y um 90° drehen). Der Kies-Haufen hat das
  schon.

## Haufen

| `AggregateKind` | Aufbau | Achsen |
| --- | --- | --- |
| `Talus` | Haldenausschnitt, unten und außen grob, oben fein. Variante 0 Bruchschutt, 1 Kalk, 2 Schiefer, 3 Granit | +X hangab, y = 0 ist die Böschung |
| `GravelPatch` | Kies, stromauf geneigt, Bankkopf grob, Ende fein | Fluss nach +X |
| `SurfBlocks` | Küstenblöcke mit Hohlkehle, rundes Geröll am Fuß | See bei +X |
| `ShingleBeach` | flache Scheiben, seewärts einfallend, grob am Strandwall, fein am Wasser | See bei +X, Saum längs Z |
| `BoulderStep` | große Blöcke quer im Lauf, verkeilt, Kolk dahinter | Fluss nach +X; breite Flüsse brauchen zwei nebeneinander |
| `BankSlump` | frische Blöcke auf einem Fächer aus Feinmaterial | Prallhang bei −X, Fluss bei +X |
| `FanTongue` | Geröllzunge, Stirn und Ränder grob | talab nach +X |

Die Körper werden auf ein Höhenraster fallen gelassen und stecken ein Stück unter
y = 0. `ao` rechnet gegen alle Körper des Haufens, die Zwickel sind also dunkel.
Haufen gegeneinander kennen sich nicht. LOD3 fasst die Körper zu 7 Buckeln zusammen.

## Verfahren

**Form.** Ein Körper ist ein Distanzfeld aus Kluftzellen, jede ein Schnitt von
Halbräumen (Klüfte, Schichtflächen). Dazu kommen eine gemeinsame Hülle, muschelige
Ausbrüche, flaches Relief und die Auflage-Ebene. Gründe gegen reine Halbraum-
Schnitte: Fugen, zurückspringende Bänke und Ausbrüche sind nicht konvex. Gegen eine
verrauschte Kugel: Bruchflächen und Kanten entstehen aus Ebenen, nicht aus Rauschen.
`rounding` ist der Radius, mit dem Ebenen ineinander übergehen, und wirkt deshalb
zuerst an den Kanten. Bruchflächen sind gestuft oder muschelig, verwitterte Flächen
tragen Näpfe und Schalen; auch die Hohlkehle steckt im Feld.

**Netz.** Marching Tetrahedra auf einem Gitter mit eigenen Reihen auf den
Schichtfugen. Das Netz ist damit von Haus aus eine geschlossene Fläche.

**LOD0 und LOD1.** Kantenkollaps mit Fehlerquadriken. Als Startebenen dienen die
Tangentialebenen des Feldes, nicht die des Rohnetzes: zwei Punkte links und rechts
einer Bruchkante verschmelzen so genau auf der Kante. Danach kippt `refine` in drei Runden Kanten und
setzt Eckpunkte auf das Feld zurück, sobald die Dreiecke ringsum dadurch näher an der
Form liegen. Das hat die Sägezähne und dunklen Splitter der ersten Fassung beseitigt.

**LOD2 und LOD3.** Konvexe Hülle mit 20 bzw. 8 gierig gewählten Ecken.

**Eichung.** Ein kleiner Software-Rasterizer misst jede Stufe in drei Ansichten und
gleicht Silhouettenfläche und Helligkeit an LOD0 an. Aus NICHT geeichten Richtungen
weichen Steine und Haufen in den Tests höchstens so weit ab: LOD1 2 / 3 %,
LOD2 4 / 7 %, LOD3 13 / 14 % (Fläche / Helligkeit).

## Gepacktes Format (20 Byte)

| Feld | Vertexformat | Inhalt | Fehler höchstens |
| --- | --- | --- | --- |
| `position_ao` | `Snorm16x4` | Position in den Bounds des Meshs, w = `ao` | 1/65534 der halben Kantenlänge; 2e-5 |
| `normal` | `Snorm16x2` | oktaedrisch | 1e-4 rad |
| `color_face` | `Unorm8x4` | Wurzel des halben Farbfaktors, a = `face` / 5 | 0,008; `face` exakt |
| `up_edge` | `Unorm16x2` | `up`, `edge` | 2e-5 |

Je Mesh kommen `center` und `extent` dazu. Indizes sind `u16`, beim Zusammenlegen in
einen Puffer also mit `base_vertex` zeichnen. `PackedMesh::unpack` rechnet dasselbe
auf der CPU.

Den Rückweg im Shader rechnet `vs_main` in `shaders/passes/boulders/boulders.wgsl`.

## Befehle

```sh
cargo test --release -p lithos                        # etwa 17 s auf 8 Kernen
cargo clippy --release -p lithos --all-targets
```

## Was noch künstlich wirkt

Bei 40 Pixeln trennen sich alle Arten nach der Silhouette: Granit als gebankter
Quader, Schutt als Keil, Moräne als abgestumpftes Bügeleisen. Am nächsten liegen sich
stark gerundeter Granit und Moräne sowie Granit und Küstenblock von der Landseite.

- Die Flächen wirken etwas knetig. Körnung gibt es in der Geometrie nicht, die legt
  der Renderer darüber (`shaders/passes/boulders/boulders.wgsl`).
- Einzelne Abschalungen am Granit sehen wie flache Krater aus.
- Die Fächer aus Feinmaterial (Uferanbruch, Geröllzunge) sind glatte Flächen mit
  sichtbarem Rand. Sie brauchen die Bodenfarbe und -textur des Geländes, sonst liegen
  sie als brauner Fleck da.
- Karren sind mit 800 Dreiecken nur als breite Mulden darstellbar.
- Geröll zeigt an den Schliffkanten bei 200 Pixeln gerade Dreieckskanten.
- LOD3 ist in Großaufnahme ein Kristall; bei 6 Pixeln (Lupe) ist kein Unterschied zu
  sehen. LOD3 der Haufen trägt erst unter etwa 40 Pixeln.
- Die Vorschau hat harte Schlagschatten, aber keine Mikrotextur und kein Moos.
