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
| `aue_time` | Rgba32Float, (2n)² | R Ablagerungsjahr, im Altarm-Bett das Jahr des Abschnürens, daneben fortgesetzt · G Weg des Ufers als Schritt in `aue_chron`, wächst zur älteren Seite, je Lappen ein eigener Bereich · B Abstand zur nächsten Schnittkante (Welt, + ältere Seite, − jüngere, auf ±1 gekappt) · A Spiegel des nächsten Gürtelflusses (Welt-Y) |
| `aue_form` | Rgba16Float, 2n × 4n | Obere Hälfte: R mittlere Höhenform (Welt-Y, addieren) · G Altarm-Lage (0 Achse, 1 Rand, bis 2,5 geführt, 4 fern) · B Verlandung (0 offen … 1 verlandet, −1 kein Altarm) · A Deckung 0…1. Untere Hälfte, gleiches Weltquadrat: R Höhe des nächsten Walls gegen sein Mittel · G Alterslage des Lappens · B Altarm-Ufer (+1 Prallufer … −1 Gleitufer) · A Stärke der Schnittkante |
| `aue_chron` | Rgba32Float, 4096×13 | Kanal = Stufe 0…3. Zeile 0–7 Weg → Phase (ganzzahlig = Wall) · Zeile 8–9 Höhe, 10–11 Weg jedes Walls (Kanalbreiten) · Zeile 12, Texel 0: ältestes Jahr, Kanalbreiten je Schritt, Zahl der Wälle, Jahr heute |

Gelesen wird nur über `shaders/common/aue.wgsl` (Gruppe 1, Bindungen 5–7):

```wgsl
fn aue_at(xz: vec2<f32>, px: f32) -> Aue   // px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
fn aue_relief(xz: vec2<f32>) -> f32        // Welt-Y, vor channel_carve addieren
struct Aue { on, age, age01, set01, ridge, line, amp, young_dir, disc, scarp, cut, oxq, oxbow, oxbank, fill, w_near }
```

`ridge` verflacht mit dem Alter, `line` nicht: das Relief nimmt `ridge`, Material und
Bewuchs nehmen `line` und das Alter aus `age01` (je Punkt) oder `set01` (je Lappen):
unter 1/3 jung (bis 1600 Jahre), über 2/3 alt (ab 5900), je ein Drittel der Bankfläche.
Die Datei fragt keine Schalter ab, das tut der Aufrufer. `src/floodplain/read.rs` rechnet
dasselbe in Rust.

**Wie aus dem Alter Uferlinien werden** (`src/floodplain/lobes.rs`):

1. *Lappen.* Bankzellen, deren Alter stetig ineinander übergeht, bilden eine
   Bankeinheit: was ein Bogen in einem Zug aufgeschüttet hat. Lücken bis vier Zellen
   gehören dazu; das sind Senken, die die Sim nicht bis zur Bankhöhe aufgefüllt hat.
2. *Glätten.* Das Alter der Sim irrt je Zelle um etwa eine Zelle Uferlage. Eine
   Ausgleichsebene über den Lappen, längs der Alterslinie bis neun Zellen weit, quer
   knapp vier, macht aus dem Rauschen durchgehende Bögen.
3. *Weg und Tempo* (`shores.rs`). Zwischen zwei Altern liegt die Fläche dazwischen
   geteilt durch die Länge der Linie: die Strecke, um die das Ufer wanderte. Jahre je
   Strecke sind sein Tempo. Wo es schnell ging, stehen die Wälle weit auseinander und
   bleiben flach; wo das Ufer stand, wuchs ein hoher. Welches Hochwasser wie stark war,
   steht in EINER Chronik für die ganze Aue, fest am absoluten Jahr: läuft die Welt
   weiter, bleibt jeder Wall, wo er steht, und nur am jungen Ufer kommen neue dazu. Ein
   schwächeres findet nur Platz, wo kein stärkeres zu nahe steht. Abstand 0,22 bis gut 2
   Kanalbreiten, Mittel eine halbe (Strick et al. 2018); neben hohen Wällen liegen breite
   Senken.
4. *Auslaufen und Gabeln.* Der Weg schwankt entlang der Linie um 0,15 Breiten (weniger
   als der Lagefehler der Sim): Nachbarn laufen zusammen und auseinander. Schwache Wälle
   brechen ab und setzen neu an, starke laufen durch.
5. *Keine Ringe.* Schließt sich eine Linie im Lappen, entfällt der Wall, und die
   Fläche dahinter bleibt eben. Streuen die rohen Alter weit um eine Linie, verblasst sie.
6. *Keine Treppen.* Steigt der Grund QUER zu den Uferlinien steiler an als ein Wall
   (ab 7 %, ganz ab 15 %), bliebe von Kamm und Senke nur eine Stufe: dort steht keiner.
   Das trifft gut die Hälfte der Bänke, die Aue der Sim ist oft geneigt.
7. *Schnittkanten.* Wo ein jüngerer Lappen an einen älteren stößt oder die Linien eines
   Lappens schräg an seinem Rand enden, hat ein späterer Bogen ihn gekappt: Böschung,
   oben ein Uferwall, am Fuß eine Senke.
8. *Alter.* Alte Wälle sind niedriger, breiter und weniger: die schwachen liegen unter
   dem Auelehm.
9. *Altarme* (`oxbow.rs`). Vom heutigen Fluss rückwärts löscht jedes Bett, was älter
   ist und unter ihm liegt; überschüttete Lücken bis eine Breite zerteilen einen Lauf
   nicht. Übrig bleiben Bögen ab 2,5 Kanalbreiten Länge, mit steilem Prallufer außen und
   flachem Gleithang innen. Bögen des Hauptflusses bis 9000 Jahre, die nicht quer am Hang
   liegen, bleiben als *Zeugen* offen (`relict`), im Wasser so breit wie der heutige Fluss.
   Offene Bögen tragen Tümpel (`Arm::pools`), jeder unter EINEM Spiegel: ein ebener Bogen
   einen, ein fallender eine Kette mit Schwellen dazwischen; wo der Bogen einen Hang quert,
   steht keiner, sonst schnitte das Wasser dort eine Wand. Auch im Bett eines heutigen
   Flusses steht keiner; ein Tümpel daneben hat Anschluss und nimmt dessen Spiegel an. Zugesichert: die Bereiche
   sind sortiert und überlappen nicht, der Boden liegt überall mindestens 0,05 unter dem
   Spiegel, das niedrigere Ufer höchstens 0,05 darunter, kein Spiegel auf Meereshöhe.
   `fill` < 0,6 heißt genau: es gibt mindestens einen Tümpel. Narben über 14 000 Jahre, die auch
   die Sim eingeebnet hat, liegen unter Auelehm und fehlen.
10. *Mittelneutral.* Über gut zwei Kanalbreiten gemittelt heben und senken die Bänke
    nichts. Am Fluss und an stehendem Wasser bleibt das Trockene über dessen Spiegel.

**Abstand bestellen.** Jede Stufe behält nur die höchsten Wälle der vorigen, im
doppelten Mindestabstand. `aue_at(xz, abstand / AUE_MIN_PX)` nimmt die feinste Stufe mit
mindestens diesem Abstand und blendet zur nächsten: Baumreihen im Abstand 0,9–1,3 lesen `aue_at(xz, 1.0 / AUE_MIN_PX)`. Jeder
Kamm einer groben Stufe ist auch ein Kamm aller feineren.

**Was die Felder zusichern** (Wächter in `src/floodplain/tests.rs`):

- Ein Wall liegt auf einer Linie gleichen Alters. Wo `barAge` konstant ist, sind
  `ridge` und `young_dir` 0.
- Außerhalb von Bänken und Altarm-Linien ist alles 0. Altarme kommen nur aus
  `sim_oxbow_*` mit mindestens 20 Knoten, ohne die Stücke unter jüngeren Bänken und Betten.
- Am Fluss trägt die Form nie tiefer ab als bis 0,03 über `w_near`. `channel_carve`
  klemmt danach wie immer.

Lage und Verlauf jeder Linie, jeder Schnittkante und jedes Altarms stammen aus der Sim,
ebenso das Tempo des Ufers. Gestaltet ist, was sie nicht kennt: die Stärke einzelner
Hochwasser, wo ein Wall abbricht, wie tief die Mulde einer Narbe bleibt und dass Zeugen
noch offen sind (in der Sim sind auch sie fast verlandet).

### Prüfen

```sh
cargo run --release -p scene --example aue-debug -- exports/1337-nah --out aue.png [--crop x,z,kante] [--size 1440]
cargo run --release -p scene --example aue-debug -- synth --out aue.png      # kleine Aue mit bekannter Geschichte
RR_EXPORT_ROOT=exports cargo test --release -p scene floodplain -- --nocapture   # dazu Wasservertrag und Lesbarkeit an der echten Welt
```

`aue-debug` schreibt `aue-alter|rippen|form|altarm|verlandung|deckung|relief.png` und
druckt Lappen, Uferlinien, Altarme und die Prüfung `floodplain::check`. Die liest nur
die HÖHE und vergleicht sie mit den Rohdaten der Sim: Richtung gleichen Alters,
lesbare Fläche, Abstand und Streuung der Kämme, Ringe, „welcher Punkt ist jünger?“,
Schnittkanten, Relief ohne Beleg. `--dump`/`--measure` messen zwei Fassungen am selben Maß.
