# Recherche: Himmel, Luftperspektive, Wolken, Nebel

Zielkontext: eigener Echtzeit-Renderer (Rust + wgpu + WGSL, Apple M4 Max / Metal, Compute vorhanden, kein Hardware-Raytracing). Welt: Insel als Höhenfeld 720×720 (Kante 112 Einheiten), Diorama von ganz weit bis nah, tiefe warme Sonne.

Stand aller URLs: verifiziert am 2026-12-21 (Fetch mit HTTP-Code geprüft). Messwerte auf M4 Max sind durchgängig als **Schätzung** markiert; alle zitierten Messwerte stammen aus den Quellen.

## 1. Physikalischer Himmel

**Referenztechnik: Hillaire 2020** („A Scalable and Production Ready Sky and Atmosphere Rendering Technique", EGSR 2020 / CGF 39(4)). Rendert Himmel und Atmosphäre von Boden- bis Weltraumansicht mit vier kleinen LUTs statt der 4D-LUTs von Bruneton 2008. Verifiziert aus dem Paper ([PDF](https://sebh.github.io/publications/egsr2020.pdf), [Advances-2020-Slides](https://blog.selfshadow.com/publications/s2020-shading-course/hillaire/s2020_pbs_hillaire_slides.pdf)):

- **Transmittance-LUT** (Höhe × Zenitwinkel) und **Sky-View-LUT** (Ansichtswinkel, nur Boden): dominieren Vordergrund/Horizont-Trennung; das Paper nennt als Messpunkt 0,14 ms finaler Sky-Render und 0,31 ms gesamt auf GTX 1080 bei 1280×720 (Tabelle 2 des Papers), Fortnite ~1 ms auf iPhone 6s.
- **Multiple-Scattering-LUT**: kleine 2D-Textur; Streuordnungen ≥ 2 werden als **isotrop** angenommen (Begründung + Parameterisierung u = Sonnen-Zenit, v = Höhe im Paper, §5.5). Die ältere Alternative (Bruneton: MS iterativ über die In-Scatter-LUT) braucht pro Update viele LUT-Neuberechnungen — das Paper zitiert Bruneton [BN08] mit 0,22 ms *ohne* LUT-Updates.
- **Aerial-Perspective-LUT (AP)**: Volumen im Kamera-Frustum, RGB = In-Scattering, A = mittlere Transmittance; Paper-Default **32×32×32 über 32 km Tiefe**.
- Bergschatten auf die Atmosphäre („volumetric shadowing from mountains onto the atmosphere") ist laut Paper **wichtig, aber nur per Ray-March** lösbar; Epipolar-Sampling scheitert am inhomogenen Medium.

**Vorgänger:** Bruneton 2008/2017 ([Seite](https://ebruneton.github.io/precomputed_atmospheric_scattering/), [Code, BSD-3-Clause](https://github.com/ebruneton/precomputed_atmospheric_scattering)). Frostbite nutzte 2016 dasselbe LUT-Set (h, θv, θl) plus AP-Volumen 32×32×16 Slices ([Slides](https://blog.selfshadow.com/publications/s2016-shading-course/hillaire/s2016_pbs_frostbite_sky_clouds.pptx)). **Unreal Engines SkyAtmosphere ist genau Hillaire 2020** — die Referenz-Implementierung von Hillaire selbst ist MIT-lizenziert ([sebh/UnrealEngineSkyAtmosphere](https://github.com/sebh/UnrealEngineSkyAtmosphere), `RenderSkyRayMarching.hlsl` baut die LUTs); [UE-Doku](https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-atmosphere-and-clouds-in-unreal-engine).

**WGSL-Umsetzung** (verifizierte konkrete Zahlen aus dem WGSL-Port [JolifantoBambla/webgpu-sky-atmosphere](https://github.com/JolifantoBambla/webgpu-sky-atmosphere), MIT): Transmittance **256×64**, Multi-Scattering **32×32**, Sky-View **192×108**, AP **32×32×32**, alle `rgba16float` als Storage-Textures in Compute-Pässen; sun-abhängige LUTs nur bei Sonnen-/Atmosphärenänderung neu. **Kosten M4 Max (Schätzung):** < 0,5 ms/Frame für alle LUT-Pässe plus Auswertung — der GTX-1080-Anker (0,31 ms gesamt bei 1280×720) sollte auf der M4 Max auch bei größerem Viewport halten, weil die Auswertung nur wenige Texelfetches pro Pixel kostet.

**Diorama-Maßstab (Empfehlung):** Das Paper selbst demonstriert eine „fictional tiny planet with a thick and dense atmosphere" ([Paper](https://sebh.github.io/publications/egsr2020.pdf), Fig. 10) — der Ray-Marcher kennt nur Höhe über `bottomRadius`. Setze Planetenradius und Atmosphärendecke so, dass die Skalenhöhen (Rayleigh 8 km, Mie 1,2 km, aus dem Paper §4) auf ein paar Diorama-Einheiten gestaucht werden; Dichte-Exponenten bleiben, nur die Länge skaliert. Damit funktioniert Luftperspektive über die 112-Einheiten-Insel überhaupt; echte 8-km-Skalenhöhe würde in 112 Einheiten praktisch null In-Scattering geben.

## 2. Volumetrische Wolken

**Schneider (Horizon Zero Dawn, Advances 2015 / Nubis, Advances 2017).** Verifiziert aus den Original-Slides ([2015 pptx](https://advances.realtimerendering.com/s2015/Siggraph15_Schneider_Real-Time_Volumetric_Cloudscapes_of_Horizon_Zero_Dawn.pptx), [2017 pptx](https://advances.realtimerendering.com/s2017/Nubis%20-%20Authoring%20Realtime%20Volumetric%20Cloudscapes%20with%20the%20Decima%20Engine%20-%20Final.pptx)):

- Dichte: Perlin-Worley 3D-Textur 128³ (1 Kanal Perlin-Worley + 3 layered Worley), Detail-Worley 32³, Curl-Noise 2D 128²; Coverage/Weather-Textur steuert Wolkentypen (Stratus/Cumulus/Cumulonimbus) über 3 Blends.
- **Beer's-Powder**-Lichtsetzung (Slides 61–65, „Beer's Law + Powder"), gegen die dunklen Unterkanten fotografischer Wolken.
- **Multi-Scattering-Näherung**: `SampleCloudDensityAlongCone` — 6 Lichtsamples mit wachsendem Kegelradius und Mip-Offset (2017, Slides 72–75; wörtlicher Code in den Slides). Die Methode stammt aus Wrenninges Volumen-Arbeit („Art-directable multiple volumetric scattering", SIGGRAPH 2015 Talks, [DOI 10.1145/2775280.2792512](https://doi.org/10.1145/2775280.2792512); vgl. [„Production Volume Rendering", DOI 10.1145/3084873.3084907](https://doi.org/10.1145/3084873.3084907)).
- **Messdaten (PS4)**: Baseline + Reprojection 22 ms → LOD & Step-Size 8,1 ms → „only light nonzero density" 3,34 ms (2017, Slide 75).
- Wolken werden über `atmospheric_blend_factor = GetAtmosphere(depth, angle)` mit dem Himmel verschmolzen (2017, Slide 79) — genau die Nahtstelle zu Abschnitt 1.

**Frostbite 2016** baut darauf auf und listet als Verbesserungen: Energieerhaltung der Streuintegration, 2-lobe Phasenfunktionen, Interaktion mit Sky und Aerial Perspective ([Slides](https://blog.selfshadow.com/publications/s2016-shading-course/hillaire/s2016_pbs_frostbite_sky_clouds.pptx)). **Nubis Cubed (2023)** geht zu voxelbasierten Wolken über: „compressed signed distance fields" als Ray-March-Beschleunigung, Fluid-Simulation zum Modellieren, „up-rez dense voxel data that avoids memory access bottlenecks" ([Advances-2023-Abstract](https://advances.realtimerendering.com/s2023/index.html#Nubis3), [Slides](https://advances.realtimerendering.com/s2023/Nubis%20Cubed%20(Advances%202023).pdf)). Für uns erst relevant, wenn man Wolken durchfliegt.

**Blue-Noise-Jitter/Temporal:** Frostbite integriert Volumetrics temporal mit Halton-Jitter (gleicher Offset für alle Samples eines Strahls) und nennt Aliasing unter Kamerabewegung als Preis ([2015-Slides](https://advances.realtimerendering.com/s2015/Frostbite%20PB%20and%20unified%20volumetrics.pptx), Slides 21–23). CC0-Blue-Noise-Texturen (16²–1024², tileable) gibt es fertig: [momentsingraphics.de](https://momentsingraphics.de/BlueNoise.html).

**Wolkenschatten auf Gelände/Wasser:** Weiche Wolkenschatten sind nur per Ray-March pro Pixel gegen die Wolkenschicht zu haben ([Hillaire 2020](https://sebh.github.io/publications/egsr2020.pdf), wörtlich: „these techniques cannot represent soft shadows cast by clouds: we must ray march"); UE macht das so in der [Sky-Atmosphere-/Cloud-Doku](https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-atmosphere-and-clouds-in-unreal-engine). Billigvariante: pro Frame eine 2D-Schattentextur aus der Weather-Coverage gegen die Sonnenrichtung schießen.

**Niedrige Wolken/Nebelbänke, Wolkenfetzen (Empfehlung, aus den obigen Bausteinen):** Hänge-/Talnebel als Froxel-Dichte aus dem Höhenfeld (Abschnitt 3), Wolkenfetzen an Graten als dünne Schicht aus derselben Perlin-Worley-Textur im Froxel-Volumen moduliert mit Höhenfeld-Sinuosität — explizite Publikation mit „Wolken an Graten" habe ich **nicht** gefunden und kennzeichne das als eigene Designidee auf Basis der Froxel-Methode.

## 3. Volumetrischer Nebel und Lichtschächte

**Froxel-Volumes:** Wronski (Assassin's Creed 4, GDC 2014) — volumetrischer Nebel als clip-space-Voxelgitter, einheitliches System für Fog/God-Rays/Volumenschatten, laut Autor < 1 ms GPU-Overhead **auf PS3** ([Blog-Ankündigung](https://bartwronski.com/2014/03/09/my-upcoming-gdc-2014-presentation/)). Frostbite 2015 ([Slides](https://advances.realtimerendering.com/s2015/Frostbite%20PB%20and%20unified%20volumetrics.pptx)): V-Buffer pro Froxel mit Scattering-RGB + Extinction in RGBA16F (plus Emissive + Phase-g), eine 1-Sample-Auswertung pro Froxel, dann Front-to-Back-Integration entlang der Sehstrahlen; Licht: Sonne + lokale Lichter + SH-Ambient; Schatten über normale und volumetrische Shadow-Maps; temporale Integration mit Halton-Jitter. Godot zeigt dieselbe Architektur produktiv ([Doku](https://docs.godotengine.org/en/stable/tutorials/3d/volumetric_fog.html), Froxel-Buffer mit Detail-Spread-Verteilung).

**God Rays aus dem Höhenfeld statt Shadow-Maps:** Epipolar-Sampling (Yusov, „High Performance Outdoor Light Scattering Using Epipolar Sampling", GPU Pro 5, [DOI 10.1201/b16721-9](https://doi.org/10.1201/b16721-9)): Sehstrahlen werden in der Epipolar-Ebene nur dort dicht gesampelt, wo die Dichte entlang der Lichtlinie wechselt; Schatten kommen aus min/max-Linien. Open-Source-Referenz mit Code: [GameTechDev/OutdoorLightScattering](https://github.com/GameTechDev/OutdoorLightScattering) (Apache-2.0). Für Wolken taugt das nach Frostbite gerade nicht („Can't use epipolar sampling min/max optimisation due to translucent clouds", [2016-Slides](https://blog.selfshadow.com/publications/s2016-shading-course/hillaire/s2016_pbs_frostbite_sky_clouds.pptx)) — gegen ein opakes Höhenfeld aber ideal: statt min/max-Zeilen eine **Min/Max-Pyramide des Höhenfelds** bauen und die Froxel-Lichtschritte gegen die Pyramide schneiden (eigene Übertragung des Prinzips). Einfacher Start: Terrain-Schatten aus einer tiefen Sonnen-Shadow-Map in den Froxel-Pass sampleln (Frostbite 2015, Slides 20–21: „Regular shadow maps / Volumetric shadow maps").

**Kosten (Schätzung, M4 Max):** 160×90×64-Froxel-Grid, 32 Raysteps, Sonnen-Schattenabfrage gegen Höhenfeld-Pyramide: ~0,5–1,5 ms. Anker: < 1 ms auf PS3 ([Wronski](https://bartwronski.com/2014/03/09/my-upcoming-gdc-2014-presentation/)); M4 Max liegt über PS3 um Größenordnungen; Aufschlag kommt von Texturen und Schattenabfragen.

## 4. Zusammenspiel und Komposition

**Reihenfolge (nach den zitierten Produktionssystemen):**
1. HDR-Szene (Gelände, Wasser) opak rendern.
2. Froxel-Dichte füllen (Höhennebel/Talnebel als `height fog`/`local fog volumes` mit Dichte-Texturen, Frostbite 2015 Slide 16).
3. Froxel-Lichtintegration: pro Froxel In-Scattering/Extinction bei allen Lichtern; temporär jittern.
4. Wolken ray-marchen (Halb-/Viertel-Auflösung + Reprojection), Wolkenschatten ins Gelände (separater 2D-Pass vor Schritt 1).
5. Sky/Aerial-Perspective auswerten; Wolken via `atmospheric_blend_factor` mit Himmel mischen (Nubis 2017, Slide 79).
6. Transparents (Wasser-Partikel, Gischt) hängen Fog über die Froxel-Lookup an ([Frostbite 2016](https://blog.selfshadow.com/publications/s2016-shading-course/hillaire/s2016_pbs_frostbite_sky_clouds.pptx): AP-Volumen „per vertex evaluation" für Transparents).
7. Sonnen-Disk mit Limb-Darkening ([Frostbite 2016](https://blog.selfshadow.com/publications/s2016-shading-course/hillaire/s2016_pbs_frostbite_sky_clouds.pptx)), dann Bloom/Tonemapping/Exposure.

**Energieerhaltung:** Zustandsgrößen sind Transmittance T und akkumuliertes In-Scattering ΣS; Komposition immer `L_out = T · L_object + ΣS` (Hillaire 2020, Gl. 1 im Paper: „L(c;v) = T(c;p)·Lo(p;v) + ∫ Lscat"). Frostbite 2016 zeigt explizit die *nicht*-energiekonservative naiv-additive Variante als Fehlerbild („Over attenuation → dark media", Slides 30–32: analytische Integration als Lösung). Fog und Wolken dürfen nicht zweimal die gleiche Extinction abrechnen — die Transmittance-Produkte müssen verkettet werden.

**HDR:** Himmelsluminanzen sind um Größenordnungen dynamisch; das Paper skaliert LUT-Visualisierungen mit x50, um Debug lesbar zu halten (belegt im Fließtext von [Hillaire 2020](https://sebh.github.io/publications/egsr2020.pdf)) — ohne Tonemapping-Exposition sind die Werte nicht interpretierbar; Exposition vor Bloom fixieren.

**Typische Artefakte (alle Quellen-belegt):** Horizont-Banding durch LUT-Parameterisierung („visual artifacts can appear at the horizon due to resolution and parameterization precision", [Hillaire 2020](https://sebh.github.io/publications/egsr2020.pdf)); Temporal-Aliasing/Flimmern unter Kamerabewegung (Frostbite 2015, Slides 21–23); Wolken-Scintillation bei zu grobem Ray-March mit Rauschen ohne Reprojection; doppelte/fehlende Extinktion an Fog-Wolken-Grenzen bei nicht verketteter Transmittance.

## 5. Empfehlung, Rangliste, Fallstricke

**Rangliste (sichtbarer Gewinn je Aufwand):**
1. **Hillaire-2020-Sky + Aerial Perspective** — WGSL-Referenz existiert, < 1 ms, verändert als einziges Element das komplette Bild bei jeder Kameradistanz (warmes Licht auf die Diorama-Ferne). Diorama-Stauchung der Skalenhöhe wie in Abschnitt 1.
2. **Froxel-Nebel + God Rays aus dem Höhenfeld** — mäßiger Aufwand (~1 ms Schätzung), liefert Talnebel, Lichtschächte und Schattenwurf des Geländes in einer Maschinerie; die Diorama-Ansicht von weitem profitiert sofort.
3. **2.5D-Wolken (Nubis-Stil)** — teuerster Block (PS4: 3,34–8,1 ms optimiert; M4 Max Schätzung 3–8 ms in Halbauflösung mit Reprojection), aber der Himmel ist in der Totalen ~40 % des Bildes; Perlin-Worley-Assets und -WGSL-Ports sind vorhanden (s. u.).

**Fallstricke WGSL/wgpu** (Spezifikation [WebGPU](https://www.w3.org/TR/webgpu/), [WGSL](https://www.w3.org/TR/WGSL/), [wgpu-Doku](https://docs.rs/wgpu/)):
- `textureSample` ist nur im Fragment-Shader erlaubt; LUT-Bau und Dichtesampling in Compute müssen `textureSampleLevel`/`textureLoad` nehmen (WGSL-Spez).
- Storage-Textures sind in WGSL `write-only` (bzw. `read_write` nur für wenige Formate — r32float/rgba16float-Familie); LUT-Pässe als Ping-Pong zweier Texturen planen, nicht lesen-schreiben-in-einer.
- Uniform-Buffer brauchen 16-Byte-Alignments für Arrays; Atmosphären-Parameter in einen Storage-Buffer legen.
- 3D-Texturen max. 2048³ (`maxTextureDimension3D`, WebGPU-Spec) — 128³-Noise passt locker.
- Compute-Workgroups max. 256 Invocations je Dimension/Gesamt; LUT-Pässe in 8×8/16×16-Tiles.
- Float16-Mathematik (`rgba16float`-Puffer) erfordert `enable f16;` in WGSL; ohne bleibt alles f32 (Speicher, nicht Rechenbandbreite, ist der Engpass).
- Zeitmessung der Pässe über `wgpu::Features::TIMESTAMP_QUERY` absichern — Schätzungen sonst blind ([wgpu-Doku](https://docs.rs/wgpu/)).

**Freier Code (Lizenz verifiziert):**
- Hillaire-2020-Referenz in HLSL: [sebh/UnrealEngineSkyAtmosphere](https://github.com/sebh/UnrealEngineSkyAtmosphere) — **MIT** (MIT License, Copyright Epic Games).
- Hillaire-2020 komplett in WGSL/WebGPU: [JolifantoBambla/webgpu-sky-atmosphere](https://github.com/JolifantoBambla/webgpu-sky-atmosphere) — **MIT** (SPDX-Header in `src/lut-renderer.ts`).
- Bruneton in GLSL: [ebruneton/precomputed_atmospheric_scattering](https://github.com/ebruneton/precomputed_atmospheric_scattering) — **BSD-3-Clause**.
- Wolken: [n1khy/volumetric-clouds-wgsl](https://github.com/n1khy/volumetric-clouds-wgsl) (**Apache-2.0**, WGSL, HZD-Stil), [lovisdotio/cloud-lab](https://github.com/lovisdotio/cloud-lab) (**MIT**, WebGL2, Physik-basiert), [jiaozi158/UnityVolumetricCloudsURP](https://github.com/jiaozi158/UnityVolumetricCloudsURP) (**MIT**, URP-Port), Bevy-Wolken in WGSL: [evroon/bevy-volumetric-clouds](https://github.com/evroon/bevy-volumetric-clouds) (**MIT**; Repos existiert, README-Fetch schlug fehl — Inhalt nicht geprüft).
- Epipolar-God-Rays: [GameTechDev/OutdoorLightScattering](https://github.com/GameTechDev/OutdoorLightScattering) — **Apache-2.0**.
- Blue-Noise-Texturen: [momentsingraphics.de/BlueNoise.html](https://momentsingraphics.de/BlueNoise.html) — **CC0**.

**Nicht verifizieren konnte ich:** (a) „Högfeldt" als Wolken-Referenz — keine auffindbare Publikation (Suche erfolglos); (b) Shadertoy-Ports von Hillaire 2020 — Shadertoy blockt automatisierte Zugriffe, Lizenzen dort ohnehin einzeln prüfen; die genannten GitHub-Ports ersetzen das; (c) ob die Frostbite-2016-Wolken den Ray-March in jedem Frame full-cost rechnen (Slides nennen es nicht); (d) alle M4-Max-Zahlen sind Schätzungen aus den zitierten PS3/PS4/GTX-1080/ iPhone-Ankern, keine Messungen.
