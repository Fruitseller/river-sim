# Recherche: Fluss-Rendering

Stand 2026-12-05. Literaturrecherche mit DeepSeek V4.1 Flash, Godot-Grenzen in der
4.7-Doku nachgelesen und in Godot 4.7.2 nachgemessen (§ 1). Die Vorschläge in § 5 hängen
fast alle an Issue #249 (Bett ins gezeigte Gelände schneiden, eine Wasserfläche): wer
die Wasser-Shader vorher anfasst, baut auf einem Aufbau, den #249 ersetzt.

Prüfstand: § 1 ist in der Doku nachgelesen und nachgemessen. §§ 2–4 stammen aus der
DeepSeek-Recherche; die Links sind die dort genannten Quellen, inhaltlich nachgelesen
wurden sie nicht. Einzelzahlen ohne Gegenprüfung sind gestrichen.

## 1. Godot-Grenzen, geprüft

Doku: docs.godotengine.org/en/4.7. Messung: Wegwerf-Szene in Godot 4.7.2.stable
(Apple M4 Max, Forward+ und Compatibility), SubViewport 256×256, MSAA aus, linearer
Tonemapper, keine Render-Skalierung. Depth/Screen: Kamera im Ursprung (FOV 60°), opake
blaue Wand bei z = −10, das Testobjekt (je Transparenz-Modus, unshaded, rot) bei z = −5
nur in der linken Bildhälfte, davor bei z = −1 ein Prüf-Quad, das `hint_depth_texture`
linearisiert bzw. `hint_screen_texture` ausgibt; gewertet wird links gegen rechts. SSR:
Kamera bei (0; 1,5; 4) mit Blick auf (0; 0,5; −2), Boden metallisch mit Rauheit 0, helle
unshaded Fläche 6 × 2 bei z = −5, `ssr_max_steps` 128, Mittel von R + G + B im unteren
Bilddrittel. Die SSR-Zahlen sind nur untereinander vergleichbar (die Normierung teilt
durch eine um 0,8 % zu kleine Pixelzahl). Es ist eine logische Prüfung (liegt das Objekt
im Puffer oder nicht), deshalb genügt das kleine Viewport. Die Szene liegt nicht auf
`main`, nur im Verlauf von PR #288:
[`docs/data/godot-render-limits/` @ 564b2fe](https://github.com/Fruitseller/river-sim/tree/564b2fe6c8cc5f193e0f12f545e4368cc6ac24ab/docs/data/godot-render-limits).

| Aussage | Doku 4.7 | Messung 4.7.2 | Urteil |
| --- | --- | --- | --- |
| Transparente Materialien fehlen in `hint_depth_texture` und `hint_screen_texture` | [spatial_shader](https://docs.godotengine.org/en/4.7/tutorials/shaders/shader_reference/spatial_shader.html): „cannot … appear in `hint_screen_texture` and `hint_depth_texture`" | Alpha-Blend fehlt, auch mit `depth_draw_always` oder Depth-Prepass, in beiden Renderern. Alpha-Scissor und Alpha-Hash sind enthalten. | stimmt für Alpha-Blend |
| Refraktion sieht keine transparenten Flächen dahinter | [screen-reading_shaders](https://docs.godotengine.org/en/4.7/tutorials/shaders/screen-reading_shaders.html): Kopie nach dem Opak-Pass | wie oben | stimmt |
| Kein SSR auf transparenten Materialien | [environment_and_post_processing](https://docs.godotengine.org/en/4.7/tutorials/3d/environment_and_post_processing.html), [3d_rendering_limitations](https://docs.godotengine.org/en/4.7/tutorials/3d/3d_rendering_limitations.html) | Spiegelhelligkeit: opak 0,055, Alpha-Blend 0,000, Depth-Prepass 0,000, **Alpha-Hash 0,053**, Scissor 0,055 | stimmt für Alpha-Blend; mit Alpha-Hash bekommt eine teiltransparente Fläche SSR (gedithert, braucht zeitliche Glättung) |
| Keine Tessellation | nur `vertex`/`fragment`/`light`; Proposal [#5995](https://github.com/godotengine/godot-proposals/issues/5995) offen | – | stimmt. Die Folgerung „kein Displacement" ist falsch: Vertex-Displacement auf dichtem Mesh geht (`terrain.gdshader`, `VERTEX.y`), ebenso per Compute erzeugte Geometrie (`ForestTrees.gd`) |
| Depth-/Screen-Texture in Compatibility | [renderers](https://docs.godotengine.org/en/4.7/tutorials/rendering/renderers.html): unterstützt; Normal-Roughness nur Forward+ | funktioniert; NDC-z dort `d * 2 − 1` statt `d` | stimmt |

**Folge für den heutigen Aufbau:** Das Band schreibt keine Tiefe (`water.gdshader`,
`depth_draw_never`), der trockene Korridor schreibt die Tiefe des Deckels
(`corridor_common.gdshaderinc`, `corridor_clip_ref`), das nasse Bett gar keine. Die
Wassertiefe muss bis #249 aus dem Querprofil kommen (`ribbon_profile`).
Auch Refraktion über `hint_screen_texture` sieht das Bett heute nicht: alle
Korridor-Shader (`corridor`, `corridor_wet`, `corridor_outgoing`) schreiben `ALPHA`
(`corridor.gdshaderinc`) und laufen damit in der
Alpha-Blend-Pipeline, die in § 1 in keiner der beiden Kopien steht. Die Deckel-Tiefe des
trockenen Korridors landet im Tiefenpuffer, aber nicht in `hint_depth_texture`. Unter dem
Band zeigen beide Texturen also das Gelände. Für Refraktion oder Weglänge müsste das Bett
auf opak oder Alpha-Scissor/-Hash umgestellt werden; mit #249 entfällt die Frage.

## 2. Wasseroberfläche in Spielen

- **Flow Maps** (Vlachos, SIGGRAPH 2010, [Folien](https://cdn.akamai.steamstatic.com/apps/valve/2010/siggraph2010_vlachos_waterflow.pdf)):
  Normal-Map entlang eines Richtungsfelds verzerren, zwei Phasen mit halbem Versatz,
  Rauschen gegen gleichzeitiges Pulsieren, Stärke nach Geschwindigkeit. Der Band-Shader
  macht das schon. Offen: Ableitungs- statt
  Normal-Maps beim Mischen der Phasen und ein Sprung-Versatz je Phase gegen Wiederholung
  auf langen Läufen ([Catlike Coding](https://catlikecoding.com/unity/tutorials/flow/texture-distortion/)).
- **Flüsse brauchen keine Wellen-Geometrie.** Unreal gibt Flüssen bewusst keine
  Wellen-Parameter, das Detail liegt im Fragment
  ([Epic Water Meshing](https://dev.epicgames.com/documentation/en-us/unreal-engine/water-meshing-system-and-surface-rendering-in-unreal-engine)).
- **Wasser als Medium:** Absorption und Streuung je RGB-Kanal über die Weglänge, Rot
  verschwindet zuerst ([Epic Single Layer Water](https://dev.epicgames.com/documentation/en-us/unreal-engine/single-layer-water-shading-model-in-unreal-engine)).
  Sediment heißt mehr Streuung und gelb-braune Absorption. Heute ist bei uns das Meer
  trüb (Sedimentfahnen), der Fluss eher klar; in der Natur meist umgekehrt.
- **Schaum** (LightSpeed Photon, GDC 2023, Mao & Wu, [Vault](https://gdcvault.com/play/1028829/Advanced-Graphics-Summit-Open-World),
  [Interview](https://80.lv/articles/developing-a-next-gen-water-rendering-solution-for-games/)):
  entsteht aus Geschwindigkeitsdifferenz und steilem Wasserspiegel, wird dann diffundiert
  und mit der Strömung verschoben. So bleibt er hinter Hindernissen liegen, statt neu
  gewürfelt zu werden.
- **Wasserfälle:** Ein Höhenfeld hat je Zelle einen Wert und kann keinen fallenden
  Wasserschleier darstellen. Photon setzt dort ein Partikelsystem auf (Kante aus
  Höhendifferenz und Pegel, Partikelzahl aus dem Durchfluss).
- **LOD:** Unreal und Photon morphen zwischen Mesh-Stufen (Quadtree bzw. CDLOD), das
  Godot-Addon Waterways ([GitHub](https://github.com/Arnklit/Waterways)) spart nur
  Textur-Abfragen in der Ferne.
- **Kaustiken** sind in Spielen projizierte, animierte Muster, skaliert mit der Tiefe;
  Unreal nennt seinen Term ausdrücklich „nur visuell".

## 3. Grafik-Forschung zu Flüssen und Gelände

- Génevaux et al. 2013 ([HAL](https://hal.science/hal-01339224)): erst Flussnetz, dann Gelände.
- Cordonnier et al. 2016 ([HAL](https://inria.hal.science/hal-01262376)): Hebung plus
  Stream-Power bis zum Fließgleichgewicht, dieselbe Grundstruktur wie `applyUplift` → Erosion.
- Cordonnier et al. 2017 ([HAL](https://inria.hal.science/hal-01518967)): Rückkopplung
  Vegetation ↔ Erosion.
- Peytavie et al. 2019, „Procedural Riverscapes" ([CGF](https://onlinelibrary.wiley.com/doi/10.1111/cgf.13814)):
  Flussbett-Geometrie und Strömung aus dem Gelände, Vorbild für Bett/Böschung/Kiesbank.
- Schott et al. 2023/2024 ([Code](https://github.com/H-Schott/StreamPowerErosion),
  [Amplification](https://research.adobe.com/publication/terrain-amplification-using-multi-scale-erosion/)):
  Grundlage der Gelände-Verfeinerung (#238), nur Darstellung.
- Paris et al. 2023 ([doi:10.1145/3618350](https://doi.org/10.1145/3618350)): Mäander als
  Migrationsgleichung mit Cutoffs und Avulsion, gegen Sinuosität und Wellenlänge geprüft.

## 4. Wasser-Simulation in Spielen

- Virtuelle Rohre (Mei et al. 2007, [HAL](https://inria.hal.science/inria-00402079)):
  Höhenfeld, Durchfluss zwischen Nachbarzellen; Basis von Timberborn
  ([Deep Dive](https://gamedeveloper.com/design/deep-dive-timberborn-s-water-mechanics):
  2D-Sim, Strömung als Textur auf flacher Oberfläche).
- Cities: Skylines 2 rechnet laut Modding-Doku auf der GPU und liest für das Spiel zurück
  (sekundär, keine offizielle Quelle). Für uns kein Vorbild: Sim-Zustand bleibt auf der CPU
  (`docs/web-tech-refactor-evaluation.md` §5).
- From Dust (SIGGRAPH 2011): Wasser und Gelände auf CPU-SIMD; nur der Abstract geprüft.

## 5. Vorschläge

| Vorschlag | Aufwand | Abhängigkeit |
| --- | --- | --- |
| Wassertiefe als Medium: Absorption aus der Tiefe, Refraktion, Kaustiken auf dem Bett | klein–mittel | nach #249 (Tiefe kommt dann aus dem eingetieften Gelände) |
| Sediment-Trübung im Fluss, Übergabe an die Sedimentfahne | klein–mittel | nach #249 B (eine Wasserfläche) |
| Schaum als verschobenes Dichtefeld in `SimRender` | mittel | nach #249 |
| Gischt-Partikel an Stufen und Kaskaden | mittel | weitgehend unabhängig |
| Flow-Map für die Raster-Zubringer aus D8/MFD | klein–mittel | nach #249 B |
| Nasse Ufer mit Gedächtnis in Sim-Jahren | klein | nach #249 A |
| SSR für das Band über Alpha-Hash plus zeitliche Glättung, Studie | klein | Studie unabhängig, Umsetzung nach #249 |
| Band-LOD (Shader zuerst, Mesh nur bei gemessenem Bedarf) | mittel–groß | nach #249, nur mit Messung |

Verworfen: Wasser-Simulation auf der GPU als Sim-Ersatz (Determinismus), Tessellation
(gibt es nicht), SSR auf dem alpha-geblendeten Band (geht nicht, s. § 1).
