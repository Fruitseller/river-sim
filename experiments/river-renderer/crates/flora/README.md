# flora

Prozedurale Baum- und Strauch-Meshes für den River Renderer (Issue #344). Reine
CPU-Bibliothek: keine GPU, keine Assets, kein fremder Code. Der Renderer erzeugt
beim Start einen festen Satz Bäume und instanziert ihn auf der GPU.

Die Bilder hier zeigen den Stand vom 22.12.2026 (`0098aeea`). Das Programm, das sie
zeichnete, ist entfernt; heutige Bäume zeigt `rr shot`.

## API

Einstieg ist `library_cached`; Signaturen: `cargo doc -p flora --open`.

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
`cache_dir/flora-<seed>.bin` (57,0 MB). Fehlt die Datei, ist sie beschädigt oder stammt
sie aus anderen Quellen, wird still neu gerechnet und atomar ersetzt. Gemessen auf dem
4-Kern-Linux-Host (release): kalt rund 3,5 s, warm rund 100 ms (Datei im Cache des
Betriebssystems). Der Schlüssel ist ein Hash über alle Quelltexte des Crates
und von `bake`, Plattform und `seed`. `Tree`, `GroundPlant` und `Stand` sind dafür generisch über
das Mesh-Format; `Tree` allein bleibt `Tree<Mesh>`.

Mesh, Zufall, Rasterizer, Packen und Cache-Datei teilt sich das Crate mit `lithos`; sie
stehen in `crates/bake`.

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
danach jede Stufe in drei Ansichten und eicht Laubgröße, Farbe und `ao` auf LOD0. Die
Schranken, auch für nicht geeichte Richtungen, stehen in `tests/trees.rs`.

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

`ground_library` liefert Flecken (Horst, Polster, Blütengruppe). Gras gehört nicht
dazu, das baut der Renderer aus Halmen (`passes/vegetation/blades.rs`). Der Maßstab
ist derselbe wie bei den Bäumen: 1 ist ein reifer Waldbaum. Wäre der 30 m hoch, stünde
Farn mit 0,045 bei 1,35 m. Die Bodenschicht ist also
wie Strauch und Krummholz rund doppelt überhöht, damit sie neben den Bäumen
sichtbar bleibt. Sie steht auf y = 0; Stumpf und Stämme reichen darunter.

| Art | `GroundKind` | LOD0 | LOD1 | Höhe | Radius |
| --- | --- | ---: | ---: | ---: | ---: |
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
Bei einem 300 Pixel hohen Baum ist Farn rund 14 Pixel hoch; LOD1 trägt bis
etwa 22 Pixel Fleckbreite, darunter lohnt nur noch die Bodenfarbe (`albedo`).

## Gepacktes Format (20 Byte)

Das Format der Cache-Datei, KEIN Vertex-Layout auf der GPU: Der Renderer entpackt jedes
Mesh (`PackedMesh::unpack`) und packt es mit Ankerpunkt und Rang je Laub-Element neu
(`Packed` in `passes/vegetation/library.rs`). Der Umweg rundet, gehört also zum Aussehen:
Wer ihn weglässt, ändert die Vertices im Spiel.

| Feld | Inhalt | Fehler höchstens |
| --- | --- | --- |
| `position_ao` | Position in den Bounds des Meshs, w = `ao` | 1/65534 der halben Kantenlänge; 2e-5 |
| `normal` | oktaedrisch | 1e-4 rad |
| `color_leaf` | Wurzel der linearen Albedo, a = `leaf` | 0,004 linear |
| `wind_phase` | `wind`, `phase` | 2e-5 |

`tests/ground.rs` prüft die Toleranzen.

## Befehle

```sh
cargo test --release -p flora                         # etwa 14 s auf 8 Kernen
cargo clippy --release -p flora --all-targets
```

Das Crate ist Mitglied des Workspace in `experiments/river-renderer` und braucht
von den anderen Crates nur `bake`, kein wgpu.

## Was noch künstlich wirkt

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
