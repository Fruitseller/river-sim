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
| `aue_time` | Rgba32Float, (2n)² | R Ablagerungsjahr, neben den Bänken aus dem nächsten Bank-Texel fortgesetzt · G Altersgradient (Jahre/Welt), 0 = einheitliches Alter · B Abstand zur Altersdiskordanz (Welt, + ältere Seite, − jüngere, auf ±1 gekappt) · A Spiegel des nächsten Gürtelflusses (Welt-Y) |
| `aue_form` | Rgba16Float, (2n)² | R mittlere Höhenform (Welt-Y, addieren) · G Altarm-Lage (0 Achse, 1 Rand, bis 2,5 geführt, 4 fern) · B Verlandung (0 offen … 1 verlandet, −1 kein Altarm) · A Deckung 0…1 (Bank oder Altarm, im heutigen Fluss 0) |
| `aue_chron` | Rgba32Float, 4096×4 | Kanal = Stufe 0…3. Zeile 0 Phase zum Jahr · Zeile 1 Hub-Faktor je Ereignis · Zeile 2 Jahr je Ereignis · Zeile 3, Texel 0: Jahr min, Jahr max, T0, Jahr heute |

Gelesen wird nur über `shaders/common/aue.wgsl` (Gruppe 1, Bindungen 5–7):

```wgsl
fn aue_at(xz: vec2<f32>, px: f32) -> Aue   // px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
fn aue_relief(xz: vec2<f32>) -> f32        // Welt-Y, vor channel_carve addieren
struct Aue { on, age, ridge, amp, young_dir, disc, scarp, oxq, oxbow, fill, w_near }
```

`disc` ist der vorzeichenbehaftete Abstand zur Altersdiskordanz für Leser mit eigener
Saumbreite, `scarp` die fertige Kante von ±0,06 Welt. Die Datei fragt keine Schalter
ab, das tut der Aufrufer. `src/floodplain/read.rs` rechnet dasselbe in Rust.

**Stufen der Chronik.** Rippenabstand der Stufe L = 2^L · T0 / G. T0 ist je Welt so
gewählt, dass beim Median des Gradienten junger Bänke gilt:

| Stufe | Abstand in Kanalbreiten | bei 1 Welt Breite | Rippen |
| --- | --- | --- | --- |
| 0 | 0,25 | 0,25 | jedes Hochwasser |
| 1 | 0,5 | 0,5 | natürlicher Mittelwert (Strick et al. 2018) |
| 2 | 1 | 1,0 | Paket, Baumreihen |
| 3 | 2 | 2,0 | grobe Bögen für die Totale |

Wo der Fluss langsamer wanderte, liegen dieselben Stufen enger, sonst weiter. Deshalb
wählt man den Abstand und nicht die Stufe: `aue_at(xz, abstand / AUE_MIN_PX)` nimmt die
feinste Stufe mit mindestens diesem Abstand und blendet zur nächsten. Für Baumreihen im
Abstand 0,9–1,3 also `aue_at(xz, 1.1 / AUE_MIN_PX)`. Jeder Kamm einer groben Stufe ist
auch ein Kamm aller feineren.

**Was die Felder zusichern** (Wächter in `src/floodplain/tests.rs`):

- Eine Rippe liegt auf einer Linie gleichen Alters. Wo `barAge` konstant ist, sind
  G, `ridge` und `young_dir` 0.
- Außerhalb von Bänken und Altarm-Linien ist alles 0. Altarme kommen nur aus
  `sim_oxbow_*` mit mindestens 20 Knoten, ohne die Stücke unter jüngeren Bänken.
- Zur Deckung zählen nur Bänke ab drei Zellen Breite und 30 Zellen Fläche. Bis zu
  11 Zellen abweichenden Alters mitten in einer Bank bekommen das Jahr der Umgebung.
- Die Form trägt nie tiefer ab als bis 0,018 über `w_near`. `channel_carve` klemmt
  danach wie immer.

Zahl und Höhe der Rippen sind gestaltet, Lage und Verlauf stammen aus der Sim.

### Prüfen

```sh
cargo run --release -p scene --example aue-debug -- exports/1337-nah --out aue.png [--crop x,z,kante] [--size 1440]
cargo run --release -p scene --example aue-debug -- synth --out aue.png      # kleine Aue mit bekannter Geschichte
RR_EXPORT_ROOT=exports cargo test --release -p scene relief_keeps -- --nocapture   # Vertrag mit dem Wasser an echten Exporten
```

`aue-debug` schreibt `aue-alter|rippen|form|altarm|verlandung|deckung|relief.png` und
druckt Flächenanteile (auch den ohne Altersgradient), Rippenabstände in Kanalbreiten,
Altarme je Verlandungsklasse und das Histogramm ihrer Alter. Rippen erkennt man erst
in Ausschnitten bis etwa 20 Welteinheiten Kante (`--crop`).
