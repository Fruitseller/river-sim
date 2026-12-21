# Globale Beleuchtung und Schatten für Höhenfeld-Welten

Recherche für den Rust/wgpu/WGSL-Renderer (Issue #344): Sonnen- und Himmelslicht,
indirektes Licht und glaubwürdige Schatten über alle Größenordnungen —
Bergschatten über Kilometer bis Kontaktschatten unter einem Kiesel — auf einer
720×720-Insel (Kante 112 Einheiten), verfeinert bis 8k–16k, mit Millionen
instanzierter Bäume und Wasserflächen. Welt und Sonne ändern sich langsam;
Compute-Shader vorhanden, kein Hardware-Raytracing angenommen.

Alle Kosten sind Schätzungen für den M4 Max, außer wo eine Quelle Messzahlen
nennt. Jede Quelle wurde am 2026-12-21 auf Erreichbarkeit geprüft; was ich nicht
verifizieren konnte, steht in §7.

## 1. Schatten auf dem Höhenfeld ohne Schattenkarte

**Ray-Marching gegen eine Min/Max-Mip-Pyramide** ist der tragende Ansatz für
Höhenfelder: Tevs et al. 2008 bauen über dem Höhenfeld eine Pyramide mit
Maximum (bzw. Minimum) je Mip und steigen den Strahl hierarchisch ab — ein
leerer Mip-Block überspringt ganze Bereiche, ein voller steigt feiner
(https://tevs.eu/project_i3d08.html, PDF:
https://tevs.eu/files/i3d08_lowres.pdf). Damit sind kilometerlange
Sonnenschatten auf dem 8k-Feld exakt machbar: Pro-Pixel-March entlang der
Sonnenrichtung mit 2–3 Mip-Stufen (grob → fein), typischerweise 16–40 Samples
bei konstanter Schrittweite in Weltmetern mit Mip-Vorauswahl nach
Distanz — **Schätzung: 0,3–1,5 ms je Full-HD-Bild** für ein 8k-Feld auf M4-Max,
weil der March early-out dominiert. Fallstricke: Die Pyramide muss bei jeder
Terrain-Änderung (teilweise) neu gebaut werden — bei unserem Zeitraffer pro
Frame nur die betroffenen Chunks + Väter (billig, ein Compute-Pass), und sie
darf nur für Sichtbarkeits-Rays benutzt werden, nicht für Positionsdaten.
Chajdas, Reichl, Dick & Westermann verfeinern genau dieses Prinzip für
streamende Terrain-Schatten (Eurographics 2015:
https://www.cs.cit.tum.de/en/cg/research/publications/2015/high-quality-shadows-for-streaming-terrain-rendering/),
und AMD zeigt, wie man Terrain aus der Schattenkarten-Passage herauscullt, wo
der Horizont die Sonne ohnehin nie freigibt (https://gpuopen.com/learn/optimizing-terrain-shadows/).

**Horizon Mapping** (Max 1988: vorberechnete Horizontwinkel je Texel für
eine Azimutmenge; Springer-Nachdruck
https://link.springer.com/chapter/10.1007/978-4-431-68036-9_10) wandert von
„ray marchen" zu „ein Blick in eine Textur". Für Terrain-Lightmaps haben das
Hoffman & Mitchell schon 2001 production-reif gemacht: je Texel
Horizontwinkel in der Sonnenbahnebene, 16-bit fix, gegen die Sonnenhöhe
verglichen — plus analytische Terme für Himmelslicht und eine
Interreflexions-Näherung (Game Developer 7/2001,
https://renderwonk.com/publications/gdm-2001/GDM_July_2001.pdf). Snyder
(Microsoft Research 2008) holt **weiche Halbschatten** aus einer
Horizont-Pyramide: je Empfänger und Azimut eine glatte Blocking-Angle-Funktion
über log-Distanz, deren Maximum gegen die Sonnenhöhe die Halbschattenrampe
ergibt (https://www.microsoft.com/en-us/research/video/fast-soft-self-shadowing-dynamic-height-fields-2/).
Das passt exakt zu uns: Sonne fest oder träge + Welt träge = Horizontkarte je
Chunk backen, bei Änderung nur den Chunk neu, Schattenweiche gratis.
**Cone Step Mapping** (Dummer 2006,
https://faculty.digipen.edu/~gherron/references/References/SurfaceDetail/ConeStepMapping.pdf;
Relaxed Cone Stepping, GPU Gems 3:
https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-18-relaxed-cone-stepping-relief-mapping)
generalisiert das auf Kegel je Texel und ist für die Mikro-Selbstverschattung
des verfeinerten Geländes (Riffel, Kiesel) die günstigste Form — ein Sample
liefert „frei bis Distanz d", was zugleich die AO an der Basis ist.

**Kombination mit Schattenkarten für Vegetation:** Bäume sind kein Höhenfeld;
hier führt an Kaskaden (Cascaded Shadow Maps) bzw. **Virtual Shadow Maps**
kein Weg vorbei. UE5s VSM virtualisiert 16k-Shadow-Maps seitenweise und
rastert nur benötigte Pages; die MegaLights-Folien (Advances 2025)
berichteten, dass VSM allein im Demo die 4-GB-Grenze des Page-Caches füllt —
das ist die reale Speicherspitze, die man einplanen muss
(https://advances.realtimerendering.com/s2025/content/MegaLights_Stochastic_Direct_Lighting_2025.pdf).
Eine gut lesbare Systembeschreibung mit Seiten-/Cache-Design bietet J.
Stephano für Sparse VSMs (https://ktstephano.github.io/rendering/stratusgfx/svsm).
**Baum-Schatten aus einem Kronen-Höhenfeld** (Kronenhöhe je Zelle als zweites
Höhenfeld, mit demselben Min/Max-Mip-March verschattet) ist eine naheliegende
Übertragung des Terrain-Machinery auf den Bestand — eigene Idee, keine Quelle
gefunden (§7). **Contact Shadows** ray-marchen kurze Distanzen im
Tiefenpuffer und schließen die Lücke unter Geometrie, die keine Karte sieht —
Unity HDRP beschreibt es genau so
(https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@14.0/manual/Override-Contact-Shadows.html);
**Schätzung: 0,3–0,8 ms** bei 8–16 Samples. **Schatten im Volumennebel**:
Sichtbarkeit der Sonne je Froxel aus demselben Höhenfeld-March (geringe
Auflösung genügt) und/oder aus der Schattenkarte sampeln; freier
Referenzcode: WickedEngine volumetricCloud_shadow_renderCS.hlsl
(https://github.com/turanszkij/WickedEngine).

## 2. Himmelslicht-Verdeckung: Welt-AO statt Screen-AO

Unser Höhenfeld macht AO **im Weltraum je Texel** möglich — kein Screen-Space
an den Rändern der Silhouette. GTAO (Jimenez et al. 2016,
https://www.activision.com/cdn/research/Practical_Real_Time_Strategies_for_Accurate_Indirect_Occlusion_NEW%20VERSION_COLOR.pdf)
liefert die radiometrisch korrekte Integralform plus **Bent Normals**; Intel
pflegt eine fertige, MIT-lizenzierte HLSL-Implementierung (XeGTAO) und misst:
1,4 ms bei 3840×2160 auf RTX 3070, +25 % für Bent Normals
(https://github.com/GameTechDev/XeGTAO). Auf dem 8k-Feld einmal je Texel
gerechnet (nicht je Pixel!), ist das ein Bake von wenigen ms, der sich über
viele Frames amortisiert, weil die Welt träge ist: **ein Budget-Slice je
Frame, z. B. 1/16 des Feldes, rotierend**. Bent-Normal + Skalar-AO je Texel
speichern; die sichtbare Sky-Visibility ergibt sich beim Shading durch
Blickrichtung ∝ Bent-Normal. Für Reflexionsanteile zusätzlich die Sichtbarkeit
als **SH-L2 je Texel** zu backen (Skalar-AO ist der L0-Anteil) ist die
klassische Precomputed-Radiance-Transfer-Idee auf Höhenfeld-Basis — als
Vorschlag markiert, keine Höhenfeld-spezifische Quelle gefunden (§7).

## 3. Indirektes Licht (1–2 Abpraller)

**Höhenfeld-Radiosity auf dem Gitter** ist für UNSER Fall die Basis:
Hoffman & Mitchell 2001 (s. o.) modellieren schon die Sky-Interreflexion
analytisch; eine Kaskade aus 2–3 Gittern (fein bis grob, je Gitter
Radiance-SH je Zelle, Sonne+Himmel einmal injizieren, 4–8
Propagation-Iterationen je Frame-Slice) ist das LPV-Prinzip
(Kaplanyan 2009, CryEngine:
https://advances.realtimerendering.com/s2009/Light_Propagation_Volumes.pdf)
— für ein Höhenfeld besonders sauber, weil die Empfängerposition das Gelände
selbst ist und die Sichtbarkeit aus §1/§2 kommt. **Voxel Cone Tracing**
(Crassin et al. 2011,
https://research.nvidia.com/publication/interactive-indirect-illumination-using-voxel-cone-tracing;
freie Implementierung MIT: https://github.com/Friduric/voxel-cone-tracing;
fertige Shader in WickedEngine: vxgi_*.hlsl) funktioniert, hat aber
Oktrees/Voxelisierung im Unterhalt. **DDGI** (Majercik et al., JCGT 8(2) 2021,
https://jcgt.org/published/0008/02/01/) tauscht nur die Sichtbarkeits-Rays
gegen Höhenfeld-Marches — Irradiance-Richtungen um die Probe sind genau das,
was die „grüne Wand beleuchtet Fels"-Effekte tragen; WickedEngine hat
ddgi_*.hlsl als MIT-Vorlage. **Lumen** ist die Referenz für Surface-Cache +
Final Gather; laut Lumen-Technikdetails sind Static/Instanced Meshes und
Landscape im Lumen Scene repräsentiert, Foliage nur mit „Affect Distance Field
Lighting" (https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-technical-details-in-unreal-engine;
Kursfolien: https://advances.realtimerendering.com/s2022/index.html) —
als Architektur benchmarks es unseren Kaskaden-Gitter-Ansatz, als
Implementierung ist es zu groß. **Radiance Cascades** (Sannikov; bewusst
unveröffentlicht, JCGT-Template, PDF auf GitHub:
https://github.com/Raikiri/RadianceCascadesPaper) lösen 2D-GI durch
Winkel-Rauffination mit logarithmisch wachsenden Blöcken; 2025 folgte
Holographic RC für 2D (https://arxiv.org/abs/2505.02041). Für 3D/„2.5D" gibt
es erst experimentelle ports: Volumetric-HRC (2048²-Szene, 11–12 ms auf RTX
3080; Unlicense: https://github.com/Yaazarai/Volumetric-HRC) und Surfel-RC
(MIT: https://github.com/mxcop/src-dgi). **Bewertung:** RC auf dem
Höhenfeld (Rays laufen im 2.5D-Höhenfeld-March!) ist der vielversprechendste
Forschungszweig 2024–2026, aber noch ohne Produktionsbeleg (§7).
**SSGI** als screen-space Ergänzung fängt Nahaufnahmen ab (Godot SSIL läuft
standardmäßig in halber Auflösung,
https://docs.godotengine.org/en/stable/tutorials/3d/global_illumination/introduction_to_global_illumination.html;
Shader in WickedEngine: ssgiCS.hlsl). **ReSTIR GI**
(https://research.nvidia.com/publication/2021-06_restir-gi-path-resampling-real-time-path-tracing)
benötigt nur Rays — die unser Höhenfeld liefern kann — aber
Sample-Resampling-Infrastruktur; ein Tutorial dazu:
https://par.nsf.gov/servlets/purl/10395452. Ich empfehle: keine
ReSTIR-Integration im ersten Schritt.

**Bestes Bild je Kosten für unsere Insel mit fester Sonne:** (a) Horizont-
und Min/Max-Mip-Schatten aus §1 für die Direktverschattung, (b) Welt-AO/Sky-
Visibility aus §2 als Himmelsboden, (c) ein farbiger Sonnen-Abpraller über die
Gitter-Kaskade (LPV-Stil) mit Albedo der Fläche als Injektion — das liefert
grünen Wald → Felswand, hellen Kies → Böschung und Himmelsblau im Schatten
(sky SH im Propagationsterm). Schätzung: (c) 1–3 ms je Frame amortisiert.

## 4. Vegetation in der GI

Laub-Transluzenz als Two-Sided-Foliage-/SSS-Ersatzmodell ist
Standard-Praxis (Epics Schulungstutorial:
https://dev.epicgames.com/community/learning/tutorials/o8x/unreal-engine-shading-models-part-3-two-sided-foliage-using-two-sided-foliage-to-simulate-a-translucent-subsurface-effect).
Für den Bestand genügt uns ein **Kronen-Höhenfeld** (Dichte+Höhe je Zelle):
(1) Sonnenverschattung des Bodens und der Stämme über denselben
Mip-March wie Terrain, (2) Okklusion im Bestand = March-Länge durchs
Kronenfeld → dunkler Waldboden, (3) Himmelsverdeckung als Feld = Mittel der
AO-Sichtbarkeit unter dem Dach — das ersetzt teures Per-Baum-Tracing für
Millionen Instanzen (Bäume werfen in der GI nur via Feld). Diese Übertragung
ist Design aus dieser Recherche, nicht belegt (§7).

## 5. Spiegelungen auf Wasser

SSR (stochastisch: Jimenez et al., Advances 2015,
https://advances.realtimerendering.com/s2015/index.html; freie
GPU-Implementierung MIT: https://github.com/GPUOpen-Effects/FidelityFX-SSSR)
deckt Nahreflexe ab, fällt aber an Landkanten und für Rückreflexe aus.
Fallback-Kette je Wasser-Pixel: SSR-Hit → sonst Min/Max-Mip-March über dem
Höhenfeld entlang des reflektierten Strahls (Rays, die die Welt verlassen,
treffen die Himmelfarbe) — dieselbe Maschinerie wie §1, also fast gratis.
Far Cry 5 nutzt auf Wasser eine lokale SSR-Variante („SSLR" in den
Kursnotizen, https://advances.realtimerendering.com/s2018/The%20Challenges%20of%20Rendering%20an%20Open%20World%20in%20Far%20Cry%205%20(With%20Notes).pdf).

## 6. Rangliste (größter sichtbarer Gewinn je Aufwand)

1. **Sonnenschatten via Min/Max-Mip-March + gebackene Horizontkarte**
   (Tevs, Snyder, Hoffman): Bergschatten über Kilometer UND weiche
   Selbstverschattung, kein Schattenkarten-Ghosting; Aktualisierung je Chunk.
   Fallstrick: Mip-Pyramide muss konsistent bleiben; Schatten-Endwert beim
   Zusammenfallen mit VSM-Kanten (Penumbra-Regime).
2. **Welt-AO/Bent-Normals je Texel (GTAO/XeGTAO) + SH-Sky-Visibility**:
   dunkler Waldboden, weiche Ecken, glaubwürdiger Himmelsboden; amortisiert,
   da Welt träge.
3. **Ein farbiger Abpraller über eine Gitter-Kaskade (LPV-Stil) mit
   Höhenfeld-Sichtbarkeit**: farbiges Rückstrahlen (Wald→Fels,
   Kies→Ufer, Himmelblau im Schatten).

Dahinter: VSM/Kaskaden für Bäume + Contact Shadows (klar sichtbar, aber
Standard-Aufwand), SSR+Höhenfeld-Fallback auf Wasser (großer Effekt auf
Wasserbildern, wenig neuer Code). DDGI statt LPV-Kaskade ist eine
gleichwertige Alternative zum Abpraller, wenn Proben über Wasser/Bäumen
problematisch werden.

**Frei lizenzierter Code:** WickedEngine MIT (VXGI/DDGI/SSGI/Fog-Shader,
https://github.com/turanszkij/WickedEngine) · XeGTAO MIT
(https://github.com/GameTechDev/XeGTAO) · FidelityFX-SSSR MIT
(https://github.com/GPUOpen-Effects/FidelityFX-SSSR) · Voxel-Cone-Tracing MIT
(https://github.com/Friduric/voxel-cone-tracing) · RadianceCascadesPaper MIT
(https://github.com/Raikiri/RadianceCascadesPaper) · Volumetric-HRC Unlicense
(https://github.com/Yaazarai/Volumetric-HRC) · Surfel-RC MIT
(https://github.com/mxcop/src-dgi) · ShadowFX MIT
(https://github.com/GPUOpen-Effects/ShadowFX) · Godot GI-Subsysteme MIT
(SDFGI/VoxelGI/SSIL, https://github.com/godotengine/godot).

## 7. Nicht verifiziert / Vorbehalte

- **„Sloan, Horizon-Angle-Texturen"**: keine Quelle gefunden; vermutlich
  Fehlzitierung. Max 1988 ist belegt.
- **Far Cry 5 Terrain-GDC-Talk** („Between Tech and Art: The Terrain
  Rendering of Far Cry 5", https://www.gdcvault.com/play/1025480/Between-Tech-and-Art-The):
  Abstract verifiziert (GPU-Compute-Pipeline fürs Höhenfeld, alle
  Distanzen); Details der Long-Range-Schatten stecken hinter der
  GDC-Vault-Bezahlschranke.
- **MegaLights-4-GB-VSM-Zitat**: aus dem Live-PDF, Textübernahme über den
  Suchindex; PDF selbst nicht textextrahierbar geprüft.
- **UE-Doku-URLs** (VSM, Contact Shadows) antworteten curl-seitig nur mit einer
  Cloudflare-Herausforderung; Inhalt nicht direkt gelesen, Existenz der
  Seiten über Suchindex bestätigt. Unity- und Lumen-Doku wurden gelesen.
- **RC-3D/Surfel-RC**: experimentell, keine Produktionsbelege; Messwert
  11–12 ms aus dem Volumetric-HRC-README (RTX 3080), nicht auf M4-Max.
- **Alle ms-Zahlen ohne Quellenverweis** sind Schätzungen für M4 Max, keine
  Messungen. Messwerte des vorliegenden Sim-/Render-Setups fehlen bewusst —
  sie gehören in ein eigenes Messprotokoll nach `docs/`.
