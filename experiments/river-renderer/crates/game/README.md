# Das Spiel (`riversim`)

App-Schale nach `docs/LIVE_PLAN.md` § 5, Stand Meilenstein M1. Die Swift-Simulation
fehlt noch: Die Welt kommt aus einer Attrappe (`mock.rs`), die einen Szenen-Export
verformt. Sie rechnet weder Abfluss noch Erosion.

```sh
cargo build --release -p game
target/release/riversim …/exports/1337-tal          # Tasten: riversim --help
target/release/riversim …/exports/1337-tal --check  # Echtzeit-Prüfung, Pflicht vor jeder Abgabe
target/release/riversim …/exports/1337-tal --demo bilder/   # Strich und Zeitraffer ohne Fenster
```

## Aufbau

| Datei | Inhalt |
| --- | --- |
| `source.rs` | `WorldSource`: Befehle hinein, Pakete heraus. Zieht nach `crates/sim`, sobald es die gibt |
| `mock.rs` | Attrappe. Reicht nur die Felder aus § 2 des Plans weiter, damit niemand von mehr abhängt |
| `takeover.rs` | Feld-Worker und Messung der Übernahmen |
| `game.rs` | Das Spiel ohne Fenster: gezeigter Stand, Strich, Zeitraffer |
| `camera.rs`, `brush.rs` | Orbit, Ansichten, freier Flug; Rand des Pinsels |
| `journal.rs` | Hänger-Protokoll |
| `script.rs` | `--check` und `--demo` |
| `main.rs` | Fenster und Eingabe |

## Neuer Weltstand

Der Worker baut aus der Szene einen kompletten neuen `Renderer`, der Hauptthread tauscht
ihn ein und fordert erst dann das nächste volle Paket an. Solange steht der alte Stand,
Kamera und Wasser laufen weiter. Das erste Bild des neuen Stands rechnet Synthese,
Relief, Bewuchs und den Einlauf des Wassers am Stück: Das ist der Ruck von M1. Zeiger und
Pinselrand liegen auf der Sim-Höhe des GEZEIGTEN Stands, ohne die Feinheiten der Synthese.

Bewegungen bekommen je Bild höchstens 0,1 s, auch nach einem langen Hänger.

## Unterschiede zu Godot

- Kleinster Pinselradius 0,6 statt 3 Einheiten (rund vier Sim-Zellen), für schmale Durchlässe.
- Der Pinsel zeigt nur den Rand seines Wirkbereichs statt einer Gitterkuppel.
- Das Spiel beginnt mit der Ansicht F1.

## Hänger-Protokoll

`~/Library/Logs/RiverSim/frames.log` (`RR_LOG` = andere Datei), ab 1 MiB beginnt eine neue,
die vorige bleibt als `frames.1.log`. Zeilen:

- `LANGSAM`: jedes Bild über 50 ms mit CPU-Abschnitten, GPU-Pässen und Ereignissen. GPU und
  Ereignisse auch der zwei Bilder davor, weil die GPU nachläuft: Wer lange auf die
  Bildfläche wartet, wartet auf ein früheres Bild. Dazu die CPU-Last des ganzen Rechners und der
  Anteil des Spiels, beides an allen Kernen, seit der vorigen Ablesung (höchstens rund 5 s): Liegen
  sie weit auseinander, rechnet jemand anders. Unter rund 2 s sind die Anteile ungenau, macOS
  aktualisiert den Zähler dann nicht bei jeder Ablesung; steht er ganz, gilt die Last von davor mit
  ihrem Alter (`0.3 s alt`).
- `SAMMEL`: alle 5 s Median, p95, Maximum, die Zahl langer Bilder, die mittlere GPU-Zeit je Pass
  und wie oft welches Ereignis vorkam.
- `Übernahme`: Dauer im Worker je Abschnitt, Tausch, erstes Bild.
- `START`: Gerät, Fenster, Netz oder Akku, Energiemodus, alle Schalter.
- `Strom`: Das Netzteil kam oder ging (bemerkt binnen rund 5 s; die Zeile steht rund 5 s später im
  Protokoll, mit dem Zeitpunkt, zu dem es auffiel).
- `PHASE`, `FEHLER`, `ENDE`.

`RR_GPU_TIMES=0` schaltet die GPU-Zeitstempel ab. Ein Modul meldet ein Ereignis mit
`ctx.trace.event(…)`.

Statt eines Exports nimmt die Attrappe auch einen Ordner mit mehreren Exporten derselben
Welt: Der Zeitraffer spielt sie nach ihrem Jahr (`world.year`) ab und hält beim letzten.
