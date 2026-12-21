# lithos

Prozedurale Gesteinskörper und Haufen für den River Renderer (Issue #344). Reine
CPU-Bibliothek: keine GPU, keine Assets, kein fremder Code. Der Renderer holt
beim Start einen festen Satz (aus dem Cache oder neu gerechnet) und instanziert ihn
auf der GPU.

![Wandfuß, Schutthalde, Kiesbank am Fluss](preview/szene.png)

## API

```rust
pub fn generate(kind: RockKind, rounding: f32, seed: u64) -> Rock;
pub fn generate_sized(kind: RockKind, rounding: f32, size: SizeClass, seed: u64) -> Rock;
pub fn library(seed: u64) -> Vec<Rock>;                   // 10 Arten × 4 Rundungen × 6 Varianten
pub fn library_index(kind: RockKind, stage: usize, variant: usize) -> usize;

pub fn generate_aggregate(kind: AggregateKind, variant: usize, seed: u64) -> Aggregate;
pub fn aggregate_library(seed: u64) -> Vec<Aggregate>;    // 9 Arten × 4 Varianten
pub fn aggregate_index(kind: AggregateKind, variant: usize) -> usize;
pub fn pack(mesh: &Mesh) -> PackedMesh;                   // 20 Byte je Vertex, 16-Bit-Indizes

pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library;

pub struct Library { rocks: Vec<Rock<PackedMesh>>, aggregates: Vec<Aggregate<PackedMesh>> }
pub struct Rock<M = Mesh> { kind, rounding, size, seed, lods: Vec<M>, bounds: Sphere,
                            axes: Axes, support: Support, sink: f32,
                            waterline: Option<Waterline> }
pub struct Aggregate<M = Mesh> { kind, variant, seed, bodies, lods: Vec<M>, bounds: Sphere,
                                 waterline: Option<Waterline>, scour: Option<Scour> }
```

`rounding` läuft stetig von 0 (frisch gebrochen) bis 1 (vom Fluss gerundet). Die
Bibliothek nimmt 0 / 0,3 / 0,65 / 1. `generate` leitet die Größenklasse aus Art und
`seed` ab; sie ändert die Form (kleine Stücke haben weniger Bänke), nicht den
Maßstab. Gleiche Eingabe ergibt bytegleiche Ausgabe, unabhängig von der Zahl der
Kerne. Das gilt je Maschine: Sinus und Kosinus kommen aus der System-libm.

Quellkompatibel zur ersten Fassung, mit einer Ausnahme: `RockKind`, `AggregateKind`
und `Surface` haben neue Werte, ein `match` ohne `_` braucht dafür Arme. Die alten
Werte und Indizes (`library_index`, `aggregate_index`) sind gleich geblieben.

## Schneller Start

`library_cached` liest `cache_dir/lithos-<seed>.bin`: beide Bibliotheken, gepackt,
samt aller Metadaten. Fehlt die Datei oder passt sie nicht, wird neu gerechnet und
die Datei still ersetzt. Der Ordner entsteht bei Bedarf, ohne Schreibrecht wird nur
gerechnet.

| 4-Kern-Linux-Host, release | kalt | warm | Datei |
| --- | ---: | ---: | ---: |
| `lithos`: 240 Steine, 36 Haufen | 19 bis 21 s | 5 bis 22 ms | 12,0 MB |
| `flora`: 156 Bäume, 56 Bodenpflanzen | 2,3 s | 40 bis 63 ms | 33,6 MB |

Die warmen Werte lesen aus dem Dateicache des Betriebssystems, nicht von kalter
Platte. Auf einem Kern dauert der Kaltstart 72 bzw. 8,4 s und ergibt byteweise
dieselbe Datei.

Die Datei beginnt mit Magie, Formatversion, Schlüssel, Länge und Prüfsumme. Der
Schlüssel ist ein Hash über alle Quelltexte des Crates (`build.rs`), Plattform und
`seed`: geänderte Formeln oder Parameter machen alte Dateien von selbst ungültig, eine
Versionsnummer muss niemand pflegen (auch ein geänderter Kommentar rechnet neu).
Nur wer den Aufbau in `store.rs` ändert, erhöht dort `FORMAT`. Geschrieben wird in
eine eigene Datei daneben, dann umbenannt. `store.rs` und `build.rs` stehen wortgleich
auch in `flora`.

## Arten

| Art | `RockKind` | Form |
| --- | --- | --- |
| Granit, Gneis | `Granite` | Quader aus wenigen Kluftblöcken, waagerecht gebankt, mit Abschalungen und Lösungsnäpfen; mit der Rundung zum Wollsack |
| Kalk, Sandstein | `Bedded` | Bänke wechselnder Dicke, treppig zurückspringend, weiche Lagen mit Fuge, oben Karren |
| Schiefer | `Slate` | 3 bis 9 dünne Lagen, jede mit eigenem splittrigem Umriss, schräg einfallend |
| Flussgeröll | `River` | Ellipsoid mit flachen Schliffen, bei kleiner Rundung noch kantig |
| Sturzschutt | `Talus` | Keile und Splitter mit gestuften und muscheligen Bruchflächen |
| Moränenblock | `Moraine` | Bügeleisen: Bug, geschliffene Facetten, parallele Kritzer |
| Felskopf | `Knob` | anstehender Fels: Bankung und zwei Kluftscharen, Blöcke ausgebrochen, gestufte Flanken, verwitterte Kappe; Rücken nach −X (hangauf) |
| Schichtrippe | `Ledge` | Bankpaket, fällt nach +X ein, keilt nach +Z aus und ist an Klüften versetzt |
| Küstenblock | `Coast` | Quader mit Brandungs-Hohlkehle, seewärts (+X) am tiefsten, Fuß gerundet |
| Strandgeröll | `Shingle` | flache Scheiben |

## Dreiecke

Mittel über die 24 Steine je Art bzw. die 4 Varianten je Haufen.

| Körper | LOD0 | LOD1 | LOD2 | LOD3 |
| --- | ---: | ---: | ---: | ---: |
| Granit | 800 | 150 | 36 | 12 |
| Kalk | 733 | 150 | 36 | 12 |
| Schiefer | 733 | 150 | 36 | 12 |
| Flussgeröll | 387 | 110 | 36 | 12 |
| Sturzschutt | 800 | 150 | 36 | 12 |
| Moränenblock | 640 | 150 | 36 | 12 |
| Felskopf | 800 | 150 | 36 | 12 |
| Schichtrippe | 800 | 150 | 36 | 12 |
| Küstenblock | 800 | 150 | 36 | 12 |
| Strandgeröll | 353 | 110 | 36 | 12 |
| Halde (35 Körper) | 7397 | 1688 | 404 | 84 |
| Blockriegel (21) | 3505 | 912 | 268 | 84 |
| Kies (40) | 7028 | 1568 | 400 | 84 |
| Spülsaum (34) | 4342 | 1159 | 411 | 84 |
| Küstenblöcke (26) | 3151 | 796 | 282 | 84 |
| Strandgeröll-Saum (40) | 6966 | 1568 | 400 | 84 |
| Blockstufe (26) | 4343 | 1119 | 309 | 84 |
| Uferanbruch (31) | 4101 | 1000 | 330 | 84 |
| Geröllzunge (40) | 4449 | 1085 | 416 | 84 |

Einzelne Steine überschreiten bei LOD1 die 150 (1 von 240 im Testsatz, Testschranke
420): der Vereinfacher gibt lieber das Budget auf, als ein Dreieck umzustülpen.
LOD0 der Haufen ist teuer, weil 21 bis 40 Körper darin stecken.

Vorgeschlagene Umschaltung nach Pixelgröße: Steine LOD0 ab 80, LOD1 ab 26, LOD2 ab
10, darunter LOD3. Haufen LOD0 ab 220, LOD1 ab 110, LOD2 ab 40, darunter LOD3.

## Vertex (52 Byte, 13 × `f32`)

| Attribut | Bedeutung |
| --- | --- |
| `position` | Schwerpunkt der Auflage im Ursprung, +Y oben, größte Ausdehnung 1. Kein Punkt eines Steins liegt unter y = 0. |
| `normal` | Einheitsnormale aus dem Feld. Ab 30° ist die Kante hart (doppelte Vertices), darunter weich. |
| `color` | Linearer Albedo-FAKTOR, im sichtbaren Mittel 1. Mit der Gesteinsfarbe des Geländes multiplizieren. |
| `ao` | Himmelslicht gegenüber einer freien Fläche gleicher Neigung, Boden eingeschlossen. Das Hemisphärenlicht des Renderers kommt also ohne Doppelzählung dazu. |
| `face` | Flächenart (`Surface`), je Dreieck konstant: 0 frischer Bruch, 1 verwittert (Flechten), 2 Schicht- oder Schlifffläche, 3 Unterseite (feucht), 4 Treibholz, 5 Feinmaterial (Farbe vom Boden nehmen, nicht vom Gestein). |
| `up` | 1 = flach und nach oben offen: Schnee, Moos. |
| `edge` | Krümmung: 0 Fuge, 0,5 eben, 1 Grat. Für Kantenabrieb und Schmutz. |

Die Meshes sind geschlossen, Backface-Culling ist erlaubt.

## Setzen

- `sink`: um so viel (mal Maßstab) entlang der Geländenormale absenken.
- `support`: Auflage als Ellipse (`half`, `angle` gegen +X in Richtung +Z, `area`),
  etwa für einen Kontaktschatten oder die Prüfung, ob der Stein auf dem Fels steht.
- `axes`: Hauptachsen, lang nach kurz, mit halben Ausdehnungen.
- Lose Steine liegen in ihrer stabilsten Lage, die längste waagerechte Achse zeigt
  nach +X. Bei Schiefer und Schichtrippe ist +X die Einfallsrichtung.
- `waterline` (nur Körper und Haufen am Wasser): Wasserspiegel auf `level` legen,
  zwischen `level` und `splash` ist der Stein überspült, also dunkel und ohne Moos.
  `toward` zeigt vom Land zum Wasser. Wasser steht, wo `dot(p.xz, toward) >= shore`;
  `shore` = −1 heißt, der ganze Körper steht im Wasser.
- `scour` (nur Blockstufe): Mulde für den Kolk im Flussbett, als Ellipse mit Tiefe.
- `world_size()` an `SizeClass` und `AggregateKind` schlägt Maßstäbe vor.
- **Dachziegellagerung:** Einzelnes Geröll am Fluss legt sich flach und fällt
  stromauf ein. Fluss nach +X heißt: die Hochachse um 15 bis 30° nach −X kippen, die
  lange Achse quer zur Strömung (also um Y um 90° drehen). Der Kies-Haufen hat das
  schon.

## Haufen

| `AggregateKind` | Aufbau | Achsen |
| --- | --- | --- |
| `Talus` | Haldenausschnitt, unten und außen grob, oben fein. Variante 0 Bruchschutt, 1 Kalk, 2 Schiefer, 3 Granit | +X hangab, y = 0 ist die Böschung |
| `BoulderBar` | Blockriegel quer zum Fluss | Fluss nach +X, Riegel längs Z |
| `GravelPatch` | Kies, stromauf geneigt, Bankkopf grob, Ende fein | Fluss nach +X |
| `DriftLine` | Geröllsaum mit Treibholz | Saum längs X, Wasser bei +Z |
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
tragen Näpfe und Schalen; die Hohlkehle und der Versatz der Schichtrippe stecken
ebenfalls im Feld.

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
weichen Steine und Haufen in den Tests höchstens so weit ab: LOD1 7 / 7 %
(Schichtrippe 10 / 12 %), LOD2 4 / 7 %, LOD3 13 / 14 % (Fläche / Helligkeit).

## Gepacktes Format (20 Byte)

Dieselben vier Vertexformate wie `flora`, ein Vertex-Layout reicht für beide.

| Feld | Vertexformat | Inhalt | Fehler höchstens |
| --- | --- | --- | --- |
| `position_ao` | `Snorm16x4` | Position in den Bounds des Meshs, w = `ao` | 1/65534 der halben Kantenlänge; 2e-5 |
| `normal` | `Snorm16x2` | oktaedrisch | 1e-4 rad |
| `color_face` | `Unorm8x4` | Wurzel des halben Farbfaktors, a = `face` / 5 | 0,008; `face` exakt |
| `up_edge` | `Unorm16x2` | `up`, `edge` | 2e-5 |

Je Mesh kommen `center` und `extent` dazu. Indizes sind `u16`, beim Zusammenlegen in
einen Puffer also mit `base_vertex` zeichnen. `PackedMesh::unpack` rechnet dasselbe
auf der CPU.

```wgsl
struct LithosIn {
    @location(0) position_ao: vec4f,
    @location(1) normal: vec2f,
    @location(2) color_face: vec4f,
    @location(3) up_edge: vec2f,
}

fn oct_decode(e: vec2f) -> vec3f {
    let z = 1.0 - abs(e.x) - abs(e.y);
    let t = max(-z, 0.0);
    return normalize(vec3f(e - select(vec2f(-t), vec2f(t), e >= vec2f(0.0)), z));
}

let position = mesh.center + in.position_ao.xyz * mesh.extent;
let ao = in.position_ao.w;
let normal = oct_decode(in.normal);
let tint = 2.0 * in.color_face.rgb * in.color_face.rgb;   // Faktor um 1, linear
let face = u32(round(in.color_face.a * 5.0));             // @interpolate(flat)
let up = in.up_edge.x;
let edge = in.up_edge.y;
```

Das WGSL ist hier nur gelesen, nicht übersetzt: das Crate kennt kein wgpu.

## Befehle

```sh
cargo test --release -p lithos                        # etwa 90 s
cargo clippy -p lithos --all-targets --features preview
cargo run --release -p lithos --features preview --bin lithos-preview   # alle Bögen, etwa 50 s
cargo run --release -p lithos --features preview --bin lithos-preview -- /tmp/aus szene
```

## Kontaktbögen und was noch künstlich wirkt

- `arten-hartgestein.png`, `arten-geschichtet.png`, `arten-wasser.png`: je Zeile
  Rundung 0 / 0,3 / 0,65 / 1 und zwei weitere Varianten, LOD0.
- `felsen-vorher-nachher.png`: Felskopf und Schichtrippe, oben die erste Fassung.
- `klein-40.png`: 14 Steine je Art bei 40 Pixeln.
- `lod-kette.png`: 200/60/20/6 Pixel, je Größe zwei benachbarte Stufen, rechts alle
  Stufen gleich groß.
- `haufen.png`, `haufen-wasser.png`: je zwei Varianten, dann die LOD-Kette.
- `szene.png`, `szene-kueste.png`, `szene-stromschnelle.png`: alles zusammen in einem
  Maßstab. Wasser, Schaum und Boden sind Kulisse der Vorschau, nicht Teil des Crates.

![Küste mit Brandungsblöcken und Strandgeröll](preview/szene-kueste.png)
![Stromschnelle mit Blockstufen](preview/szene-stromschnelle.png)

Bei 40 Pixeln trennen sich alle Arten nach der Silhouette: Granit als gebankter
Quader, Schutt als Keil, Moräne als abgestumpftes Bügeleisen. Am nächsten liegen sich
stark gerundeter Granit und Moräne sowie Granit und Küstenblock von der Landseite.

- Die Flächen wirken weiter etwas knetig. Körnung gibt es in der Geometrie nicht, der
  Renderer braucht eine triplanare Mikrotextur, die `face` und `edge` liest.
- LOD1 der Schichtrippe ist in Großaufnahme grob: 150 Dreiecke reichen für Versatz und
  Bänke nicht. Lieber erst unter 60 Pixeln umschalten statt unter 80.
- Der Felskopf trägt oft einen einzelnen Restblock auf der Kappe. Viele Köpfe
  nebeneinander verraten das; drehen und verschieden tief einsenken hilft.
- Einzelne Abschalungen am Granit sehen wie flache Krater aus.
- Die Fächer aus Feinmaterial (Uferanbruch, Geröllzunge) sind glatte Flächen mit
  sichtbarem Rand. Sie brauchen die Bodenfarbe und -textur des Geländes, sonst liegen
  sie als brauner Fleck da.
- Karren sind mit 800 Dreiecken nur als breite Mulden darstellbar.
- Geröll zeigt an den Schliffkanten bei 200 Pixeln gerade Dreieckskanten.
- LOD3 ist in Großaufnahme ein Kristall; bei 6 Pixeln (Lupe) ist kein Unterschied zu
  sehen. LOD3 der Haufen trägt erst unter etwa 40 Pixeln.
- Die Vorschau hat harte Schlagschatten, aber keine Mikrotextur und kein Moos. Im
  Renderer ist das Crate noch nicht erprobt.
