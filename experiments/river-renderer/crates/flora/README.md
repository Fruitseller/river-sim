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
```

`age` läuft von 0 (Sämling) bis 1 (überständig). Gleiche Eingabe ergibt
bytegleiche Ausgabe, unabhängig von der Zahl der Kerne. Das gilt je Maschine:
Sinus und Potenz kommen aus der System-libm.

`library` nimmt die Alter 0,05 / 0,35 / 0,72 / 1,0. Auf dem 4-Kern-Linux-Host
braucht sie rund 2 s (release) und liefert 156 Bäume mit 80 MB, davon 65 MB für
LOD0. Wem das zu viel ist: 52 Byte je Vertex lassen sich beim Hochladen auf etwa
24 packen (Position 3 × 16 Bit, Normale oktaedrisch, Rest 8 Bit).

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

**Laub.** Ein einziges Element, ein gefaltetes Viereck aus zwei Dreiecken. Je nach
Maß ist es ein Blattbüschel, ein benadelter Zweig oder ein Nadelstrahl.

**Verschattung.** Die Laubfläche von LOD0 füllt ein Dichtegitter, 18 Strahlen je
Zelle ergeben den Lichtanteil nach Beer-Lambert. Alle Stufen lesen dasselbe
Gitter. Dazu kommt der dunkle Bauch jeder Teilkrone analytisch.

**LOD.** LOD1 ist eine vergrößerte Auswahl der LOD0-Blätter bzw. ein Fächer aus
4 bis 6 Vierecken je Ast, LOD2 ein Viereck je Büschel oder Ast, LOD3 eine an den
Blattspitzen vermessene Hülle. Ein kleiner Software-Rasterizer misst danach jede
Stufe in drei Ansichten und eicht Laubgröße, Farbe und `ao` auf LOD0.

## Arten, Dreiecke, Kronen

Mittel über die drei Varianten der reifen Stufe; Krone aus Variante 0.

| Art | `Species` | LOD0 | LOD1 | LOD2 | LOD3 | Basis | Dach | Radius | σ |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Fichte | `Spruce` | 6852 | 1364 | 264 | 30 | 0,04 | 1,08 | 0,26 | 3,1 |
| Tanne | `Fir` | 6999 | 1444 | 280 | 30 | 0,12 | 1,09 | 0,22 | 4,3 |
| Lärche | `Larch` | 4424 | 1044 | 206 | 30 | 0,13 | 1,02 | 0,23 | 1,8 |
| Kiefer | `Pine` | 7594 | 1252 | 180 | 30 | 0,47 | 0,98 | 0,37 | 1,7 |
| Krummholz | `MountainPine` | 7884 | 1476 | 204 | 30 | 0,00 | 0,24 | 0,25 | 3,5 |
| Birke | `Birch` | 6064 | 962 | 180 | 30 | 0,22 | 0,81 | 0,23 | 2,9 |
| Weide | `Willow` | 7174 | 1334 | 198 | 30 | 0,04 | 0,52 | 0,33 | 2,8 |
| Erle | `Alder` | 6662 | 1162 | 180 | 30 | 0,13 | 0,78 | 0,23 | 4,2 |
| Pappel | `Poplar` | 7200 | 1266 | 180 | 30 | 0,17 | 1,14 | 0,22 | 5,0 |
| Buche | `Beech` | 7066 | 1274 | 180 | 30 | 0,23 | 0,97 | 0,50 | 2,1 |
| Bergahorn | `Maple` | 6804 | 1094 | 180 | 30 | 0,25 | 1,01 | 0,52 | 1,9 |
| Strauch | `Shrub` | 4427 | 766 | 204 | 30 | 0,00 | 0,24 | 0,19 | 5,5 |
| Totholz | `Snag` | 898 | 234 | 36 | 20 | 0,14 | 0,66 | 0,15 | 0 |

Vorgeschlagene Umschaltung nach Pixelhöhe: LOD0 ab 90, LOD1 ab 45, LOD2 ab 16,
darunter LOD3. Sträucher und Krummholz sind neben einem 300-Pixel-Baum nur rund
70 Pixel hoch und erreichen LOD0 deshalb selten.

## Befehle

```sh
cargo test --release                                  # etwa 5 s, Debug etwa 45 s
cargo clippy --all-targets --features preview
cargo run --release --features preview --bin flora-preview   # Bilder nach preview/, Tabelle
```

Das Crate ist Mitglied des Workspace in `experiments/river-renderer` und braucht
weder wgpu noch die anderen Crates: `-p flora` baut nur dieses.

## Was noch künstlich wirkt

Kontaktbögen: `preview/arten-*.png` (je Zeile Sämling, Jungwuchs, reif,
überständig, zweite reife Variante) und `preview/lod-*.png` (300/120/40/12 Pixel, je
Größe die benutzte Stufe neben den feineren, oben rechts die 12-Pixel-Gruppe
vierfach vergrößert). Die Vorschau hat keine Schlagschatten.

- Laub ist bei 300 Pixeln als Viereck erkennbar, am deutlichsten bei Ahorn,
  Strauch und Weide. Bis etwa 120 Pixel fällt es nicht auf.
- Die Nadelbüschel von Kiefer und Krummholz lesen sich nah eher als schmale
  Blätter. Echte Nadeln wären dünner als ein Pixel.
- Die obersten 15 % von Fichte und Tanne sind etwas dünn, der Stamm scheint durch.
- LOD3 der Laubbäume ist in der Lupe eine Kugel, LOD2 ist dort fleckiger. Der
  Übergang braucht Überblendung oder einen Wechsel erst unter 12 Pixeln.
- Rinde ist reine Vertexfarbe ohne Struktur. Äste stecken im Stamm, ohne Astansatz.
- Überständige Laubbäume sind an kahlen Ästen zu erkennen, aus der Ferne kaum.
