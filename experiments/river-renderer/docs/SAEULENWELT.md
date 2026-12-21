# Säulenwelt: Beweis des radikalen Gegenentwurfs (Issue #344)

Bauplan: `research/design-radical.md`. Crate `crates/columns` (Binärdatei `rc`),
Shader `shaders/columns/*.wgslt`. Teilt mit der Hauptlinie nur `crates/scene`.
Die Endung ist Absicht: die Dateien sind WGSL-Vorlagen (`@bind` nummeriert
Bindungen, `$name` liest Stellwerte, s. `shader.rs`), kein reines WGSL, das der
Shader-Test der Hauptlinie prüfen könnte.
Stand 2026-12-21, M4 Max (40 GPU-Kerne), Welten `1337-nah/-tal/-diorama`.

## Urteil

Beide Abbruchkriterien des Entwurfs sind bestanden, der Ansatz trägt als
Bild-Renderer. **Nicht** eingelöst ist das Zeitraffer-Versprechen: der
Weltaufbau kostet rund 0,8 s statt der geschätzten 3–5 ms.

| Kriterium (§ 8) | Grenze | Gemessen (schlechteste Kamera) | |
| --- | --- | --- | --- |
| Primär-Trace, Median, 2316×1410 | 8 ms | 6,4 ms mit Felsschale, 2,3 ms ohne (`tal`) | bestanden |
| Iterationen je Strahl, p99 | 300 | 101 (`tal`); Schritte IN der Felsschale zählen nicht mit | bestanden |
| Atlas gegen Referenz, Luminanzfehler | 10 % | 6,8 % (`diorama`), 6,1 % `nah`, 3,3 % `tal` | bestanden, Wasser allein nicht (`nah` 11,5 %) |
| Licht leckt an der Felswand in `nah` | sichtbar | keine Lecks zu sehen; Fels im Schatten in einer Stichprobe im Mittel 12 % zu dunkel, einzelne Blöcke bis 40 %; schmale zu helle Säume an Schattenkanten | bestanden mit Vorbehalt |
| Flimmern der Fahrt | keine Zahl im Entwurf | Stillstand p99 1,1 von 255; Fahrt reprojiziert Median 0,5, p95 3,1, p99 7,7 | kein Urteil möglich, s. u. |

## Bedienung

Aus `experiments/river-renderer/`, `E` = Export-Ordner (braucht die `sim_*`-Felder,
`synth` reicht nicht):

```sh
cargo build --release -p columns
target/release/rc shot  $E --out bild.png                 # Echtzeitbild, 16 Bilder gemittelt
target/release/rc shot  $E --out ref.png --reference 512  # Pfadverfolger
target/release/rc bench $E [--moving 1]                   # GPU-Zeit je Pass, Iterationen
target/release/rc reference $E --out ordner/ --spp 512    # Atlas, Referenz, Differenz, Fehler je Schicht
target/release/rc check $E                                # Tracer gegen sture Gegenprobe
target/release/rc flight $E --out ordner/                 # Kamerafahrt, Flimmermaß
target/release/rc                                         # Hilfe und alle Stellwerte (--set name=wert)
```

`--set debug=1…5`: Iterationen, Normale, Schicht, Makrofarbe, Überhänge.
`--cam x,y,z,zx,zy,zz` setzt Auge und Ziel.

## Aufbau

Kein Dreieck, nur Compute. Einmal je Sim-Stand (`Renderer::bake`):

1. `world.rs` (CPU): Felder umrechnen, Korridor- und Band-Netze als Bett und
   Spiegel rastern, Altarme und Zubringer aus dem Raster-Wasserfeld eintiefen.
2. `erode.wgslt`: Relief-Verstärkung 1440² → 2880² → 5760² mit implizitem
   Stream-Power-Einschnitt, danach großräumig auf die Sim-Höhe zurückgezogen.
3. `bake_bed.wgslt`: Bett 5760², Spiegel 2880², Felsschale, Max-Pyramide.
4. `bake_canopy.wgslt`: Baum-Slots, Sonnen- und Himmelsdurchlass des Kronenraums.
5. `bake_clouds.wgslt`, `bake_light.wgslt`: Wolken, Schattenhöhe 2880² mit
   Verdecker-Abstand, Strahlungsatlas 1440² (SH-L1, 2 Durchgänge × 144
   Richtungen, je Dispatch EINE Richtung für alle Texel) und Sondengitter
   192×48×192 für Luft, Laub und Steilwände.

Je Bild: `primary` (Tracer) → `canopy_view` (Laub) → `shade` (Material, Atlas,
Wasser mit verfolgter Spiegelung und Brechung, Wolken, Luft) → Mittelung bzw.
Zeitfilter → Ausgabe (AgX).

Schichten einer Säule: Bett, Felsschale, Wasser, Kronenraum, Wolken. **Talnebel
aus dem Auftrag fehlt**; Dunst mit Geländeschatten gibt es, einen Nebelsee nicht.

### Abweichungen vom Entwurf

- **Blatttest**: nicht die exakte Quadratik, sondern drei Teilabschnitte plus
  ein Sekantenschritt (Wasser und Bett liegen auf verschiedenen Gittern).
  `rc check` gegen Schritte von ¼ Texel: 0 Löcher auf 172 000–211 000 Strahlen je
  Kamera, 0,02–0,04 % zu spät. Die Probe läuft OHNE Felsschale.
- **Überhänge**: kein eigenes `ovh_lo/hi`-Intervall, sondern eine Schale, in der
  der Fels die Nullstelle eines Felds f(x, y, z) ist. Weil die Verschiebung von
  der Höhe abhängt, trifft eine Säule den Fels mehrfach
  (`ueberhang-nachweis.jpg`, rot). Die Schale ist nur für Primärstrahlen und die
  Referenz Geometrie; Schattenatlas und Spiegelungen sehen das glatte Bett.
- **Bäume** sind im Baustein deterministisch, aber nicht speicherfrei: ein
  Slot-Raster 1024² (16 MB) trägt Fuß, Höhe und Breite. 16 Dichtevolumen,
  deren 3D-Mips das LOD sind. Kein Instanzpuffer, keine Schattenkarte. Es stehen
  rund 151 000 Bäume, nicht die 2,5 Millionen aus dem Entwurf.
- **Atlas** wird komplett gebacken, nicht kachelweise nachgeführt. Änderungsmaske,
  Warteschlangen (Wavefront), ReSTIR für Steilwände und Hochskalierung fehlen.

## Messwerte

### Bildzeit

GPU-Zeitstempel, 2316×1410, Median aus drei Läufen zu 120 Bildern, Fälle
abwechselnd. Ein Lauf zählt nur, wenn währenddessen kein fremdes Godot/`rr`/`rc`
lief (alle 50 ms geprüft, 44 Läufe verworfen). Andere Lasten (Fenster-Server,
Übersetzer) sind nicht ausgeschlossen. wgpus Laufzeitprüfungen im Shader sind
AUS; mit ihnen (`--checked 1`, zwei Läufe) kostet das Bild 0,4–2,5 ms mehr.

| ms | `nah` | `tal` | `diorama` |
| --- | ---: | ---: | ---: |
| Primärsicht | 5,5 | 6,4 | 5,7 |
| Laub | 6,1 | 4,6 | 2,2 |
| Licht, Wasser, Wolken, Luft | 4,3 | 6,2 | 7,4 |
| Mittelung + Ausgabe | 0,4 | 0,4 | 0,4 |
| **Summe** | **16,2** | **17,5** | **15,8** |
| ohne Felsschale | 12,3 | 13,0 | 11,9 |
| ohne Bäume | 9,9 | 12,2 | 13,4 |
| ohne Wolken | 16,3 | 17,7 | 13,8 |
| nativ 3456×2104 | 32,8 | 36,6 (2 Läufe) | 31,1 |

Mit Zeitfilter statt Mittelung: 16,4 / 18,4 / 15,6 ms (zwei Läufe). Die
Laufsummen streuen bis etwa 1 ms (ohne Felsschale in `diorama` 2 ms);
Unterschiede darunter sagen nichts.

Weltaufbau ohne Laden und Shader-Übersetzen: 0,73–0,85 s in den ruhigen Läufen,
Wanduhr. GPU-Speicher 1,5 GB (nativ 1,8 GB), Entwurf 1,1 GB.

### Atlas gegen Referenz

512 Proben, 1728×1052, 5 Reflexionen, Fehler = mittleres |Δ Luminanz| auf
4×4-Blöcken geteilt durch die mittlere Luminanz. Vorzeichen: Atlas − Referenz.

| Schicht | `nah` | `tal` | `diorama` |
| --- | --- | --- | --- |
| Boden | 2,9 % (−0,5) | 2,5 % (−1,1) | 2,8 % (−0,9) |
| Wasser | 11,5 % (−9,7) | 5,0 % (−2,3) | 8,5 % (−6,9) |
| Fels | 5,5 % (−3,8) | 4,3 % (−3,7) | 7,1 % (−5,3) |
| Laub | 7,7 % (−0,9) | 6,9 % (−6,1) | 6,4 % (−5,3) |
| Bild | 6,1 % (−3,6) | 3,3 % (−2,1) | 6,8 % (−5,1) |

Was diese Zahl NICHT sagt:

- Die Referenz teilt Materialien, Luft, Wolken und die gemalte Kaustik mit dem
  Echtzeitbild. Gemessen wird der Lichttransport, nicht die Nähe zur Natur.
- Der erste Vergleich lag bei 21,5 % (`nah`). Ein Teil der Verbesserung sind
  echte Fehler im Atlas (Lichtsäule unter Vorsprüngen, zu dunkle Meeresspiegelung),
  ein Teil Korrekturen der REFERENZ: ihr fehlte der Sonnenglanz trockener
  Flächen (Boden 8,7 → 3,0 %), und sie verwarf abgewandte Wellen falsch.
- `leaf_sun` ist an `nah` gegen die Referenz eingestellt. `tal` und `diorama`
  sind unabhängige Kameras, aber dieselbe Welt.
- Helle Pfade sind bei 60 gekappt, die Referenz ist dort leicht zu dunkel.

Das Wasser bleibt systematisch zu dunkel, vor allem flach gesehen. Die Ursache
ist nicht gefunden; Anheben der Spiegelrichtung und Licht über statt unter dem
Wasserspiegel erklären sie nicht.

### Kamerafahrt

150 Bilder, 1728×1052, Zeitfilter mit exakter Reprojektion. Wasser und Wolken
stehen dabei still, das Maß trifft also nur Geometrie, Material und Licht. Der
Entwurf nannte keine Schwelle; nachträglich eine zu setzen wäre beliebig. Selbst
gesehen habe ich Einzelbilder der Fahrt, kein laufendes Video.

## Eigener Blick auf die Bilder

**Besser als Godot**
- Die Wände: Bänke wechselnder Mächtigkeit mit Unterschneidung, Klüften und
  Schatten in den Fugen. Aus der Nähe (`detail-ueberhang.png`) der stärkste Teil.
- Licht aus einem Guss: weiche Bergschatten, Baumschatten, Wolkenschatten und
  Himmelsverdeckung passen zueinander.
- Der Fluss spiegelt die besonnte Wand, auch wo sie außerhalb des Bildes liegt
  (`detail-spiegelung.png`).

**Godot ist besser**
- Farbe und Frische. In `tal` und `diorama` wirkt die Säulenwelt daneben matt und
  bräunlich, Godots Grün, Blau und Türkis sind lebendiger.
- Der Wald in `tal`: Godots Bäume sind größer und lesbar, hier wird er zur
  gleichmäßigen Noppenfläche.
- Seen und Altarme haben bei Godot saubere Umrisse und Kiesränder.

**Verrät den Computer in zwei Sekunden**
- Mündungen in `tal`: Flussbetten laufen als aufgeworfene Rinnen über den Strand,
  auf dem Sand stehen Treppenkanten der Sim-Zellen.
- Die Erosionsrinnen sind zu regelmäßig, manche Hänge sehen gekämmt aus.
- Unter etwa drei Einheiten Abstand wird Boden und Fels weich und fleckig
  (`detail-prallhang.png` links): 0,02 Einheiten je Texel sind dort zu grob, und
  Mikromaterial fehlt.
- Weißwasser an Stufen steht als flache helle Platte.

## Sackgassen

- **Fels als reine Höhenkarte mit Schichtfarbe** las sich als gemalt. Erst die
  höhenabhängige Verschiebung bringt Wände.
- **Schale in festen Schritten** abtasten: Primärsicht 8,3 ms in `nah` und `tal`
  (unter Fremdlast), über der Grenze. Schritte nach dem Abstandsfeld und ein
  vorgerechneter Hang: 5,5 bzw. 6,4 ms.
- **Kegel-Ausbreitung mit eigener Steigung je Quelle** für die Ufer zog Rampen
  weit ins Gelände; nächster Uferpunkt plus Abstand ist stabil.
- **Wellenspektrum ohne Normierung** war rund 7-fach zu energiereich. Aufgefallen
  durch den Vergleich mit Cox & Munk (1954), nicht im Bild.

## Was die Hauptlinie übernehmen sollte

1. **Den Pfadverfolger als Messlatte** (`reference.wgslt`). Er hat hier Fehler
   gezeigt, die im Bild nicht auffielen: Schatten unter Vorsprüngen, zu dunkle
   Meeresspiegelung, zu helles Laub.
2. **Den Weltatlas** (`bake_light.wgslt`): Schattenhöhe mit Verdecker-Abstand,
   SH-L1-Bestrahlung und Luftsonden. Bodenfehler unter 3 %, je Pixel nur
   Texturzugriffe, unabhängig davon, wer die Primärsicht liefert.
3. **Die verfolgte Wasserspiegelung und -brechung** im Höhenfeld (`trace.wgslt`),
   passt in einen Fragment-Shader.
4. **Die Felsschale** (`shell.wgslt`): als Fragment-Marsch in einer Hülle über
   steilem Fels auch hinter einem Raster-Gelände denkbar (nicht erprobt).

Nicht übernehmen: den Kronenraum als Volumen in seiner jetzigen Form. Mit
6 ms in `nah` ist er der teuerste Posten, und Godots Bäume sehen besser aus.

## Nächste Schritte

1. Weltaufbau zerlegen und messen (Erosion 380 Schritte, Atlas 24 Durchgänge);
   Atlas kachelweise nachführen. Davon hängt der Zeitraffer ab.
2. Mündungen und Strand: Korridor zum Meer hin auslaufen lassen.
3. Mikromaterial unter 0,02 Einheiten, Farbabstimmung gegen die Vorlagen.
4. Wasserfehler in `nah` klären, Talnebel als Schicht ergänzen.

## Bilder

`exports/_abgabe/saeulenwelt/`: `rc-*`, `nebeneinander-*` (links Godot),
`iterationen-*`, `referenz-*`, `atlas-referenz-differenz-*` (rot = Atlas zu
hell), `ueberhang-nachweis.jpg`, `detail-*`, `fahrt/`, `fahrt.mp4`,
`fahrt-uebersicht.jpg`.
