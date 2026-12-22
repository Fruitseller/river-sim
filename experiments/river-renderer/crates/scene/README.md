# scene

Lädt und prüft den Szenen-Export (`docs/EXPORT_FORMAT.md`) und rechnet daraus
Felder auf der CPU: Gerinne (`channel`) und Geschichte der Aue (`floodplain`).
Ohne GPU, `cargo test --release -p scene` läuft überall.

## Aue-Felder

`scene::floodplain::fields(&scene)` liefert `AueFields`, einmal je Szene. Hintergrund:
`research/konzept-auengeschichte.md`. Quellen sind `sim_barAge`, `sim_oxbow_*`,
`sim_meander_*`, `heights`, `filled` und die Stützpunkte aus `channel`. Alle Texturen
decken das Weltquadrat `frame.field_rect` ab, Texelmitte (k + ½)/res.

| Feld | Format, Größe | Kanäle |
| --- | --- | --- |
| `aue_time` | Rgba32Float, (2n)² | R Ablagerungsjahr, im Altarm-Bett das Jahr des Abschnürens, daneben fortgesetzt · G Phase der früheren Uferlinien: ganzzahlig = Uferwall, wächst zur älteren Seite, je Lappen ein eigener Bereich · B Abstand zur Grenze gegen einen anderen Lappen (Welt, + ältere Seite, − jüngere, auf ±1 gekappt) · A Spiegel des nächsten Gürtelflusses (Welt-Y) |
| `aue_form` | Rgba16Float, (2n)² | R mittlere Höhenform (Welt-Y, addieren) · G Altarm-Lage (0 Achse, 1 Rand, bis 2,5 geführt, 4 fern) · B Verlandung (0 offen … 1 verlandet, −1 kein Altarm) · A Deckung 0…1 (Bank oder Altarm, im heutigen Fluss und am Steilhang 0) |
| `aue_chron` | Rgba32Float, 4096×4 | Zeile 0–2: Höhe des Walls gegenüber dem Mittel, Kanal = Stufe 0…3, Texel = Nummer des Walls in der Stufe · Zeile 3, Texel 0: Jahr min, Jahr max, Zahl der Wälle, Jahr heute |

Gelesen wird nur über `shaders/common/aue.wgsl` (Gruppe 1, Bindungen 5–7):

```wgsl
fn aue_at(xz: vec2<f32>, px: f32) -> Aue   // px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
fn aue_relief(xz: vec2<f32>) -> f32        // Welt-Y, vor channel_carve addieren
struct Aue { on, age, ridge, line, amp, young_dir, disc, scarp, oxq, oxbow, fill, w_near }
```

`ridge` verflacht mit dem Alter (nach 12.000 Jahren auf 0,35), `line` nicht: das Relief
nimmt `ridge`, Material und Bewuchs nehmen `line`. Die Datei fragt keine Schalter ab, das tut der Aufrufer. `src/floodplain/read.rs`
rechnet dasselbe in Rust.

**Wie aus dem Alter Uferlinien werden** (`src/floodplain/lobes.rs`):

1. *Lappen.* Bankzellen, deren Alter stetig ineinander übergeht, bilden eine
   Bankeinheit: was ein Bogen in einem Zug aufgeschüttet hat. Lücken bis vier Zellen
   gehören dazu; das sind Senken, die die Sim nicht bis zur Bankhöhe aufgefüllt hat.
2. *Glätten.* Das Alter der Sim irrt je Zelle um etwa eine Zelle Uferlage. Eine
   Ausgleichsebene über den Lappen, längs der Alterslinie bis neun Zellen weit, quer
   knapp vier, macht aus dem Rauschen durchgehende Bögen.
3. *Weg statt Jahre.* Zwischen zwei Altern liegt die Fläche dazwischen geteilt durch
   die Länge der Linie: die Strecke, um die das Ufer wanderte. Alle halbe Kanalbreite
   (Strick et al. 2018) steht ein Wall, bevorzugt, wo das Ufer lange stand; je länger,
   desto höher. Am höchsten ist das jüngste Ufer eines Lappens.
4. *Keine Ringe.* Schließt sich eine Linie im Lappen, entfällt der Wall, und die
   Fläche dahinter bleibt eben. Streuen die rohen Alter um eine Linie weiter als ein
   Drittel des Wallabstands, verblasst sie.
5. *Altarme* (`oxbow.rs`). Vom heutigen Fluss rückwärts löscht jedes Bett, was älter
   ist und unter ihm liegt. Übrig bleiben Bögen ab 2,5 Kanalbreiten Länge.

**Abstand bestellen.** Stufe L behält jeden 2^L-ten Wall. `aue_at(xz, abstand /
AUE_MIN_PX)` nimmt die feinste Stufe mit mindestens diesem Abstand und blendet zur
nächsten: Baumreihen im Abstand 0,9–1,3 lesen `aue_at(xz, 1.0 / AUE_MIN_PX)`. Jeder
Kamm einer groben Stufe ist auch ein Kamm aller feineren.

**Was die Felder zusichern** (Wächter in `src/floodplain/tests.rs`):

- Ein Wall liegt auf einer Linie gleichen Alters. Wo `barAge` konstant ist, sind
  `ridge` und `young_dir` 0.
- Außerhalb von Bänken und Altarm-Linien ist alles 0. Altarme kommen nur aus
  `sim_oxbow_*` mit mindestens 20 Knoten, ohne die Stücke unter jüngeren Bänken und Betten.
- Am Fluss trägt die Form nie tiefer ab als bis 0,03 über `w_near`. `channel_carve`
  klemmt danach wie immer.

Lage und Verlauf stammen aus der Sim. Gestaltet ist, welche der vielen früheren
Uferlinien einen Wall trägt, wie hoch er ist und wie tief die Mulde einer Narbe bleibt.

### Prüfen

```sh
cargo run --release -p scene --example aue-debug -- exports/1337-nah --out aue.png [--crop x,z,kante] [--size 1440]
cargo run --release -p scene --example aue-debug -- synth --out aue.png      # kleine Aue mit bekannter Geschichte
RR_EXPORT_ROOT=exports cargo test --release -p scene floodplain -- --nocapture   # dazu Wasservertrag und Lesbarkeit an der echten Welt
```

`aue-debug` schreibt `aue-alter|rippen|form|altarm|verlandung|deckung|relief.png` und
druckt Lappen, Uferlinien, Altarme und die Prüfung `floodplain::check`. Die liest nur
die HÖHE und vergleicht sie mit den Rohdaten der Sim: Richtung gleichen Alters,
lesbare Fläche, Abstand, Ringe, „welcher Punkt ist jünger?“, Relief ohne Beleg.
