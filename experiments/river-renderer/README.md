# River Renderer (Issue #344)

Eigener Landschaftsrenderer in Rust/wgpu/WGSL neben dem Godot-Spiel. Liest einen
eingefrorenen Szenen-Export (`docs/EXPORT_FORMAT.md`), Aufteilung und Regeln in
`docs/ARCHITECTURE.md`. Stand: Fundament (G-Buffer, Bildkette, Weltfelder,
Referenz-AA, Zeitmessung), Licht und Luft, Vegetation, Oberfläche, Wasser und Gerinne,
Nachbearbeitung und Bewegung (je ein Abschnitt unten).

Alle Befehle aus diesem Ordner (`experiments/river-renderer/`).

## Bilder

Dieselbe Welt, dieselbe Kamera: links Godot, rechts dieser Renderer.
[Auch in der Nahsicht](docs/bilder/godot-rust-nah.jpg).

![Tal: links Godot, rechts Rust](docs/bilder/godot-rust-tal.jpg)

| Diorama (F1) | Tal (F2) | Nah (F3) |
| --- | --- | --- |
| ![Diorama](docs/bilder/rust-diorama.jpg) | ![Tal](docs/bilder/rust-tal.jpg) | ![Nah](docs/bilder/rust-nah.jpg) |

Zeitraffer im Spiel, 60 Jahre je Sekunde: [zeitraffer.mp4](docs/bilder/zeitraffer.mp4) (12 s,
Bildschirmaufnahme).

Standbilder: Welt 1337 im Jahr 20.000, gerendert in 3456×2104, verkleinert auf 1920 bzw.
2 × 1200 Pixel Breite. Die Rust-Bilder zeigen den Stand `e43d5050`, der Clip einen Stand
kurz davor. Die Godot-Bilder (Godot 4.7.2) entstanden am 21.12.2026 beim Szenen-Export und
zeigen das Spiel bis `8988ca3b`; die neue Wiese, die weicheren Schaumkronen und die
Kantenglättung SMAA kamen in Godot erst danach dazu.

### Zeitraffer ohne Takt

Im Zeitraffer rechnet die Simulation voraus, und das Bild gleitet auf einer eigenen
Anzeigezeit von Weltstand zu Weltstand. Im Bild der Übernahme ändert sich dabei nichts
mehr auf einen Schlag. Die Kurven zeigen den Anteil der Landpixel, die sich von Bild zu
Bild um mehr als 3 von 255 ändern, rot ist jede Übernahme; `release2` ist der Stand
`v0.0.1-pre`, `k` der Stand `ed8d79aa`:

![Geänderte Landpixel je Bild, Release gegen den neuen Stand](docs/bilder/zeitraffer-kurven.png)

| Welt 1337, je 30 s | am Tausch, vorher | am Tausch, jetzt | zwischen den Ständen, jetzt |
| --- | --- | --- | --- |
| Tal (F2), 60 Jahre je Sekunde | 63,6 % | 3,7 % | 3,5 % |
| Tal (F2), 30 Jahre je Sekunde | 61,5 % | 3,0 % | 2,8 % |
| Nah (F3), 60 Jahre je Sekunde | 64,4 % | 3,8 % | 3,5 % |
| Nah (F3), 30 Jahre je Sekunde | 60,5 % | 3,1 % | 2,8 % |
| Tal (F2), 60 Jahre je Sekunde, mit Pinsel | 65 % | 4,3 % | 4,3 % |
| Nah (F3), 60 Jahre je Sekunde, mit Pinsel | 66 % | 4,9 % | 4,5 % |

Gemessen am 23.12.2026 mit `riversim --lapse 30 --rate <Jahre je Sekunde> --view <2|3>`
(`--brush` für den Pinsel) und `scripts/tick.py`, ohne Fenster, allein auf dem Rechner.

Pinsel im laufenden Zeitraffer: Der neue Boden zeigt seinen Fels mit der ersten sichtbaren
Verformung, oben der Stand bis `8dd29e2a`, unten mit `surface_raise=1` (Vorgabe). Rechts ein schmaler
Einschnitt aus der Nähe. Der nächste Weltstand gleitet aus diesem Fels hervor.

![Hebestrich und Einschnitt, bisher oben, jetzt unten](docs/bilder/fels-nach-strich.jpg)

Land unter den Meeresspiegel senken, im laufenden Zeitraffer: links vor den Korrekturen
dieser Runde, rechts danach. [Bildreihe](docs/bilder/zeitraffer-absenken.jpg).

## Bauen und testen

```sh
cargo build --release                  # Binärdatei target/release/rr
cargo test --release                   # ohne GPU: Loader, Präprozessor, Kamera, alle Shader (naga)
RR_GPU_TESTS=1 cargo test --release    # zusätzlich GPU-Rauchtest (Synth-Szene offscreen)
cargo clippy --release --all-targets   # muss ohne Warnung bleiben; kein zweites target/debug (2–4 GB)
```

Die Simulation live statt aus dem Export (Swift nötig, deshalb nur mit `-p simbridge`):
`crates/simbridge/README.md`. Der Sim-Thread für das Spiel darüber: `crates/sim`.

Shader liegen in `shaders/` und werden zur LAUFZEIT gelesen: eine Shader-Änderung
braucht keinen Neubau (`rr view`: Taste `R`). Anderer Ordner: `--shaders <ordner>`
oder `RR_SHADERS`. Alle Ordner (Shader, Scans, Fahrten, Cache) sucht `renderer::resources`:
Umgebungsvariable, App-Bundle (`../Resources/…`), neben dem Programm, Quellbaum.

## Befehle

`<export>` ist ein Export-Ordner oder `synth` (kleine Testszene, wird nach
`$TMPDIR/rr-synth` geschrieben).

```sh
E=…/exports/1337-nah
target/release/rr shot  $E --out bild.png [--size 1728x1052] [--set sun=0 --set debug_view=2]
target/release/rr shot  $E --out nah.png --orbit 15,13,5,0.5,0.32 --time 12   # eigene Kamera, Zeitpunkt
target/release/rr view  $E                        # Fenster, Start an der Export-Kamera
target/release/rr bench $E --seconds 10           # nur ohne fremde GPU-Last (pgrep -fl -i godot leer)
target/release/rr path  $E --path fluss --mp4 fluss.mp4 [--out bildfolge/] [--resolved orbits.json]
target/release/rr flicker $E --path fluss --from 2 --to 2.3 --reference 32   # Flimmern je Klasse
target/release/rr sweep $E --out folge/ --frames 40 --arc 0.4 --zoom 0.97   # LOD-Sprünge
target/release/rr compare $E/godot.png bild.png --out vergleich/ --name nah --markers $E
target/release/rr side  links.png rechts.png --out neben.jpg [--width 1600]
target/release/rr synth ordner/ [--n 256]
RR_EXPORT_ROOT=…/exports scripts/shots.sh ausgabe/ [rr-Argumente…]   # Abgabe-Bilder nah, tal, diorama
RR_REFERENCE=32 scripts/shots.sh ausgabe/          # dazu die native Referenz je Kamera
target/release/rr steady $E --path fluss godot=godot.mp4 rust=rust.mp4 --sections 0,5,9,14.5   # Ruhe beider Renderer
scripts/godot-path.sh video|timing $E orbits.json ziel   # dieselbe Fahrt in Godot (GODOT=<binär>)
scripts/bench-ab.sh …/exports ausgabe/            # Bildzeit Godot | rr abwechselnd, mit Tabelle
scripts/bench-quiet.sh $E [rr-Argumente…]         # rr bench, wartet auf ein Fenster ohne fremde GPU-Last
scripts/motion.sh $E ausgabe/ [rr-Argumente…]     # Clips mit/ohne TAAU, Flimmer-Zahlen, Standbilder
scripts/clips.sh boe|schauer|fluss $E clip.mp4 …  # beschriftete Clips: stehende Kamera bzw. Godot | Rust
target/release/rr path  $E --path kamera --orbit 17,10,20,2.27,0.45 --to 9 --mp4 steh.mp4   # stehende Kamera
```

- **shot** rendert offscreen die Export-Kamera in Manifest-Viewportgröße (oder
  `--size`, vertikales fov bleibt) und schreibt ein sRGB-PNG. Vorgabe ist das
  Bild der Abnahme: intern 0,67 je Achse, TAAU, 64 Bilder eingeschwungen.
  Nativ und ungefiltert: `--set taa=0 --set render_scale=1`. `--accumulate N`
  mittelt N gejitterte Bilder nativ im linearen HDR vor dem Tonemapping
  (Referenzbild ohne Aliasing, Gegenprobe fürs TAAU; ohne `render_scale` und
  TAAU). `--timings` misst danach die Bildzeit des NORMALEN Bilds.
  `--orbit x,z,abstand,yaw,pitch` oder `--eye … --look …` setzt eine eigene Kamera
  (auch `bench`, `sweep`), `--time s` den Zeitpunkt der Wellen.
- **view**: WASD fahren, Q/E runter/hoch, Shift schneller, Maustaste ziehen =
  umsehen, `R` Shader neu laden (bei Fehler bleibt der alte Stand, Meldung mit
  Datei:Zeile), `Tab` Schalter wählen, Leertaste schalten, `C` zurück zur
  Export-Kamera, `P` Kamera drucken, Esc beendet. Titelzeile: Bildzeit (CPU).
- **bench** rendert fortlaufend bei eingefrorener Szene, Bilder überlappen wie im
  Betrieb (höchstens zwei unterwegs). `Bildzeit (Takt)` ist die Wanduhr von Bild
  zu Bild ohne Zeitstempel und damit die Zahl der Abnahme (Mittel, Median, p95,
  p99); darunter in einem zweiten Abschnitt die GPU-Zeit je Pass, `Rest` =
  Kopien und Lücken, Feld-Stufen einmalig. `--window 1` misst im maximierten
  Fenster mit Präsentation (`--vsync 1` mit VSync), `--wall 1` mit laufender Wanduhr
  wie `view` (sonst 1/60 s je Bild; nur so zeigen sich Hänger, die ein langes Bild
  selbst auslöst, s. `max`; die ersten 2 s stehen getrennt als `Anlauf`), `--path name` über eine Kamerafahrt, `--json datei` schreibt alles samt Auflösungen, Schaltern und
  VSync-Zustand. Im Fenster gibt macOS auch ohne VSync höchstens die
  Schirmrate ab (120 Hz ≙ 8,33 ms), und die GPU taktet darunter herunter: auch
  `gesamt` und die Pass-Zeiten sind dann gestreckt. Kosten unter 8,33 ms misst
  nur der Offscreen-Lauf. Läuft ein Godot oder ein zweites `rr`, steht „UNTER FREMDLAST" dabei.
- **path** fährt eine Kamerafahrt ab (s. Kamerafahrten), als Bildfolge
  `NNNN.png` (`--out`, über 1 GB nur mit `--big 1`, der Aufrufer löscht sie) und/oder
  H.264 (`--mp4`, braucht ffmpeg und keine Einzelbilder; 1728 breit, crf 23, größer nur
  mit `--mp4-width`). `--from/--to`
  Ausschnitt in Sekunden, `--fps`, `--accumulate N` für die Referenzfahrt.
- **flicker**, **steady** beziffern Unruhe (s. Flimmern messen), Ergebnis als JSON
  (`--json`), das Fehlerbild nur mit `--map`.
- **sweep**: langsame Fahrt um den Blickpunkt (`--ramp schalter=a:b` fährt einen
  Schalter), meldet je Bild den Unterschied zum vorigen.
- **compare**: `nebeneinander-<name>.jpg`, `ueberblendung-<name>.jpg` (50 %)
  und `versatz-<name>.txt` (s. Kameratreue). `--features 1` schreibt die
  Merkmalsbilder mit.

Schalter (`--set name=wert`, im Viewer per Taste; Liste druckt jeder Lauf):
`jitter render_scale dyn_scale dyn_min channel_res river_min_q channel_carve aue_relief delta_relief height_res surface_godot surface_synth surface_talus surface_route terrain terrain_px terrain_morph
synth_budget surface_rock surface_material surface_micro surface_top relief_res relief_levels relief_budget
surface_detail surface_space surface_gust surface_shade surface_debug aue_ground boulders water water_* vegetation veg_meadow
veg_size veg_symbol veg_river_sight veg_thin veg_full veg_budget veg_prune veg_occlude veg_aggregate veg_fade
veg_leaf_split veg_aue veg_wind veg_sheen veg_ao veg_ao_baked veg_debug sun sky_light debug_view
sun_disk stress taa taa_frames taa_clip dof dof_tilt bloom sharpen exposure tonemap`, Licht und Luft s. u. `debug_view`: 1 Albedo,
2 Normale, 3 Tiefe, 4 Klasse, 5 Rauheit, 6 Bewegung (|Pixel| / 16), 7 Sonnen-
Sichtbarkeit, 8 Himmelslicht, 9 Abpraller, 10 Offenheit, 11 Geschichte der Aue (§ Aue), 12 zeitliche Verlässlichkeit (HDR.a). `height_res` und `sun_res`
gelten ab Start bzw. `R`. Eigene Kamera für shot, bench und path: `--eye x,y,z
--look x,y,z` (Welt). `rr path` und `rr bench` lassen mit `--sun von:bis` die Sonne
wandern (Grad Höhe), `rr path --turn grad` begrenzt die Drehung.

## Ressourcen

Builds, Bilder und Clips sind schwer (Akku, GPU, Platte), mehrere Agenten teilen sich
einen Rechner:

- **Schleuse:** `shots.sh`, `motion.sh`, `bench-quiet.sh` und `export.sh` starten jeden
  schweren Aufruf einzeln über `scripts/gate.sh`. `RR_GATE` muss gesetzt sein: auf ein
  Schleusen-Skript, das über den Start entscheidet (`RR_WER` nennt den Aufrufer), oder leer
  (`RR_GATE=`), dann laufen die Befehle direkt. Ende 75 heißt „jetzt nicht"; mit `RR_RESUME=1` später erneut gestartet, rechnen
  `shots.sh` und `motion.sh` nur, was noch fehlt. Eigene `cargo`-, `rr`-, `rc`- und
  `ffmpeg`-Aufrufe gehen denselben Weg: `. scripts/gate.sh; heavy <GiB> <befehl …>`.
- **`rr` direkt:** Jeder rendernde Befehl außer `view` startet sich selbst durch die
  Schleuse neu (`RR_GATE`, sonst die neben dem Export) und gibt deren Exit-Code zurück.
  Ohne Schleuse, etwa im frischen Klon, gilt nur die Sperre `/tmp/rr-schwer.lock` und die
  Akkugrenze (`RR_MIN_BATT`, 25 %). Fremdes, etwa Godot, startet `rr locked <befehl…>`;
  `rr foreign` zählt Renderer, die laufen statt zu warten. `bench-ab.sh` geht je Block von
  rund zwei Minuten durch die Schleuse und setzt beim nächsten Aufruf fort. Mit
  `MAX_BLOCKS=1` läuft je Aufruf ein Block. Fällt der Akku in einem Block, zählt nur dieser
  nicht und der nächste Aufruf holt ihn nach.
- **Sparsam schreiben:** Volle PNG gibt es nur von den drei Abnahmekameras, alles andere
  ist JPG (`RR_PNG=1` für volle PNG). Zwischenprodukte liegen in einem Temp-Ordner, der mit
  dem Skript verschwindet. `export.sh` ersetzt einen Export erst, wenn der neue geprüft ist.
- **Aufräumen:** `scripts/aufraeumen.sh [<eigener Abgabe-Ordner>]` zeigt den Fußabdruck,
  `--ja` löscht nur Regenerierbares. Tests und clippy immer mit `--release`, sonst entsteht
  ein zweiter Build von mehreren GiB in `target/debug`.

## Licht und Luft

EIN Licht für alle Flächen: Felder über dem Grundriss (`src/fields/light/`, Tabelle
mit Formaten im Modulkopf), gelesen nur über `common/light.wgsl`, `common/sky.wgsl`
und `common/air.wgsl` (Gruppe 4, in allen Stufen nach `geometry` gebunden, dazu
Gruppe 1). Bauplan: `research/design-light.md`.

| Funktion | liefert |
| --- | --- |
| `irradiance(welt, n)` | Sonne + Himmel + Abpraller als E/π; mal Albedo = Leuchtdichte |
| `sun_visibility(shade_point(welt, n))` | sichtbarer Anteil der Sonnenscheibe (Gelände, Bäume, Wolken); neue Schattenquellen erweitern `ShadePoint` |
| `sun_light(y)` | Sonne senkrecht zu ihr, E/π, ohne Schatten; Farbe aus dem Durchlass der Luft |
| `sky_light(welt, n)`, `bounce_light(welt, n)` | Himmelslicht nach Verdeckung, Licht der Hänge, E/π |
| `scene_radiance(p, richtung, öffnung)` | Spiegelstrahl: Abstrahlung des getroffenen Geländes, sonst Kumuli, sonst Himmel; `öffnung` (rad) verwischt |
| `water_mirror(n, v, slope2)`, `sea_slope2(xz)` | Spiegelrichtung, Fresnel und Öffnung bewegten Wassers; Neigungsvarianz des Meers |
| `sun_glint(welt, n, v, slope2)` | Sonnenglanz auf bewegtem Wasser samt Schatten, `slope2` = Neigungsvarianz der Wellen unter einem Pixel |
| `wet_at(welt, n, minuten)` | Nässe nach dem Schauer: `film` 0…1 (trocknet in so vielen Minuten Sonne), `rain` 0…1; ohne Schauer 0 und kostenlos |
| `sky_radiance(richtung)`, `sun_disk(richtung)` | Himmel ohne bzw. nur Sonnenscheibe |
| `apply_air(farbe, welt)`, `air_between(welt)` | Dunst und Nebel davor (Durchlass, Streulicht) |

- **Forward-Flächen:** `scene_color` enthält Himmel und Luft schon. Wer es bricht,
  wendet `air_between` nur auf seinen eigenen Anteil an (Beispiel `passes/water/water.wgsl`).
- **Sonne:** `sun_h` hält je Texel vier Schattenhöhen über die Sonnenscheibe; der
  Halbschatten wächst mit dem Werferabstand, Kaskaden gibt es nicht. Ein
  (max,+)-Scan je Zeile im Sonnenraum rechnet es exakt.
- **Übernahme eines Weltstands:** Im Tausch-Bild ändert sich am Licht nichts, danach gleitet es
  mit dem Gelände (`frame.settle`) in den neuen Stand. Bergschatten: Jeder Stand hat sein
  eigenes `sun_h` (170 MB), das des vorigen bleibt gebunden (`then_*` in
  `common/light_fields.wgsl`), das Bild fragt beide gleich ab und mischt die Sonnensichten.
  Gerechnet wird es vor dem Tausch. Himmelslicht und Abpraller rechnen in den ersten Bildern
  in den Reserve-Stand und blenden bis `settle` = 1 hinein (`indirect.rs`). Hangwolken,
  Kaltluftseen und Windschatten mischt je Bild ein Rechenpass (`fields/fade.rs`), die
  Wolkentiefe folgt in kleinen Schritten. Den Boden, an den sich Wolkenbank und Dampf
  schmiegen, liest die Luft nur über `air_ground`: er geht ebenso über.
- **Farbe der Sonne** ist kein Regler: weißes Licht durch die Luft (`air_haze` =
  optische Dicke des Dunsts); `frame.sun_color` ist derselbe Wert auf Meereshöhe. Die
  Koeffizienten der Luft sind spektral für sRGB angepasst (`scripts/sky_coefficients.py`):
  einzelne Wellenlängen machten Horizont und Abendsonne lila. Der Dunst ist Seesalz: er
  verschluckt fast nichts, der Horizont ist hell und weißlich, darüber wird es blau.
- **Verdeckung durch das Gelände** lesen Sonne, Horizonte und Abpraller nur über
  `fields/light/hull.wgsl` (heute das Höhenfeld; dort kommt die Hüllhöhe des verschobenen
  Felses hinein).
- **Kumuli** (`common/clouds.wgsl`): eine einmal gerechnete Kachel als Abstandsfeld
  (`cloud_shape`, 38 km Periode), alle mit flacher Basis auf EINEM Kondensationsniveau
  (`cloud_base`). Wo sie stehen, sagt `cloud_bank` (a): über der Insel und im Ring um sie halten
  sich nur große, am ehesten über besonnten Hängen und im Lee, Gipfel stehen frei (`cloud_clear`
  skaliert, 0 = gleichmäßig verteilt). Das Feld muss sanft bleiben: ein steiler Verlauf
  schneidet Wolken wie mit dem Messer und zeichnet Kringel.
- **Hangwolken** (`cloud_bank` r, g): wo der Westwind der Simulation feuchte Luft
  (`sim_rain`) am Hang hebt; im Lee verdunsten sie.
- Schatten auf Land, Meer, Dunst und im Abpraller kommen aus `cloud_od`, der Tiefe zur
  Sonne aus derselben Dichte. Gezeichnet in halber Auflösung, über vier Bilder geschärft
  (`cloud_temporal`), voll mit `cloud_quality=1`.
- **Nebel und Dunst:** Talnebel liegt in Kaltluftseen (`fog_pool`: Einschluss, Feuchte,
  `sim_temperature`) und reißt über großen Flüssen (`sim_area`) auf; `air_mist_lie` hält
  ihn morgens auch in der Sonne. `air_layer` ist die Dunstschicht unter der Inversion, in
  der Lichtfinger stehen; sie dämpft und rötet auch die Sonne darunter. Der klare Tag
  (Vorgabe) hat keine.
- **Bewegtes Wasser:** `water_mirror(n, v, slope2)` liefert mittlere Spiegelrichtung,
  Fresnel und Öffnung für `scene_radiance`; `sea_slope2(xz)` die Neigungsvarianz aus dem
  Wind. Ein glatter Spiegel zeigt bei streifendem Blick nur den fahlen Horizont und
  liest sich als Nebelbank (`sea_rough=0`).
- **Farbe der Kamera:** Weißabgleich in Kelvin (`camera_kelvin`), kein freier Farbton. Ein
  warmer Abgleich (7000) nimmt Himmel und Meer das Blau; die Wärme soll aus der Sonne kommen.
- **Belichtung** in zwei Schritten (`passes/tonemap`): global nach dem einfallenden Licht,
  dann lokal, wo der Berg die Sonne nimmt (`local_shadows`: Anteil der fehlenden Blenden;
  Führungsfilter in 1/8 der Auflösung). Gemessen wird das LICHT, nicht die Helligkeit im
  Bild: wer dunkle Flächen aufhellt, macht das tiefe Meer milchig, wer helle abdunkelt,
  den Himmel grau. Prüfgröße: besonntes Land im Bild wie in den Zielbildern rund 2,5
  Blenden über dem Schatten (p80/p15). Werden Schatten schwarz, ist zuerst die Tonkurve
  verdächtig, nicht das Licht: `--set tonemap=0` zeigt die Szene linear.
- **Bäume:** eine Schattenkarte der echten Bäume, an den Bildausschnitt angepasst
  (`tree_shadow.rs`), dahinter und in der Ferne das Kronenfeld `crown`. Im Laub zählt die
  Dicke hinter der ersten Fläche. `crown_shadow` steuert Schatten auf anderen Flächen,
  `crown_self` die Selbstverschattung. Unter dem Dach dämpft `crown_sky_transmit` den
  Himmel, Laub (`FLAG_FOLIAGE`) lässt Sonne und Himmel durch. Das Kronenfeld enthält auch
  den eigenen Baum: für Bäume zählt deshalb die stärkere von `crown_sky_transmit` und
  `surface_ao`, nicht das Produkt. Die Karte kennt nur die erste Krone zur Sonne hin;
  hinter ihr bleibt ein Rest von rund 10 % (`leaf_transmit`), sonst wird jeder Bestand am
  sonnenabgewandten Hang schwarz.
- **Nur bei Bedarf:** die Baum-Schattenkarte wählt neu aus, wenn sich Ausschnitt oder
  Bestand ändern, und zeichnet im Takt des Winds (0,06 s); `cloud_od` entsteht streifenweise
  über acht Bilder in einer zweiten Textur und wird am Stück ausgetauscht.
- **Verteilt gerechnet:** Horizonte, Himmelslicht und Abpraller laufen in Stücken über
  mehrere Bilder (`light_budget`, rund ms je Bild; 0 = alles sofort). Gezeigt wird nur ein
  fertiger Stand, überblendet aus dem vorigen (`indirect.rs`). Sonnenschatten, Himmel und
  Wolkentiefe rechnet jedes Bild, in dem sich die Sonne ändert. Was welcher Schalter neu
  auslöst: `STAGES` in `fields/light/mod.rs`, `fields::Dirty` für andere Erzeuger.
- **Wind** (`common/wind.wgsl`, Felder `src/fields/wind.rs`): EINE Richtung (`WIND_DIR`) für
  Wolken, Schauer, Nebel, Bewuchs und Wasser. `wind_at(xz, höhe, t)` liefert `dir`, `mean`
  (0…2,3 des freien Winds, kleinräumig unruhig), `gust` (0…1), `front` und `shelter` (0…1);
  Lee steckt in `mean` und `gust` schon drin. Böen sind Zellen, keine Fronten: Flecken von
  einigen Einheiten, die entstehen, mit rund 2,4 Einheiten/s ein Stück wandern, sich verformen
  und nach wenigen Sekunden vergehen, die meisten schwach, in losen Schwärmen mit Ruhe
  dazwischen. Das Gelände lässt sie voraneilen und auffächern (`wind_flow`). `front` gehört
  zu der Zelle, aus der `gust` hier stammt: `front / WIND_FRONT_SPEED` sind die Sekunden, seit
  sie an diesem Ort ankam, gleich wie schnell sie zieht (99 = keine). `wind_gust` 0…1,5 regelt
  die Stärke für alle Verbraucher zugleich; eigene Faktoren auf die Böe braucht keiner.
  `wind_shelter` ist der Windschatten, abgestuft: still nur im dichten Bestand und auf Wasser
  dicht hinter Böschung oder Bank, sonst bremst er; `wind_free_gust(w)` ist die Böe ohne ihn.
  `wind_edge(w)` ist die vordere Hälfte der Böe, die eine Kurve für alles, was kurz aufblitzt.
  Kronen fragen mit der Höhe ihres Dachs, nicht mit 0: darunter ist es still. Gruppe 1, also
  in jeder Stufe lesbar; zwei Zugriffe und rund 500 Rechenschritte je Aufruf, Bewuchs deshalb
  je Pflanze, nicht je Vertex.
  `wind_drift` verschiebt, was mitgetragen wird. `wind_debug=1` zeigt alles in Falschfarben.
- **Schauer** (`--mood schauer`, `common/shower.wgsl`, Konzept `research/konzept-schauer.md`):
  Decke, Sonnenfenster und Regen sind EIN Muster (`shower_map`), das mit dem Westwind
  zieht. `shower_t` 0…1 schiebt es über die Insel, ohne den Schalter läuft es mit der
  Bildzeit (`shower_start`, `shower_seconds`). Kein Zustand: wie viel Sonne ein Ort seit dem
  Regen hatte, steht als Summe in der Karte, daraus folgt die Nässe. Wer nass aussehen
  soll, fragt `wet_at`; im Licht-Pass tut das `passes/light/wet.wgsl` für alle Flächen des
  G-Buffers, der selbst trocken bleibt. Der Abpraller rechnet ohne Wetter
  (`without_weather`), sonst fröre er den Stand seines Durchgangs ein, und wird beim Lesen
  gedämpft (`shower_ground`). Mit `shower=0` steht er gar nicht in den Pipelines
  (`generated/weather.wgsl`) und kostet nichts; Einschalten wirkt nach R.
  Glitzern und Lichtschächte gibt es nur gegen die Sonne: `--orbit 17,10,20,2.27,0.45`.
- **Stimmungen:** `--mood abend|gegenlicht|morgendunst|schauer` (shot, bench, path, view) sind
  Schaltersätze über den Vorgaben; ohne gilt die Export-Sonne. `scripts/shots.sh`
  rendert sie mit.
- Schalter: `sun sun_elevation sun_azimuth sun_radius sun_penumbra sun_contact sun_res`,
  `sky_light sky_sh sky_contrast gi_bounce gi_gain gi_glint light_budget`, `air_haze
  air_ap air_shafts air_mist air_mist_lie air_layer air_layer_top`, `clouds cloud_* sea_rough`, `shower shower_*`, `wind_gust wind_debug`, `crown_shadow crown_self
  tree_shadow tree_shadow_res`, `exposure exposure_adapt camera_kelvin local_shadows
  tonemap agx_contrast agx_toe agx_hue agx_saturation agx_lights`. `white_world=0.12` zeigt nur das Licht.
- Kosten von Stufe 2, seither nicht neu gemessen (M4 Max, 3456×2104, 2026-12-21, zeitweise **unter Fremdlast** durch andere
  `rr`; Mittel in ms je Bild für nah / tal / diorama): Baum-Schattenkarte 1,5 / 1,9 / 0,4,
  Licht-Pass samt Himmel 3,8 / 3,4 / 3,3, Wolken-Marsch 1,9 / 5,1 / 3,2, Schärfen über die
  Zeit 1,9–2,2, Auflegen 0,3–0,5, Tonemap 0,2–0,4. Das Luft-Volumen läuft neben anderen
  Pässen und erscheint dort als ≈ 0. Wolken in voller Auflösung kosteten im Marsch 16.
  Einmal beim Start: Wolkenkachel ≈ 45, Rauschen 4–7. Wandernde Sonne: indirektes Licht
  7 je Bild mit `light_budget=4` (das Budget ist eine grobe Schätzung) statt 29 am Stück.
- **Albedo des Abprallers** steht als Schichtmittel in `land_albedo`
  (`fields/light/bounce.wgsl`), gemessen am Material des Geländes; wer dort die Farben
  ändert, zieht sie nach.

## Aufbau

```
crates/scene      Manifest + Puffer laden/prüfen (ohne GPU), synth-Generator, Tests der Ablehnungsgründe
crates/renderer   wgpu-Bibliothek
  src/frame.rs      Uniforms, Bind-Group-Layouts, PassInit/FrameCtx, Pipeline-Helfer, Jitter
  src/targets.rs    Render-Ziele, Formate, Flächen-Klassen (CLASSES)
  src/fields/       Register der Weltfelder (FieldStore), Stufe `fields` (FieldStage), Feld `height`
  src/passes/       mod.rs: die Bildkette (Passes::record); je Pass ein Modul
  src/camera.rs     Godot-Kamera → View/Reverse-Z-Projektion, Weltpunkt → Pixel
  src/shader.rs     WGSL von der Platte, #import "pfad", naga-Prüfung mit Datei:Zeile
  src/switches.rs   Feature-Schalter (Name → f32), WGSL-Konstanten SW_<NAME>
  src/timer.rs      GPU-Zeit je Pass (Timestamp-Queries)
crates/viewer     Binärdatei rr
paths/            Kamerafahrten (JSON)
shaders/common    frame (Gruppe 0), surface, channel, aue (Gruppe 1), gbuffer_read (Gruppe 2), gbuffer_write, light_fields (Gruppe 4), light, sky, air, clouds
shaders/fields, shaders/passes/<name>   WGSL je Feld-Erzeuger bzw. Pass
```

## Ein Subsystem einhängen

1. **Stufe wählen** (Reihenfolge steht nur in `Passes::record`):

   | Stufe | Einhängepunkt | liest | schreibt |
   | --- | --- | --- | --- |
   | `fields` | `FieldStage::record`, Compute | Export, frühere Felder | Weltfelder |
   | `geometry` | `draw(&mut RenderPass, &FrameCtx)`, gemeinsamer Pass | Felder | G-Buffer, Tiefe |
   | `light` | `record(&mut CommandEncoder, &FrameCtx)` | G-Buffer (`read_opaque`) | HDR |
   | `forward` | `draw(…)`, gemeinsamer Pass | Kopien `scene_color`/`scene_depth` | HDR, Tiefe |
   | `air` | `record(…)` | fertige Tiefe (`read_opaque`) | HDR (mischen) |
   | `post` | `record(…)` | HDR, Tiefe, intern (`read_hdr`) | eigene Ziele |
   | `post` Tonemapping | `record(…)` | die Ziele davor | Ausgabe |

2. **Modul anlegen**: `src/passes/<name>/mod.rs` (Felder: `src/fields/<name>.rs`) mit
   `SWITCHES` und `new(&PassInit)`, dann je eine Zeile bei `mod`, `SWITCHES`, Struct,
   `new`, `record` in der `mod.rs`. `new` läuft bei Start und `R`. Wer bildgroße
   Texturen hält (`init.targets.size`, intern), bekommt zusätzlich eine Zeile in
   `Passes::resize`: bei neuer Fenstergröße oder `render_scale` läuft nur das.
3. **Gruppen**: 0 Frame, 1 Geländefläche, Gerinne, Aue, 2 Bild, 3 gehört dem Modul, 4 Licht (nach `geometry`). Layout über
   `layouts.world(device, own)` (fields, geometry) bzw. `layouts.image(…)` (Rest),
   Pipelines über `GeometryPipeline::build`/`build_forward`, `fullscreen_pipeline`, `compute_pipeline`.
4. **Felder**: `init.fields.group(&["color", "sim_area"])?` lädt Export-Puffer bei Bedarf
   und liefert Layout + Bind-Group (Bindung k = k-ter Name; u8 aus `sim_*` ist `texture_2d<u32>`,
   i32 `<i32>`, sonst `<f32>`; `color` kommt linear an). Eigenes Feld: Textur anlegen,
   `init.fields.register("name", Field::new(textur, rect))`. In WGSL `sim_uv(xz)` für
   Raster der Sim-Abdeckung, sonst `world_to_field_uv(xz, rect)`.
5. **Geländehöhe** nur über `common/surface.wgsl`: `surface_height(xz)`, `surface_normal(xz)`,
   `*_lod`, `height_minmax`. Verfeinert wird in `shaders/fields/synth.wgsl`, letzter
   Schritt ist `channel_carve` (`common/channel.wgsl`).
6. **G-Buffer** nur über `gbuffer_pack(geo_surface(welt, normale, albedo, rauheit, CLASS_…))`
   (bewegte Geometrie setzt `world_prev`) und `gbuffer_load(pixel)`, `motion_at`, `depth_at`,
   `color_at`. Neue Klasse: Zeile in `CLASSES` (`targets.rs`). Licht und Luft: § Licht und Luft.
7. **Schalter**: WGSL `sw(SW_NAME)`/`sw_on(…)`, Rust `ctx.switches.get("name")`. Wer nur
   bei neuem Stand rechnet, fragt `fields::Dirty` mit seinen eigenen Schaltern. Zeitliche Filter bei `ctx.accumulate` aus.
   Selbst gewählte Mip-Stufen: `+ lod_bias()` (≤ 0, das TAAU sammelt mehr Detail, als ein
   internes Pixel zeigt; `surface_lod` hat ihn schon).
8. **Zeit**: `ctx.timestamps("stufe/modul")` bzw. `ctx.compute(encoder, "stufe/modul")`; Module
   in `geometry`/`forward` misst man per Schalter an/aus. Abgabe: `scripts/shots.sh`.

## Vegetation

`src/passes/vegetation/` (Shader `shaders/passes/vegetation/`). Alle Pflanzen der
Welt stehen ortsfest in EINEM Puffer; die Kamera wählt nur aus.

| Schritt | Datei | Wann |
| --- | --- | --- |
| Wasserabstand `veg_shore` (r fließend, g stehend, b umgelagerter Kies, a Meer; Welteinheiten bis 0,88) | `shore.wgsl` | neuer Stand |
| Standort `veg_site` (Baumdichte, Nadelholz, Alter, Wuchshöhe), `veg_ground` (Gebüsch, Schilf, Gras, Feuchte) | `site.wgsl` | neuer Stand |
| Bäume mit Konkurrenz um den Kronenraum, Unterwuchs, Totholz, Bestands-Körper | `place.wgsl` | neuer Stand |
| Kronenfeld `crown` samt Mips | `crown.wgsl`, `crown.rs` | neuer Stand |
| Gras, Kraut, Blüten, Farn um die Kamera (4 Ringe), angehängt an den Pflanzen-Puffer | `meadow.wgsl` | je Bild |
| Frustum, Gelände-Verdeckung, Kartensymbol, Detail, Instanzlisten | `cull.wgsl`, `view.rs` | je Bild |
| Zeichnen, Wind | `tree.wgsl`, `wind.wgsl` | je Bild |

- **Ökologie** steht nur in `site.wgsl` (wo und wie alt), `species.wgsl` (welche Art,
  welcher Ton) und `community` in `meadow.wgsl` (Bodengesellschaften). Wo Wasser ist,
  erfährt sie nur aus `cs_seed` in `shore.wgsl` (Quelle `common/channel.wgsl`).
- **Bestand:** Wald steht, wo die Sim ihn führt (`forest`), ganz oder gar nicht;
  Rauschen verschiebt die Grenze und schneidet Lichtungen. Kronen überlappen sich
  (`PACK`), eine zweite Schicht füllt Lücken, davor ein Saum aus Büschen, außerhalb
  Haine und seltene Einzelbäume. Bestandsflecken (`stand_patch`) tragen je eine
  Hauptbaumart und eine von drei Alters- und Höhenstufen; am Wasser bleibt eine Schneise
  mit niedrigem Saum. `rr cover <export>` misst die Deckung von oben aus den
  Meshes (`--aggregate 1`: mit den Bestands-Körpern der Ferne).
- **Bestand und Sim:** WO Wald steht, sagt allein `forest`, die Waldmaske des Exports
  (`SimRender.ForestCanopyMask`; Galeriewald, Ufersaum und Lichtungen stecken schon darin).
  `sim_vegClass` taugt dafür nicht: sie führt im Tiefland fast überall Wald. Rauschen
  verschiebt nur den Rand und lichtet, wo die Maske selbst licht ist. Wächter:
  `trees_follow_the_forest_mask`. Messen: `rr cover <export> --out bild.png` (Rot
  Baumdichte, Grün gedeckter Anteil, Blau Maske).
- **Dreiecke:** Ziel im Bild ≤ 7,5 Mio. (`nah`) und ≤ 7 Mio. (`tal`). Dickicht zeichnen ab 17–32
  Einheiten seine Körper (`PLANT_SCRUB`), Wald erst viel später; Schilf läuft bei 22–32 aus.
- **Auengeschichte** (`veg_aue`, `succession.wgsl`): Auf Bänken bekannten Alters bestimmt
  `aue_at` Art, Höhe und Farbe in drei Zonen (`age01`, zum Alter der ganzen Bank `set01`
  gezogen): silbriges Weidendickicht, helles Weichholz (Pappel, Erle, Weide), dunkles
  Hartholz (Eiche, Esche). Senken schneiden Gassen hinein; der Wall führt, Rauschen reißt
  nur auf. Altarme: Bett ohne Bäume, entlang der Uferlinie ein Saum Röhricht mit Buchten
  (Oliv, ab ~20 Einheiten im Wiesenton; die Mitte bleibt frei), am Prallufer (`oxbank`)
  Weiden, am Gleitufer Seggen; Bäume daneben bleiben niedrig (`arm_cap`), damit man die
  Sichel sieht. Bäume stehen auch hier nur in der Waldmaske; daneben zeichnen Gebüsch,
  Röhricht und Kraut.
- **Fels:** Pflanzen stehen auf `surface_top`, der sichtbaren Fläche samt vorstehendem Fels. Ihre
  Neigung und `relief_weights` (Fels, lose Steine) entscheiden, wo etwas wächst. Wo die Sim Wald
  führt, hält er sich auch auf steinigem Hang; kahl bleiben Wände, Überhänge und offener Schutt.
- **Baumgröße** (`veg_size` 0,7: reifer Baum ~36 m): Größere Bäume verdecken im Schrägblick
  die Wiesen hinter sich. Im sichtbaren Tiefland von `1337-tal` (Maske 42 %) nahm die
  Vegetation mit 52 m und Kartensymbol 1,7 61 % der Bildpunkte ein, so 52 %.
- **Meshes** kommen nur aus `library.rs` (`flora::library`, `flora::ground_library`,
  `clumps.rs`). 20 Byte je Vertex wie `flora::pack`, aber mit Ankerpunkt und Rang je
  Laub-Element, die der Übergang braucht; Indizes 16 Bit. Gerechnete
  Bäume liegen als Platten-Cache im Cache-Ordner des Nutzers (`renderer::resources::cache`, macOS
  `~/Library/Caches/io.github.fruitseller.riversim/`, `RR_CACHE`; prüft selbst, ob er passt).
- **Detail nach Bildfläche:** `veg_budget` Dreiecke je Pixel Pflanzenfläche. Innerhalb
  einer Stufe entfallen Laub-Elemente nach Rang, der Rest wächst zum Ausgleich; die
  Stufe wechselt mit derselben Bewegung, ohne Dither und `discard`. `veg_full=1` ist
  die Qualitätsstufe (fünffaches Budget, keine Bestands-Körper).
- **Nähe:** Ab 120 Pixel Baumhöhe zeichnet `veg_leaf_split` das Laub von LOD0 in bis zu
  sieben Kopien mit entsprechend kleineren Blättern, jedes Blatt für sich versetzt
  (ganze Kopien gedreht ergäben Ringe um den Stamm); das Holz nur einmal.
- **Uferprofil:** An großen Flüssen steigt die erlaubte Höhe vom Ufer mit ~23° an
  (`river_cap`), damit das Wasser vom Hang aus sichtbar bleibt.
- **Ferne:** Unter `veg_aggregate` Pixel Baumhöhe (auf 1410 Zeilen bezogen) vertritt ein
  Bestands-Körper rund zehn Bäume im Innern geschlossener Bestände; Rand, Lichtungen
  und die ranghöchsten Überhälter bleiben Einzelbäume.
- **`crown`** (Rgba16Float, 4096², weltfest): r Kronenbasis, g Kronendach über dem
  Gelände des Texels (Welteinheiten), b Extinktion/40 (1/Welteinheit), a Deckung. Echte
  Größe, ohne das Kartensymbol der Kamera; Stämme fehlen darin.
- **Flags** der Klasse `vegetation`: Bit 0 Laub (durchscheinend), Bit 1 Bodenbewuchs, Bit 2 Böe,
  keins = Holz. **Instanz:** Bits 16–23 Himmelslicht durch die eigene Krone, gelesen mit
  `surface_ao(s)`; 0–7 Nummer.
- **Eigenverschattung (ao):** dämpft im Licht-Pass Himmel und Abpraller, nicht die Sonne;
  für Bäume zählt die stärkere von `surface_ao(s)` und `crown_sky_transmit`, nicht das Produkt.
  `veg_ao_baked=1` legt sie zum Vergleich zusätzlich in die Albedo.
- **Wind:** Die Auswahl fragt `wind_at` ein- bis dreimal je Pflanze (`plant_stir` in `wind.wgsl`) und
  legt Neigung jetzt und im Vorbild, Unruhe des Laubs und Flirren in die Instanz. Die Krone
  antwortet als gedämpfter Schwinger mit dem Takt ihrer Art (`Tree::wind`) auf den Verlauf
  der Böe, `front` braucht sie nicht. Verzögerung, Anteil, Takt und Phase streuen je
  Baum, auch ohne Böe bleibt Grundunruhe. In der Böe drehen sich einzelne Blätter auf ihre
  hellere Unterseite, Luv und Wipfel zuerst (`leaf_turn`; Stärke je Art: `silver` in
  `library.rs`, gesamt `veg_sheen`); solche Pixel tragen `FLAG_GUST`, die Licht-Stufe meldet
  sie dem TAAU als reaktiv. `world_prev` trägt die Verschiebung zur Zeit des Vorbilds. Nicht
  enthalten: Größenänderung durch Kartensymbol und Stufenwechsel bei bewegter Kamera.
- **Zweite Ansicht** (Schattenkarte): `cull_depth(encoder, ctx, view_proj, px)` vor,
  `draw_depth_only(pass, ctx)` im Tiefenpass; Muster `Renderer::vegetation_depth`.

Prüfen: `--set debug_view=1 --set veg_debug=1` (Art), `2` (Alter); Bestands-Körper sind
magenta. `rr sweep … --arc 0 --zoom 1 --ramp veg_budget=0.45:0.3` zeigt nur LOD-Wechsel.

## Oberfläche (Gelände, Fels, Material)

| Baustein | Ort | Schalter |
| --- | --- | --- |
| Geometrie-LOD: Halbierung der längsten Kante mit räumlichem, gesättigtem Maß (rissfrei, Morph) | `passes/terrain/lod.rs` | `terrain_px` (längste Kante in Pixeln), `terrain_morph` |
| Höhen-Synthese 512² → 4096²: Abfluss ab `sim_area`, Abtrag ab Mindest-Einzugsgebiet, Härte aus der Schichtfolge, Mittel an die Sim gebunden | `fields/synth.{rs,wgsl}` | `surface_synth` (Stärke), `surface_talus` (Schuttkegel), `surface_route` (Rinnen laufen zusammen); Vergleich `surface_godot` |
| Fels als räumliche Verschiebung: Wandstufen (Härtewelle der Sim), Bänke, Pfeiler, Klüfte, Bruchflächen | `common/{strata,geology}.wgsl` | `surface_rock` |
| Material Makro → Meso → Mikro, Scans mit Hex-Tiling, durch ihr Mittel geteilt | `shaders/fields/relief/{material,shore,fields}.wgsl` | `surface_material`, `surface_micro`, `surface_debug` 1–7 |
| **Relief-Clipmap:** Form, Normale, Verdeckung und Material gebacken; Weltstufe 2048² mit Mips, bis 4 Fenster um die Kamera (5,5 → 0,34 m·100 je Texel) | `fields/relief/`, `shaders/fields/relief/bake.wgsl` | `relief_res`, `relief_levels`, `relief_budget` |
| Je Bildpunkt nur, was das Relief in der Aufsicht nicht auflöst: feiner Bruch, Bänke an Wänden, Felswand-Scan | `passes/terrain/terrain.wgsl`, Bruch-Würfel `fields/relief/fracture.rs` | `surface_detail`: 0 aus, 1 Bruch aus dem Würfel, 2 im Raum gerechnet (Qualitätsstufe) |
| Mittlere Skala der Wände, trägt sie aus der Ferne: Schichtstufen mit Schattenfuge, abgesetzte Pfeiler, dunkler Rinnengrund | `shaders/common/geology.wgsl` (`ledge_*`), `terrain.wgsl`, `material.wgsl` | `surface_ledges` |
| Erosionsweg: Rinnen der Sim durchbrechen die Stufen (Kerbe), darunter Schuttfächer im Ton der durchbrochenen Bank; Bänke je Pfeiler versetzt, geneigt, auskeilend | `geology.wgsl` (`ledge_at`, `gully_cut`), `material.wgsl` (`breach_fan`) | `surface_breach` |
| Aue: Wälle, Senken und Altarme aus `common/aue.wgsl` in der Höhe (vor `channel_carve`), Boden nach Lage und Alter: Kies auf jungen Wällen, feuchter Auelehm in Senken, Torf in Altarmen | `shaders/fields/height.wgsl`, `shaders/fields/relief/floodplain.wgsl` | `aue_relief`, `aue_ground` |
| Mündungsplatten: Rinnen, Lagunen und Bänke, wo die Sim flaches Land knapp über dem Meer aufschüttet; das Meer reicht bis darunter (`plate` in `scene/src/channel/still.rs`) | `shaders/fields/height.wgsl` (`delta_relief`) | `delta_relief` |
| Blöcke und Haufen (`lithos`) an Halde, Wandfuß, Ufer, Riffel, Küste, Schwemmkegel: gesetzt je Stand, Auswahl und LOD je Bild | `shaders/fields/relief/boulders.wgsl`, `passes/boulders/` | `boulders` |

- **Schnittstelle zum Licht:** EIN Feld, `surface_top` (R32F, Raster und Mips wie `height`): die
  höchste Fläche über jedem Ort NACH der Fels-Verschiebung, gelesen nur in `hull_height`
  (`shaders/fields/light/hull.wgsl`; Schalter `surface_top=0` nimmt `height`): Sonnenschatten,
  Horizonte und Abpraller. Was das Relief an sich selbst verdeckt,
  steht je Bildpunkt in den Instanz-Bits des G-Buffers: `relief_shade(class_id, instance)`
  (`common/relief_shade.wgsl`) → x Himmel, y Sonne. Fels rückt nur nach AUSSEN (≤ `ROCK_REACH`), `height`
  bleibt der feste Kern; `wall_clearance` in `light.wgsl` fragt den Fernschatten vor der Wand ab.
- **Kosten je Bildpunkt:** Wiese, Schnee, Schutt, Ufer lesen drei Relief-Texturen, sonst nichts;
  keine Materialschicht wird im Bild gemischt. Fels kostet dazu höchstens drei Projektionen
  (je Scan-Farbe und -Normale), zwei Abgriffe in den Bruch-Würfel und an Wänden die Bankung, bis 0,12 Welt je Bildpunkt.
  Zerlegen: `surface_detail=0|1|2`, `boulders=0`, `terrain=0`, `vegetation=0`, `relief_res`, `relief_levels`.
- **Wände:** Das Relief liegt in der Aufsicht, an Wänden wird sein feines Muster zu senkrechten Schlieren.
  Wo es gestreckt oder zu grob ist, liest das Bild nur die grobe Form und holt das Feine je Bildpunkt aus
  dem Raum (`surface_space`; 0 zeigt die Schlieren).
- **Wind auf der Wiese:** `common/meadow_wind.wgsl`. Die ferne Wiese schimmert in Strichen und Flecken
  (`meadow_shimmer`, höchstens ein Viertel heller, `surface_gust`), das echte Gras davor nimmt dieselbe
  Funktion.
- **Wiesenton:** `common/meadow_tone.wgsl` für Boden und Büschel, abgeglichen auf Rot ≈ Grün im
  besonnten Bild (Zielbilder d/e/f).
- **Boden für den Bewuchs** (`fields::Ground` entsteht VOR `VegetationPass::new`, die Felder sind dort bindbar):
  `surface_top` (R32F, Raster und Mips wie `height`) ist die sichtbare Fläche samt Fels, der Fuß einer
  Pflanze steht auf `surface_top(xz)`. `relief_weights` (Rgba8, 2048², Mips) sagt, was dort liegt: R Fels,
  G lose Steine, B nass. `surface_top − height > 0,03` heißt: der Fels steht vor, hier wächst nichts.
  Beide gelten für den aktuellen Stand, wenn `prepare(…, height = true)` läuft.
- **Mittlere Albedo** des Geländes: Feld `relief_albedo` (√-kodiert, Mips), daraus der Abpraller.
- **Muster im Gestein:** ein Zellmaß (Kluftabstand) muss je Körper fest sein. Hängt es stetig an Ort
  oder Höhe, zieht es fern vom Ursprung das ganze Muster durch und zackt im Raster.
- **Zeitraffer:** `height` entsteht in Scheiben (`synth_budget`, Mio. Texel je Bild), bis zum letzten
  Schritt gilt der alte Stand. Erstes Bild eines Stands und Referenzbild rechnen am Stück.
  Nur geänderte Gebiete zu rechnen ist entworfen, nicht gebaut: `research/entwurf-inkrementelle-synthese.md`.
- **Nach einem Strich** (`Renderer::strike`, `surface_raise`): Das Relief des gezeigten Stands backt im
  Strichgebiet neu, auf der Höhe samt `V`: erst die Weltstufe, dann die Fenster, alles im Budget von
  `relief_budget`; was noch fehlt, zeichnet die gröbere Stufe (`ReliefInfo::hole`). `raised` sagt dem
  Backen nur, wie steil und wie hoch der Strich den Boden gemacht hat. Muster und Versatz bleiben im Bezugsraum des
  Stands, das Gestein steigt also mit. Unter dem Pinsel springt der Übergang der Stände stetig ans
  Ziel (`stroke` in `settle_at`), denn den abgelösten Stand backt niemand mehr.
- **Abweichung vom Entwurf:** kein CDLOD. Dessen Stufe hängt am waagrechten Abstand,
  an Wänden (dem Fels) stünden die Vertices bis viermal zu weit; Begründung im Kopf von `lod.rs`.
- **Farbraum:** `color` kommt als Unorm an. Godots `color_tex` trägt kein `source_color`,
  der Shader liest die Bytes dort linear.
- **Feld-Abhängigkeiten:** `height`, `height_minmax`, `terrain_maps` hängen zur Laufzeit nur an
  `fields::height::DEPENDS`, Relief, `surface_top` und Blöcke an `fields::relief::DEPENDS`.
- **Ufer:** `shore.wgsl` ist die eine Stelle, die Kies, Korn, Nässe und Anbruch bestimmt; sie
  liest nur `common/channel.wgsl` (Bank: `bar_position`). `water_bed=1` legt zum Vergleich das
  Abziehbild des Wassers darüber.
- **Fels am Wasser:** `dry_foot` nimmt die Verschiebung am Wandfuß zurück, sonst stäche sie über
  die Uferlinie.
- **Flags im G-Buffer** (Gelände, Klassen `terrain`/`rock`): 1 nass, 2 Schnee und Eis, 4 Böe (`FLAG_GUST`), 8 locker.
- **Bindung an die Sim** hat Vorrang vor der Form: Was Halden und Zacken aufschütten, geben die Hänge
  ringsum her (`cs_settle`). Feste Schranken: Mittel über 16×16 Zellen ≤ 0,15 Welt, Gesamtmittel ≤ 0,01
  (`RR_GPU_TESTS=1 cargo test --release --test gpu synthesis`, mit `RR_TEST_EXPORT=<ordner>` auch gegen
  einen Export). Rinnen bleiben im Einzugsgebiet der Sim (`surface_route`, Test `gullies_keep_…`).
- Scans: `game/assets/materials/` (CC0, MANIFEST dort), anderer Ordner über `RR_MATERIALS`.
- Schichtdicke und Provinz-Anteil der Lithologie stehen als Konstanten in `strata.wgsl`
  (Produktionswerte aus `sim.config`); der Loader reicht sie noch nicht durch.

## Wasser und Gerinne

Der Wasserspiegel ist ein Feld, keine Geometrie. `scene::channel` (CPU, ohne GPU
testbar) rechnet einmal je Szene aus Mäander-Läufen, D8-Netz, Altarmen, `filled`,
Eis und Meeresspiegel vier Raster; `common/channel.wgsl` (Gruppe 1, überall mit
`surface` gebunden) ist der einzige Lesezugang:

| Feld | Kanäle |
| --- | --- |
| `water_level` (Rg32Float, 4096²) | R Spiegel W (Welt-Y; jenseits des Ufers unter das Gelände fallend, ohne Wasser −100) · G Untergrenze des Geländes |
| `channel` (Rgba16Float, 4096²) | R Bett-Solltiefe unter W (negativ = Obergrenze über W) · G Abstand zur Uferlinie (Welt, negativ im Wasser, gekappt bei 4) · B −1 Gleithang … +1 Prallhang · A 0 Kolk … 1 Riffel, **negativ = Altarm** (−0,05 offen … −1 verlandet, dort Schilf) |
| `flow_velocity` (Rgba16Float, 2048², Mips) | RG Geschwindigkeit xz (Welt/s) · B Weißwasser · A Halbbreite (Welt, 0 = kein Gerinne) |
| `water_quality` (Rgba8Unorm, 2048²) | R Fracht · G Gletschermilch · B Huminstoffe · A Bindung der Simulation |
| `silt` (R8Unorm, n², sonst 1²) | Quelle des Schwebstoffstoßes nach einem Durchstich (`scene/src/channel/silt.rs`, Puffer `cut` der Szene) |
| `coast` (Rg32Float, n²) | R Abstand zur Küste (+ im Meer) · G Wellen-Laufzeit zur Küste (s) |
| `sim_flow` (Rgba16Float, Kachelatlas, lesen über `sim_atlas.wgsl`, je Bild) | RG simulierte Geschwindigkeit · B Spiegel − W · A 0 außerhalb der Kacheln, sonst 1 + Schaumquelle |

```wgsl
struct Channel { level: f32, depth: f32, shore: f32, side: f32, riffle: f32 }
fn channel_at(xz: vec2<f32>) -> Channel
fn water_level_at(xz: vec2<f32>) -> f32        // < NO_WATER: weit und breit kein Wasser
fn flow_at(xz: vec2<f32>) -> vec4<f32>         // dazu flow_at_lod(xz, lod)
fn bar_position(c: Channel, half_width: f32) -> f32
fn channel_carve(h: f32, xz: vec2<f32>) -> f32 // letzter Schritt der Höhen-Synthese
```

`channel_carve` klemmt jede Geländehöhe zwischen Unter- und Obergrenze: im
Wasser ist das Ergebnis W − Tiefe, am Ufer mindestens W + 0,008. Es addiert
nichts, die Verfeinerung darunter ist beliebig.

| Baustein | Ort |
| --- | --- |
| Läufe, Bäche (pendeln auf flachem Grund, beginnen am Eisrand), Zusammenflüsse | `scene/src/channel/{network,station}.rs` |
| Querprofil, Blöcke in Schnellen, Farbgrenze hinter Zusammenflüssen | `section.rs` |
| Fracht, Gletschermilch, Huminstoffe: Quelle je Zelle, stromab über den D8-Baum summiert, Seen klären | `quality.rs` |
| Altarme: WELCHER Bogen Wasser führt, sagt allein `floodplain::visible_arms` (offen unter 0,3, Sumpf bis 0,6, darüber trocken). Zeugen bringen Spiegel und Bett mit. Ein Spiegel je Bogen, keine Strömung, Wasserlinsen am Lee-Ende; dem Stillwasser der Sim ist die Fläche entzogen | `oxbow.rs` |
| Stillwasser aus `filled` > `heights`: Seen (tief genug, ≥ 8 Zellen), in der Aue auch flache Tümpel (≥ 4 Zellen) mit Bett und Ufer aus der Mulde der Sim. Staupfützen, die für ihren Durchfluss viel zu klein sind (enge Schluchten), laufen vorher aus (`Input::drain_plugs`). `filled` stammt vom Anfang des letzten Sim-Schritts, `heights` von seinem Ende: `channel::held` senkt den Spiegel schon beim Anlegen der Szene auf das, was der jetzige Boden hält, sonst stünde der Abtrag des Schritts als Wasser am Hang ([Bildpaar](docs/bilder/wasser-auf-fels.jpg)) | `still.rs`, `mod.rs` |
| Gischt-Quellen (Fall, Aufschlag, Felsküste) und Becken unter Fällen (`Station::pool`, im Feld `channel` Riffel 1…2, gelesen als `Channel::boil`) | `spray.rs`, `station.rs` |

**Strömungssimulation** (`passes/water/sim.rs`, `sim*.wgsl`): Flachwassergleichungen
(HLLC, hydrostatische Rekonstruktion, zweite Ordnung) auf dem GEZEICHNETEN Bett, nur
auf Kacheln mit Fluss oder Küste (rund ein Fünftel der Welt), je Bild nur auf
sichtbaren, deren Zellen im Bild groß genug sind (`water_sim_px`). Dahinter und solange
eine Kachel einläuft, zeigt `water.wgsl` das analytische Feld (Textur `share`). Quellen und Ränder folgen dem analytischen Feld, dazwischen ist die
Strömung frei. Sie trägt Schaum und Farbstoffe mit; an der Küste läuft dieselbe
Rechnung mit Dünung vom Außenrand, die Brandung bricht über der echten Wassertiefe.
Je Bild rechnet sie höchstens `water_sim_budget` Kachelschritte (rund 3 ms). Was darüber
liegt, verfällt: nach einem Hänger springt die Uhr vor und der Zustand bleibt, ein neues
Bett beginnt beim analytischen Feld und läuft in Echtzeit weiter. Standbilder und Filme
(`rr shot`, `path`, `sweep`) setzen den Deckel auf 0; nur dort läuft sie im ersten Bild
`water_sim_warmup` Sekunden ein, und das Bild hängt nur von seiner Zeit ab. `water_sim=0` ist der analytische Weg (Vergleich,
Rückfall ohne Kacheln).

`passes/water` zeichnet Fluss, See und Meer in einem Vollbild-Pass: Eintritt des
Sehstrahls in W, Uferlinie = Schnitt mit dem gezeichneten Bett. Ausnahme sind
Wände und Bäche unter drei Texeln Breite, dort gilt der Uferabstand. In der Totale
scheinen schmale Läufe durch das Kronendach, sonst zerfiele das Flussnetz im Wald.

**Für die Nachbearbeitung:** `WaterPass::surface_out()` (Rgba16Float, Bildgröße): xy
Bewegung der Wasseroberfläche samt Strömung (uv, jetzt − Vorbild), z reaktiv 0…1
(Schaum, schnelles Wasser), w Deckung (0 = kein Wasser, dann gilt `gb_motion`).
`HDR.a` trägt dieselbe Aussage als Verlässlichkeit (1 − reaktiv · Deckung); die Gischt
senkt es um ihre Deckung. Die Tiefe der Oberfläche steht in `depth`.
Schatten, Spiegelung (`scene_radiance`), Sonnenglanz (`sun_glint`) und Dunst kommen aus den
gemeinsamen Helfern des Lichts. Kies und Nässe malt das Gelände (`fields/relief/shore.wgsl`);
`record_bed` ist die Vergleichsfassung als Abziehbild (`water_bed=1`).

| Schalter | Wirkung |
| --- | --- |
| `channel_carve` · `channel_res` · `river_min_q` · `river_boulders` | Einschnitt · Rasterkante · kleinster Bach · Blöcke (die letzten drei beim Start) |
| `water` · `water_bed` | Wasserfläche · Ufermaterial als Abziehbild (Vergleich, Vorgabe aus) |
| `water_refraction` `water_absorb` `water_reflect` `water_terrain_reflection` `water_caustics` `water_quality` | Optik, Farbe aus den mitgeführten Stoffen |
| `water_lean` · `water_still` | Sparweg in der Ferne · Altarme als Spiegel (beide für das A/B) |
| `water_waves` `water_wind` `water_flow` `water_rapids` `water_foam` `water_foam_life` `water_surf` `water_spray` | Bewegung, Schaum, Gischt |
| `water_sim` `water_sim_bind` `water_sim_px` `water_sim_budget` `water_sim_warmup` `water_swell` | Simulation, Bindung ans analytische Feld, Reichweite (kleinste Zelle in Pixeln), Deckel je Bild, Einlauf ohne Deckel, Dünung |
| `water_min_px` | Mindestbreite eines Laufs in der Totale |
| `water_debug` | 1 W − Bett, 2 Strömung, 3 Normale, 4 Schaum, 5 Farbstoffe, 6 Spiegel − W |

Wächter: `scene/src/channel/tests.rs` (mit `RR_EXPORT_ROOT` auch an den echten
Exporten), `carved_height_keeps_the_water_contract` und
`simulated_water_is_balanced_and_flows_downstream` (GPU). Stützpunkte an einem Ort:
`cargo run --release -p scene --example stations -- <export> x z radius`.

## Aue

Woher der Fluss kam: `scene::floodplain` rechnet einmal je Szene (nach dem Gerinne) aus
`sim_barAge` und `sim_oxbow_*` die Felder `aue_time`, `aue_form`, `aue_chron`
(`fields/aue.rs`; Kanäle, Stufen und Zusicherungen: `crates/scene/README.md` § Aue-Felder).
Gruppe 1, Bindungen 5–7, also überall gebunden, wo `surface` oder `channel` gebunden ist,
auch im Erzeuger der Höhe. Einziger Lesezugang:

```wgsl
#import "common/aue.wgsl"
let a = aue_at(xz, px);          // px = Bildpunkt in Welt, 0 = Auflösung des Höhenfelds
let dy = aue_relief(xz);         // Welt-Y, vor channel_carve addieren
```

`debug_view=11` legt Alter, Rippen, Brüche und Altarme in Falschfarben über das Bild.
`aue_relief` (Schalter) legt die Form ins Höhenfeld (`shaders/fields/height.wgsl`). Wächter: `aue_reads_the_same_on_gpu_and_cpu`.

## Bild über die Zeit

**Kette** (`post`): HDR intern → `taa` (Verlauf in AUSGABEGRÖSSE) → `dof` und `bloom`
rechnen ihre Ebenen in halber Ausgabegröße → `tonemap` schärft, legt die Ebenen
darüber (`compose.wgsl`) und belichtet, alles in EINEM Vollbild-Pass ohne
Zwischenbild. Optik nach der Hochskalierung, weil Tiefenschärfe und Bloom sonst das
Flimmern des Einzelbilds breit streuten; halbe Größe genügt, beide sind weich. Leichte
Tiefenschärfe (`dof` ≤ 0,25, so `natur`) kommt ohne Ebenen aus, erst `diorama` legt sie
an (44 MB bei 3456×2104).

**Optik:** `--look klar|natur|diorama` setzt Tiefenschärfe, Bloom und Schärfung
zusammen (`LOOKS` in `passes/compose/mod.rs`); ohne gilt `dof=0`.

**Vertrag fürs TAAU** (Regeln: `shaders/passes/taa/taa.wgsl`):

- Der Verlauf ruhender opaker Flächen wird NICHT auf die Nachbarfarben geklemmt
  (das löscht dünne Stämme und Blätter), solange Tiefe und Parallaxe ihn belegen.
  Wer eine Fläche bewegt, setzt also `world_prev` (Wind, Morph), und wer nur ihre
  FARBE bewegt (Kaustik, wandernder Wolkenschatten), meldet das über `HDR.a`.
- `HDR.a` = zeitliche Verlässlichkeit: 1 ruhig (Vorgabe, so schreiben es heute
  alle), 0 reaktiv, dazwischen stufenlos. Reaktiv heißt: Farbe eng klemmen, nur ein
  Drittel des Gedächtnisses. Für Glitzern, Schaum, Gischt, ziehende Wolken, Nebel.
- Forward-Flächen (vor der opaken Tiefe) bekommen ihre Bewegung aus Tiefe und
  Kamera und gelten höchstens als halb verlässlich. Das Wasser meldet Bewegung samt
  Strömung und Reaktivität selbst (`WaterPass::surface_out`); deckende Wolken tragen dort
  ihre Bewegung ein, ihre Verlässlichkeit steht in `HDR.a`. Wandernde Wolkenschatten senkt
  der Licht-Pass in `HDR.a`.
- Bildrauschen (Kronen- und Kontaktschatten) addiert `noise_phase()`: das TAAU
  mittelt es weg, ohne TAAU steht ein festes Muster.
- Was am Bild hängt, nimmt `surface_lod` bzw. `lod_bias()`; Standort und Geometrie
  nehmen `surface_level` (ohne Versatz).

**Kamerafahrten** (`paths/*.json`, Format im Kopf von `crates/viewer/src/path.rs`):
Stützpunkte in Godots Orbit-Größen, relativ zu den Kameras der Geschwister-Exporte
(`<welt>-nah`, `-tal`, `-diorama`) und zum Hauptlauf der Nahsicht, gültig für
jede Welt. `fluss` ist die Abnahmefahrt, `umkreisung` ein Kreis um die Übersicht.
Steht Gelände im Weg, hebt sich der Blick weich darüber. `--resolved` schreibt je
Bild Ziel, Abstand, Gier und Nick absolut, die Vorlage für dieselbe Fahrt in Godot.

**Flimmern messen** (`rr flicker`, Verfahren im Kopf von `flicker.rs`): zieht das
Vorbild über die Bewegungsvektoren aufs jetzige Bild und zählt den Luminanz-Rest je
Klasse, ohne frisch Aufgedecktes. Mit `--reference N` stehen daneben `flimmern`
(was sich stärker ändert als die Referenz an derselben Stelle; Unschärfe zählt
nicht) und `fehler` (RMSE zur Referenz; Unschärfe und Schmieren zählen).
`--frames ordner` prüft eine fremde Bildfolge derselben Fahrt, etwa aus Godot.
`--set stress=1` schaltet den Härtetest dazu (dünne Kronen, Rauschen im Boden),
`stress=2` mit Wind.

**Godot und Rust vergleichen.** `rr path $E --path fluss --resolved orbits.json` →
`scripts/godot-path.sh video …` fährt dieselbe Tabelle im Spiel ab. `rr steady`
misst dann beide Clips mit demselben Maß, ohne Tiefe oder Bewegungsvektoren
eines der Renderer: Startschätzung aus Kamera und nackter Sim-Höhe, danach sucht
jeder 8×8-Block seine Verschiebung im Bild selbst. Was als Bewegung erklärbar
ist, zählt nicht; `je Detail` teilt durch die Feinstruktur, damit Unschärfe
nicht gewinnt; `sprung%` sind Blöcke, deren Helligkeit springt. `rr flicker`
bleibt das genauere Maß für `rr` allein.

**Grenze von `rr steady`: dichtes nahes Laub.** Gemessen 2026-12-22 auf `fluss`, 5,9 bis
6,7 s (Stand `ad846a94`, 1728×1052, jedes Bildpaar, erste halbe Sekunde, ganzes Bild):

| Folge | sichtbar % | sprung % | je Detail |
| --- | --- | --- | --- |
| TAAU | 5,3 | 2,2 | 0,67 |
| Referenz, 24 gemittelte Bilder je Kamera | 11,5 | 3,0 | 0,70 |
| TAAU, `veg_wind=0` | 5,3 | 2,2 | 0,67 |

Die saubere Referenz schneidet schlechter ab als das TAAU: 8×8-Blöcke erklären die
Parallaxe einzelner Blätter nicht, je schärfer das Laub, desto „unruhiger“. Weichzeichnen
gewänne hier. Regeln daraus: Nahe Kronen beurteilt `rr flicker --reference` (`fehler` und
`flimmern`). `rr steady` vergleicht zwei Renderer nur bei gleicher Tiefenschärfe, beide mit
oder beide ohne. Die Tabellen in `_abgabe/bewegung2` und `bewegung3` erfüllen das nicht
(Godot mit, Rust ohne) und sind mit diesem Vorbehalt zu lesen.

## Kameratreue (gemessen 2026-12-21)

Godot: rechtshändig, +Y oben, Blick entlang −Z, vertikales fov. `Camera` nimmt
`world_from_camera` unverändert (View = Inverse), die Projektion hat Godots
x/y-Zeilen und Reverse-Z in z. Gegen die echten Exporte `1337-nah/-tal/-diorama`
(3456×2104), Bilder und Protokolle in `exports/_abgabe/skelett/`:

| Messung | nah | tal | diorama |
| --- | --- | --- | --- |
| Analytisch: Godots `camera.projection` gegen `Camera::project`, Geländepunkte im Bild | 0,0000 px (3608) | 0,0000 px (7331) | 0,0000 px (8922) |
| Flussmitte quer zum Lauf, Median (vorzeichenbehaftet) | +3,2 px | −0,2 px | +0,7 px |
| Flussmitte, \|Versatz\| Median / p90 | 7,3 / 14,8 px (168) | 5,0 / 20,6 px (577) | 8,6 / 26,5 px (1650) |
| Küstenlinie quer, Median | −11,8 px (17) | −9,3 px (38) | −13,0 px (181) |
| Horizont (tal, Kante Meer/Himmel) | | ≤ 1 px (y 225–226 gegen 226) | |

Lesart: Die Projektion ist identisch (analytisch exakt). Der Bildvergleich
zeigt keine Spiegelung, keinen Achsen- oder Höhenmaßstabsfehler; die Restwerte
sind Darstellungsunterschiede, keine Projektionsfehler: Godot färbt im Band nur
das tiefe Wasser (Kolk am Prallhang) teal, daher streut der Fluss-Schwerpunkt
um einige Pixel ohne systematischen Versatz; an der Küste beginnt Godots Blau
erst hinter Brandung und Strand, also seewärts der Sim-Küstenlinie, die das
Skelett zeichnet (Median ≈ 10–13 px, in `nah` ≈ 0,1 Welteinheiten). Wo Godots
Verfeinerung Grate hebt, verdeckt sie im Skelett sichtbare Flussstücke.

## Abhängigkeiten (Stand Dezember 2026, auf crates.io geprüft)

wgpu 31.0.1 (mit naga 31.0.1 für die Shader-Prüfung), winit 0.30.13, glam 0.34.4,
bytemuck 1.25.2, image 0.25.10, serde 1.0.230, serde_json 1.0.157,
pollster 1.0.3, anyhow 1.0.105. MP4 schreibt ein installiertes ffmpeg. Toolchain: Rust 1.100, Edition 2024.

## Offene Punkte

- Wasser: der Sehstrahl muss fallen (Kamera nie unter der Wasserfläche); Bäche unter
  fünf Texeln Breite sind nicht simuliert.
- Die Fels-Verschiebung (bis 0,42 Welteinheiten) entsteht erst im Vertex-Shader:
  Schattenhöhen, Abpraller und Pflanzenfüße kennen nur das Feld `height`. Bänke werfen
  nur Kontaktschatten, Pflanzen am Wandfuß verschwinden stellenweise im Fels.
- Vegetation: Verdeckung nur durch das Gelände (kein Hi-Z), Stämme werfen keinen
  Schatten, `crown` rechnet bei jedem geänderten Schalter neu (`fields_dirty`).
