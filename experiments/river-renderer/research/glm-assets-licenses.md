# Frei lizenzierte Bausteine für den Landschafts-Renderer (Rust + wgpu + WGSL)

Geprüfte Liste; alle Lizenzen am **2026-12-21 direkt an der Quelle** verifiziert
(Lizenzseiten per HTTP, Website-APIs von ambientCG/Poly Haven/Sketchfab/crates.io bzw.
LICENSE-Dateien der Repositories). Projektregel: nur CC0, MIT, Apache-2.0, BSD, MPL-2.0
(dateiweise); **kein** CC-BY, GPL/AGPL, zahlungspflichtige Quellen, Custom-Lizenzen mit
Weitergabe-Verbot. Nicht an der Quelle Verifiziertes ist ausdrücklich gekennzeichnet.

## Lizenzstatus der Quellen

| Quelle | Lizenz (an der Quelle geprüft) | Lizenz-URL | Bewertung für 0BSD-Repo |
| --- | --- | --- | --- |
| ambientCG | CC0 1.0 („include the raw files in your project, e.g. a video game") | https://ambientcg.com/license | uneingeschränkt |
| Poly Haven | CC0 1.0, no attribution required | https://polyhaven.com/license | uneingeschränkt |
| cgbookcase | CC0 1.0 | https://cgbookcase.com/textures (Abschnitt „License") | uneingeschränkt |
| 3dtextures.me | CC0 („All textures on this site are licensed as CC0") | https://3dtextures.me/about/ | uneingeschränkt |
| ShareTextures | CC0 („copyright-free… commercial projects too") | https://www.sharetextures.com/ | uneingeschränkt |
| Kenney | CC0 | https://kenney.nl/assets/nature-kit | uneingeschränkt |
| Poly Pizza | CC0 je Modell („Public Domain (CC0)") | https://poly.pizza/ (z. B. https://poly.pizza/m/79gmlLnweB) | uneingeschränkt |
| OpenGameArt | je Asset einzeln prüfen | https://opengameart.org/ | hier nur CC0-Assets nutzen |
| Sketchfab | Filter/API `license=cc0` | https://api.sketchfab.com/v3/search?license=cc0&downloadable=true | nur CC0-Treffer |
| **Quaternius** | **Nicht mehr CC0**: „Quaternius Asset License" v1.0 (Stand 2026-08-28) — kommerziell ok, aber Weitergabe der Assets „as standalone asset, asset pack… whether for free" verboten | https://quaternius.com/license.html | **gesperrt** fürs Repo; alte Kopien auf poly.pizza laufen dort als CC0 |
| **Quixel Megascans (Fab)** | „Fab Standard License": Nutzung mit **jedem** Werkzeug erlaubt („not limited to Unreal Engine"), aber keine Standalone-Weitergabe, Endnutzer müssen am Extrahieren gehindert werden | https://www.fab.com/eula | **gesperrt** fürs öffentliche Repo; die alte Aussage „nur Unreal" ist damit **widerlegt**, bleibt aber ungeeignet |
| FreePBR | kostenloser Download nur nicht-kommerziell; kommerziell $19/$39 | https://freepbr.com/about/ | ausgeschlossen |

## 1. PBR-Materialscans (Albedo/Normal/Roughness/Height/AO)

ambientCG-Assets: 1K–8K, JPG+PNG (per API geprüft); Poly Haven: 1K–8K PNG; beide CC0.
Schon im `game/assets/materials/MANIFEST.md`: dark_rock_02, Rock030, Rocks006,
ganges_river_pebbles, aerial_beach_02, aerial_rocks_02/04, aerial_grass_rock,
marble_cliff_05, snow_field_aerial.

| Material | Kandidat(en) | Auflösung/Format | Eignung |
| --- | --- | --- | --- |
| Fels, Granit | ambientCG Granite001A (https://ambientcg.com/a/Granite001A) — Achtung: glatte Platte; Poly Haven dark_rock_02 (MANIFEST) | 1K–8K PNG | Granit als Makrofarbe, nicht als Klippe |
| Fels, Kalkstein | Poly Haven marble_cliff_01…06 (https://polyhaven.com/a/marble_cliff_05, 20 m, im MANIFEST) | 2K–8K | Klippe mit Displacement, Kalk-Marmor |
| Fels, Schiefer | ambientCG Gravel040 (https://ambientcg.com/a/Gravel040, Schieferkies); natürlicher Schieferfels-Scan **nicht verifiziert** | 1K–8K | nur Kies |
| Geschichteter Sandstein | ambientCG Rock063 (https://ambientcg.com/a/Rock063, „layered, cracked, eroded"); Poly Haven sandstone_cracks (https://polyhaven.com/a/sandstone_cracks), large_sandstone_blocks, mossy_sandstone, old_sandstone_02 | 1K–8K | Bänke/Schichtung |
| Klippe/Wand | ambientCG Rock051/050/052/053/057/058/060 (https://ambientcg.com/a/Rock051); Poly Haven cliff_side (https://polyhaven.com/a/cliff_side) | 1K–8K | Felswände, Klüfte |
| Schutt/Geröll | ambientCG Rocks022 (kleine Steine, https://ambientcg.com/a/Rocks022), Rocks006 (MANIFEST), Rock020 („wet, flat", https://ambientcg.com/a/Rock020) | 1K–8K | Schutthalden; Rock020 für nassen Fels |
| Flusskies, Korngrößen | Poly Haven large_pebbles (https://polyhaven.com/a/large_pebbles), clean_pebbles, floor_pebbles_01, multicolored_pebble_floor, dry_river_pebbles, river_small_rocks, pebble_ground_01; ambientCG Ground021 (https://ambientcg.com/a/Ground021, „river bed pebbles"), Gravel022 | 1K–8K | mehrere Korngrößen |
| Nasser Kies | **kein CC0-Scan verifiziert** — Empfehlung: Kies-Scan + Roughness senken/Albedo dunkeln; Vorlage nasser Oberfläche: ambientCG Rock020 | — | Material-Trick |
| Sand, Strand | Poly Haven coast_sand_01…05 (https://polyhaven.com/a/coast_sand_01), damp_beach_sand (feucht!), aerial_beach_02 (MANIFEST) | 1K–8K | trocken + feucht |
| Sand, Fluss/Wüste | ambientCG Ground080 (https://ambientcg.com/a/Ground080), Ground097 (trocken, rissig), Ground102 (verdichtet), Ground045 | 1K–8K | Flussufer, Playa |
| Schlamm/Schluff | ambientCG Ground083 (https://ambientcg.com/a/Ground083, „mud, river, wet"), Ground106 (Waldboden, matschig), Ground042 (Laub+Matsch); Poly Haven brown_mud, brown_mud_03, mud_cracked_dry_riverbed_002 (https://polyhaven.com/a/mud_cracked_dry_riverbed_002) | 1K–8K | Auen, verlandende Altarme |
| Waldboden, Nadelstreu | ambientCG PineNeedles001 (https://ambientcg.com/a/PineNeedles001, bis 8K), Ground077 (Zapfen/Laub) | 1K–8K | Nadelwald |
| Waldboden, Laub | ambientCG ScatteredLeaves009 (https://ambientcg.com/a/ScatteredLeaves009); Poly Haven forest_ground_04/05/06, forest_floor (https://polyhaven.com/a/forest_floor), forrest_ground_01, forest_leaves_02…04 | 1K–8K | Laubwald |
| Moos | ambientCG Moss001/002 (https://ambientcg.com/a/Moss001), Ground037 (feuchter Waldboden); Poly Haven mossy_rock (https://polyhaven.com/a/mossy_rock); cgbookcase moss-01, mossy-bark-01…03 | 1K–8K | Fels/Boden |
| Wiese/Gras | ambientCG Grass005 (https://ambientcg.com/a/Grass005, kurz), Grass001/004/006/007/008; cgbookcase grass-01; Poly Haven grass_ground (https://polyhaven.com/a/grass_ground) | 1K–8K | Talwiese |
| Alpine Matte | **keine verifizierte CC0-Scan-Textur** — cgbookcase bilberry-leaf-01…03 (Blaubeer-Kraut, Opacity-Map) + Prozedural | — | zusammensetzen |
| Schnee/Firn/Eis | Poly Haven snow_01…05 (https://polyhaven.com/a/snow_02), snow_field_aerial (MANIFEST); ambientCG Snow006 (https://ambientcg.com/a/Snow006, „stomped"), Snow013/014, Ice001 (See-Eis, https://ambientcg.com/a/Ice001), Ice002…004, IceSubstance001 | 1K–8K | Schneedecke, Gletscher, Eis |
| Rinde | ambientCG Bark014 (https://ambientcg.com/a/Bark014, **Fichte**), Bark001; Poly Haven pine_bark (https://polyhaven.com/a/pine_bark), knotted_pine_bark, bark_willow (Weide!), bark_brown_01/02; cgbookcase birch-bark-01 (https://cgbookcase.com/textures/birch-bark-01), bark-01…19 | 1K–8K | Fichte/Kiefer/Weide/Birke |
| Flechten | Poly Haven lichen_rock (https://polyhaven.com/a/lichen_rock), rock_pitted_mossy; reine Flechten-Textur **nicht verifiziert** | 1K–8K | Felsaufsitz |

**Empfehlung:** Hauptquelle ambientCG (konsistente CC0-Kette, API für Auflösungen),
Ergänzung Poly Haven für Klippen/Aerial-Scans und cgbookcase für Blatt-/Rinden-Atlanten.

## 2. 3D-Modelle (alle CC0, per Poly-Haven-API verifiziert)

| Objekt | Kandidat(en) | URL |
| --- | --- | --- |
| Fichte/Tanne | Poly Haven fir_tree_01 | https://polyhaven.com/a/fir_tree_01 |
| Kiefer | Poly Haven pine_tree_01, pine_sapling_medium, pine_sapling_small, pine_roots | https://polyhaven.com/a/pine_tree_01 |
| Birke | Sketchfab CC0 „Mediterranean White Birch" (29 536 Faces, API-Verifikation) | https://sketchfab.com/3d-models/mediterranean-white-birch-6b30488cca0542f8b23f7386bcdc7a5d |
| Weide, Erle, Buche | **keine verifizierten CC0-Modelle**; generische Laubbäume: Poly Haven island_tree_01…03, tree_small_02 | https://polyhaven.com/a/island_tree_01 |
| Büsche | Poly Haven shrub_01…04, shrub_sorrel_01, wild_rooibos_bush | https://polyhaven.com/a/shrub_01 |
| Totholz | Poly Haven dead_tree_trunk, dead_tree_trunk_02, dead_quiver_branch_01/02, dry_branches_medium_01, tree_stump_01/02 | https://polyhaven.com/a/dead_tree_trunk |
| Felsblöcke/Klippen-Scans | Poly Haven coastal_cliff_01/02/04, namaqualand_cliff_01/02, namaqualand_boulders_01…03, boulder_01, rock_face_01/02, coast_rocks_01/02/03/05, rock_moss_set_01/02, sand_rocks_small_01 | https://polyhaven.com/a/coastal_cliff_01 |
| Platzhalter (low-poly) | Kenney Nature Kit (CC0, OBJ/FBX/glTF) | https://kenney.nl/assets/nature-kit |
| Low-poly-Natur | Poly Pizza (je Modell „Public Domain (CC0)", FBX/glTF) | https://poly.pizza/ |

Quaternius direkt: gesperrt (QAL, s. o.); Megascans: gesperrt (Fab Standard License, s. o.).

## 3. Blatt-/Nadel-/Gras-Atlaten (Alpha)

| Typ | Quelle | URL/Lizenz |
| --- | --- | --- |
| Laub-Atlanten (mit Opacity-Map) | cgbookcase autumn-leaf-01…31, oak-leaf-01…06, green-leaf-01…12, maple-leaf-01, walnut-leaf-01…04, leaf-nibbled-01 | https://cgbookcase.com/textures/autumn-leaf-01 — CC0 |
| Busch-/Zwergstrauch-Blätter | cgbookcase bush-leaf-01…06, bilberry-leaf-01…03 (Blaubeere, alpine Matten) | https://cgbookcase.com/textures/bilberry-leaf-01 — CC0 |
| Ganzer Baum mit Alpha | cgbookcase tree-01…07 (Opacity-Map verifiziert) | https://cgbookcase.com/textures/tree-01 — CC0 |
| Nadel-Atlas | **nicht verifiziert** (CC0-Einzelnadel fehlt) — Nadelstreu-Boden: ambientCG PineNeedles001; Nadeln prozedural modellieren | — |
| Gras-Büschel-Atlas | **nicht verifiziert** — tiling: ambientCG Grass005, cgbookcase grass-01; Blätter prozedural | — |

**Empfehlung:** cgbookcase (nur Quelle mit breitem CC0-Blattatlas inkl. Alpha, 2K-Pakete).

## 4. HDRI/Himmel, Rauschen, Wasser, Kaustik, Schaum

| Typ | Kandidat | Auflösung/Format | Lizenz/URL |
| --- | --- | --- | --- |
| HDRI (Referenz/IBL) | Poly Haven alps_field, horn-koppe_snow, drakensberg_solitary_mountain_puresky, kloofendal_28d_misty, fouriesburg_mountain_lookout | bis 16K HDR/EXR (API) | CC0, https://polyhaven.com/a/alps_field, https://polyhaven.com/license |
| HDRI (alternativ) | ambientCG DayEnvironmentHDRI107 u. a. | 4K+ | CC0, https://ambientcg.com/list?cat=hdri |
| Blue Noise (2D/3D/4D) | Christoph Peters, tileable, 16²–1024², 1–4 Kanäle | PNG + Raw | CC0 („dedicated to the public domain", „CC0-licensing"): https://momentsingraphics.de/BlueNoise.html, https://momentsingraphics.de/3DBlueNoise.html |
| Perlin/Worley-Volumen | sebh/TileableVolumeNoise (HLSL) | Code | MIT, https://github.com/sebh/TileableVolumeNoise |
| Wasser-Normalen | 3dtextures.me Water001 (Normal/Displacement/Roughness) | 1024² PNG/JPG (4K nur Patreon) | CC0, https://3dtextures.me/2017/12/28/water-001/ |
| Kaustik | OpenGameArt „Caustic textures" (PNG-Serie), „Caustics with color split" (1024², tileable) | PNG | CC0 je Seite verifiziert: https://opengameart.org/content/caustic-textures, https://opengameart.org/content/caustics-with-color-split |
| Schaum | ambientCG Foam001 (Tags „foam, ocean, sea"; Rendering optisch prüfen); OGA-Schaum-Serie ist CC-BY → ausgeschlossen | 1K–8K | CC0, https://ambientcg.com/a/Foam001 |
| Schaum/Kaustik langfristig | prozedural im Shader (Blue Noise + TileableVolumeNoise) — lizenzfrei, animierbar | — | s. o. |

## 5. Wiederverwendbarer Code (Lizenz an LICENSE-Datei/API geprüft)

| Baustein | Kandidat | Lizenz | URL |
| --- | --- | --- | --- |
| GLSL-Noise | ashima/webgl-noise | MIT | https://github.com/ashima/webgl-noise |
| WGSL-Noise | ZRNOF/wgsl-noise (webgl-noise-Port); johanhelsing/noisy_bevy | MIT; MIT/Apache | https://github.com/ZRNOF/wgsl-noise, https://github.com/johanhelsing/noisy_bevy |
| Noise (Rust, CPU) | Crate noise (razaekel/noise-rs) | Apache-2.0/MIT | https://crates.io/crates/noise |
| Atmosphäre (Hillaire) | sebh/UnrealEngineSkyAtmosphere (Referenz des Autors) | MIT | https://github.com/sebh/UnrealEngineSkyAtmosphere |
| Bruneton-Himmel + FFT-Ozean | goldflag/blue-water-sea-and-sky (Rust/wgpu/WGSL-Referenz: JONSWAP, GPU-FFT, Whitecaps, Wolken; ~55k Zeilen, „Reference, not a library") | MIT | https://github.com/goldflag/blue-water-sea-and-sky |
| FFT-Ozean (klein) | vmanucharyan/wgpu-ocean | **WTFPL** (nicht in erlaubter Liste — nur nach Rücksprache) | https://github.com/vmanucharyan/wgpu-ocean |
| Tonemapping „Tony McMapface" | h3r2tic/tony-mc-mapface (LUT + Sampling-Code) | Apache-2.0 | https://github.com/h3r2tic/tony-mc-mapface |
| Tonemapping AgX | dmnsgn/shaders-tone-map (u. a. Godots AgX-Näherung, GLSL **und WGSL**) | MIT | https://github.com/dmnsgn/shaders-tone-map |
| AgX (Original) | Blender-Implementierung/Unity-Port | **GPL** → für 0BSD-Repo ungeeignet | https://github.com/meenphie/AgX-Tonemapping-Unity (Beleg) |
| Upscaling FSR | GPUOpen-Effects/FidelityFX-FSR2 (LICENSE.txt = MIT-Text) | MIT | https://github.com/GPUOpen-Effects/FidelityFX-FSR2 |
| FidelityFX-SDK (FSR1/3/4 heute) | Achtung: eigene AMD-Lizenz — Weitergabe „binary form only", kein Reverse-Engineering | **Custom, nicht OSS** | https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/blob/main/docs/license.md |
| TAA (WGSL) | bevy_anti_alias/src/taa (Bevy) | MIT OR Apache-2.0 | https://github.com/bevyengine/bevy/tree/main/crates/bevy_anti_alias |
| Mesh-Vereinfachung | zeux/meshoptimizer; Rust-Bindings Crate meshopt | MIT; MIT OR Apache-2.0 | https://github.com/zeux/meshoptimizer, https://crates.io/crates/meshopt |
| Texturkompression | BinomialLLC/basis_universal; Rust-Wrapper basis-universal; ktx2; KTX-Software (Apache-2.0, Einzeldateien teils anders, LICENSE.md beachten) | Apache-2.0; MIT OR Apache-2.0; Apache-2.0 | https://github.com/BinomialLLC/basis_universal, https://crates.io/crates/basis-universal, https://crates.io/crates/ktx2 |
| Baum-Erzeugung (Rust) | bevy_procedural_tree, bevy_flora (parametrisch); verdant-plants (0.1.0, sehr früh) | je MIT OR Apache-2.0 | https://crates.io/crates/bevy_procedural_tree, https://crates.io/crates/bevy_flora, https://crates.io/crates/verdant-plants |

**Empfehlung:** Noise wgsl-noise (MIT) + crate noise; Himmel sebh (MIT) oder gleich
blue-water-sea-and-sky (MIT) für Ozean+Himmel+Wolken in einem Guss; Tonemapping
Tony McMapface (Apache-2.0), AgX nur über shaders-tone-map (MIT); Upscaling FSR2 (MIT)
— FidelityFX-SDK meiden; Kompression basis_universal + ktx2.

## 6. Herkunft dokumentieren

Bestehendes Muster (`game/assets/materials/MANIFEST.md`, `NOTICE`) beibehalten:

- **MANIFEST je Asset-Gruppe:** Tabelle mit Rolle, Quelle (Name + Asset-ID + Seiten-URL),
  Download-URL, Lizenz + Lizenz-URL, SHA-256 je gepackter Quelldatei; bei
  Repacking (Array-Packing) die Regel (z. B. Albedo-Mittel) mitschreiben.
- **NOTICE:** CC0-Assets unter „Third-party assets in the public domain" mit Verweis
  aufs MANIFEST; Code MIT/Apache-2.0/MPL-2.0 als eigene Abschnitte mit
  Urheberrechtszeile + Lizenztext (wie bestehender MultiScaleErosion-Block); keine
  QAL-/Fab-/CC-BY-Teile aufnehmen. CC0 verlangt keine Nennung, Provenance trotzdem
  festhalten (Reproduzierbarkeit, Prüfsummen).
- **Vor Aufnahme prüfen:** Lizenzseite erneut aufrufen (Quellen ändern sich — Quaternius
  wechselte 2026 von CC0 auf QAL), Dateien herunterladen und hashen.
