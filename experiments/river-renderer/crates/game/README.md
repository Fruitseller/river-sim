# Das Spiel (`riversim`)

Fenster, Oberfläche, Werkzeuge und Zeitraffer über der echten Swift-Simulation. Der Plan dazu
steht in `docs/LIVE_PLAN.md` § 4 und § 5.

```sh
# Aus experiments/river-renderer. Linux: vorher Swift wie in AGENTS.md § Befehle einrichten.
cargo build --release -p game --features bridge
target/release/riversim                             # neue Insel, Seed 1337 (--seed 42 = eine andere)
target/release/riversim welt.rsworld                # ab einem Spielstand, auch aus Godot
target/release/riversim --check                     # Echtzeit-Prüfung, Pflicht vor jeder Abgabe
target/release/riversim --input                     # Maus, Tasten und Oberfläche im Fenster (macOS)
target/release/riversim --demo bilder/ --ui         # Strich und Zeitraffer als Bilder, mit Oberfläche
```

Ohne `--features bridge` oder mit einem Szenen-Export als Argument spielt eine Attrappe
(`mock.rs`): alle sechs Werkzeuge, Zeitraffer und Zeitsprung, aber weder Abfluss noch Erosion, keine
neue Insel und kein Spielstand.

## Bedienung

| Eingabe | Wirkung |
| --- | --- |
| Linke Maustaste | formen, solange gedrückt |
| `1` bis `6` | Anheben, Absenken, Glätten, Einebnen, Aufrauen, Spitzhacke |
| Shift | tauscht Anheben und Absenken, die Anzeige wechselt mit |
| `[` `]`, Alt+Mausrad | Radius (oder Regler) |
| Leertaste | Zeitraffer an, aus |
| `,` `.` | langsamer, schneller: 10, 30, 60 Jahre je Sekunde |
| Rechte Maustaste, Mausrad, `+` `-` | drehen und neigen, Abstand |
| `W` `A` `S` `D` | bewegen |
| `F1` `F2` `F3` | Diorama, Tal, Nah |
| `F` | freier Flug, dazu `Q` `E` für die Höhe und Shift für schnell |
| `F5` `F9`, Cmd oder Strg mit `S` und `O` | speichern, laden |
| `Tab` | zuschauen und wieder eingreifen, siehe unten |
| `H` | Hilfe |
| `L` | nächste Lichtstimmung |
| `G` | Wind: normal, Sturm, still, leicht |
| `B` | Pinselring zeigen, verbergen |
| Esc | schließt, was offen ist, dann bricht es den Zeitsprung ab, dann fragt es nach dem Beenden |

**Eingreifen und zuschauen.** Mit Oberfläche greift der Spieler ein: Der Pinsel steht immer im Bild,
auch im Zeitraffer und bei ruhender Maus. So ist vor jedem Klick zu sehen, was er träfe. `Tab` nimmt
die Oberfläche weg, zum Zuschauen: Der Pinsel erlischt 2 s nach der letzten Regung der Maus, auch in
der Pause, und die Schärfe geht zurück auf die Bildmitte. Ein Klick formt trotzdem. Eine Werkzeugtaste
holt den Pinsel für 2 s zurück, `Tab` ganz.

Das Eis unter dem Pinsel stammt aus dem letzten vollen Weltstand und ist im Zeitraffer etwas älter als
die Höhen im Bild. Umgekehrt trifft ein Hieb die Simulation, die dem Bild etwas voraus ist.

Oben rechts stehen Zeitsprung (+100 bis +100.000 Jahre, mit Fortschritt und Abbruch), Welt (Seed,
speichern, laden, neue Insel, beenden), Kamera und Hilfe. Es gibt einen Spielstand:
`~/Library/Application Support/io.github.fruitseller.riversim/welt.rsworld`, unter Linux
`$XDG_DATA_HOME` bzw. `~/.local/share`, mit `RR_SAVES` in einem anderen Ordner.

![Oberfläche über der Welt mit Seed 1337](../../docs/bilder/oberflaeche.jpg)

![Vorschau der sechs Werkzeuge](../../docs/bilder/werkzeuge.jpg)

Beide Bilder stammen von einem Software-Vulkan unter Linux mit sparsamen Schaltern, ohne Bewuchs
und Wolken.

## Aufbau

| Datei | Inhalt |
| --- | --- |
| `tools.rs` | Tabelle der sechs Werkzeuge und die Regel, welche Hiebe ein Strich schickt. Ein neues Werkzeug ist eine Zeile |
| `ui/` | Oberfläche. `mod.rs` entscheidet, wem ein Klick gehört, `panels.rs` malt, `paint.rs` ist der wgpu-Pass für egui |
| `game.rs` | Das Spiel ohne Fenster: gezeigter Stand, Strich, Zeitraffer, Weltwechsel. `Action` ändert es, `Hud` beschreibt es |
| `tasks.rs` | Regeln, was Zeitsprung, Weltwechsel, Speichern und Beenden sperren und wann sie enden. Ohne GPU prüfbar |
| `clock.rs` | Anzeigezeit |
| `saves.rs` | Ort des Spielstands |
| `refill.rs` | Puffer, den Pinsel und Oberfläche je Bild neu füllen, statt einen neuen anzulegen |
| `mock.rs` | Attrappe |
| `takeover.rs` | Feld-Worker und Messung der Übernahmen |
| `camera.rs`, `brush.rs`, `outlook.rs` | Orbit, Ansichten, freier Flug; Rand und Zeichen des Pinsels, Profil der Spitzhacke; Ausblick auf Abtrag und Auftrag |
| `journal.rs` | Hänger-Protokoll |
| `presence.rs` | Sieht jemand zu? Tätigkeit bei macOS anmelden, unbesehen anhalten |
| `script.rs`, `events.rs` | `--check`, `--demo`, `--strokes`, `--lapse`; `--input` |
| `still.rs` | `--still`: Standbilder F1 bis F3 eines Szenen-Ordners bei fester Zeit |
| `main.rs` | Fenster und Eingabe |

## Oberfläche

egui liefert Text, Trefferprüfung und Dreiecke. Den Zeichenpass und die Übersetzung der Eingaben
hat das Spiel selbst: `egui-wgpu` 0.38 verlangt wgpu 30, hier läuft 31, und von `egui-winit` bräuchte
es nur Zeiger und linke Maustaste. Tastatur bekommt egui nicht, es gibt kein Textfeld.

`Ui::press` entscheidet beim Drücken, wem die linke Maustaste gehört, und dabei bleibt es bis zum
Loslassen. Ein Zug vom Regler ins Gelände formt also nichts. Läuft ein Strich unter ein Panel, setzt
er dort aus. Ein Klick neben ein offenes Menü schließt es nur. Bei langsamen Bildern baut das
Fenster die Oberfläche vor jedem Druck ohne Bild fertig. So trifft der Klick, was nach allem davor
an seinem Ort liegt, und auf freiem Gelände wirkt schon der erste. Zeigt das letzte Bild dort noch
ein Panel, verfällt er.

Gemalt wird nach dem Renderer in voller Auflösung, ohne Eingriff in `crates/renderer`.

## Strich im Zeitraffer

Die Zeit läuft im Strich weiter. Der Sim-Thread rechnet wartende Hiebe vor jedem Schritt, das Bild
zeigt sie als Aufschlag auf allen gepufferten Höhen (`clock.rs`, `Layer`), auch wenn die Simulation
der Anzeige voraus ist. In der Pause und im Zeitsprung ruht dagegen alles bis zum Ende des Strichs.

## Anhalten, speichern, laden

Im Zeitraffer hängt das Bild der Simulation gut zwei Umläufe nach, bei 60 Jahren je Sekunde einige
hundert Jahre (`clock.rs`). Beim Anhalten steht die Simulation sofort, das Bild schließt in einigen
Sekunden auf. Solange nennt die Zeitkarte das Ziel („läuft bis Jahr 5.396“). Dieses Jahr sichert F5,
und dort steht die Welt nach F9. Rechnet beim Anhalten noch ein Schritt, steht nur „läuft aus“ da, bis
der Sim-Thread den Halt bestätigt (`Packet::Halted`); auch F5 sichert erst nach diesem Schritt.
„Angehalten“ steht erst da, wenn auch der letzte Weltstand ganz im Bild ist. Hängt das Bild beim
Druck auf F5 zurück, nennt die Meldung auch dessen Jahr.

Laden und Neue Insel warten, bis ein F5 davor geschrieben ist (`Tasks::change_due`). Scheitert es,
bleibt die Welt.

## Neuer Weltstand

Der Worker baut aus der Szene einen neuen `Renderer`, der Hauptthread tauscht ihn ein und
fordert erst dann das nächste volle Paket an. Solange steht der alte Stand, Kamera und
Wasser laufen weiter. Shader und Pipelines gehören dem GPU-Gerät
(`crates/renderer/src/programs.rs`): Ein Stand übersetzt nur, was die letzten nicht brauchten.
Das erste Bild des neuen Stands rechnet Synthese, Relief, Bewuchs und den Einlauf des Wassers
am Stück: Das ist der Ruck von M1. Zeiger und Pinselrand liegen auf der Sim-Höhe des GEZEIGTEN
Stands, ohne die Feinheiten der Synthese.

Bewegungen bekommen je Bild höchstens 0,1 s, auch nach einem langen Hänger.

## Unterschiede zu Godot

- Kleinster Pinselradius 0,6 statt 3 Einheiten (rund vier Sim-Zellen), für schmale Durchlässe.
- Statt der Gitterkuppel zeigt der Pinsel den Rand seines Wirkbereichs und darin je Werkzeug ein
  eigenes Zeichen. Einebnen und Spitzhacke färben vor dem Klick, was sie bewegen (`outlook.rs`):
  Orange wird abgetragen, Blau aufgefüllt, gerechnet für eine Sekunde Einebnen bzw. einen Hieb.
  Wo Gletscher liegt, wirkt kein Werkzeug: Dort bleibt die Farbe weg, und der Rand ist eisblau.
- Bei der Spitzhacke steht statt des Rands die Kante, an der der Hieb endet. Er ist aus der Ferne
  nur ein paar Pixel groß, deshalb steht am Pinsel ein Schnitt quer zum Blick: das Gelände danach,
  orange der Abtrag, eisblau, was stehen bleibt. Höhe und Breite haben denselben Maßstab.
- Der Pinsel ist auch im Zeitraffer zu sehen, in Godot nur in der Pause und beim Malen.
- Im Zeitraffer läuft die Zeit beim Malen weiter, in Godot hält sie an.
- Zeitsprünge haben Fortschritt und Abbruch.
- Das Spiel beginnt mit der Ansicht F1.
- Die Sonne steht anders als in Godot (README des Renderers, „Licht und Luft“). `--mood name`
  startet in einer Lichtstimmung, Taste `L` wechselt sie im Lauf.
- Es fehlen: Diagnose-Kennzahlen, Δ-Karte und Referenzpunkt (die Brücke reicht sie nicht durch), die
  Wahl der Qualitätsstufe (die Auflösung regelt sich nach der GPU-Zeit) und der Weichzeichner
  hinter den Panels.

## Unbesehen

Ist das Fenster ganz verdeckt, minimiert oder der Schirm aus, zeichnet das Spiel nicht und hält die
Simulation an; der Zeitraffer läuft weiter, sobald wieder etwas zu sehen ist. Prüfabläufe geben nach
10 s ohne Sicht mit „ungültig“ auf.

Solange sich im sichtbaren Fenster etwas bewegt, meldet `presence.rs` macOS eine Tätigkeit des
Nutzers. Ohne sie setzte App Nap das Spiel bei dunklem Schirm nach 30 s auf Priorität 4: 248 Bilder
über 50 ms in 40 s, ein Weltstand bis 10,9 s. Mit ihr: 1 Bild, höchstens 2,0 s (Welt 1337, 60 J./s,
am Netz, 23.12.2026). `RR_ACTIVITY=0` schaltet sie zum Vergleich ab. Den Ruhezustand des Rechners
hält sie nicht auf.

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
- `GEDROSSELT`, `nicht mehr gedrosselt`: macOS hat den Hauptfaden zurückgestuft (App Nap). Zeiten
  dazwischen sagen nichts über das Spiel.
- `Fenster nicht zu sehen`, `Fenster zu sehen`: s. § Unbesehen.
- `PHASE`, `FEHLER`, `ENDE`.

`RR_GPU_TIMES=0` schaltet die GPU-Zeitstempel ab. Ein Modul meldet ein Ereignis mit
`ctx.trace.event(…)`.

Statt eines Exports nimmt die Attrappe auch einen Ordner mit mehreren Exporten derselben
Welt: Der Zeitraffer spielt sie nach ihrem Jahr (`world.year`) ab und hält beim letzten.
