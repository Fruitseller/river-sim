# Vom Prototyp zum Spiel: Live-Anbindung des Rust-Renderers

Status: Plan, nur M0 (Messen) ist erledigt. Stand der Belege: Commit `62dcfa19`.

Ziel: Der Renderer unter `experiments/river-renderer` zeigt eine laufende Welt statt eines
Exports, hat die Bedienung der Godot-Fassung und erscheint als Mac-App in einem von Hand
ausgelösten GitHub-Release. Die Simulationsphysik bleibt, wie sie ist.

Kürzel in den Belegen:

- `R/` = `experiments/river-renderer/crates/renderer/src/`
- `S/` = `experiments/river-renderer/crates/scene/src/`
- `V/` = `experiments/river-renderer/crates/viewer/src/`
- `Sim/` = `SimCore/Sources/SimCore/`, `Rend/` = `SimCore/Sources/SimRender/`
- `Main.gd` = `game/scripts/Main.gd`

**[Annahme]** heißt: nicht gemessen und nicht am Code belegt. Zahlen „M4 Max" stammen aus dem
Auftrag oder aus `docs/perf-measurements.md`, Zahlen „VM" habe ich für diesen Plan auf einer
Linux-VM mit 4 Kernen gemessen (Anhang A). VM-Zeiten zeigen Verhältnisse, keine Mac-Zeiten.

## Kurzfassung

1. Die Sim läuft im selben Prozess, als Swift-Bibliothek mit C-ABI. Ein eigener Sim-Thread
   besitzt die `WorldSession` allein, der Hauptthread schickt Befehle und holt Ergebnisse ab.
2. Der Renderer bekommt zwei Datenwege. Der schnelle bringt je Sim-Takt nur die Höhe und zeigt
   sie als Verschiebung auf dem letzten Detailstand. Der langsame rechnet Gerinne, Synthese,
   Relief und Pflanzen im Hintergrund neu und wird überblendet.
3. Nur geänderte Kacheln zu rechnen lohnt sich im Zeitraffer nicht: Bei vier Takten sind
   35 bis 64 % aller Kacheln betroffen, je nach Schwelle zwischen 0,02 und 0,002 Welteinheiten
   (gemessen, Anhang A).
4. Der größte unbekannte Posten ist CPU-Arbeit, die heute beim Laden läuft: `channel` und
   `floodplain` brauchen auf der VM zusammen 8,5 bis 10 s je Weltstand, auf dem M4 Max 2,2 s
   (M0, Anhang A). Ohne das doppelte `past` wären es rechnerisch 1,5 s: Das Gerinne kann auf
   der CPU bleiben.
5. Der erste spielbare Schnitt (M1) rechnet jeden Weltstand noch ganz neu. Er zeigt früh, ob
   die Kette trägt. Flüssig wird sie erst mit M2 und M3.

## 1. Zielarchitektur

### 1.1 Prozessmodell

Entscheidung: ein Prozess, Swift als dynamische Bibliothek mit C-ABI.

| Weg | Dafür | Dagegen | Urteil |
| --- | --- | --- | --- |
| Swift-dylib mit C-ABI im Rust-Prozess | Puffer per Zeiger, eine App, gleiche Codebasis wie Godot | Ein Swift-Trap beendet das Spiel | **gewählt** |
| Swift statisch gelinkt | eine Datei weniger | Cargo müsste Swifts Autolink-Angaben und Runtime-Pfade nachbauen | später möglich, kein Gewinn für Nutzer |
| Eigener Sim-Prozess, Shared Memory | Absturz der Sim beendet das Fenster nicht | Protokoll, Lebenszyklus, zweites Binary; der Weltstand ginge beim Absturz trotzdem verloren | Rückfall, wenn Traps im Betrieb auftreten |
| Sim nach Rust übertragen | eine Sprache | `Terrain.swift` hat rund 7.500 Zeilen, Bit-Gleichheit und alle Wächter wären neu zu beweisen | verworfen |
| Godot behalten, Renderer als Extension | Bedienung bleibt | zwei Renderer, zwei GPU-Kontexte | verworfen |

Die Datenmenge entscheidet nichts: Ein voller Stand sind rund 37 MB (§ 2), einmal je Sekunde.
Für den gemeinsamen Prozess spricht die kleinere Zahl beweglicher Teile.

Neue Pakete:

- `experiments/river-renderer/simbridge/` ist ein Swift-Paket nach dem Muster von
  `simexport/Package.swift` (tools 6.0, macOS 13, Pfad-Abhängigkeit auf `SimCore`), Produkt
  `libriversim` (dynamisch), Einstiege per `@_cdecl`, dazu ein handgeschriebener C-Header.
- `crates/sim` enthält die Rust-Seite: `extern "C"`, sichere Hülle, Sim-Thread, Befehle.
  Ohne die Bibliothek muss der Rest des Workspace weiter bauen, sonst verliert der Renderer
  seine heutigen Tests auf Rechnern ohne Swift.
- `crates/game` ist das Spiel. `crates/viewer` bleibt Werkzeug für Shots, Benches und Kamerafahrten.

### 1.2 Threads

```
Hauptthread (winit)      Sim-Thread (Rust, besitzt WorldSession)    Feld-Worker (Rust)
Eingabe, UI, Kamera  ──► Befehle in Reihenfolge ──► step/brush/…
schnelles Paket      ◄── Höhe je Takt
                         volles Paket (auf Anforderung) ──────────► channel, floodplain,
                                                                    Synthese-Vorbereitung,
                                                                    Staging-Puffer füllen
Detailstand abholen  ◄──────────────────────────────────────────── fertiges Bündel
GPU-Arbeit in Scheiben, Überblenden
```

`WorldSession` verlangt genau einen Besitzer-Thread (`Rend/WorldSession.swift:29` ff.). Den
stellt in Rust ein eigener Thread. Er ruft die synchronen Einstiege `step` und `renderFrame`
statt `beginStep`/`stepReady`/`finishStep`.

Das weicht von der Vorannahme im Auftrag ab, und zwar aus einem Grund: `beginStep` holt nur den
Zeitraffer vom Hauptthread. `generate`, `load`, `save`, `recomputeFlow` und Sprünge blockieren
Godot heute (`docs/perf-measurements.md` § L, „Offene Punkte"). Einlauf und Erzeugung dauerten
auf der VM 18 bis 25 s, `recomputeFlow` 35 ms auf dem M4 Max. Mit einem Sim-Thread laufen alle
Befehle auf demselben Weg im Hintergrund. Die Rechnung ist dieselbe:
`testBackgroundStepsAreBitIdenticalToSynchronousSteps` in `WorldSessionTests.swift:222` prüft
die Gleichheit beider Wege schon heute.

Regeln:

- Der Hauptthread wartet nie auf Sim oder Feld-Worker. Er liest Kanäle nur mit `try_recv`.
- Der Sim-Thread beginnt einen Zeitrafferschritt nur, wenn kein Befehl wartet.
- Pinselbefehle fasst er zusammen, bevor er `recomputeFlow` ruft.
- Kommt ein Pinselstrich während eines Schritts, wartet der Befehl dessen Rest ab: höchstens
  Schritt plus Frame, auf dem M4 Max 47–57 ms plus 31–37 ms (§ L). Godot lässt den Strich in
  dieser Zeit aussetzen, hier geht nichts verloren.
- Der Sim-Thread setzt auf dem Mac die QoS-Klasse `userInitiated` wie
  `Rend/BackgroundJob.swift:57`. Ob `utility` ruhigere Bilder gibt, ist wie bei Godot ungemessen.
- Sprünge laufen in 2.000-Jahre-Stücken. Zwischen den Stücken prüft der Thread auf Abbruch.

### 1.3 Besitz

| Was | Besitzer |
| --- | --- |
| `Terrain`, `RenderState` | `WorldSession` auf dem Sim-Thread |
| Paket (Puffer eines Stands) | Swift legt an, Rust hält einen Verweis und gibt ihn mit `rs_frame_release` frei |
| Gezeigter Stand (Höhe, Seespiegel, Jahr, `area`, `receiver`) | Hauptthread. Raycast, Pinselkuppel, Kamera-Presets und Jahresanzeige lesen nur ihn |
| Detailstand A (gezeigt) und B (in Arbeit) | Renderer auf dem Hauptthread |
| Tempo, Werkzeug, Kamera, UI | Hauptthread |

Jedes Paket trägt eine Weltnummer (steigt bei Neu und Laden) und eine Standnummer. Der Renderer
verwirft Ergebnisse alter Weltnummern. Damit entfällt die Disziplin von Godots `_settle_sim()`:
Pakete kommen aus einem Kanal in Reihenfolge an, ein älterer Stand kann keinen neueren verdrängen.

### 1.4 C-ABI

Skizze, Namen vorläufig:

```c
uint32_t  rs_abi_version(void);
RsStatus  rs_create(uint32_t seed, double settle_years, RsWorld **out, RsError *err);
void      rs_destroy(RsWorld *);
RsStatus  rs_step(RsWorld *, double years);
RsStatus  rs_brush(RsWorld *, int32_t tool, double gx, double gz, double radius, double strength, double target);
RsStatus  rs_recompute_flow(RsWorld *);
RsStatus  rs_generate(RsWorld *, uint32_t seed, double settle_years);
RsStatus  rs_save(RsWorld *, const char *path, RsError *err);
RsStatus  rs_load(RsWorld *, const char *path, RsError *err);
RsStatus  rs_frame(RsWorld *, int32_t trigger, double now, uint32_t detail, RsFrame **out);
RsStatus  rs_frame_field(const RsFrame *, uint32_t field, RsSlice *out);   /* Zeiger, Länge, dtype */
void      rs_frame_release(RsFrame *);
RsStatus  rs_diagnostics(RsWorld *, RsDiag *out);
```

`rs_frame` wandelt `Double` nach `Float` noch auf dem Sim-Thread. Die Brücke fährt
`SimConfig.production`, `SimConfig.productionSettleYears` und `RenderContract.defaultSeed`,
genau wie `SimNode`, sonst entstünde eine andere Welt.

### 1.5 Fehlerfälle

| Fall | Verhalten |
| --- | --- |
| Bibliothek passt nicht zum Programm | `rs_abi_version` beim Start prüfen, Abbruch mit Klartext |
| Laden scheitert | Status plus Meldung. Die Welt bleibt unverändert (`testFailedLoadLeavesTheWorldUntouched`, `WorldSessionTests.swift:91`) |
| Spielstand hat anderes `n` oder `world` | wie Godot vorher mit `peekConfig` prüfen und ablehnen (`Main.gd:1783`) |
| Speichern scheitert, Platte voll | Status plus Meldung. Der alte Spielstand bleibt, weil `WorldSnapshot` schon atomar schreibt (`Sim/WorldSnapshot.swift:155`) |
| Swift-Trap (`precondition`, Überlauf) | Prozess endet. Nicht abfangbar. Vorschlag: Autosave alle 5 min in eine eigene Datei |
| Sim langsamer als der Takt | Takte fallen aus, Jahre sammeln sich bis zum Deckel 240 je Schritt (`Main.gd:1969`) |
| Feld-Worker langsamer als die Sim | Der Worker fordert das nächste volle Paket erst an, wenn er frei ist. Es staut sich nichts |
| Fehler im Feld-Worker | alter Detailstand bleibt, Meldung in der Diagnose |
| GPU-Gerät verloren | heute nur gezählt und gemeldet (`R/gpu.rs`). Spiel: Hinweis, Welt sichern, Renderer neu aufbauen |

## 2. Datenvertrag live

### 2.1 Zwei Pakete

- **Schnell**, jeder Sim-Takt und jeder Pinsel-Nachzug: `heights`, Jahr, Auslöser. 2,1 MB.
- **Voll**, auf Anforderung des Feld-Workers: alles, was die Tabellen als „voll" führen, aus einem
  einzigen Weltstand. Rund 37 MB bei n = 720.

Ein voller Stand darf nie gemischt sein. Bett, Wasserspiegel und Abfluss müssen aus demselben
Schritt stammen, sonst steht Wasser neben dem Gerinne. `RenderState.frame` drosselt Overlays auf
0,30 s (`Rend/RenderState.swift`, `overlayIntervalSeconds`) und liefert dazwischen `nil`. Das
volle Paket entsteht deshalb nur aus einem Frame, der Overlays enthält. `rs_frame` mit
`detail = 1` muss sie erzwingen können. Der Auslöser `.settled` täte das heute schon, umgeht aber
auch die weiche Wasserblende von 0,15. Das Rust-Bild nutzt davon nur den G-Kanal, `.settled` ist
hier also vertretbar **[Annahme, am Bild prüfen]**.

Schmutzige Bereiche überträgt die Brücke in keinem Fall. Im Zeitraffer ändert sich zu viel, und
37 MB je Sekunde sind auf dem Mac kein Engpass. Für den Pinsel genügt sein Kreis.

### 2.2 Frame-Felder

Größen für n = 720, also 518.400 Zellen: f32 = 2,07 MB, u8×4 = 2,07 MB, u8 = 0,52 MB.

| Feld | Woher live | Größe | Rate | Schmutzig | Leser in Rust |
| --- | --- | ---: | --- | --- | --- |
| `heights` | `WorldFrame.heights` (Double → f32) | 2,07 | schnell + voll | Zeitraffer: ganz. Pinsel: Kreis | Synthese, Gerinne, Wind, Relief, Raycast |
| `filled` | `WorldFrame.waterLevel` | 2,07 | voll | ganz | Gerinne, Synthese |
| `bands` | `WorldFrame.bands`, Reihenfolge wie `SimNode.packBands` | 32 B | voll | ganz | Pflanzen (`R/passes/vegetation/plants.rs:72`) |
| `water` | `frame.overlays.water` | 2,07 | voll | ganz | nur G-Kanal in den Synthese-Masken (`R/fields/synth.rs:431`) |
| `color` | `overlays.colors` | 2,07 | voll | ganz | Relief, Pflanzen, Wasser |
| `surface` | `overlays.surfaces` | 2,07 | voll | ganz | Synthese, Relief, Pflanzen |
| `cover` | `overlays.covers` | 2,07 | voll | ganz | Synthese, Relief, Pflanzen |
| `flow` | `overlays.flowDetail` | 0,52 | voll | ganz | Pflanzen |
| `protect` | `overlays.protectMask` | 0,52 | voll | ganz | Synthese-Masken (`synth.rs:430`) |
| `forest` | `overlays.forestMask` | 0,52 | voll | ganz | Relief, Pflanzen |
| `plume` | `overlays.plume` | 2,07 | voll | ganz | Wasser (`R/passes/water/mod.rs:95`) |
| `ribbon_{verts,colors,uvs,uv2s,flows,profile,indices,strip_starts}` | `WorldFrame.ribbons` | variabel | – | – | nur Vergleich: **streichen** |
| `corridor_{verts,normals,colors,uvs,uv2s,custom,indices}` | `RibbonMesh.corridor` | variabel | – | – | **streichen** |
| `spray` | `RiverSpray` | variabel | – | – | **streichen**, Rust hat eigene Quellen aus `scene::channel` |

Die Bänder werden in Swift trotzdem gebaut, weil `protect` und `forest` an ihrer Deckung hängen
(`Rend/RenderFrame.swift`, Kommentare an `protectMask` und `forestMask`). Der Aufwand steckt in den
31–37 ms je Frame auf dem M4 Max.

### 2.3 Felder aus Godot-Skripten und -Shadern

| Feld im Export | Heutige Quelle | Live |
| --- | --- | --- |
| `amplify_relief`, `amplify_maps` | Compute-Shader aus `TerrainAmplifier.gd` | **streichen**. Die eigene Synthese ersetzt sie, der Schalter `surface_godot` bleibt für Vergleiche mit Exporten |
| `air_params` | `Air.gd` | **streichen**, Rust hat eigene Atmosphäre |
| `manifest.world` | Export | aus `SimConfig` und `RenderContract` über die Brücke |
| `manifest.camera` | `Main.gd` | aus der Spielkamera. `Manifest` verlangt das Feld heute, der Live-Aufbau setzt es |
| `manifest.light` | `Lighting.gd` | Konstanten in Rust: Azimut −50°, Höhe 26°, Farbe und Energie (`game/scripts/Lighting.gd:20–29`) |
| `calibration` | `CalibrationRegistry` | nur `heightScale` und `defaultSeed` |
| `materials`, `meshes` | Export | **streichen** |
| `frame.scalars` (`trigger`, `year`, `water_blend`, `ribbons`) | Frame-Dictionary | `trigger` und `year` im Paket, die anderen beiden streichen |
| `frame.frames`, `key_from_frame`, `source`, `state`, `godot.png` | Protokoll des Exports | **streichen**, Weltnummer und Standnummer ersetzen sie |
| `world.rsworld` | Spielstand neben dem Export | entfällt, die Welt lebt in der Sitzung |

Nichts aus Godot muss für das Bild neu gebaut werden. Neu entsteht nur die Bedienung (§ 4).

### 2.4 Sim-Felder, die der Renderer liest

Alle kommen mit dem vollen Paket, alle ändern sich weltweit.

| Feld | Quelle in `Terrain` | Sichtbarkeit heute | Größe | Leser |
| --- | --- | --- | ---: | --- |
| `sim_area` | `area` | public, auch `session.flowArea` | 2,07 | Gerinne, Synthese, Wolken, Kamera |
| `sim_receiver` | `receiver` (i32) | public, auch `session.receivers` | 2,07 | Gerinne, Synthese, Kamera |
| `sim_barAge` | `barAge` | public | 2,07 | Aue, Relief, Pflanzen |
| `sim_rain` | `rain` | public | 2,07 | Wolken, Relief, Pflanzen |
| `sim_temperature` | `temperature` | public | 2,07 | Wolken |
| `sim_ice` | `ice` | public | 2,07 | Gerinne, Relief |
| `sim_veg` | `veg` | public | 2,07 | Wasserqualität, Relief, Pflanzen |
| `sim_vegClass` | `vegClass` (u8) | public | 0,52 | Wasserqualität |
| `sim_flowWeight` | `flowWeight` | public (`Sim/Terrain.swift:110`), der Export rechnet es auf einer Kopie nach | 2,07 | Wasserqualität |
| `sim_lithErodeK` | `lithErodeK` | internal (`Sim/Terrain.swift:121`) | 2,07 | Wasserqualität |
| `sim_riparian` | `riparian` | **private** (`Terrain.swift:211`) | 2,07 | Pflanzen |
| `sim_lithBed` | `lithBed` | **private** (`Terrain.swift:125`), fix je Seed | 2,07 | Synthese, Relief |
| `sim_lithProvince` | `lithProvince` | **private** (`Terrain.swift:128`), fix je Seed | 2,07 | Synthese, Relief |
| `sim_meander_{cell,discharge,strip_starts}` | `meander.channels` | public | klein | Aue, Gerinne |
| `sim_meander_width` | `MeanderState.beltWidthCells` (`Sim/Meander.swift:590`) | public | klein | Aue |
| `sim_oxbow_{cell,strip_starts,age}` | `meander` | public | klein | Aue, Altarme |

`lithBed` und `lithProvince` reisen nur bei neuer Weltnummer. Die `flowWeight`-Werte live und im
Export können sich unterscheiden: Der Export rechnet sie aus dem geladenen Stand nach, live
stammen sie aus dem letzten Schritt.

`sim_meander_world` liest nur die Kamerafahrt des Viewers (`V/path.rs:94`). Es ist
`grid_origin + cell · (i, j)` und braucht keine Übertragung.

### 2.5 Sim-Felder ohne Leser

Diese überträgt die Brücke nicht. Wer eines braucht, ergänzt eine Zeile in Brücke und Tabelle.

`sim_h` (gleich `heights`), `sim_waterLevel` (gleich `filled`), `sim_rock`, `sim_sed`,
`sim_upliftBase`, `sim_rainWeight`, `sim_lithHardness`, `sim_snow`, `sim_hf`, `sim_lakeBalance`,
`sim_saltCrust`, `sim_endorheicInflow`, `sim_endorheicBasin`, `sim_playaBed`, `sim_areaMFD`,
`sim_floodParent`, `sim_order`, `sim_isChannel`, `sim_streamMap`, `sim_streamRate`, `sim_disturb`,
`sim_regenPending`, `sim_underIce`, `sim_strahler`, `sim_meander_run`, `sim_meander_bend`,
`sim_meander_born`, `sim_oxbow_world`.

Zwei davon könnten später nützen. `sim_meander_born` gibt es nur live, im Spielstand fehlt es,
und es sagt, wo ein Arm neu einwächst. `sim_saltCrust` zeigt Playas, die der Rust-Renderer heute
nur über die Makrofarbe kennt.

### 2.6 Was in Swift fehlt

`WorldSession` gibt `Terrain` nicht heraus, und `WorldFrame` enthält kein Feld aus § 2.4. Nötig:

1. In `SimRender` ein Werttyp, Arbeitsname `RendererFields`, und
   `WorldSession.rendererFields()`, das wie jeder andere Zugriff auf einen laufenden Schritt wartet.
2. In `SimCore` Lesezugriff auf `lithErodeK`, `riparian`, `lithBed`, `lithProvince`. Swifts
   Zugriffsstufe `package` reicht, weil `SimRender` im selben Paket liegt. Nach außen wird nichts
   öffentlich.
3. Eine Möglichkeit, Overlays für das volle Paket zu erzwingen (§ 2.1).

Keiner der Punkte ändert die Physik. Abnahme: `simperf --hash` vorher und nachher gleich. Jede
Änderung unter `SimCore/Sources` ändert aber den Build-Stempel (`scripts/build-stamp.sh`), die
Godot-Extension ist danach neu zu bauen. Die drei Punkte gehören deshalb in einen einzigen Commit.

## 3. Aktualisierung im Zeitraffer

### 3.1 Was heute nicht geht

Der Renderer kennt keinen zweiten Weltstand:

- `Renderer` hält eine feste `Arc<Scene>` (`R/lib.rs:78`), es gibt keinen Weg, sie zu tauschen.
- `mark_fields_dirty` (`R/lib.rs:343`) rechnet nur dieselben Texturen neu. `world_dirty` schaltet
  dabei alle Scheiben ab: Synthese (`R/fields/height.rs:167`), Relief (`R/fields/relief/mod.rs:560`)
  und indirektes Licht (`R/fields/light/indirect.rs:84`) laufen dann in einem Bild.
- Die Felder von Gerinne, Aue und Wind entstehen einmal je Szene und kehren danach früh zurück
  (`R/fields/water.rs:35`, `aue.rs:23`, `wind.rs:177`).
- Ein neuer Stand verwirft das TAA-Vorbild (`R/lib.rs`, `render`, Variable `same`). Bei einem
  Stand je Sekunde flimmerte das Bild jede Sekunde.
- `HeightField::record` beginnt bei jedem neuen Eingang von vorn (`height.rs:154`). Kommt der
  nächste Stand, bevor die rund 37 Bilder einer verteilten Synthese vorbei sind, wird sie nie
  fertig. Deshalb fordert der Renderer Stände an, statt sie geschickt zu bekommen.

### 3.2 Kacheln helfen nicht

`research/entwurf-inkrementelle-synthese.md` fragt als Erstes, ob sich eine Synthese nur für
schmutzige Kacheln lohnt, und nennt ein Drittel als Grenze. Gemessen mit der Produktionswelt,
Seed 1337, 45 × 45 Kacheln, davon rund 1.150 mit Land:

| Abstand der Stände (Jahr 20.000) | Δy > 0,005 | Δy > 0,010 | Δy > 0,020 | Abfluss ±19 % |
| --- | ---: | ---: | ---: | ---: |
| 1 Takt bei 30 J./s (7,5 J.) | 41 % | 33 % | 21 % | 21 % |
| 4 Takte bei 30 J./s (30 J.) | 51 % | 45 % | 37 % | 34 % |
| 1 Takt bei 60 J./s (15 J.) | 39 % | 30 % | 20 % | 20 % |
| 4 Takte bei 60 J./s (60 J.) | 54 % | 46 % | 37 % | 31 % |

Δy in Welteinheiten, ein Texel der Höhe misst 0,027. Dazu käme noch der Rand je Kachel. Bei einem
Stand je Sekunde ist fast die halbe Karte und damit der größte Teil des Lands neu. Der Entwurf
nennt für diesen Fall selbst den besseren Weg, einen größeren Takt mit Überblendung. Kacheln
bleiben eine Option für den Pinsel, der nur einen Kreis berührt.

### 3.3 Schneller Weg: die Verschiebung

Zwischen zwei Detailständen soll das Gelände nicht stehen. Vorschlag:

```
gezeigte Höhe(x, z) = Detailhöhe_A(x, z) + V(x, z)
V = Sim-Höhe jetzt − Sim-Höhe, aus der A gerechnet ist
```

`V` ist eine Textur 720² R32F (2 MB), bilinear gelesen, je Takt neu geschrieben und über 0,25 s
geglättet. Alle Geländeleser holen die Höhe über `shaders/common/surface.wgsl`, die Datei nennt
sich selbst die eine sichtbare Fläche. Eine Stelle deckt also die meisten Leser ab. Ausnahmen, die
einzeln nachzuziehen sind:

- `surface_top` in `meadow.wgsl:122`, `place.wgsl:189`, `site.wgsl:36` und `hull.wgsl:13`,
- `height_minmax` in `cull.wgsl:242` und `common/light.wgsl:593` (Schranken um max |V| weiten),
- Wasserspiegel und Simulationsbett: beide um dasselbe `V` heben, dann bleibt die Wassertiefe gleich,
- bereits gesetzte Pflanzen und Blöcke: `V` im Vertex-Shader addieren.

Das trägt auch den Pinsel: Der Hügel wächst im nächsten Bild unter dem Mauszeiger, obwohl die
Synthese erst später nachkommt.

Grenzen, ehrlich benannt: Wo ein Fluss sein Bett verlegt, hebt `V` das alte Gerinne an, statt ein
neues zu zeigen. Das sieht man, bis B übernommen ist. An der Küste kann `V` Land unter den
Meeresspiegel drücken, bevor die Küstenfelder folgen. Ob das im Zeitraffer auffällt, ist offen
**[Annahme: bei 1 bis 2 s Abstand vertretbar]**. Das ist der erste Versuch in M2.

### 3.4 Langsamer Weg: Stand B rechnen, dann blenden

1. Der Feld-Worker ist frei und fordert ein volles Paket an.
2. Er rechnet auf der CPU: `Input`, Netz, Aue, Gerinne-Raster, Synthese-Vorbereitung, Wind.
3. Er schreibt die Ergebnisse in Staging-Puffer, die er selbst abgebildet hat. Der Hauptthread
   bekommt nur noch Kopierbefehle.
4. Der Renderer kopiert in Scheiben und rechnet auf der GPU B in Scheiben fertig.
5. Er blendet über 0,5 s von A nach B. Dabei geht `V` auf die Differenz zum Stand von B über,
   die gezeigte Grobform bleibt also gleich. Nur Feinheiten und Material wechseln.
6. A wird frei und dient dem nächsten Stand als Ziel.

Das Muster gibt es im Renderer schon: Das indirekte Licht hält drei Sätze, zwei gezeigte im
Überblenden und einen in Arbeit (`R/fields/light/indirect.rs:1–5`).

Bindungsgruppen halten Views fest. Der Umbau legt deshalb für A und B je eigene Texturen und
Bindungsgruppen an und tauscht nur, welche gebunden ist. Texturen neu zu registrieren hieße, alle
Pässe neu zu bauen.

Speicher für den zweiten Satz, gerechnet aus den Formaten:

| Feld | Format und Größe | MiB |
| --- | --- | ---: |
| `water_level` | Rg32F 4096² | 128 |
| `channel` | Rgba16F 4096² | 128 |
| `flow_velocity` | Rgba16F 2048² mit Mips | 43 |
| `water_quality` | Rgba8 2048² | 16 |
| `aue_time`, `aue_form`, `aue_chron` | Rgba32F 1440², Rgba16F 1440×2880, Rgba32F 4096×13 | 64 |
| `coast` | Rg32F 720² | 4 |
| `height` | R32F 4096² mit Mips | 85 |
| **Summe** | | **468** |

Dazu kommen Relief, `surface_top` und der Pflanzenpuffer (64 MiB). Auf 64 GB ist das egal, auf
einem Mac mit 8 GB nicht. Kleinere Stufen (`channel_res` 2048) gehören zu den Qualitätsstufen.

### 3.5 Je Subsystem

Kosten GPU M4 Max aus dem Auftrag, CPU von der VM (Anhang A).

| Subsystem | Bei neuem Stand nötig | Kosten heute | Weg |
| --- | --- | --- | --- |
| Gerinne `scene::channel` | alles, die Zentrumslinien wandern | **M4 Max 1,15 s**, VM 5,3–6,7 s. Auf der VM davon Aue-Vorarbeit `past` rund 1,8 s, Raster 2,0 s, Einsammeln und Mips rund 1 s, seriell | Worker. `past` nur einmal rechnen, `lobes` parallelisieren, Einsammeln parallel, Kacheln ohne Wasser überspringen |
| Aue `scene::floodplain` | alles | **M4 Max 1,01 s**, davon 0,67 s dasselbe `past` noch einmal. VM 3,2–3,9 s, davon 1,7–1,9 s | Worker. Ergebnis von `past` aus dem Gerinneschritt übernehmen |
| Synthese-Vorbereitung (`synth.rs:164–170`) | alles | CPU, ein Thread, M4 Max 0,13 s | Worker |
| Hochladen | rund 380 MiB aus Gerinne und Aue | M4 Max 41 ms am Stück | Staging im Worker, 16 MiB je Bild **[Annahme]** = 24 Bilder. Nur Kacheln mit Inhalt senken das |
| Höhen-Synthese | ganz | GPU rund 190 ms | Scheiben nach `synth_budget`: 24 Mio. Texelschritte je Bild, rund 37 Bilder zu 5 ms |
| Relief | Weltstufe und alle Fenster | GPU rund 53 ms | in B backen, Budget auch bei neuem Stand. Heute hebt `fresh` das Budget auf |
| Pflanzen | alle setzen | GPU rund 7 ms | in B setzen, im Blendfenster die alten schrumpfen und neue wachsen lassen. Der Ort hängt am Hash der Position, die meisten Pflanzen bleiben also stehen |
| Kronenfeld | folgt den Pflanzen | GPU rund 4,7 ms | ein Bild ohne andere Weltarbeit |
| Strömungssimulation | neues Bett, neue Kachelliste | GPU rund 1,8 s Einlauf über alle Kacheln | **nicht neu einlaufen**, Warmstart (§ 3.6) |
| Wind `wind_flow` | hängt an der Höhe | CPU, **ungemessen** | Worker, nur jeder vierte Stand. Der Wind reagiert auf Großformen |
| `wind_shelter` | hängt an Höhe und Kronen | GPU, **ungemessen** | mit B |
| Sonnenhöhe, Nebelbecken | hängen an der Höhe | GPU, im Auftrag nicht beziffert | mit B |
| Wolkendichte | Regen, Temperatur, Abfluss | schon über 8 Bilder verteilt | jeder vierte Stand |
| Wolkenform, Rauschen | hängt nicht an der Welt | 32 ms einmalig | nur beim Start |
| Indirektes Licht | hängt an allem | verteilt, `light_budget` 4 ms je Bild | wie heute, aber ohne „alles sofort" bei neuem Stand |
| TAA | – | Vorbild wird verworfen | behalten, solange nur geblendet wird. Verwerfen nur bei Neu und Laden |

### 3.6 Wasser: Warmstart

Der härteste Brocken auf der GPU. Heute entstehen Kachelliste und Puffer bei der Erzeugung in
fester Größe (`R/passes/water/sim.rs:63` ff.). Jede Änderung setzt alles zurück und rechnet
8 Sekunden Wasserzeit in Schritten von 1/180 s, also 1.440 Schritte über alle Kacheln
(`sim.rs:240–256`, `water_sim_warmup` in `water/mod.rs:47`).

Plan:

- Kachelvorrat mit fester Obergrenze und Freiliste, Schlüssel ist die Kachelposition.
- Kacheln, die es in A und B gibt, behalten Tiefe, Geschwindigkeit und Schaum. Das Bett wechselt
  gleitend über das Blendfenster, damit keine Welle entsteht.
- Neue Kacheln starten mit Solltiefe und Fließrichtung aus `channel` und `flow_velocity`. Nur sie
  laufen kurz ein.
- Kacheln außerhalb des Bilds rechnen schon heute nicht (`sim.rs`, `visible`).

Rückfall, wenn der Warmstart schwappt: Im Zeitraffer zeigt das Wasser nur die Geschwindigkeit aus
`flow_velocity`, die Simulation läuft erst bei Pause wieder an. Bei 60 Jahren je Sekunde ist eine
Welle in Echtzeit ohnehin nicht stimmig. Diese Fassung ist die billigere, sie sollte in M3 zuerst
stehen.

### 3.7 Budget und Reihenfolge je Bild

Das Bild kostet in `nah` schon 19,5 ms. 60 Bilder je Sekunde sind heute also auch im Stand nicht
erreicht. Ziel im Zeitraffer: Median ≤ 25 ms, p95 ≤ 33,3 ms. Das ist die Grenze, an der sich auch
Godots Messreihe misst (`docs/perf-measurements.md` § L).

Damit bleiben rund 5 ms GPU und 2 ms Hauptthread für Weltarbeit. Reihenfolge, Rest verfällt nicht,
sondern geht ins nächste Bild:

1. `V` hochladen (2 MB) und Wasserspiegel anpassen, immer.
2. Überblenden, falls B fertig ist.
3. Genau eine große Arbeit an B: Kopieren, dann Synthese, dann Relief, dann Pflanzen und Kronen.
4. Indirektes Licht mit dem, was übrig bleibt.

Rechnung für die GPU auf dem M4 Max: 190 + 53 + 7 + 4,7 ≈ 255 ms, dazu `surface_top` mit 6–8 ms
laut Entwurf. Bei 5 ms je Bild sind das 53 Bilder, mit dem Kopieren zusammen rund 77. Bei 25 ms je
Bild dauert ein Detailstand damit knapp 2 s. Der CPU-Teil läuft parallel dazu und muss ebenfalls
unter 2 s bleiben. Dann liegt das gezeigte Detail 2 bis 4 s hinter der Sim. Die Grobform liegt
dank `V` höchstens einen Takt zurück.

Bei Pause, Strichende und Sprungende darf B mehr bekommen, etwa 12 ms je Bild. Neu und Laden
zeigen einen Ladezustand und rechnen am Stück.

### 3.8 Härteste Brocken

1. **Gerinne und Aue auf der CPU.** Auf dem M4 Max 2,2 s (M0, Anhang A), auf der VM 8,5 bis 10 s.
   `past` läuft doppelt und kostet je 0,67 s; einmal gerechnet bleiben rechnerisch
   1,5 s. Die Rasterung muss nicht auf die GPU, ihre Kacheln brauchen nur 0,14 s.
2. **Wasser ohne Einlauf.** Kein Vorbild im Code, Stabilität ungewiss.
3. **Fluss wechselt sein Bett.** Eine Überblendung zeigt für 0,5 s zwei halbe Flüsse. Godot blendet
   seine Bänder über 1,0 s (`Main.gd:95`) und lässt Arme in Sim-Jahren einwachsen. Hier fehlt das.
4. **Relief und Pflanzen in B.** Beide sind auf einen Stand gebaut. Der zweite Satz kostet Umbau
   quer durch die Pässe, mehr als Rechenzeit.

## 4. Funktionsparität mit Godot

Aufwand: S bis ein Tag, M mehrere Tage, L mehr als eine Woche, jeweils für einen Menschen
geschätzt **[Annahme]**. „Brücke" = § 1.4, „Stand" = gezeigter Stand auf dem Hauptthread.

### 4.1 Werkzeuge

Quelle: `Main.gd:508–516` und `Sim/BrushTool.swift`.

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Anheben (1) | Modus 0, mit Shift Absenken | S | Brücke, Raycast |
| Absenken (2) | Modus 1, mit Shift Anheben | S | wie oben |
| Glätten (3) | Modus 2 | S | wie oben |
| Einebnen (4) | Modus 3, Ziel ist die Geländehöhe am Strichbeginn | S | Stand |
| Aufrauen (5) | Modus 4 | S | wie oben |
| Spitzhacke (6) | Modus 5, Einzelhiebe alle 1,5 Zellen, Stärke × 1,5, Radius höchstens `pickaxeMaxRadiusWorld`, Kuppel-Exponent 4 | M | Strichlogik |
| Radius | 3 bis 30, Schritt 1, Vorgabe 10, `[` und `]` je 2 | S | UI |
| Stärke | 0,25 bis 3,0, Schritt 0,05, Vorgabe 1. Je Bild × min(Δt, 0,05) × 60 | S | UI |
| Nachzug im Strich | alle 0,15 s Abfluss neu und Frame `stroke`, am Ende `settled` | S | Sim-Thread |
| Strich und Zeitraffer | während des Strichs beginnen keine Schritte | S | Sim-Thread |
| Sofort sichtbar | jedes Bild im Strich | M | § 3.3 |

### 4.2 Zeiger

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Raycast | auf der gezeigten Fläche, `Main.gd:2750–2783` | S | `Ground::trace` in `V/orbit.rs:123` liest heute nur die Sim-Höhe eines Exports |
| Raycast auf Detailhöhe | Godot rechnet die Relief-Verschiebung mit ein | M | grobe Rückgabe der Höhe von der GPU oder eine CPU-Näherung. Für M1 reicht die Sim-Höhe |
| Pinselkuppel | 5 Breitenkreise, 12 Meridiane, 96 Segmente, Höhe 0,5 · r · w(d), Abstand 0,08, sichtbar bei Pause oder im Strich | M | Linienpass nach Tonemapping |

### 4.3 Zeit

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Tempo | 10, 30, 60 J./s, Knopf schaltet reihum | S | Sim-Thread |
| Pause, Abspielen | Leertaste, merkt sich das letzte Tempo | S | – |
| Takt | alle 0,25 s, höchstens 240 Jahre je Schritt | S | – |
| Sprünge | +100, +1.000, +10.000, +100.000 in Stücken zu 2.000 J. | M | Fortschritt und Abbruch. Beides fehlt in Godot. 20.000 J. dauerten auf der VM 17–19 s, +100.000 also grob 90 s |
| Flüssiger Zeitraffer | siehe § 3 | L | M2, M3 |

### 4.4 Welt

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Neue Insel | Seed = (Seed · 16807 + 1) mod 2147483647, danach Abfluss und Frame | S | Brücke, Ladezustand |
| Seed-Anzeige | aktueller Seed | S | UI |
| Seed eingeben | gibt es in Godot nur über `RS_SEED` | S | Zusatz, gehört ins Neu-Menü |
| Speichern (F5) | eine Datei `welt.rsworld`. Gemessen 107,6 MB bei n = 720 | S | Sim-Thread, Nutzerordner |
| Laden (F9) | Geometrie prüfen, danach Pause, Fehlerdialog | S | Brücke |
| Godots Spielstand lesen | gleiches Format | S | Dateidialog oder fester Pfad |

### 4.5 Kamera

Quelle: `Main.gd:551–560`, `2077–2093`, `2536–2602`.

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Orbit | rechte Maustaste, 0,005 rad je Pixel, Neigung 0,15 bis 1,5 | S | `Orbit` in `V/orbit.rs` ist schon in Godots Maßen |
| Zoom | Mausrad ± 8, `+`/`−` ± 12, Wischen und Kneifen am Trackpad, Abstand 20 bis 4 × Weltbreite | S | winit |
| Schwenk | WASD, Tempo 0,4 × Abstand | S | – |
| F1 Diorama | Land zu 85 % im Bild, Neigung 0,62, Gier bleibt | M | `frame_land` übertragen |
| F2 Tal, F3 Nah | Abstand 30 und 22, Neigung 0,40 und 0,52, 12 und 4 Einheiten oberhalb der Mündung, Neigung steigt bis freie Sicht | M | `area`, `receiver`; `river_view`, `_clear_pitch` |
| Fahrt | 0,6 s | S | – |
| Schärfe auf Pinsel oder Ziel | Tilt-Shift | S | `Renderer::focus` gibt es |

### 4.6 Anzeigen, Qualität, Leerlauf

| Funktion | Verhalten | Aufwand | Braucht |
| --- | --- | :-: | --- |
| Jahr, Tempo, Status, Hinweiszeile | wie Godot | S | UI |
| Diagnose | Kennzahlen, Warnung zur Relief-Untergrenze, 1 Hz | S | `debugTerrainStats` |
| Δ-Karte mit Legende | Skala aus größtem Auf- und Abtrag, 0,005 bis 0,25 | M | `heightDifferenceBytes`, Textur im Geländepass |
| Referenz setzen | neuer Vergleichspunkt | S | `captureDebugReference` |
| Qualitätsstufen | Godot: `performance` 0,5, `balanced` 0,67, `quality` 1,0 je Achse, nur über `RS_QUALITY` | M | `render_scale` plus Voreinstellungen der Schalter, im Spiel wählbar |
| Leerlauf | nach 3 s ohne Eingabe kein Bild mehr, sonst höchstens 60 Bilder/s | M | siehe offene Frage 4: Wasser und Wolken bewegen sich hier ständig |
| Screenshot | `RS_SHOT` | S | `rr shot` gibt es |

Nicht übernommen werden die `RS_*`-Schalter der Bildstudien, die Compatibility-Darstellung und
`RS_EXPORT`. Der Rust-Renderer hat dafür eigene Schalter und `rr`.

## 5. App-Schale in Rust

### 5.1 Fenster und Eingabe

winit bleibt bei 0.30.13 (`Cargo.toml:12`). `V/view.rs` hat bereits Fenster, Oberfläche und
Größenwechsel. Das Spiel übernimmt `Screen` und ersetzt die freie Kamera durch `Orbit`.
winit 0.31 gibt es nur als Beta (Stand 2026-12-08), das bleibt außen vor.

Eingabe geht zuerst an die UI. Was sie nicht nimmt, geht an Werkzeug und Kamera, wie bei Godots
`_unhandled_input`.

### 5.2 UI: egui mit eigenem Zeichenpass

Geprüft am 2026-12-22 auf crates.io und im Hauptzweig von egui:

| Paket | Version | Verlangt | Bei uns |
| --- | --- | --- | --- |
| `egui` | 0.38.1 | Rust 1.95 | 1.100, passt |
| `egui-winit` | 0.38.1 | winit ^0.30.13 | 0.30.13, passt |
| `egui-wgpu` | 0.38.1 | **wgpu ^30.0** | 31.0.1, **passt nicht** |

Auch der Hauptzweig von egui steht noch auf wgpu 30. Drei Wege:

1. `egui` und `egui-winit` nehmen, den Zeichenpass selbst schreiben. egui liefert Dreiecke,
   Ausschnitte und eine Schriftatlas-Textur, der Pass ist geschätzt 300 Zeilen **[Annahme]**.
2. wgpu auf 30 zurücknehmen. Das ist ein Umbau am Renderer für ein Hilfspaket.
3. Auf `egui-wgpu` mit wgpu 31 warten. Kein Termin bekannt.

Empfehlung: Weg 1. Er hängt an keiner fremden Freigabe, und bei jedem wgpu-Update bleibt der
Renderer frei. Erscheint ein passendes `egui-wgpu`, ersetzt es den Pass.

### 5.3 Aufbau und Aussehen

Anordnung wie in Godot: oben links Titel, Jahr, Tempo und Werkzeuge, oben rechts Sprünge, unten
rechts Diagnose, Welt und Kamera, unten der Hinweistext. Werkzeuge stehen als Tabelle in
`crates/game`, neues Werkzeug gleich neue Zeile.

- Schrift: egui bringt eine mit. Umlaute und `Δ` sind beim ersten Bild zu prüfen.
- Icons: `game/scripts/UiIcon.gd` zeichnet sie als Linien. Das lässt sich mit eguis Painter
  nachzeichnen, Bilddateien braucht es nicht.
- Glasoptik mit Weichzeichner: erst einfarbig halbtransparent, der Weichzeichner kommt in M6 (S).
- Die UI wird nach Tonemapping und TAA in voller Auflösung gezeichnet, sonst schmiert Text.

## 6. Auslieferung

### 6.1 Was heute am Checkout hängt

| Was | Beleg | Im Bundle |
| --- | --- | --- |
| Shader, 988 KB | `R/lib.rs:32–36`, `RR_SHADERS` oder `CARGO_MANIFEST_DIR` | `Contents/Resources/shaders` |
| Material-Scans, zwei PNG, 51,7 MB | `R/fields/relief/scans.rs:32–36`, `RR_MATERIALS` | `Contents/Resources/materials` |
| Generator-Cache für Pflanzen und Steine | `R/passes/vegetation/library.rs:175–177`, keine Umgebungsvariable | `~/Library/Caches/<Kennung>/` |
| Kamerafahrten | `V/path.rs:319` | nicht nötig |
| Spielstände | neu | `~/Library/Application Support/<Kennung>/saves/` |

Eine Funktion `Paths` in `crates/renderer` löst das: Umgebungsvariable, sonst Ressourcen neben dem
Programm, sonst Checkout. Shader bleiben Dateien, damit das Neuladen mit `R` beim Entwickeln
weiter geht. Der Cache prüft selbst, ob er zu seinen Quellen passt (Kommentar an `cache_dir`),
muss aber mit nur lesbarem Bundle und leerem Nutzerordner zurechtkommen.

Wie lange der erste Start ohne Cache dauert, ist ungemessen. Dauert er mehr als ein paar
Sekunden, gehört der fertige Cache ins Bundle.

### 6.2 Mac-Bundle

```
River Sim.app/Contents/
  Info.plist
  MacOS/river-sim            Rust, @rpath → ../Frameworks
  Frameworks/libriversim.dylib
  Resources/shaders, materials, NOTICE, LICENSE
```

- Zuerst nur arm64. macOS 13 ist die Untergrenze aus `SimCore/Package.swift:6`. Ob der Renderer
  dort läuft, muss ein Gerät zeigen.
- Die Swift-Runtime ist Teil von macOS, das Bundle braucht sie nicht. `otool -L` prüft im
  Release-Lauf, dass keine Pfade aus Xcode oder dem Checkout übrig sind.
- `NOTICE` muss mit: `ErosionFilter.swift` steht unter MPL-2.0, die Synthese hat MIT-Anteile, die
  Scans sind CC0.
- Ein Skript `scripts/build-app.sh` baut erst Swift, dann Cargo, dann das Bundle. CI und Mensch
  rufen dasselbe Skript.

### 6.3 Release

Ein neuer Workflow `release.yml` mit `workflow_dispatch` und Eingabe der Version, Läufer
`macos-15` oder `macos-26` (arm64, laut `actions/runner-images`). Das Abbild `macos-26-arm64`
bringt Rust 1.100.1 mit. Schritte: Tests, `build-app.sh`, signieren, ZIP oder DMG, Prüfsumme,
Entwurf eines GitHub-Release. Freigeben tut ein Mensch. `contents: write` bekommt nur dieser
Workflow, Actions sind wie in `ci.yml` per SHA festgelegt.

Signatur ist eine Entscheidung des Eigners. Ad-hoc signiert (`codesign -s -`) startet die App,
nach dem Herunterladen verlangt macOS aber eine Freigabe von Hand in den Systemeinstellungen. Ohne
Hürde geht es nur mit Developer ID und Notarisierung, also mit bezahltem Entwicklerkonto.

### 6.4 Linux und Windows, nur Ausblick

Linux: Swift-Runtime mitliefern oder `-static-stdlib`, Vulkan statt Metal, bisher ungeprüft.
Windows: `SimCore` ist dort nie gebaut worden, DirectX 12 ebenso. Beide Ziele beginnen erst nach
einem stabilen Mac-Release.

## 7. Meilensteine

Messungen, wo nicht anders gesagt, auf dem M4 Max, maximiertes Fenster, Seed 1337, Ansicht `nah`.

| | Inhalt | Abnahme | Hängt an |
| --- | --- | --- | --- |
| **M0** Messen | Zeiten von `channel`, `floodplain`, Synthese-Vorbereitung, Wind und Upload auf dem M4 Max. Start ohne Cache | Tabelle in `LIVE_PLAN.md` ergänzt, je 5 Läufe, Median. Entscheidung, ob Gerinne auf der CPU bleibt. **Erledigt 2026-12-22** (Anhang A): es bleibt, sobald `past` nur einmal läuft | – |
| **M1** Spielbarer Schnitt | `simbridge`, `crates/sim`, `crates/game`. Welt aus Seed ohne Export, Orbit, Anheben, Zeitraffer 60 J./s, volle Neuberechnung je Stand | siehe unten | – |
| **M2** Flüssige Grobform | Verschiebung `V`, zwei Sätze Weltfelder, Feld-Worker, `past` nur einmal, TAA bleibt | Zeitraffer 60 J./s über 60 s: Bild Median ≤ 25 ms, p95 ≤ 33,3 ms, kein Bild > 100 ms. Pinsel im nächsten Bild sichtbar | M0, M1 |
| **M3** Flüssiges Detail | Relief, Pflanzen und Wasser im zweiten Satz, Überblenden, Wasser ohne Einlauf | Detailstand höchstens 4 s alt, Bildzeiten wie M2, kein sichtbarer Sprung im Video nach Urteil des Eigners | M2 |
| **M4** Alle Werkzeuge | sechs Werkzeuge, Kuppel, Radius, Stärke, Nachzug | gleiche Strichfolge über Brücke und direkt über `WorldSession` ergibt denselben Fingerabdruck | M1 |
| **M5** Welt und Zeit | Neu, Speichern, Laden, Sprünge mit Abbruch, Kamera F1–F3 | Speichern → Laden → 10 Schritte bitgleich. Hauptthread während aller Aktionen nie > 5 ms blockiert | M1 |
| **M6** Bedienung vollständig | egui-Panels, Diagnose, Δ-Karte, Qualitätsstufen, Leerlauf | jede Zeile aus § 4 abgehakt oder vom Eigner gestrichen | M1, M4, M5 |
| **M7** Release | Pfade, Bundle, `release.yml` | heruntergeladene App startet auf einem zweiten Mac ohne Checkout, Swift und Rust, 30 min Zeitraffer ohne Fehler | M1. Freigabe nach M6 |

### M1 im Einzelnen

Kleinster Schnitt, der die ganze Kette beweist:

1. Swift: § 2.6 als ein Commit, dann `simbridge`.
2. `Scene::from_parts` neben `Scene::load` (`S/lib.rs:148`): baut `Scene` aus Puffern im Speicher.
   `check_grid` läuft auch hier.
3. `crates/sim` mit Sim-Thread.
4. Neuer Stand heißt in M1: Feld-Worker rechnet Gerinne und Aue vor, der Renderer baut die Pässe
   neu wie bei `R`. Das ruckelt, und das ist in Ordnung.
5. Tasten statt UI: Leertaste, linke Maustaste, Jahr im Fenstertitel.

Abnahme M1:

- Start ohne Export-Ordner auf der Platte zeigt die Insel zu Seed 1337. Fingerabdruck der Welt
  gleich der über `WorldSession` direkt erzeugten.
- Kamera dreht während des Zeitraffers und während der Erzeugung weiter. Nur die Übernahme eines
  Stands darf das Bild anhalten. Diese Zeit wird gemessen und protokolliert, ein Grenzwert gilt
  erst ab M2.
- Zwei Screenshots im Abstand von 1.000 Sim-Jahren zeigen verschiedenes Gelände.
- Ein Strich Anheben ist nach der nächsten Übernahme zu sehen und bleibt nach 100 Jahren messbar.

### Was parallel laufen kann

- M0 sofort, unabhängig von allem.
- In M1: Swift-Seite und `Scene::from_parts` getrennt, sobald der C-Header steht.
- Nach M1: M2 (Renderer), M4 und M5 (Spiel) und der Pfad-Teil von M7. M2 und M3 fassen dieselben
  Dateien an und bleiben in einer Hand.
- egui-Pass und Panels von M6 lassen sich gegen einen festen Export bauen, ohne Brücke.

### Risiken

| Risiko | Folge | Gegenmittel |
| --- | --- | --- |
| Gerinne auf der CPU bleibt > 2 s | Detail hinkt weit nach | M0: 2,2 s, ohne doppeltes `past` rechnerisch 1,5 s. `past` teilen, dann `lobes` weiter parallelisieren |
| `V` sieht an wandernden Flüssen falsch aus | M2 verfehlt den Zweck | früher Versuch mit zwei Exporten derselben Welt, vor dem Umbau der Pässe |
| Warmstart des Wassers instabil | Schwappen bei jedem Stand | Rückfall aus § 3.6 |
| Zweiter Satz verdoppelt Speicher | kleine Macs lagern aus | Qualitätsstufe mit `channel_res` 2048, Speicher in der Diagnose zeigen |
| Bild kostet 19,5 ms schon im Stand | kein Spielraum | Zeitraffer darf `render_scale` senken. Messen, bevor M3 beginnt |
| Swift-Trap beendet das Spiel | Fortschritt verloren | Autosave, Dauerlauf in M7 |
| Zwei Oberflächen pflegen | Godot und Rust laufen auseinander | Eigner legt fest, ab wann Godot nur noch Referenz ist |

## 8. Tests und CI

### 8.1 Ohne GPU prüfbar

| Prüfung | Ort |
| --- | --- |
| Brücke gleich direkte `WorldSession`: 6 Schritte, Strich dazwischen, alle Felder bitgleich. Vorbild `WorldSessionTests.swift:222` | `simbridge`, XCTest |
| Dasselbe von Rust über die geladene Bibliothek und den Sim-Thread, Vergleich des Fingerabdrucks | `crates/sim` |
| Feldvertrag: Name, dtype, Länge jedes Felds in C-Header, Swift und Rust gleich | beide Seiten |
| `RendererFields` gegen `simexport` derselben Welt, `flowWeight` ausgenommen (§ 2.4) | `simbridge`, XCTest |
| Fehlerwege: kaputte Datei, falsche Größe, unendliche Pinselwerte | `simbridge` |
| Speicher: 1.000 Pakete holen und freigeben, keine lebenden Pakete übrig | `simbridge` |
| Sim-Thread: Reihenfolge der Befehle, Abbruch eines Sprungs, Ende während eines Schritts | `crates/sim` mit Attrappe |
| Feld-Worker: geteiltes `past` gleich doppelt gerechnetes, 1 Thread gleich 16 Threads | `crates/scene` |
| Strichlogik, Tempo, Kamera-Presets gegen Zahlen aus Godot | `crates/game` |
| Alle Shader durch naga | gibt es, `tests/shaders.rs` |

### 8.2 Mit GPU

`R/../tests/gpu.rs` läuft mit `RR_GPU_TESTS=1`. Dazu kommen:

- Stand A → B in Scheiben ergibt dieselben Felder wie ein frisch gebauter Renderer mit B. Vorbild
  `sliced_synthesis_equals_the_whole` (`tests/gpu.rs:721`).
- `V = 0` ändert kein Pixel.
- Wasserbilanz nach Warmstart, Vorbild `simulated_water_is_balanced_and_flows_downstream` (`:1225`).
- Zeitraffer-Messung als `rr bench`-Betrieb, der eine aufgezeichnete Folge von Ständen abspielt.

### 8.3 Was `ci.yml` zusätzlich braucht

Heute gibt es zwei Jobs, `test` und `godot-contract`, beide auf `ubuntu-22.04`. Weder Rust noch
`simexport` laufen dort. Dazu:

1. **`renderer`** auf `ubuntu-22.04`: Rust fest auf 1.100, `cargo fmt --check`, `cargo clippy`,
   `cargo test --release` ohne GPU, Cache nach `Cargo.lock`. Ohne Swift, ab sofort möglich.
2. **`bridge`** auf `ubuntu-22.04`: Swift über die vorhandene Composite-Action
   `.github/actions/swift-toolchain`, `swift test` für `simbridge` und `simexport`, dann
   `cargo test -p sim` gegen die gebaute Bibliothek. Prüft die ABI auf Linux.
3. **`mac-app`** auf einem macOS-Läufer: `build-app.sh` ohne Release. Bei Pull Requests nur, wenn
   sich Brücke, App oder Skript ändern, sonst täglich.

GPU-Tests laufen vorerst lokal auf dem Referenz-Mac. Ob llvmpipe in CI für diesen Renderer taugt,
ist offen: Er verlangt filterbare R32F-Texturen und 4096²-Compute. Ein Versuch mit der
Synth-Szene gehört in M6, er darf nicht Pflicht sein, bevor die Laufzeit bekannt ist.

Laufzeiten der drei Jobs sind unbekannt. Sie kommen nach dem ersten Lauf in `docs/ci-measurements.md`.

### 8.4 Was von Godot bleibt

- Godot bleibt bis zum Ende von M6 die spielbare Fassung. `godot-contract` bleibt Pflicht, solange
  sie ausgeliefert oder als Referenz genutzt wird.
- `SceneExport.gd` und `simexport` bleiben: feste Exporte sind die Grundlage für Bildvergleiche
  und GPU-Tests.
- `SimRender` bleibt vollständig, auch die Bänder.
- Als Referenz für die Bedienung dienen Zahlen aus `Main.gd`, nicht Bilder.

## 9. Offene Fragen an den Eigner

1. **Zielgeräte.** Nur M-Max-Klasse, oder auch ein MacBook Air mit 8 bis 16 GB? Davon hängen
   Speicherplan und Qualitätsstufen ab.
2. **Signatur.** Gibt es ein Apple-Entwicklerkonto für Developer ID und Notarisierung? Sonst
   müssen Nutzer die App von Hand freigeben.
3. **Verzögerung im Detail.** Ist es in Ordnung, wenn Feinheiten im Zeitraffer 2 bis 4 s
   nachlaufen, solange die Grobform sofort folgt? Und darf das Wasser im Zeitraffer vereinfacht
   fließen?
4. **Leerlauf.** Godot friert das Bild nach 3 s ein. Hier bewegen sich Wasser, Wind und Wolken.
   Weiterlaufen mit weniger Bildern, oder einfrieren?
5. **Rolle von Godot.** Ab welchem Meilenstein gilt die Rust-Fassung als das Spiel, und wird die
   Godot-Fassung danach entfernt oder als Referenz gepflegt?
6. **Ort und Name.** Bleibt das Spiel unter `experiments/`, und wie heißen App und Bundle-Kennung?

## Anhang A: Messungen für diesen Plan

Linux-VM, x86-64, 4 Kerne, 7 GB RAM, Swift 6.3.3 und Rust in Docker (`rust:1-slim-bookworm`),
Release, 2026-12-22. Produktions-Config, n = 720, Seed 1337, Einlauf 3.000 Jahre. Die
Messprogramme sind nicht eingecheckt. Andere Prozesse liefen mit, die Zeiten streuen.

**Schmutzige Kacheln** (16 × 16 Zellen, 2.025 gesamt). Schmutzig: mindestens eine Zelle über der
Schwelle, Δy in Welteinheiten, Meer mitgezählt. Abfluss: Landzellen mit mehr als 48 Zellen
Einzugsgebiet und |log₂-Änderung| > 0,25.

| Stand | Schritt | Δy > 0,002 | > 0,005 | > 0,010 | > 0,020 | > 0,050 | Abfluss |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| nach Einlauf | 1 × 2,5 J. | 42 % | 36 % | 31 % | 21 % | 9 % | 43 % |
| nach Einlauf | 4 × 2,5 J. | 50 % | 45 % | 41 % | 35 % | 23 % | 44 % |
| nach Einlauf | 1 × 15 J. | 49 % | 40 % | 32 % | 22 % | 9 % | 18 % |
| nach Einlauf | 4 × 15 J. | 63 % | 54 % | 46 % | 38 % | 24 % | 30 % |
| 20.000 J. | 1 × 2,5 J. | 44 % | 37 % | 30 % | 18 % | 6 % | 41 % |
| 20.000 J. | 4 × 2,5 J. | 52 % | 47 % | 42 % | 35 % | 19 % | 42 % |
| 20.000 J. | 1 × 15 J. | 49 % | 39 % | 30 % | 20 % | 9 % | 20 % |
| 20.000 J. | 4 × 15 J. | 64 % | 54 % | 46 % | 37 % | 23 % | 31 % |

**Sim**: Erzeugung samt Einlauf 18,4 und 25,2 s (zwei Läufe). 20 Schritte zu 1.000 J. 16,6 und
18,8 s. Ein Zeitrafferschritt 99–127 ms (nach Einlauf) und 149–280 ms (20.000 J., Rechner stärker
belegt). Frame mit Overlays 163–495 ms.

**Spielstand**: 107,6 MB.

**`scene`** auf dem Stand 20.000 J., Vorgabe-Parameter, je 4 Läufe ohne Zeitmarken:

| | Läufe (ms) |
| --- | --- |
| `channel::fields` | 6651, 5757, 6052, 5768 |
| `floodplain::fields` | 3446, 3571, 3504, 3894 |

Zerlegung in einem Lauf mit Zeitmarken: `lobes::lobes` in `floodplain/mod.rs` (`past`) rund
1,6 s, und zwar einmal in jedem der beiden Aufrufe. Die Kachelrasterung in `channel/raster.rs`
rund 2,0 s auf 4 Threads, danach rund 1 s seriell.

**Auf der VM nicht gemessen**: alles auf der GPU, `Synth::new`, `wind_flow`, Upload, Erzeugung
des Pflanzen- und Steincaches.

### M0 auf dem M4 Max

2026-12-22, Commit `402d6786`, Release, 16 Threads, Netzteil, kein anderer schwerer Job. Export
`1337-nah` (Seed 1337, Jahr 20.000, n = 720), Vorgabe-Parameter. Je 5 Läufe hintereinander in einem
Prozess, Median. Die Zeitmarken waren ein Patch nur für die Messung und sind nicht eingecheckt.

| Je Weltstand | Median (ms) | Läufe (ms) |
| --- | ---: | --- |
| `channel::fields` | 1155 | 1168, 1154, 1157, 1135, 1145 |
| `floodplain::fields` | 1006 | 1011, 1004, 1006, 1000, 1010 |
| Synthese-Vorbereitung (CPU-Teil von `Synth::new`) | 130 | 130, 130, 130, 129, 129 |
| `wind_flow` | 11 | 11, 11, 11, 11, 11 |
| Hochladen Gerinne | 34 | 35, 33, 37, 34, 33 |
| Hochladen Aue | 7 | 8, 7, 6, 7, 6 |
| Hochladen der 17 Rohfelder des Exports | 14 | 26, 14, 15, 14, 14 |

Hochladen heißt: Texturen anlegen, füllen und warten, bis die GPU fertig ist.

| Anteil | Median (ms) | |
| --- | ---: | --- |
| `channel`: Netz und Stationen | 50 | ein Thread |
| `channel`: Altarme (`visible_arms`, darin `past`) | 673 | teils parallel |
| `channel`: Raster, Kacheln | 144 | parallel |
| `channel`: Raster, Einsammeln, Küste, Mips | 235 | ein Thread |
| `floodplain`: `past` | 667 | teils parallel, dieselbe Rechnung noch einmal |
| in jedem `past`: `lobes::lobes` | 488 | nutzt schon `par_map`, der Rest läuft auf einem Thread |

Zusammen sind das 2,30 s CPU und rund 55 ms Hochladen je Weltstand. In frischen Prozessen (5 Starts)
lagen `channel` bei 1224 und `floodplain` bei 1043 ms.

**Folgerung.** Das Ziel unter 2 s ist heute knapp verfehlt. Fällt das zweite `past` weg, bleiben
rechnerisch 1,63 s, das Gerinne bleibt also auf der CPU. Danach lohnen `lobes` (488 ms)
und das Einsammeln (235 ms) mehr als die Kacheln der Rasterung. Gemessen ist das ohne Last: Neben Sim-Thread und laufendem Bild wird es länger.

**Start** (`rr shot`, 1728 × 1052, bis zum fertigen Bild, 5 Läufe, Median):

| | mit Cache | ohne Cache |
| --- | ---: | ---: |
| ganzer Prozess | 6,6 s | 9,4 s |
| Baum-Bibliothek `flora` | 16 ms | 296 ms |
| Fels-Bibliothek `lithos` | 4 ms | 2538 ms |

Shader- und Pipeline-Caches von macOS waren in beiden Fällen warm.
