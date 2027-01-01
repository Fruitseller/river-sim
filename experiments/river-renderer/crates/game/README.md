# Das Spiel (`riversim`)

Fenster, Oberfläche, Werkzeuge und Zeitraffer über der echten Swift-Simulation.

```sh
# Aus experiments/river-renderer. Linux: vorher Swift wie in AGENTS.md § Befehle einrichten.
cargo build --release -p game --features bridge
target/release/riversim                             # neue Insel, Seed 1337 (--seed 42 = eine andere)
target/release/riversim welt.rsworld                # ab einem Spielstand
target/release/riversim --check                     # Echtzeit-Prüfung, Pflicht vor jeder Abgabe
target/release/riversim --input                     # Maus, Tasten und Oberfläche im Fenster (macOS)
target/release/riversim --pad                       # Controller mit gespielten Eingaben im Fenster, ohne Gerät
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
| Shift | tauscht Anheben und Absenken, die Anzeige wechselt mit. Im freien Flug nur schnell |
| `[` `]`, Alt+Mausrad | Radius (oder Regler) |
| Leertaste | Zeitraffer an, aus |
| `,` `.` | langsamer, schneller: 10, 30, 60 Jahre je Sekunde |
| Rechte Maustaste oder Strg+Klick, Mausrad, `+` `-` | drehen und neigen, Abstand |
| `W` `A` `S` `D` | bewegen, auch beim Drehen mit Strg+Klick (`S` speichert dann nicht) |
| `F1` `F2` `F3` | Diorama, Tal, Nah. Beendet wie `F` den laufenden Strich |
| `F4` | Blick merken; danach von überall dorthin, und dort zurück an die vorige Stelle. Shift+`F4` merkt neu |
| `F` | freier Flug, dazu `Q` `E` für die Höhe und Shift für schnell |
| `F5` `F9`, Cmd oder Strg mit `S` und `O` | speichern, laden |
| `Tab` | zuschauen und wieder eingreifen, siehe unten |
| `F11` | randloses Vollbild an, aus, auch im Menü Bild (nicht unter macOS). Gilt auch beim nächsten Start; `--fullscreen 0` oder `1` nur für diesen |
| `H` | Hilfe |
| `L` | nächste Lichtstimmung |
| `G` | Wind: normal, Sturm, still, leicht |
| `B` | Pinselring zeigen, verbergen |
| `I` | Zwischenbilder für diese Sitzung aus, wieder an (experimentell), siehe unten |
| Esc | schließt, was offen ist, dann bricht es den Zeitsprung ab, dann fragt es nach dem Beenden |
| Fenster schließen, Cmd+Q | fragt sofort nach dem Beenden |

### Controller

Das ganze Spiel geht ohne Maus und Tastatur. Nur auf der Tastatur liegen `R` und `M`, beide für Entwickler. Die Tasten
heißen hier wie auf einem Xbox-Controller, auf anderen zählt dieselbe Lage. Was sie gerade tun, steht unten im Bild.

| Eingabe | allein | mit gehaltenem LT |
| --- | --- | --- |
| Linker Stick | bewegen | fein zielen, die Kamera steht |
| Rechter Stick | drehen und neigen | ebenso, langsamer |
| RT oder A | formen, solange gedrückt | ebenso |
| X halten | wie Shift: Anheben wird Absenken, im Flug schnell | ebenso |
| LB, RB | Radius | Stärke |
| Steuerkreuz ← → | Werkzeug | Tempo |
| Steuerkreuz ↑ ↓ | Abstand, im freien Flug die Höhe | ebenso |
| Y | Zeitraffer an, aus | freier Flug |
| Ansicht | die nächste nach Diorama, Tal, Nah | gemerkter Blick (`F4`) |
| Menü | Menüs, zuerst Welt mit Speichern und Laden | ebenso |
| B | ausgeblendete Oberfläche zurückholen, Zeitsprung abbrechen, Flug beenden | ebenso |
| R3 | Ziel zurück in die Bildmitte | ebenso |

In Menüs und Fragen wählt A, B schließt, Steuerkreuz oder linker Stick bewegen die Auswahl, LB und RB wechseln das
Menü. Eine Frage beginnt auf dem Knopf, der nichts ändert. Licht, Wind, Pinselring, Zwischenbilder und Zuschauen stehen
im Menü Bild.

Der Pinsel zielt mit dem Controller auf eine feste Stelle im Bild, am Anfang die Mitte. Es führt, wer zuletzt etwas tat:
Die Maus übernimmt, sobald sie sich deutlich bewegt, klickt oder das Rad dreht, der Controller mit jeder Taste und jedem
deutlich gekippten Stick. RT und A formen dabei noch nicht, denn vorher stand kein Ring dort. Hat noch niemand Maus oder
Tastatur angefasst, führt ein angeschlossener Controller von selbst. Tasten der Tastatur gelten immer. Verliert das
Fenster den Fokus, geht ein Menü auf oder reißt die Verbindung ab, gilt alles als losgelassen.

Gelesen wird mit `gilrs`, samt seiner Liste bekannter Controller. Fehlt einer, meldet das Spiel seinen Namen. Seine
Tasten gelten dann nach einer geratenen Belegung, bis eine Zeile im Format von SDL in `SDL_GAMECONTROLLERCONFIG` ihn
ergänzt. Die fertige App sieht die Variable nur beim Start im Terminal:
`SDL_GAMECONTROLLERCONFIG=… RiverSim.app/Contents/MacOS/RiverSim`. Unter Linux braucht der Bau `libudev-dev` und das
Feature `gamepad` (`--features bridge,gamepad`), sonst gibt es dort keinen Controller. Unter macOS verlangen manche Geräte
eine Freigabe, s. `docs/RELEASE.md` § Eingabeüberwachung.

### Sichern, zurück und wiederfinden

„Beenden“ im Spiel sichert bei offenem Fenster, was noch in keiner Datei steht. Gelingt das nicht, sagt es das und
bleibt offen. Wer danach noch einmal „Beenden“ wählt, geht ohne diese Sicherung. „Beenden“ im Dock und das Abmelden
fragen nicht: Das Spiel schreibt dann zu Ende, was mit `F5` oder „Speichern und beenden“ schon verlangt war, und sichert
die Welt im Bild neben dem Spielstand. Das geht nicht in einem zweiten Spiel, und nicht, wenn alle sieben Plätze belegt
sind und der Spieler keinen hergab. Ist dabei die Platte voll, erfährt es niemand mehr. Die zuletzt geschriebene Fassung
liegt dann noch da.

**Eingreifen und zuschauen.** Mit Oberfläche greift der Spieler ein: Der Pinsel steht immer im Bild,
auch im Zeitraffer und bei ruhender Maus. So ist vor jedem Klick zu sehen, was er träfe. `Tab` nimmt
die Oberfläche weg, zum Zuschauen: Der Pinsel erlischt 2 s nach der letzten Regung der Maus, auch in
der Pause. Ein Klick formt trotzdem. Eine Werkzeugtaste holt den Pinsel für 2 s zurück, `Tab` ganz.

**Zurück in eine andere Welt.** Vor jedem Zeitsprung, vor `F9` und vor einer neuen Insel sichert das Spiel die Welt
neben dem Spielstand. Fehlt ein Platz, lässt es nur zwei aus: eine Insel ohne Strich, und eine Welt, die genau so im
Spielstand steht. Unten im Menü Zeitsprung steht jede Welt, in die es zurückgeht, mit ihrem Alter, die jüngste oben:

- „Zurück ins Jahr 1.200“ führt vor den letzten Sprung oder vor ein `F9` in derselben Welt. Auch dieser Weg sichert
  zuerst, deshalb führt er danach wieder her („Vor ins Jahr 2.200“), samt allem, was dort gebaut ist.
- „Insel 1337, Jahr 1.200“ führt in eine andere Welt. Die Insel darf dieselbe sein: Jede Sitzung beginnt auf 1337, und
  jede kann dort etwas anderes bauen. Lesen sich zwei Einträge gleich, steht das Alter genauer da („vor 3 Min. 20 Sek.“),
  notfalls eine Nummer.
- Auch der Spielstand, den ein `F5` ersetzt, steht danach hier, wenn das Spiel ihn nicht kannte oder nur er den Stand
  einer anderen Welt hatte: Jede Sitzung beginnt mit einer Insel, auch wenn ein Spielstand daliegt. Eine andere Fassung
  der Welt im Bild ersetzt `F5` einfach, außer nur `F9` führte vor ihren Sprung zurück.

**Eine geformte Welt weicht nur auf zwei Arten.** Entweder der Spieler gibt sie her (die letzten drei Dateien liegen als
`weggelegt-1.rsworld` bis `-3` noch neben dem Spielstand, s. § Sicherungen), oder ihr Weg endet, und das sagt das Menü
vorher („gilt bis zum nächsten Sprung …“). So endet der Stand vor dem letzten Sprung mit dem nächsten, und auch
mit dem Beenden: Dann bleibt die Welt danach. Und wer nach `F9` oder „Zurück“ in derselben Welt weiterbaut, lässt mit
dem nächsten Sprung oder Wechsel den Versuch davor hinter sich: Nach mehreren Versuchen mit je einem `F9` liegt nur noch
der letzte da.

Reichen die sechs Plätze für einen Sprung oder Wechsel nicht, fragt das Spiel vorher: „Welche Welt darf weichen?“ Zur Wahl
stehen die gesicherten und die im Bild. Nach „Abbrechen“ bleibt alles, wie es ist, und auch die gewählte weicht erst, wenn
die neue Sicherung ganz geschrieben ist. Steht die Welt genau so im Spielstand, fragt es nicht: `F9` führt vor den Sprung
zurück, und das nächste `F5` hebt diesen Stand auf. Lässt sich vor einem Sprung gar nichts sichern, etwa weil die Platte
voll ist, fragt es, ob er ohne Weg zurück beginnen soll.

Hat eine frisch geformte Welt gar keinen Platz, kommt die Frage von selbst, sobald der Pinsel ruht. Klicks und Esc nimmt
sie erst nach 0,7 s, vorher galten sie dem Gelände. Gleich nach einem Zeitsprung kommt sie nicht, erst beim nächsten
Strich oder nach fünf Minuten. „Abbrechen“ und Esc stellen das Fragen bis zum nächsten Strich ab, „Keine“ für diese
Welt. In beiden Fällen, und auch wenn das Spiel vor der Antwort endet, kommt sie beim Beenden auf einen siebten Platz.
Ist auch der noch vom letzten Mal belegt, fragt das Spiel gleich am Anfang, bevor etwas entsteht. Gibt der Spieler dann
eine her, gilt das, bis die neue gesichert ist, auf deren Platz oder mit `F5`. Sonst hält die neue nur `F5` fest. Das sagt
das Spiel, und in jeder weiteren Welt ohne Platz gleich zu Beginn wieder, auch in einer, die noch genau so im Spielstand
steht und nach der es deshalb nicht fragt.

Eine Insel ohne einen einzigen Strich weicht ungefragt, auch wenn auf ihr die Zeit lief. Ein Klick in den Himmel ist
kein Strich, eine Welt mit `F5` gilt als geformt. Wer das Fenster ohne `F5` schließt, findet die Welt beim nächsten
Start im Menü wieder, und nach einem Absturz ihre letzte Sicherung.

**Einen Fluss wiederfinden.** `F4` merkt den Blick, auch im freien Flug. Er steht fest im Raum, deshalb
liegt die Landschaft nach 500 Jahren im selben Ausschnitt, und zu sehen ist, was der Fluss getan hat. Nur
wo sich der Boden stark hebt oder senkt, geht der Blick mit. Die Meldung nennt die vergangenen Jahre.
`F2` und `F3` suchen dagegen jedes Mal den größten Fluss, und der kann inzwischen ein anderer sein. Nach
einer neuen Insel gilt der Blick nicht mehr, nach `F9` auf derselben Insel schon. Im Spielstand steht er
nicht. Ein Strich endet, sobald die Kamera zu einer Ansicht fährt, und bis zur Ankunft formt kein Klick.

Das Eis unter dem Pinsel stammt aus dem letzten vollen Weltstand und ist im Zeitraffer etwas älter als
die Höhen im Bild. Umgekehrt trifft ein Hieb die Simulation, die dem Bild etwas voraus ist.

Oben rechts stehen Zeitsprung (+100 bis +100.000 Jahre, mit Fortschritt und Abbruch), Welt (Seed,
speichern, laden, neue Insel, beenden), Kamera, Bild (Licht, Wind, Ring, Zwischenbilder, zuschauen) und Hilfe. Es gibt einen Spielstand:
`~/Library/Application Support/io.github.fruitseller.riversim/welt.rsworld`, unter Linux
`$XDG_DATA_HOME` bzw. `~/.local/share`, unter Windows `%APPDATA%`, mit `RR_SAVES` in einem anderen Ordner.

![Oberfläche über der Welt mit Seed 1337](../../docs/bilder/oberflaeche.jpg)

![Vorschau der sechs Werkzeuge](../../docs/bilder/werkzeuge.jpg)

Beide Bilder stammen von einem Software-Vulkan unter Linux mit sparsamen Schaltern, ohne Bewuchs
und Wolken.

## Aufbau

| Datei | Inhalt |
| --- | --- |
| `tools.rs` | Tabelle der sechs Werkzeuge und die Regel, welche Hiebe ein Strich schickt. Ein neues Werkzeug ist eine Zeile |
| `ui/` | Oberfläche. `mod.rs` entscheidet, wem ein Klick gehört, `panels.rs` malt, `pad.rs` Auswahl und Tastenhinweise für den Controller, `paint.rs` ist der wgpu-Pass für egui |
| `pad.rs`, `pad/` | Controller: was Sticks und Tasten bewirken. `source.rs` liest die Geräte, `check.rs` ist `--pad` |
| `game.rs` | Das Spiel ohne Fenster: gezeigter Stand, Strich, Zeitraffer, Weltwechsel. `Action` ändert es, `Hud` beschreibt es |
| `notice.rs` | Meldungen: wie lange sie stehen und wann sie nicht mehr stimmen. Ohne GPU prüfbar |
| `worlds.rs` | Zeitsprung, Weltwechsel, Speichern und Beenden: was davor gesichert wird, wohin, und wann das Spiel fragt. Ohne GPU und Fenster. `worlds/model.rs` spielt es in den Tests gegen einen Ordner im Speicher |
| `clock.rs` | Anzeigezeit |
| `saves.rs` | Die Dateien dazu: Ort, Rang, Aufheben, wem der Ordner gehört |
| `refill.rs` | Puffer, den Pinsel und Oberfläche je Bild neu füllen, statt einen neuen anzulegen |
| `mock.rs` | Attrappe |
| `takeover.rs` | Feld-Worker und Messung der Übernahmen |
| `camera.rs`, `brush.rs`, `outlook.rs` | Orbit, Ansichten, freier Flug; Rand und Zeichen des Pinsels, Profil der Spitzhacke; Ausblick auf Abtrag und Auftrag |
| `journal.rs` | Hänger-Protokoll |
| `age.rs` | Wann Bilder wirklich am Schirm standen (`screen_age`), siehe § Zwischenbilder |
| `console.rs` | löst unter älterem Windows die Konsole, die ein Doppelklick öffnet |
| `fullscreen.rs` | Vollbild: gemerkte Wahl, und wann das Spiel von selbst darin beginnt |
| `presence.rs` | Sieht jemand zu? Tätigkeit bei macOS und Windows anmelden, unbesehen anhalten |
| `script.rs`, `events.rs` | `--check`, `--demo`, `--strokes`, `--lapse`; `--input` |
| `still.rs` | `--still`: Standbilder F1 bis F3 eines Szenen-Ordners bei fester Zeit |
| `twice.rs` | Ablauf mit Zwischenbildern, siehe unten |
| `trail.rs` | Weg des Zeigers, damit der Ring dabei gleichmäßig läuft |
| `sequence.rs` | `--between`: feste Folge durch diesen Ablauf, ohne Fenster |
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
ein Panel, verfällt er. Der Klick, der das Fenster nach vorn holt, bedient die Oberfläche, formt
aber nicht: Davor stand kein Ring im Bild. Ist eine Frage offen, verfällt er ganz: Vielleicht sah
der Spieler sie noch nicht.

Eine Meldung steht mindestens 4 s, eine lange so lange, wie man zum Lesen braucht (1 s und 15 Zeichen je
Sekunde). Stimmt sie nicht mehr, geht sie sofort (`About` in `notice.rs`), „angehalten“ etwa mit dem Zeitraffer.

Gemalt wird nach dem Renderer in voller Auflösung, ohne Eingriff in `crates/renderer`.

## Zwischenbilder (experimentell)

Zwischen zwei echten Bildern zeigt das Spiel ein oder zwei gerechnete (`renderer/src/between/`). Auf einem Schirm mit
120 Hz sind das 60 echte und 120 gezeigte Bilder/s oder 40 echte und 120 gezeigte. Im Fenster sind sie ab Werk an und
kommen nur, wenn die Grafikkarte Luft hat. `I` schaltet sie für diese Sitzung ab, `--set between=0` beim Start.
`--still`, `--out`, `--vsync 0` und `rr` bauen nichts davon.

Laufen sie ab Werk, meldet das Spiel nichts dazu, den Stand nennen Hilfe und Protokoll. Meldungen kommen erst nach
einem Druck auf `I` oder mit `--set between=…`.

- **Interpolator:** Es rechnet der eigene (`renderer/src/between/own.rs`). Er kann jede Phase und läuft überall.
  `between=2` nimmt zum Vergleichen MetalFX, wo ein einzelnes Bild dazwischen liegt. Es kann nur die Mitte, braucht
  macOS 26 und am Anfang jeder Folge drei Bilder Anlauf; so lange und bei einem Ausfall rechnet der eigene.
- **Latenz:** Ein echtes Bild erscheint später als ohne, denn die Zwischenbilder gehen ihm voraus: im Modell je nach
  Ansicht rund 7 bis 16 ms, mit `between=3` 18 bis 22 (`Pace::later`). Am Schirm gemessen waren es bei 40 → 120 rund
  17 ms (M4 Max, F3 in Fahrt). Der Wert steht in der Hilfe, im Protokoll und in der Meldung, wenn Zwischenbilder
  angehen oder die Stufe wechselt. Ein Teil der Bewegung ist dafür schon da zu sehen, wo sonst die ganze käme. Wie die
  Bilder aufeinander folgen, steht im Kopf von `twice.rs` und von `renderer/src/pace.rs`.
- **Ohne Zwischenbild** bleiben Striche, Ruhe, Schnitte der Kamera, Laden, Pause und Tempowechsel und alles, was
  unregelmäßig kommt (`renderer/src/between/judge.rs`). Im Strich und in Ruhe geht das echte Bild sofort hinaus. Mit
  `between=2` läuft es auch über den Wechsel des Weltstands hinweg, zum Vergleichen.
- **Platz:** Echte Bilder/s kommen so viele wie ohne den Schalter. Laufen 60, werden 120 daraus oder es bleibt bei 60,
  laufen 40, werden 120 daraus. Das entscheidet je Runde der Takt (`renderer/src/pace.rs`): Die GPU-Zeit der
  Zwischenbilder geht von der des Bilds ab, dafür sinkt die interne Auflösung. Im Zeitraffer müssen sie auch neben die
  Scheiben des nächsten Weltstands passen, sonst pausieren sie so lange. `between=3` erzwingt 40 → 120 auch da, wo 60
  liefen, zum Vergleichen. Passt es nicht oder verpasst der Schirm zu viele
  Wechsel, bleibt es bei echten Bildern, und warum, steht in der Hilfe und nach anderthalb Sekunden einmal als Meldung
  (`notice.rs`). Nötig ist der geregelte Takt (`dyn_scale`).
- **Ring und Oberfläche** zeichnet das Spiel auf jedes gezeigte Bild neu, mit Eingaben, die es kurz davor holt. Ein
  Klick zielt aus der Kamera des Bilds, das zu sehen ist, nicht aus der schon weiter gefahrenen.
- **Ring bei 40 → 120:** Die drei Bilder einer Runde entstehen kurz nacheinander, der neueste Zeigerort wäre auf ihnen
  rund 9, 14 und 18 ms alt, und der Ring ruckte. Deshalb steht er auf allen dreien da, wo der Zeiger gleich lange
  vorher war (`trail.rs`). Zwei der drei Bilder zeigen ihn also älter als nötig, gerechnet rund 18 ms und dazu, wie
  lange die Maus sich zuletzt nicht gemeldet hat (bis 8 ms bei 125 Hz). Ein Hieb trifft den neuesten Ort. Im Strich, in
  Ruhe, bei 60 → 120 und ohne Zwischenbilder steht der Ring immer dort.
- **Bekannte Grenze:** Fallende Blätter, Vögel, Pollen und Gischt schreiben keine eigene Bewegung. Dazwischen folgen
  sie dem, was hinter ihnen liegt.
- **Protokoll:** alle fünf Sekunden eine Zeile `ZWISCHENBILDER` mit echten und gezeigten Bildern/s, den GPU-Zeiten, den
  Gründen, aus denen es keines gab, und dem, was der Takt verpasst hat. Gezeigt heißt hier: der Fläche übergeben.
- **Am Schirm messen** (`--set screen_age=1`, nur macOS, wirkt beim Start, mit und ohne Zwischenbilder): alle fünf
  Sekunden eine Zeile `ALTER` (`age.rs`, `renderer/src/shown.rs`) mit echten und wirklich gezeigten Bildern/s, ihren
  Abständen, ihrem Alter beim Erscheinen und der Zeit von der Eingabe bis zum Bildwechsel, jeweils p50/p95/p99.
  Wer erst ohne und dann mit Zwischenbildern spielt (Taste `I`), liest am Ende der Zeile, wie viel später ein echtes
  Bild seitdem kommt. Beide Werte gelten für die Ansicht, die gerade zu sehen war. Beim Beenden schreibt das Spiel
  alle Bilder einzeln nach `frames.schirm.csv` neben das Protokoll.

`riversim <szene> --between <ziel>` geht ohne Fenster eine feste Folge durch denselben Ablauf und legt jedes gezeigte
Bild als PNG ab: Ruhe, Fahrt mit einem und mit zwei Zwischenbildern, Neigung, Strich, Schnitt, Zeitraffer mit Tausch,
anderes Fenster. Fehlen Zwischenbilder, wo welche sein müssen, endet er mit einem Fehler.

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

## Sicherungen

Vor einem Tausch der Welt und vor einem Zeitsprung schreibt das Spiel eine Sicherung, rund 100 MB und eine halbe
Sekunde. Steht die Welt genau so im Spielstand und fehlt ein Platz, genügt der. Es gibt sechs Plätze (`zurueck-a.rsworld`
bis `-f`) und einen siebten fürs Beenden (`-g`). Sonst kommt dorthin nur, wofür der Spieler die Welt auf ihm hergab, die
neue Fassung einer Welt, die er von dort holte, und beim Start ein aufgehobener Spielstand, der noch keinen Platz hat. Zu
jedem belegten führt eine Zeile im Menü, außer zu dem mit der Welt im Bild. Die Regeln stehen in `worlds.rs`:

- **Erst schreiben, dann gehen.** Sprung und Tausch gehen erst hinaus, wenn die Sicherung geschrieben ist, und auch ein
  F5 davor (`Stage`). Scheitert eins davon, bleibt die Welt im Bild. Nur ein Sprung beginnt trotzdem, wenn die Insel
  keinen Strich trägt oder genau so im Spielstand steht. Trägt sie keinen, sagt die Meldung am Ende, dass das Schreiben
  scheiterte. Fehlte bloß ein Platz, sagt sie nichts.
- **Nichts Fremdes anrühren.** Vor jedem Schreiben, Datieren und Löschen sieht das Spiel nach, was dort liegt
  (`Worlds::look`). Es merkt sich je Platz und für den Spielstand den Kopf der Datei, darin stehen Länge und Prüfsumme.
  Hat jemand anderes eine ersetzt, gelöscht oder auf einen freien Platz etwas gelegt, bleibt das liegen, und die Welt,
  die dort war, gilt als fort. Den Inhalt prüft es nicht, dafür hielte das Bild an.
- **Wohin geschrieben wird, steht an einer Stelle** (`Worlds::room`): zuerst auf den Platz mit der vorigen Fassung
  derselben Welt, dann auf einen freien, dann auf den einer Insel, auf der nur Zeit verging, dann auf den, den der
  Spieler hergab. Beim Beenden kommen der siebte dazu und zuletzt der Stand vor dem letzten Sprung. Nie auf den, in den
  der Wechsel gerade führt. Nur ein aufgehobener Spielstand achtet darauf nicht: Wartet hinter dem `F5` schon der Weg in
  eine Insel, auf der nur Zeit verging, kann er deren Platz bekommen. Dann bleibt die Welt im Bild, und das Spiel sagt
  es.
- Was mit einer Welt verloren ginge, sagt `Worth`: nichts, wenn sie ist, wie ihr Seed sie macht, dann die vergangene Zeit,
  dann die Striche. Das Geringere verdrängt nie das Größere.
- Ein Sprung oder Wechsel braucht zwei Plätze, für die Welt davor und die danach (`Worlds::crowded`). Fehlt einer, wählt
  der Spieler, und die Wahl gilt nur für diesen einen Versuch: Die hergegebene bleibt im Menü und auf der Platte, bis die
  andere geschrieben ist.
- Welche Einträge dieselbe Welt sind, sagt eine laufende Nummer (`Left::line`), nicht die Insel und das Jahr. Ob einer
  aus dem hervorging, was im Spielstand steht, sagt sie nicht, dafür gibt es ein Zeichen (`Left::heir`). Ob ein Stand
  gesichert ist, sagen der Zustand der Simulation und die Zahl der Hiebe bis dahin (`Moment`). Die Simulation meldet
  einen Hieb erst später, für die Datei zählt er sofort.
- Kennt die Sitzung den Spielstand nicht, oder steht darin eine andere Welt als die im Bild und ging keine Sicherung
  aus ihm hervor (`Worlds::lone`), hebt das F5 ihn auf: Er bekommt zuerst einen zweiten Namen (`welt-davor.rsworld`)
  und nach dem Schreiben einen Platz. Ist keiner frei, fragt das Spiel. Auf FAT und exFAT geht ein zweiter Name nicht,
  dort kopiert es die Datei, rund 100 MB, und solange steht das Bild. Auf einem langsamen Stick kann das einige
  Sekunden dauern, gemessen ist es nicht.
- Mit dem Spielstand liegen höchstens acht Dateien da, rund 870 MB, ohne die weggelegten (nächster Punkt), während des
  Schreibens eine neunte: Die alte Fassung weicht erst, wenn die neue ganz dasteht. Dazu kommen höchstens neun
  `welt-davor…`, wenn ein zweites Spiel dort speichert. Der nächste Start gibt ihnen einen Platz, sobald einer frei ist.
- **Netz unter allen Regeln** (`Worlds::catch`): Bevor das Spiel eine geformte Welt ersetzt oder löscht, zählt nur, ob
  eine andere Datei dieselbe mindestens so neu hat (`Worlds::versions`). Wenn nicht, bekommt sie einen zweiten Namen,
  `weggelegt-1.rsworld` bis `-3`, die jüngste mit der 1. Was der Spieler hergab, auch dann, wenn es eine neuere Fassung
  davon gibt. Drei bleiben, höchstens 324 MB, die nächste verdrängt die älteste. Wovon es nie eine Datei gab, das kann
  auch das Netz nicht halten. Ein neuer Versuch derselben Welt gilt als neuere Fassung: Endet der Weg zum alten, ist er
  fort, wie es das Menü sagt. Nach einem Absturz gilt auch als geformt, was nach seinem Datum nichts zählt. Das Netz
  fehlt im zweiten Spiel und auf FAT und exFAT, die keinen zweiten Namen kennen, und für den Spielstand selbst, wenn er
  ein Verweis auf ein anderes Laufwerk ist.
- Ins Menü kommen weggelegte Welten nicht von selbst. `riversim <Ordner>/weggelegt-1.rsworld` öffnet eine, und beim Beenden
  bekommt sie wieder einen Platz neben dem Spielstand, wenn sie noch auf keinem liegt. Ein laufendes Spiel vorher beenden:
  Neben ihm sichert das zweite nichts. `F5` macht sie zum Spielstand, der davor kommt ins Menü.
- Beim Beenden schreibt das Spiel, was noch in keiner Datei steht. Mitten in Sprung oder Tausch genügt die Sicherung
  davor, außer danach fiel noch ein Strich, oder es gab keine. Dann bricht der Sprung ab, und gesichert wird der Stand
  mitten daraus.
- `Worlds::order` sagt, welche Sicherungen danach zählen: zuerst die Welt im Bild, wenn F5 sie nicht hat, dann die, aus
  der man zuletzt kam, und die geformten vor allen übrigen. Gelöscht wird beim Beenden nur, was dort fehlt: eine
  unberührte Insel, ein Stand, den der Spielstand auch hat, die ältere Sicherung der Welt im Bild, wenn er ihre neuere
  hat, und das Jahr vor ihrem letzten Sprung, wenn sie selbst gesichert ist. Außer es ging gerade dorthin zurück.
  Scheiterte dabei ein Speichern oder war die Simulation ausgefallen, bleiben alle.
- Dieselbe Reihenfolge steht schon während der Sitzung im Datum der Dateien (`saves::rank`). Deshalb bietet der Start
  nach einem Absturz dieselben Wege an wie nach dem Beenden. Eine Insel, auf der nur Zeit verging, trägt ein Datum Ende
  1993, was gar nicht zählt, den 1. Januar 1990. Beides geht auch auf FAT und exFAT, die erst 1980 beginnen. Nimmt ein
  Dateisystem gar kein Datum an, zählt nach einem Absturz die jüngste Datei am meisten. Das Alter im Menü kommt vom
  Erstelldatum. macOS zieht es mit, wenn das Änderungsdatum davor liegt, darum setzt das Spiel es dort gleich zurück.
- Die nächste Sitzung bietet alle an, mit Insel, Jahr und Alter aus der Datei (`saves::describe`). Eine Datei, die keine
  Welt oder die eines anderen Programmstands ist, heißt nach ihrem Datum „Zur Sicherung vom letzten Mal“ oder, wenn sie
  weniger zählt, „Zur Insel vom letzten Mal“.
- Lässt sich der Spielstand nicht laden, zählt er nicht mehr als Fassung einer Welt (`Worlds::lose_save`): Ihre Sicherung
  bleibt liegen, und die Welt im Bild gilt als ungesichert.
- Den Ordner hält immer nur ein Spiel (`saves::open`). Ein zweites daneben sichert nichts von selbst, sonst überschriebe
  es die Welten des ersten, und sagt das beim Start. Dort hält nur `F5` eine Welt fest: Eine geformte weicht erst, wenn
  sie gespeichert ist, auch vor `F9` und nach einem Sprung, und die Frage beim Beenden verspricht nichts. Ebenso, wenn
  sich der Ordner nicht beschreiben lässt, nur scheitert dann auch `F5` und nennt den Grund. Schreibt das erste Spiel auf
  einen Platz, den das zweite im Menü zeigt, verschwindet die Zeile dort beim nächsten Sprung, Wechsel oder F5.
- Abläufe wie `--check`, `--lapse` und `--demo` sichern, ordnen und löschen nichts und halten den Ordner nicht. Das
  Spiel daneben merkt nichts von ihnen.

Gegen Absturz und Stromausfall sichert sich eine veränderte Welt außerdem von selbst, wenn die letzte Datei fünf
Minuten alt ist (`worlds::AUTOSAVE`). Sie nimmt einen freien Platz und behält ihn. Ist keiner frei, weicht eine Insel,
auf der nur Zeit verging, nie aber „Zurück ins Jahr …“, außer es führt auf eine unberührte Insel, und für eine
geformte Welt fragt das Spiel. Solange eine Frage offen ist, sichert sich nichts von selbst, auch nicht im laufenden
Zeitraffer. Stirbt das Spiel beim Schreiben, bleibt ein Bruchstück neben der heilen Datei liegen, der nächste Start
räumt es weg (`saves::sweep`).

Gemessen mit der echten Simulation auf der agentbox (Gitter 720, 2026-12-24, Median und Maximum):

| | ohne | mit Speichern |
| --- | --- | --- |
| Simulation steht (Pause, 22-mal) | | 510, höchstens 657 ms |
| Bild im Zeitraffer, 60 J./s: kleinster Vorlauf in 2,4 s (27-mal) | 3,7 s | 3,4, mindestens 3,1 s |
| erster Hieb in der Pause bis zu seiner Höhe | 3 ms | 544, höchstens 581 ms |
| gehaltener Strich in der Pause: längste Lücke zwischen zwei Höhen | 17 ms | 630, höchstens 682 ms |
| dasselbe im Zeitraffer, 60 J./s | 161 ms | 725, höchstens 758 ms |

Das Bild hat genug Vorlauf, auch wenn ein Stand nur 0,5 s baut (dann bleibt mindestens 1,0 s). Ein Strich merkt es.
Deshalb wartet die Sicherung, bis der Pinsel zwei Sekunden ruht. Rund 108 MB alle fünf Minuten sind 1,3 GB in der
Stunde. Scheitert sie, sagt das Spiel es einmal, bis wieder ein Speichern gelingt oder der Spieler eine Welt hergibt,
und versucht es nach fünf Minuten wieder.

- Geschrieben wird neben das Ziel, auf die Platte gebracht und umbenannt (`WorldSnapshot.write`). Zwölfmal wurde
  ein Speichern abgeschossen, dreimal davon mitten im Schreiben: Die vorige Fassung war jedes Mal heil. Das Bruchstück
  (`.dat.nosync…`) räumt der nächste Start weg.

## Neuer Weltstand

Der Worker baut aus der Szene einen neuen `Renderer`, der Hauptthread tauscht ihn ein und
fordert erst dann das nächste volle Paket an. Solange steht der alte Stand, Kamera und
Wasser laufen weiter. Shader und Pipelines gehören dem GPU-Gerät
(`crates/renderer/src/programs.rs`): Ein Stand übersetzt nur, was die letzten nicht brauchten.
Vor dem Tausch rechnet er seine Felder in Scheiben, je Bild des alten Stands eine: die Synthese noch beim Bau
(`Worker::grant`), damit ihre Zwischenstufen von bis zu 1,1 GiB frei sind, bevor der Rest entsteht, dann Relief und
Bewuchs mit `Renderer::advance`. Im Zeitraffer fließt das Wasser analytisch, ein Stand entsteht dort deshalb ohne
Strömungssimulation, auch beim Ausrollen; bleibt die Welt auf ihm stehen, kommt er noch einmal mit ihr. Seine feinen
Relief-Fenster backt er dort erst nach dem Tausch (`Renderer::windows_later`). Reicht der Grafikspeicher trotzdem nicht,
bleibt der gezeigte Stand, das Spiel sagt es und bestellt alle 5 s neu. Den abgelösten Stand gibt der Worker frei, sobald
die GPU ihn nicht mehr braucht: Im Hauptthread hielte das ein Bild auf. Nach dem Übergang hält der Neue vom Alten nur
noch die Sim-Höhe. Das erste Bild eines Nachfolgers zeigt das Wasser des alten Stands ohne einen
Schritt. Eine andere Welt und die erste nach dem Start rechnet der Worker selbst so und wartet jede
Scheibe mit `Gpu::wait_aside` ab: `Device::poll(Wait)` hielte `Queue::present` an, und ein Auftrag
am Stück hielte jedes Bild dahinter auf, beides rund 0,4 s. Die Relief-Fenster folgen dabei der
Kamera des Bilds. Was trotzdem auf das erste Bild fällt, misst `takeover.rs`. Zeiger und Pinselrand
liegen auf der Sim-Höhe des GEZEIGTEN Stands, ohne die Feinheiten der Synthese.

Bewegungen bekommen je Bild höchstens 0,1 s, auch nach einem langen Hänger.

## Pinsel und Bedienung

- Kleinster Pinselradius 0,6 Einheiten (rund vier Sim-Zellen), für schmale Durchlässe.
- Der Pinsel zeigt den Rand seines Wirkbereichs und darin je Werkzeug ein eigenes Zeichen, auch im
  Zeitraffer. Einebnen und Spitzhacke färben vor dem Klick, was sie bewegen (`outlook.rs`):
  Orange wird abgetragen, Blau aufgefüllt, gerechnet für eine Sekunde Einebnen bzw. einen Hieb.
  Wo Gletscher liegt, wirkt kein Werkzeug: Dort bleibt die Farbe weg, und der Rand ist eisblau.
- Bei der Spitzhacke steht statt des Rands die Kante, an der der Hieb endet. Er ist aus der Ferne
  nur ein paar Pixel groß, deshalb steht am Pinsel ein Schnitt quer zum Blick: das Gelände danach,
  orange der Abtrag, eisblau, was stehen bleibt. Höhe und Breite haben denselben Maßstab.
- Im Zeitraffer läuft die Zeit beim Malen weiter.
- Zeitsprünge haben Fortschritt und Abbruch.
- Das Spiel beginnt mit der Ansicht F1. `--mood name` startet in einer Lichtstimmung, Taste `L`
  wechselt sie im Lauf.

## Unbesehen

Ist das Fenster ganz verdeckt, minimiert oder der Schirm aus, zeichnet das Spiel nicht und hält die
Simulation an; der Zeitraffer läuft weiter, sobald wieder etwas zu sehen ist. Prüfabläufe geben nach
10 s ohne Sicht mit „ungültig“ auf.

Solange sich im sichtbaren Fenster etwas bewegt, und 60 s nach jeder Eingabe am Controller, meldet
`presence.rs` macOS eine Tätigkeit des Nutzers. Ohne sie setzte App Nap das Spiel bei dunklem Schirm nach 30 s auf Priorität 4: 248 Bilder
über 50 ms in 40 s, ein Weltstand bis 10,9 s. Mit ihr: 1 Bild, höchstens 2,0 s (Welt 1337, 60 J./s,
am Netz, 23.12.2026). `RR_ACTIVITY=0` schaltet sie zum Vergleich ab. Den Ruhezustand des Rechners
hält sie nicht auf. Eingaben am Controller schieben ihn und den des Schirms auf wie eine Taste, denn macOS
zählt dafür sonst nur Maus und Tastatur.

Windows bekommt dieselbe Meldung, solange das Fenster den Fokus hat, und dann bleibt dort auch der Schirm an. Unbesehen
heißt dort minimiert oder Schirm aus: Ein verdecktes Fenster meldet Windows nicht.

## Hänger-Protokoll

`~/Library/Logs/RiverSim/frames.log`, unter Windows
`%LOCALAPPDATA%\io.github.fruitseller.riversim\logs\frames.log`, ohne Fenster (`--out`, `--still`, `--between`) stattdessen im Ordner
der Bilder (`RR_LOG` = andere Datei). Ab 1 MiB beginnt eine neue, die vorige bleibt als `frames.1.log`. Ein
eigener Thread schreibt es und auch alles, was das laufende Spiel nach stderr meldet. Bauen andere
Programme nebenher, hielt eine einzige Zeile ihren Aufrufer bis zu 146 ms fest (M4 Max, 25.12.2026), im
Bildtakt war das ein Hänger. Sofort und ohne diesen Thread gehen nur zwei Dinge hinaus: GPU-Fehler, die
der Renderer selbst nach stderr meldet, und jede Panik und was sonst das Programm beendet. Zeilen:

- `LANGSAM`: jedes Bild über 50 ms mit CPU-Abschnitten, GPU-Pässen und Ereignissen. GPU und
  Ereignisse auch der zwei Bilder davor, weil die GPU nachläuft: Wer lange auf die
  Bildfläche wartet, wartet auf ein früheres Bild. Dazu die CPU-Last des ganzen Rechners und der
  Anteil des Spiels, beides an allen Kernen, seit der vorigen Ablesung (höchstens rund 5 s): Liegen
  sie weit auseinander, rechnet jemand anders. Unter rund 2 s sind die Anteile ungenau, macOS
  aktualisiert den Zähler dann nicht bei jeder Ablesung; steht er ganz, gilt die Last von davor mit
  ihrem Alter (`0.3 s alt`).
- `SAMMEL`: alle 5 s Median, p95, Maximum, die Zahl langer Bilder, die mittlere GPU-Zeit je Pass
  und wie oft welches Ereignis vorkam. `Teilung bei x %`: So viel der GPU-Zeit liegt vor der Stelle, an der
  Zwischenbilder eine Szene teilen; genau ist das nur, solange sie aus sind.
- `ALTER`: nur mit `screen_age`, s. § Zwischenbilder.
- `Übernahme`: Dauer im Worker je Abschnitt, Tausch, erstes Bild.
- `START`: Gerät, Fenster, Netz oder Akku, Energiemodus, alle Schalter.
- `Strom`: Das Netzteil kam oder ging (bemerkt binnen rund 5 s; die Zeile steht rund 5 s später im
  Protokoll, mit dem Zeitpunkt, zu dem es auffiel).
- `GEDROSSELT`, `nicht mehr gedrosselt`: macOS hat den Hauptfaden zurückgestuft (App Nap). Zeiten
  dazwischen sagen nichts über das Spiel.
- `Fenster nicht zu sehen`, `Fenster zu sehen`: s. § Unbesehen.
- `FEHLER`: auch, wenn das Spiel wegen einer falschen Angabe, eines kaputten Spielstands oder ohne
  Grafikgerät gar nicht erst startet. Unbekannte Angaben stehen immer im Protokoll des Spielers, das
  Übrige dann, wenn es den Ordner der Bilder noch nicht gibt. `PANIK`: ein Absturz mit Ort und Faden,
  auch einer, nach dem das Spiel weiterläuft.
- `PHASE`, `ENDE`.

`RR_GPU_TIMES=0` schaltet die GPU-Zeitstempel ab. Ein Modul meldet ein Ereignis mit
`ctx.trace.event(…)`.

Statt eines Exports nimmt die Attrappe auch einen Ordner mit mehreren Exporten derselben
Welt: Der Zeitraffer spielt sie nach ihrem Jahr (`world.year`) ab und hält beim letzten.
