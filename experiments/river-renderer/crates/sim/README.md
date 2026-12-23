# sim

Der Sim-Thread für das Spiel (`docs/LIVE_PLAN.md` § 1.2): Befehle hinein, Pakete heraus,
der Hauptthread wartet nie. Schnittstelle: `src/lib.rs` (`WorldSource`, `Command`,
`Packet`), Regeln: `src/engine.rs`, echte Simulation: `LiveWorld` (Feature `bridge`,
braucht Swift, s. `crates/simbridge/README.md`).

```sh
cargo test --release -p sim                      # Regeln gegen eine Attrappe, ohne Swift
cargo test --release -p sim --features bridge    # dazu die echte Welt, auch gegen simexport
cargo run --release -p sim --features bridge --example fields    # Messung unten
cargo run --release -p sim --features bridge --example record -- target/record
```

`record` schreibt sechs Weltstände (Seed 1337, Jahr 20.000, dann +15, +60, +120, +240,
+480) als Ordner für `Scene::load`, zusammen rund 490 MB, dazu `folge.json` (Seed, Jahr,
Fingerabdruck) und `deltas.md` (Unterschiede je Feld). Gerechnet im Takt des
Zeitraffers. `water`, `protect` und `forest` hängen an der Vorgeschichte der Frames
(`crates/simbridge/README.md`): dieselbe Folge entsteht nur mit denselben Schaltern. Schalter im Kopf von `examples/record.rs`.

## Strichende: Höhe, Seespiegel und Fließweg

Nach `Command::StrokeEnd` rechnet der Thread den Abfluss neu und schickt sofort, vor jedem
vollen Paket (im laufenden Zeitraffer ohne Abfluss, `filled` und `fields`: Der nächste Schritt
rechnet ihn, und das Bild liegt ohnehin Hunderte Jahre zurück):

```rust
Packet::Fast { stamp, trigger: Trigger::Settled, heights, filled: Some(filled), fields }
```

- `filled`: `Arc<[f32]>`, n×n, row-major, Sim-Höhe wie `heights`. Bitgleich dem Feld
  `filled` im vollen Paket desselben Stands (gleicher `stamp.state`). Trocken heißt
  `filled == heights` (in flachen Senken bis 0,0001 darüber), sonst ist die Differenz
  die Wassertiefe. Unter dem Gelände liegt er hier nie, im vollen Paket des Zeitraffers
  schon. Dort senkt `Scene::from_parts` ihn auf das, was der Boden hält; nach dem Nachzug hält er
  alles, deshalb bleibt es hier bitgleich.
- `fields`: `Vec<scene::Buffer>` mit `sim_receiver` (i32, Zellindex `j*n + i` des
  D8-Empfängers, −1 = Senke oder Meer) und `sim_area` (f32, Einzugsgebiet in
  Welteinheiten², gewichtet mit Regen und Schmelze, durch `cell²` in Zellen). Dieselben Puffer wie im vollen Paket desselben
  Stands, also `fields.iter().find(|b| b.name == "sim_area")`, dann `f32s()`.
  `sim_receiver` über die Bytes lesen: `indices()` lehnt −1 ab. Auch sie ändern sich nach
  Zeitraffer weit weg vom Pinsel. Ein weiteres Feld ist ein Name mehr in `STROKE_FIELDS`
  (`src/bridge.rs`), die Signatur bleibt.
- `None` bzw. leer in jedem anderen `Fast` (Strich, Zeitraffer, Sprung), auch in anderen mit
  `Settled`. Im Strich ist der Spiegel veraltet, dort bleibt es bei der Näherung.
  `None` am Strichende heißt: Der Nachzug ist gescheitert, davor kam ein `Packet::Error`.
- **Das Fenster nicht aus `filled ≠ alt` bilden.** Im Zeitraffer hinkt der Spiegel dem
  Gelände nach, der Nachzug holt ihn auf der GANZEN Karte ein. Gemessen (n = 720, Seed
  1337, nach 600 und 1200 Jahren zu 15): 95 % der Zellen ändern sich, 3 % um mehr als
  0,001, rund 500 bis 700 Zellen um mehr als 0,01, auch ganz ohne Hieb. Ohne Zeitraffer davor
  nur die Zellen am Pinsel. Also: Fenster um die geänderten HÖHEN, erweitert um den See,
  der daran hängt; den Rest bringt das volle Paket.
- Das volle Paket kommt wie bisher nur auf `RequestFull`.
- Wer nur die Höhe liest, schreibt `Packet::Fast { stamp, trigger, heights, .. }`. Wer
  selbst welche baut (Attrappe), setzt `filled: None` bzw. am Strichende `Some`, dazu
  `fields: Vec::new()` bzw. die Puffer.

Kosten des zusätzlichen Kopierens (VM, Median aus 101): `filled` 0,8 ms, `sim_receiver` und
`sim_area` zusammen 1,6 ms, je Feld 2,1 MB. Auf dem Mac nicht gemessen; die gleich große
Höhe kostet dort 0,3 ms.

## Der Sprung alle 1000 Jahre

Der Mäandergürtel koppelt alle 1000 Jahre in EINEM Schritt neu ans Flussnetz
(`meanderBeltCouplingYears`): Flüsse wechseln dabei schlagartig den Lauf. Die Folge
darüber hinweg, sieben Stände, Kopplung im Schritt 20.000 → 20.015:

```sh
cargo run --release -p sim --features bridge --example record -- target/record \
    --year 19955 --settle 955 --gaps 15,15,15,15,60,240
```

`deltas.md` stellt den Schritt neben die ruhigen davor. Seed 1337, Linux (2026-12-22):

| Je Schritt von 15 Jahren | drei ruhige davor | mit Kopplung |
| --- | ---: | ---: |
| neuer / verlassener Lauf, Zellen (von rund 17.000) | 0–20 / 0–10 | 2036 / 1544 |
| Läufe | 629 | 629 → 663 |
| Höhe: Zellen mit Änderung über 0,001 | 1634–1826 | 6615 |
| `water` R (Fluss): Sprung über 64, heller / dunkler | 321–631 / 257–926 | 1057 / 1140 |
| `water` G (See): Sprung über 64 | 0 | 99 |
| `forest`: Sprung über 64, mehr / weniger | 0 / 169–246 | 0 / 362 |
| `protect`: gewechselt | 2527–3487 | 4603 |

- **Flüsse** tragen den Ruck: rund 12 % der Mäanderlinien liegen danach woanders, auch
  an den größten Flüssen (Abfluss bis 38.000 Zellen). Alles, was der Renderer aus
  `sim_meander_*` baut (Gerinne, Aue), springt mit.
- **Höhen** folgen kaum: in 3 Zellen Umgebung der gewechselten Läufe p99 0,004, sonst
  0,0008 (ruhig 0,0004). Der größte Einzelwert, 0,046, ist nicht größer als sonst.
- **Wasserfeld**: gut die Hälfte der Sprünge liegt an den gewechselten Läufen.
- **Waldmaske**: Wald weicht dem neuen Wasser sofort, wächst am alten Lauf aber
  langsam nach (150 Jahre am Wasser, sonst 800). Der eine Schritt bringt also nur Lücken.
- **Höhenbänder** (`bands`) ändern sich nicht mehr als sonst. Das Mesh der Flussbänder
  kennt die Brücke nicht.

Zum Abfangen: `sim_meander_born` nennt je Knoten das Jahr der Kopplung, die ihn einsetzte
(hier 20.000); in einer frischen Welt und nach dem Laden ist es überall −∞. Verlassene
Strecken stehen nirgends, hier auch nicht als Altarm, sie ergeben sich nur aus dem
Vergleich mit dem Stand davor.
Godot lässt neue Arme über 180 Sim-Jahre einwachsen und verlassene über 150 versiegen
(`WaterRender.ribbonGrowYears`, `ribbonGhostYears`), bei 60 J./s also 3 und 2,5 s.
`Packet::Full` trägt `sim_meander_born`. Älter als 180 Jahre heißt ausgewachsen.

Nach dem Laden eines Stands läuft der Takt weiter, der Übertrag steht im Spielstand. Ein
Pinselstrich, der einen Lauf zerstört, zieht die nächste Kopplung auf den nächsten Schritt
vor.

## Was ein neuer Weltstand auf der CPU kostet

n = 720, Seed 1337, `channel_res` 4096, 5 Läufe mit je neuem Stand, alt und neu im selben
Lauf (2026-12-22). Links M4 Max mit 16 Threads ohne Last, rechts eine Linux-VM mit 4 Kernen.

| Schritt | M4 Max, Median ms | min–max | VM, Median ms | min–max |
| --- | ---: | ---: | ---: | ---: |
| Sim-Schritt, 200 Jahre (Vergleichsmaß) | 79 | 78–102 | 213 | 200–270 |
| schnelles Paket: Höhe kopieren | 0,3 | 0,3–0,5 | 0,8 | 0,7–2,0 |
| Frame-Felder in Swift (`prepare_frame`) | 76 | 72–77 | 246 | 205–275 |
| alle Felder kopieren, `from_parts` mit Seespiegel | 22,7 | 22,3–26,0 | nicht gemessen | – |
| davon `sim_flowWeight` (rechnet `computeRain` und stellt die Welt zurück) | 1,3 | 1,2–1,4 | 4,5 | 3,9–9,9 |
| Gerinne allein (`channel::fields`) | 915 | 903–941 | 4558 | 4224–4689 |
| Aue allein (`floodplain::fields`) | 767 | 750–773 | 2453 | 2395–2710 |
| beide zusammen, Flüsse und Auengeschichte einmal gerechnet | 1185 | 1167–1194 | 5373 | 5158–5891 |
| Synthese-Vorbereitung (`synth::Prepared`) | 144 | 143–147 | 414 | 375–430 |
| Wind (`wind::flow`) | 12 | 11–12 | 26 | 25–40 |

Der Seespiegel (`Scene::hold_water`) kam später dazu: alt und neu im Wechsel, je drei Prozesse zu 7 Läufen (M4 Max,
2026-12-23), `from_parts` 7,2 → 22,7 ms nach 200 Jahren, in jedem der drei Paare gleich. Die Zeit
wächst mit dem überschwemmten Gebiet, also mit der Schrittweite: 3 bis 4 ms nach 15 Jahren, knapp 7
nach 60. Neben dem Gerinne sind das auf dem Mac 1 bis 2 %. Auf der VM ist nur der Stand
davor gemessen (20 ms, 20–40).

`sim_flowWeight` kostete 94 ms, solange es dafür die ganze Welt kopierte.

Geteilt statt doppelt: 1682 → 1185 ms auf dem Mac (30 % weniger), 7011 → 5373 ms auf der VM, bitgleich
(`floodplain::tests::shared_past_equals_the_separate_paths`).

## Beenden

`WorldSource::quit` (oder `Drop`) wartet nur auf ein unbeantwortetes `Save`, ein Sprung
bricht dafür ab. `quit` gibt zurück, was nicht zu schreiben war; beim bloßen `Drop` steht
es auf stderr. Ein laufender Schritt oder eine laufende Erzeugung bricht mit dem Prozess
ab (`tests/live.rs`: `quitting_during_generation_is_immediate`).

## Abweichungen von `Main.gd`

Mit Absicht, der Rest der Regeln folgt Godot:

- „Neue Insel" beendet einen laufenden Zeitsprung. Godot setzt ihn auf der neuen Insel
  fort.
- „Neue Insel" und Laden beenden einen gehaltenen Pinselstrich; die restlichen Hiebe
  galten der alten Welt und verfallen.
- Der Zeitraffer ruht, solange ein Sprung läuft.
- Im Strich kommt der Abfluss erst am Ende nach, nicht alle 150 ms.
- Der Zeitraffer läuft im Strich weiter; Godot hält ihn an. Hier liegt das Bild gut zwei
  Umläufe hinter der Simulation. Ruhte sie im Strich, zehrte er diesen Vorlauf auf, und das
  Bild stünde. Hiebe wirken vor dem nächsten Schritt. Ein Sprung ruht im Strich weiterhin.
- Holt niemand Pakete ab (verdecktes Fenster), steht die Zeit nach 16 Paketen. Befehle,
  auch `Save`, wirken weiter.
- `Packet::Full` trägt das Wasserfeld des Stands unvermischt. Godot blendet es im
  Zeitraffer in Schritten von 0,15 ein; hier muss das der Empfänger tun.
