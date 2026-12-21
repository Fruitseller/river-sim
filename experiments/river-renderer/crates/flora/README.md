# flora

Prozedurale Baum- und Strauch-Meshes für den River Renderer (Issue #344). Reine
CPU-Bibliothek: keine GPU, keine Assets, kein fremder Code. Der Renderer erzeugt
beim Start einen festen Satz Bäume und instanziert ihn auf der GPU.

![Mischwald aus der Diorama-Sicht](preview/wald.png)

## API

```rust
pub fn generate(species: Species, age: f32, seed: u64) -> Tree;
pub fn generate_with(species: Species, age: f32, seed: u64, options: &Options) -> Tree;
pub fn library(seed: u64) -> Vec<Tree>;                   // 13 Arten × 4 Alter × 3 Varianten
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

pub fn library_cached(seed: u64, cache_dir: impl AsRef<Path>) -> Library;
pub struct Library { trees: Vec<Tree<PackedMesh>>, ground: Vec<GroundPlant<PackedMesh>> }
```

`age` läuft von 0 (Sämling) bis 1 (überständig). Gleiche Eingabe ergibt
bytegleiche Ausgabe, unabhängig von der Zahl der Kerne. Das gilt je Maschine:
Sinus und Potenz kommen aus der System-libm.

`library` nimmt die Alter 0,05 / 0,35 / 0,72 / 1,0. Auf dem 4-Kern-Linux-Host
braucht sie rund 2 s (release) und liefert 156 Bäume mit 83 MB, gepackt 33 MB.
`ground_library` braucht dort rund 0,5 s.

**Schneller Start.** `library_cached` liest beide Bibliotheken fertig gepackt aus
`cache_dir/flora-<seed>.bin` (33,6 MB). Fehlt die Datei, ist sie beschädigt oder stammt
sie aus anderen Quellen, wird still neu gerechnet und atomar ersetzt. Gemessen auf dem
4-Kern-Linux-Host (release): kalt 2,3 s, warm 40 bis 63 ms (Datei im Cache des
Betriebssystems). Der Schlüssel ist ein Hash über alle Quelltexte des Crates
(`build.rs`), Plattform und `seed`. `Tree` und `GroundPlant` sind dafür generisch über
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
| `phase` | Windphase des Hauptasts, 0 … 1. Der Stamm hat 0 (mehrstämmige Arten: je Stamm eine). |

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

**Laub.** Ein einziges Element: ein gewölbter, längs gefalteter Umriss, als Fächer
vom Ansatz gezeichnet. Der Umriss ist je Art eine Handvoll Randpunkte: Birke und
Pappel rautenförmig (2 Dreiecke), Weide lanzettlich (2), Buche, Erle und Strauch
oval (3), Ahorn mit drei angedeuteten Lappen (4). Blätter stehen wechselständig an
kleinen Zweigen, 3 bis 4 Zweige bilden ein Büschel; dahinter liegt ein dunkler,
gezackter Füllumriss (nicht bei der Weide). Kiefer und Krummholz tragen statt der
Zweige Quirle aus Nadeln zu je einem Dreieck.

**Rinde.** LOD0 teilt den Stamm in 12 Seiten und 20 Ringe, am Fuß dichter. Risse
und Platten sind Vertexfarbe, Wurzelanläufe verformen den Fuß. Bei der Birke fassen
je vier Ringe ein dunkles Querband scharf ein.

**Verschattung.** Die Laubfläche von LOD0 füllt ein Dichtegitter, 18 Strahlen je
Zelle ergeben den Lichtanteil nach Beer-Lambert. Alle Stufen lesen dasselbe
Gitter. Dazu kommt der dunkle Bauch jeder Teilkrone analytisch.

**LOD.** LOD1 zeichnet je Zweig oder Quirl ein Viereck bzw. je Ast einen Fächer aus
4 bis 6, LOD2 ein Viereck je Büschel oder Ast. LOD3 sind vier Schirme (Fichte,
Tanne, Lärche) oder drei versetzte Oktaeder, jedes an die Blattspitzen seines
Kronenteils angepasst. Ein kleiner Software-Rasterizer misst danach jede Stufe in
drei Ansichten und eicht Laubgröße, Farbe und `ao` auf LOD0. Aus nicht geeichten
Richtungen weicht die Silhouettenfläche in den Tests höchstens um 8 % (LOD1), 6 %
(LOD2) und 13 % (LOD3) ab.

## Arten, Dreiecke, Kronen

Mittel über die drei Varianten der reifen Stufe; Krone aus Variante 0.

| Art | `Species` | LOD0 | LOD1 | LOD2 | LOD3 | Basis | Dach | Radius | σ |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fichte | `Spruce` | 7336 | 1490 | 286 | 30 | 0,02 | 1,08 | 0,26 | 3,4 |
| Tanne | `Fir` | 6478 | 1244 | 238 | 30 | 0,12 | 1,09 | 0,22 | 5,1 |
| Lärche | `Larch` | 4828 | 1090 | 212 | 30 | 0,13 | 1,02 | 0,23 | 1,9 |
| Kiefer | `Pine` | 7759 | 990 | 180 | 30 | 0,48 | 1,02 | 0,36 | 1,7 |
| Krummholz | `MountainPine` | 7968 | 1188 | 204 | 30 | 0,00 | 0,26 | 0,26 | 3,4 |
| Birke | `Birch` | 6764 | 962 | 180 | 30 | 0,21 | 0,81 | 0,21 | 2,7 |
| Weide | `Willow` | 6592 | 1334 | 198 | 30 | 0,03 | 0,51 | 0,30 | 1,6 |
| Erle | `Alder` | 7557 | 1162 | 180 | 30 | 0,14 | 0,77 | 0,22 | 3,5 |
| Pappel | `Poplar` | 7174 | 1266 | 180 | 30 | 0,17 | 1,11 | 0,21 | 4,5 |
| Buche | `Beech` | 7610 | 1170 | 180 | 30 | 0,24 | 0,97 | 0,51 | 1,8 |
| Bergahorn | `Maple` | 7914 | 1164 | 180 | 30 | 0,23 | 0,98 | 0,55 | 1,7 |
| Strauch | `Shrub` | 5981 | 945 | 204 | 30 | 0,01 | 0,23 | 0,18 | 5,3 |
| Totholz | `Snag` | 794 | 234 | 36 | 20 | 0,14 | 0,66 | 0,15 | 0,0 |

Vorgeschlagene Umschaltung nach Pixelhöhe: LOD0 ab 90, LOD1 ab 45, LOD2 ab 16,
darunter LOD3. Sträucher und Krummholz sind neben einem 300-Pixel-Baum nur rund
70 Pixel hoch und erreichen LOD0 deshalb selten.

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
cargo test --release                                  # etwa 10 s
cargo clippy --all-targets --features preview
cargo run --release --features preview --bin flora-preview   # Bilder nach preview/, Tabelle
```

Das Crate ist Mitglied des Workspace in `experiments/river-renderer` und braucht
weder wgpu noch die anderen Crates: `-p flora` baut nur dieses.

Alle Bilder schreibt `flora-preview` bis auf `vorher-nachher-laub.png`: dort ist die
obere Reihe der Stand `f195426` (Stufe 1), mit derselben Kamera aufgenommen.

## Kontaktbögen und was noch künstlich wirkt

- `arten-*.png`: je Zeile Sämling, Jungwuchs, reif, überständig, zweite reife Variante.
- `nah-300.png`, `nah-600-*.png`: reife Bäume 300 und 600 Pixel hoch.
- `lod-*.png`: 300/120/40/12 Pixel, die benutzte Stufe neben den anderen, oben
  rechts die 12-Pixel-Gruppe vierfach vergrößert.
- `boden.png`: vier Varianten LOD0, dann LOD1, dann beide klein.
- `waldrand.png`, `wald.png`: Bodenschicht mit Bäumen, Mischwald.

Die Vorschau hat keine Schlagschatten; Wind und GPU sind hier ungeprüft.

- Blätter sind überhöht: an einer Buche von 300 Pixeln misst eines rund 13 Pixel.
  Bei 600 Pixeln sieht man die geraden Blattkanten und bei Buche und Ahorn einzelne
  dunkle Füllflächen.
- Buche und Ahorn sind etwas lichter als in Stufe 1, weil ein Blatt mehr Dreiecke
  kostet als vorher das Viereck.
- Die Nadelquirle lesen sich bei 300 Pixeln als Bürsten, bei 600 als grobe Sterne.
- Fichte und Tanne tragen weiter Vierecke als Zweige; bei 600 Pixeln wirken sie wie
  Blätter, nicht wie Nadeln.
- Rindenrisse sind erst bei 600 Pixeln deutlich, Platten bleiben weich, weil sie
  zwischen den Vertices verlaufen.
- LOD3 ist bei 40 Pixeln als Klumpen aus drei Körpern zu erkennen, bei
  12 Pixeln (Lupe) nicht mehr.
- LOD1 von Blumen, Heide und Alpenrose ist in Großaufnahme grob: wenige große
  Farbflecken.
