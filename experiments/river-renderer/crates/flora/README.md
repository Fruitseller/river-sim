# flora

Prozedurale Baum- und Strauch-Meshes für den River Renderer (Issue #344). Reine
CPU-Bibliothek: keine GPU, keine Assets, kein fremder Code. Der Renderer erzeugt
beim Start einen festen Satz Bäume und instanziert ihn auf der GPU.

![Mischwald aus der Diorama-Sicht](preview/wald.png)

## API

```rust
pub fn generate(species: Species, age: f32, seed: u64) -> Tree;
pub fn generate_with(species: Species, age: f32, seed: u64, options: &Options) -> Tree;
pub fn library(seed: u64) -> Vec<Tree>;                   // 15 Arten × 4 Alter × 3 Varianten
pub fn library_index(species: Species, stage: usize, variant: usize) -> usize;

pub struct Tree { species, age, seed, lods: Vec<Mesh>, crown: CrownHull,
                  bounds: Sphere, albedo: [f32; 3] }
pub struct Mesh { vertices: Vec<Vertex>, indices: Vec<u32> }
pub struct CrownHull { base, top, radius, profile: [f32; 8], extinction }
pub struct Options { normal_bend: f32 }                   // Standard 0,6

pub fn generate_ground(kind: GroundKind, variant: usize, seed: u64) -> GroundPlant;
pub fn ground_library(seed: u64) -> Vec<GroundPlant>;     // 14 Arten × 4 Varianten, je 2 LODs
pub fn ground_index(kind: GroundKind, variant: usize) -> usize;
pub fn pack(mesh: &Mesh) -> PackedMesh;                   // 20 Byte je Vertex, 16-Bit-Indizes

pub fn stand_library(seed: u64) -> Vec<Stand>;            // 10 Bestände × 4 Varianten, je 3 LODs
pub fn stands_from(trees: &[Tree], seed: u64) -> Vec<Stand>;  // dasselbe aus einer fertigen library(seed)
pub fn stand_index(kind: StandKind, variant: usize) -> usize;
pub fn Species::wind(self) -> Wind;                       // Tree::wind: auf die Baumhöhe umgerechnet

pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library;
pub struct Library { trees: Vec<Tree<PackedMesh>>, ground: Vec<GroundPlant<PackedMesh>>,
                     stands: Vec<Stand<PackedMesh>> }
```

`age` läuft von 0 (Sämling) bis 1 (überständig). Gleiche Eingabe ergibt
bytegleiche Ausgabe, unabhängig von der Zahl der Kerne. Das gilt je Maschine:
Sinus und Potenz kommen aus der System-libm.

Neue Arten hängen in `Species` hinten an, bestehende Plätze in `library` bleiben
gültig. Ein `match` über `Species` ohne `_` muss die neuen Arten aber nennen.

`library` nimmt die Alter 0,05 / 0,35 / 0,72 / 1,0. Auf dem 4-Kern-Linux-Host
braucht sie rund 2,5 s (release) und liefert 180 Bäume mit 125 MB, gepackt 49,5 MB.
`ground_library` und `stands_from` brauchen dort je rund 0,4 s, die Bestände sind
gepackt 4,8 MB groß.

**Schneller Start.** `library_cached` liest alle drei Bibliotheken fertig gepackt aus
`cache_dir/flora-<seed>.bin` (54,7 MB). Fehlt die Datei, ist sie beschädigt oder stammt
sie aus anderen Quellen, wird still neu gerechnet und atomar ersetzt. Gemessen auf dem
4-Kern-Linux-Host (release): kalt rund 3,5 s, warm rund 100 ms (Datei im Cache des
Betriebssystems). Der Schlüssel ist ein Hash über alle Quelltexte des Crates
(`build.rs`), Plattform und `seed`. `Tree`, `GroundPlant` und `Stand` sind dafür generisch über
das Mesh-Format; `Tree` allein bleibt `Tree<Mesh>`. `store.rs` und `build.rs` stehen
wortgleich auch in `lithos`.

## Vertex (52 Byte, 13 × `f32`)

| Attribut | Bedeutung |
| --- | --- |
| `position` | Baumfuß im Ursprung, +Y oben. 1 ist ein reifer Waldbaum, Sträucher sind 0,24 hoch (`Species::mature_height`), EIN Maßstab gilt also für alle Arten. Der Stamm reicht 12 % der Höhe unter den Boden, für Hanglagen. |
| `normal` | Einheitsnormale nach außen, bei Laub zur Teilkrone und Krone gebogen (`Options::normal_bend`). Auf der Rückseite NICHT umdrehen. |
| `color` | Lineare Albedo mit Variation je Blatt, Ast und Teilkrone. |
| `ao` | Himmelslicht, das durch die eigene Krone ankommt, 0 … 1. |
| `leaf` | 0 Holz, 1 Laub (für Transluzenz). |
| `wind` | Auslenk-Gewicht: 0 am Stammfuß, wächst mit Höhe und Abstand vom Stamm. |
| `phase` | Windphase des Hauptasts, 0 … 1; Laubblätter weichen bis ±0,1 davon ab und flirren. Der Stamm hat 0 (mehrstämmige Arten: je Stamm eine). |

Bei Bodenpflanzen läuft `wind` vom Fuß (0) zur Spitze (bis 1) der Pflanze, nicht
eines Baums: die Amplitude dort an `GroundKind::height` bemessen.

Laub ist offene, opake Geometrie: ohne Backface-Culling zeichnen, kein `discard`.

`CrownHull` ist ein Drehkörper um die Hochachse und umschließt das Laub aller
Stufen. `profile` gibt den Radius je Höhenachtel, damit eine Fichte im
Kronen-Höhenfeld kein Zylinder wird. `extinction` ist das σ für `exp(−σ·L)`. Es
gilt für Baumhöhe-Einheiten: bei Skalierung s durch s teilen.

## Verfahren

**Gerüst.** Parametrisch nach dem Prinzip von Weber und Penn, nicht Space
Colonization. Gründe: Es bleibt über `age` stabil (jeder Ast zieht aus einem
eigenen Zufallsstrom, neue Äste ändern die alten nicht), und seine Ebenen sind
schon die LOD-Kette. Zwei Bauformen reichen: Stamm mit Astquirlen (Fichte, Tanne,
Lärche) und Hauptäste, die auf Teilkronen zielen (alle anderen). Totholz hat ein
eigenes kleines Modul.

**Laub.** Ein einziges Element, ein flacher oder gefalteter Umriss am Ansatz. Ein
Laubblatt hat zwei Dreiecke, geknickt an der Mittelrippe; jede Hälfte trägt eine
eigene Normale, die Wölbung längs steckt nur in den Normalen und der hängenden
Spitze. Blätter stehen wechselständig an kleinen Zweigen, bei der Esche paarweise in
einer Ebene (Fiederblatt); 3 bis 5 Zweige bilden ein Büschel. Dahinter liegt ein
dunkler, gezackter Füllumriss (nicht bei der Weide). Kiefer und Krummholz tragen
statt der Zweige Quirle aus Nadeln zu je einem Dreieck.

**Äste.** Belaubte Zweige enden im Büschel. Kahle Hauptäste gibt es nur zum Alter 1
hin, bei der Eiche öfter (`dead` in `species.rs`).

**Rinde.** LOD0 teilt den Stamm in 12 Seiten und 20 Ringe, am Fuß dichter. Risse
und Platten sind Vertexfarbe, Wurzelanläufe verformen den Fuß. Bei der Birke fassen
je vier Ringe ein dunkles Querband scharf ein.

**Verschattung.** Die Laubfläche von LOD0 füllt ein Dichtegitter, 18 Strahlen je
Zelle ergeben den Lichtanteil nach Beer-Lambert. Alle Stufen lesen dasselbe
Gitter. Dazu kommt der dunkle Bauch jeder Teilkrone analytisch.

**LOD.** Laubkronen und Kiefern bestehen in LOD1 und LOD2 aus Splittern (ein schiefes
Dreieck, im Einsatz rund 3 Pixel groß; etwa 900 in LOD1, 126 in LOD2) vor einem
dunklen Kern je Teilkrone. Der Kern deckt, die Splitter geben Korn und einen
aufgelösten Rand. Fichte, Tanne und Lärche behalten je Ast einen Fächer. LOD3 sind
vier Schirme (Fichte, Tanne, Lärche) oder drei versetzte Oktaeder, jedes an die
Blattspitzen seines Kronenteils angepasst. Ein kleiner Software-Rasterizer misst
danach jede Stufe in drei Ansichten und eicht Laubgröße, Farbe und `ao` auf LOD0. Aus
nicht geeichten Richtungen weicht die Silhouettenfläche in den Tests höchstens um
5 % (LOD1), 9 % (LOD2) und 7 % (LOD3) ab.

## Arten, Dreiecke, Kronen

Mittel über die drei Varianten der reifen Stufe; Krone aus Variante 0.

| Art | `Species` | LOD0 | LOD1 | LOD2 | LOD3 | Basis | Dach | Radius | σ |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fichte | `Spruce` | 7336 | 1490 | 286 | 30 | 0,02 | 1,08 | 0,26 | 3,4 |
| Tanne | `Fir` | 6478 | 1244 | 238 | 30 | 0,12 | 1,09 | 0,22 | 5,1 |
| Lärche | `Larch` | 4828 | 1090 | 212 | 30 | 0,13 | 1,02 | 0,23 | 1,9 |
| Kiefer | `Pine` | 7759 | 1062 | 162 | 30 | 0,47 | 1,01 | 0,37 | 1,7 |
| Krummholz | `MountainPine` | 7968 | 1296 | 198 | 30 | 0,03 | 0,25 | 0,25 | 3,1 |
| Birke | `Birch` | 7246 | 1292 | 168 | 30 | 0,21 | 0,80 | 0,23 | 2,6 |
| Weide | `Willow` | 6592 | 1289 | 185 | 30 | 0,03 | 0,51 | 0,31 | 1,6 |
| Erle | `Alder` | 8294 | 1282 | 172 | 30 | 0,13 | 0,79 | 0,24 | 3,4 |
| Pappel | `Poplar` | 8140 | 1386 | 178 | 30 | 0,16 | 1,14 | 0,23 | 4,3 |
| Buche | `Beech` | 8214 | 1272 | 172 | 30 | 0,24 | 1,01 | 0,51 | 1,8 |
| Bergahorn | `Maple` | 7266 | 1230 | 160 | 30 | 0,20 | 1,03 | 0,55 | 2,0 |
| Strauch | `Shrub` | 6160 | 1274 | 182 | 30 | 0,01 | 0,25 | 0,19 | 4,5 |
| Totholz | `Snag` | 794 | 234 | 36 | 20 | 0,14 | 0,66 | 0,15 | 0,0 |
| Stieleiche | `Oak` | 8262 | 1292 | 174 | 30 | 0,15 | 1,01 | 0,58 | 1,4 |
| Esche | `Ash` | 8592 | 1310 | 176 | 30 | 0,41 | 1,04 | 0,47 | 1,9 |

Vorgeschlagene Umschaltung nach Pixelhöhe: LOD0 ab 90, LOD1 ab 45, LOD2 ab 16,
darunter LOD3. Sträucher und Krummholz sind neben einem 300-Pixel-Baum nur rund
70 Pixel hoch und erreichen LOD0 deshalb selten.

## Wind

`wind` läuft bei allen Arten gleich: der Stamm erreicht an der Spitze 0,27 (Fichte,
Tanne und Lärche 0,34), Äste im Mittel 0,2 bis 0,5, Laub 0,24 (Fichte) bis 0,65 (Esche).
Das Gewicht wächst selbst schon mit dem Quadrat der Höhe, ist also die Biegelinie:
LINEAR verwenden. Quadriert der Shader es noch einmal, bleibt von einer
60-Pixel-Buche rund ein halber Pixel Ausschlag übrig, von einer Fichte unter 0,1.

`Species::wind()` nennt je Art Eigenfrequenz (Hz) und Nachgiebigkeit (0 starr … 1) von
Stamm und Zweigen, von Hand gesetzt. `Tree::wind()` macht den Stamm niedriger Bäume
schneller. Gedacht ist:

```wgsl
let nod = trunk_give * sin(TAU * trunk_hz * t + root_phase);
let flutter = twig_give * leaf * sin(TAU * (twig_hz * t + in.phase));
offset = in.wind * (nod + 0.3 * flutter) * gust;
```

| Art | Stamm Hz | nachgiebig | Zweige Hz | nachgiebig |
| --- | ---: | ---: | ---: | ---: |
| Fichte | 0,22 | 0,45 | 0,8 | 0,30 |
| Tanne | 0,22 | 0,42 | 0,8 | 0,26 |
| Lärche | 0,27 | 0,60 | 1,3 | 0,55 |
| Kiefer | 0,24 | 0,52 | 1,0 | 0,38 |
| Krummholz | 0,90 | 0,20 | 1,3 | 0,30 |
| Birke | 0,30 | 0,90 | 2,3 | 0,90 |
| Weide | 0,45 | 0,85 | 1,6 | 0,90 |
| Erle | 0,30 | 0,60 | 1,6 | 0,55 |
| Pappel | 0,28 | 0,80 | 3,0 | 1,00 |
| Buche | 0,24 | 0,48 | 1,5 | 0,50 |
| Bergahorn | 0,24 | 0,48 | 1,4 | 0,50 |
| Strauch | 0,90 | 0,60 | 1,8 | 0,65 |
| Totholz | 0,35 | 0,12 | 0,0 | 0,00 |
| Stieleiche | 0,18 | 0,28 | 1,1 | 0,35 |
| Esche | 0,24 | 0,52 | 1,6 | 0,62 |

## Bestands-Körper

`stand_library` liefert Stücke Kronendach für Entfernungen, in denen eine Krone nur
noch wenige Pixel hat. Die Kronen sind die reifen Bäume aus `library` mit demselben
`seed`, im Schluss schmaler gedrückt, von den Nachbarn beschattet (`ao`), mit Farbe
und Phase je Krone.

![Bestands-Körper neben Einzelbäumen](preview/bestand-1.png)
![Mischwald, Auen und Gebüsch](preview/bestand-2.png)

| `StandKind` | Arten | LOD0 | LOD1 | LOD2 | Dach |
| --- | --- | ---: | ---: | ---: | ---: |
| `Spruce` | Fichte, Tanne | 2040 | 732 | 92 | 1,20 |
| `Larch` | Lärche, Fichte | 2033 | 728 | 92 | 1,10 |
| `Pine` | Kiefer | 2665 | 961 | 170 | 1,10 |
| `MountainPine` | Krummholz | 2609 | 949 | 112 | 0,29 |
| `Beech` | Buche, Ahorn | 2561 | 959 | 180 | 1,07 |
| `Mixed` | Fichte, Tanne, Buche, Ahorn | 2464 | 911 | 109 | 1,16 |
| `Birch` | Birke, Kiefer | 2635 | 941 | 170 | 1,07 |
| `Riparian` | Weide, Erle, einzelne Pappeln | 2638 | 970 | 134 | 1,09 |
| `Hardwood` | Eiche, Esche, Ahorn | 2611 | 970 | 152 | 1,14 |
| `Shrub` | Strauch | 2674 | 949 | 112 | 0,29 |

- **Maßstab** wie überall: 1 ist ein reifer Waldbaum. Eine Kachel misst
  `STAND_TILE` = 1,4 im Quadrat und trägt 9 bis 25 Kronen; sie steht auf y = 0.
- **Kacheln.** Die Kronenfüße halten zum Rand im Mittel den halben Baumabstand. Kacheln im
  Raster 1,4 schließen deshalb in jeder Vierteldrehung und Mischung ohne Naht an. Frei
  gestreut: Abstand höchstens 1,2, dann decken sich die Ränder.
- **Varianten** 0 und 1 sind geschlossen, 2 und 3 (`is_edge`) Waldränder: der Bestand
  fällt nach +X über einen Mantel aus niedrigen Kronen zum Boden. Diese Seite
  nach außen drehen. Rücken an Rücken passt −X an jede geschlossene Kachel.
- **Stufen.** LOD0 für Kronen von etwa 20 bis 35 Pixeln, LOD1 ab 12, darunter LOD2.
- **Farbe** ist echte Albedo. Zum Umfärben durch `albedo` teilen.
- **Elemente.** Jede Krone ist EIN zusammenhängendes Element (entartete Dreiecke
  verbinden die Teile), der dunkle Sockel dazwischen ein weiteres mit `leaf` = 0.
  Geschlossene Kacheln haben an den Seiten nur diesen Sockel: nicht frei hinstellen.

![Einzelbäume links, gekachelte Körper rechts](preview/bestand-flaeche.png)

## Bodenpflanzen

`ground_library` liefert Flecken (Horst, Polster, Blütengruppe), keine einzelnen
Halme. Der Maßstab ist derselbe wie bei den Bäumen: 1 ist ein reifer Waldbaum. Wäre
der 30 m hoch, stünde langes Gras mit 0,045 bei 1,35 m. Die Bodenschicht ist also
wie Strauch und Krummholz rund doppelt überhöht, damit sie neben den Bäumen
sichtbar bleibt. Sie steht auf y = 0; Stumpf und Stämme reichen darunter.

| Art | `GroundKind` | LOD0 | LOD1 | Höhe | Radius |
| --- | --- | ---: | ---: | ---: | ---: |
| Kurzes Gras | `GrassShort` | 80 | 20 | 0,020 | 0,049 |
| Langes Gras | `GrassLong` | 84 | 22 | 0,045 | 0,063 |
| Trockenes Gras | `GrassDry` | 76 | 24 | 0,045 | 0,060 |
| Segge | `Sedge` | 88 | 24 | 0,050 | 0,055 |
| Schilf mit Rispen | `Reed` | 109 | 40 | 0,110 | 0,071 |
| Farn | `Fern` | 96 | 16 | 0,045 | 0,050 |
| Wiesenblumen: weiß, gelb, violett, rosa | `Flowers` | 87 | 20 | 0,032 | 0,050 |
| Hochstauden: weiß, purpurn, gelb, violett | `TallHerb` | 138 | 30 | 0,070 | 0,061 |
| Heide | `Heath` | 134 | 27 | 0,030 | 0,059 |
| Alpenrose | `Alpenrose` | 100 | 23 | 0,045 | 0,066 |
| Jungwuchs: 0/1 Nadel-, 2/3 Laubholz | `Saplings` | 174 | 24 | 0,075 | 0,087 |
| Liegender Stamm, bemoost | `Log` | 138 | 48 | 0,035 | 0,188 |
| Treibholz mit Wurzelteller | `Driftwood` | 244 | 72 | 0,050 | 0,163 |
| Baumstumpf | `Stump` | 99 | 25 | 0,040 | 0,075 |

Dreiecke im Mittel über die vier Varianten, Radius der Hüllkugel aus Variante 0.
Bei einem 300 Pixel hohen Baum ist langes Gras rund 14 Pixel hoch; LOD1 trägt bis
etwa 22 Pixel Fleckbreite, darunter lohnt nur noch die Bodenfarbe (`albedo`).

![Bodenschicht und Bäume im gemeinsamen Maßstab](preview/waldrand.png)

## Gepacktes Format (20 Byte)

| Feld | Vertexformat | Inhalt | Fehler höchstens |
| --- | --- | --- | --- |
| `position_ao` | `Snorm16x4` | Position in den Bounds des Meshs, w = `ao` | 1/65534 der halben Kantenlänge; 2e-5 |
| `normal` | `Snorm16x2` | oktaedrisch | 1e-4 rad |
| `color_leaf` | `Unorm8x4` | Wurzel der linearen Albedo, a = `leaf` | 0,004 linear |
| `wind_phase` | `Unorm16x2` | `wind`, `phase` | 2e-5 |

Je Mesh kommen `center` und `extent` dazu (24 Byte Uniform oder Storage). Indizes
sind `u16`, beim Zusammenlegen in einen Puffer also mit `base_vertex` zeichnen.
`PackedMesh::unpack` rechnet dasselbe auf der CPU, `tests/ground.rs` prüft die
Toleranzen.

```wgsl
struct FloraIn {
    @location(0) position_ao: vec4f,
    @location(1) normal: vec2f,
    @location(2) color_leaf: vec4f,
    @location(3) wind_phase: vec2f,
}

fn oct_decode(e: vec2f) -> vec3f {
    let z = 1.0 - abs(e.x) - abs(e.y);
    let t = max(-z, 0.0);
    return normalize(vec3f(e - select(vec2f(-t), vec2f(t), e >= vec2f(0.0)), z));
}

let position = mesh.center + in.position_ao.xyz * mesh.extent;
let ao = in.position_ao.w;
let normal = oct_decode(in.normal);
let albedo = in.color_leaf.rgb * in.color_leaf.rgb;   // linear
let leaf = in.color_leaf.a;
```

## Befehle

```sh
cargo test --release                                  # etwa 35 s
cargo clippy --release --all-targets --features preview
cargo run --release --features preview --bin flora-preview   # Bilder nach preview/, Tabelle
```

Das Crate ist Mitglied des Workspace in `experiments/river-renderer` und braucht
weder wgpu noch die anderen Crates: `-p flora` baut nur dieses.

Alle Bilder schreibt `flora-preview` bis auf `vorher-nachher-laub.png`: dort steht
links der Stand `231e83f8` (Stufe 2), rechts dieser, mit derselben Kamera.

## Kontaktbögen und was noch künstlich wirkt

- `arten-*.png`: je Zeile Sämling, Jungwuchs, reif, überständig, zweite reife Variante;
  `arten-aue.png` zeigt Eiche und Esche neben dem Ahorn.
- `vorher-nachher-laub.png`: LOD0 bei 300, LOD1 bei 120 und 60, LOD2 bei 30, LOD3 bei
  14 Pixeln (breite Arten kleiner, die Zahl steht darüber).
- `bestand-*.png`: Einzelbäume, LOD0 bis LOD2, Rand, von oben. `bestand-flaeche.png`:
  links Einzelbäume, rechts Körper, Kronen 30 und 13 Pixel hoch.
- `nah-300.png`, `nah-600-*.png`: reife Bäume 300 und 600 Pixel hoch.
- `lod-*.png`: 300/120/40/12 Pixel, die benutzte Stufe neben den anderen, oben
  rechts die 12-Pixel-Gruppe vierfach vergrößert.
- `boden.png`: vier Varianten LOD0, dann LOD1, dann beide klein.
- `waldrand.png`, `wald.png`: Bodenschicht mit Bäumen, Mischwald.

Die Vorschau hat keine Schlagschatten; Wind und GPU sind hier ungeprüft.

- Blätter sind weiter überhöht: an einer Buche von 300 Pixeln misst eines rund
  11 Pixel. Bei 600 Pixeln liest man gefaltete Rauten statt gerundeter Blätter.
- LOD1 zeigt bei 120 Pixeln vergrößert einzelne spitze Dreiecke; ab 60 Pixeln
  verschwinden sie im Korn.
- Bestands-Körper sind nur in ihrer Entfernung überzeugend. Größer gezeigt sind
  Laubkronen Dreieckshaufen, und LOD2 sind glatte Zelte.
- Im strengen Raster zeigt der Fichtenbestand senkrechte Streifen; Körper versetzen
  oder drehen.
- Die Krone der Esche gerät je nach Seed schirmförmig statt eiförmig.
- Die Nadelquirle lesen sich bei 300 Pixeln als Bürsten, bei 600 als grobe Sterne.
- Fichte und Tanne tragen weiter Vierecke als Zweige; bei 600 Pixeln wirken sie wie
  Blätter, nicht wie Nadeln.
- Rindenrisse sind erst bei 600 Pixeln deutlich, Platten bleiben weich, weil sie
  zwischen den Vertices verlaufen.
- LOD3 ist bei 40 Pixeln als Klumpen aus drei Körpern zu erkennen, bei
  12 Pixeln (Lupe) nicht mehr.
- LOD1 von Blumen, Heide und Alpenrose ist in Großaufnahme grob: wenige große
  Farbflecken.
