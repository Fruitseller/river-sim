# Vegetations-Rendering in Echtzeit — Recherche (Issue #344)

Kontext: eigener Renderer in Rust + wgpu + WGSL, Zielgerät Apple M4 Max (Metal),
Compute-Shader vorhanden, **keine** Tessellation-/Mesh-Shader. Insel als
Höhenfeld 720×720 (= 518.400 Zellen), betrachtet als Diorama von der Totalen
(ganze Insel, Wald als Teppich) bis zur Nahaufnahme (einzelne Flussschlinge,
einzelne Bäume, Büsche, Gras, Schilf). Bäume sind bewusst überhöhte
Kartensymbole. Je Zelle liegen vor: Vegetationsdichte, Typ, Alter seit letzter
Störung, Höhe/Temperatur, Feuchte, Abstand zum Wasser.

Alle Quellen wurden am 2026-12-21 abgerufen und geprüft (Statuscode bzw. Inhalt); was ich nicht verifizieren konnte,
steht explizit in §8. Alle Kostenzahlen in §6 sind **Schätzungen**.

## 1. GPU-getriebene Platzierung und Culling

**Horizon Zero Dawn** ist der Referenzfall: Jaap van Muijden,
„GPU-Based Run-Time Procedural Placement in 'Horizon: Zero Dawn'", GDC 2017
(https://www.gdcvault.com/play/1024700/GPU-Based-Run-Time-Procedural).
Aus den Original-Slides (GDC-2017-Fassung, über das Internet-Archiv geladen)
verifiziert:

- Platzierung **aller** Natur-Assets auf der GPU, 500+ Asset-Typen,
  100.000+ Objekte in der Szene; ~250–265 „avg busy load on GPU"
  (Einheit in der Textextraktion unleserlich, vermutlich µs, s. §8).
- „WorldData": Sammlung 2D-Karten, gestreamt in Sektionen, malbar,
  ~4 MB/km²; u. a. `Placement_Trees` (Dichtekarte mit Werten für Inner
  Forest / Forest Edge / Sparse Trees), `Water_Flow`, `Erosion_*`,
  `Terrain_Cavity`, `Topo_Water` — alles BC7, 0,5–2 m/Texel.
- **Ecotopes** bestimmen Asset-Typen, Verteilung, Colorierung (nicht:
  Position).
- Explizite Anforderungen: **deterministisch** und **lokal stabil**
  (kein Flackern/Zittern bei wiederholtem Laden oder Kamerabewegung).

Algorithmus-Skizze (übertragbar auf unser 720er-Feld): je Zelle (oder je
Sub-Grid-Kachel) berechnet ein Compute-Shader aus den Sim-Feldern
(Dichte × Feuchte × Temperatur × Wasserabstand × Störungsalter) Kandidaten;
Position, Rotation, Skalierung und **der** Asset-Typ sind eine reine Funktion
von (Zellindex, Seed), z. B. Integer-Hash → Jitter im Zellinneren. Da die
Platzierung nicht von der Kamera abhängt, kann Bewegung nichts verschieben;
Änderungen der Felder erzeugen nur Erscheinen/Verschwinden an Schwellwerten.
Dichte-Jitter per Hash ersetzt teures Poisson-Disk; für blaues Rauschen beim
Prototyping sind Blue-Noise-Punktmengen via Sliced Optimal Transport
erreichbar (https://blog.demofox.org/2023/12/24/making-blue-noise-point-sets-with-sliced-optimal-transport/).
Verwandt: „Procedural World Generation of 'Far Cry 5'", GDC 2018 von Etienne
Carrier (https://www.gdcvault.com/play/1025557/Procedural-World-Generation-of-Far),
und Unreals PCG-Framework als Beleg, wohin die Industrie die Flächenregeln
verlagert (https://dev.epicgames.com/documentation/en-us/unreal-engine/procedural-content-generation-framework-in-unreal-engine).

Culling/Zeichnen: GPU-seitiges Frustum- plus Hi-Z-Occlusion-Culling mit
verketteten Compute-Passes und indirekten Draws ist Stand der Technik seit
Haar & Aaltonen, „GPU-Driven Rendering Pipelines", Advances in Real-Time
Rendering 2015 (https://advances.realtimerendering.com/s2015/index.html);
Details zur Kluftung bei Drobot, „Improved Culling for Tiled and Clustered
Rendering", Advances 2017 (https://advances.realtimerendering.com/s2017/index.html).

**Altersklassen/Sukzession** aus unseren Feldern: HZD wählt den Asset-Typ
aus dem Ecotope (s. o.); Deussen et al., „Realistic modeling and rendering of
plant ecosystems", SIGGRAPH 1998 (DOI 10.1145/280814.280898) legen die
Grundlage, Verteilung aus Umweltfeldern statt aus Position zu lesen. Für
Pionierweide → Auwald → Bergwald → Krummholz → alpine Matte genügt eine
Schwellwert-Tabelle (Alter, Höhenband, Feuchte) — bewusste Designentscheidung
von uns, nicht ein zitiertes Verfahren.

## 2. Baumdarstellung über Entfernungen

LOD-Kette von nah nach fern: (a) Meshes mit LOD, (b) **Octahedral Impostors**,
(c) Wald als Fläche. Der wichtigste Baustein für unseren Kartensymbol-Stil ist
(b): Ryan Brucks, Octahedral Impostors
(https://shaderbits.com/blog/octahedral-impostors, Tool:
https://github.com/ictusbrucks/ImpostorBaker). Verifiziert daraus: Bäume werden
aus vielen Blickrichtungen in ein Atlas gebacken; die „Gittergeometrie" ist
**virtuell im Vertex-Shader** (ein Quad je Instanz), es gibt keine Karte pro
Rahmen; die Hemi-Octahedron-Verteilung überabtastet den Horizont — genau woher
man Bäume meist sieht; Parallax (bis POM) glättet Übergänge zwischen Frames,
ist aber teuer; Pixel-Depth-Offset erzeugt echte Verschnitt-Kanten; Fortnite
Battle Royale nutzt es seit „map 2.0" inkl. Übergang beim Fallschirmabstieg.
Billboard Clouds als wissenschaftliche Basis: Decoret et al., „Billboard
clouds", EGSR 2003 (DOI 10.1145/777792.777850); für Landschaften: Behrendt et
al. 2005 (DOI 10.1111/j.1467-8659.2005.00876.x). Übergang ohne Sprung:
Blend/dither zwischen Mesh und Impostor über einige Meter Distanz plus TAA
(survey: https://www.elopezr.com/temporal-aa-and-the-quest-for-the-holy-trail/).

Die „Keine-LOD-Meshes-mehr"-Antwort Epics ist **Nanite Foliage**
(Epic, als Experimental-Feature dokumentiert, gezeigt am
The-Witcher-4-Techdemo-Wald;
https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage).
Laut Doku scheiden klassische Wege aus: Alpha-Masking (Overdraw, teure Maske,
flache Karten), reine Nanite-Dreiecke (schlechtes Cluster-Culling/Simplifizierung,
Platzbedarf), World-Position-Offset (per-Vertex-Kosten, konservative Cluster-
Bounds); stattdessen Instancing, Skinned Meshes, Voxelisierung und Animation.
Das ist der Beleg, dass „individuelle Blätter überall" ohne Nanite-artige
Vernetzung teuer bleibt — wir brauchen die LOD-Kette schon.

Punktbasierte/3D-Gaussian-Splatting-Darstellung von Vegetation (2024–2026)
bewegt sich noch überwiegend in Rekonstruktion/Forschung, nicht als
Engine-Asset-Pfad: Wald-Rekonstruktion per Novel View Synthesis vs.
Photogrammetrie (https://arxiv.org/abs/2410.05772), animierbare Bäume
(https://arxiv.org/abs/2510.22213), windgetriebene Vegetation als 4DGS
(https://arxiv.org/abs/2609.17810). Für uns 2026 kein produktionsreifer Weg.

Anti-Aliasing dünner Geometrie: **Hashed Alpha Testing** (Wyman & McGuire,
i3D 2017) löst das Verschwinden alpha-getesteter Silhouetten mit der Distanz
(https://casual-effects.com/research/Wyman2017Hashed/index.html, DOI
10.1145/3023368.3023370); Referenz-Implementierung in three.js
(`alphaHash`, Schwellwert aus Hash zweier logarithmischer Skalen:
https://github.com/mrdoob/three.js/blob/dev/src/renderers/shaders/ShaderChunk/alphahash_pars_fragment.glsl.js).
Alpha-to-Coverage braucht MSAA und ist in wgpu nur ein Pipeline-Flag
(`MultisampleState.alpha_to_coverage_enabled`,
https://docs.rs/wgpu/latest/wgpu/struct.MultisampleState.html); pro Sample
dithered zu zeichnen verlangt Sample-Rate-Shading und wird schnell teuer —
Hashed Alpha läuft auf Pixel-Rate.

## 3. Prozedurale Baum-Erzeugung

- **Space Colonization** (Runions, Lane, Prusinkiewicz, Eurographics NPH
  2007): Attraktorpunkte um die Krone, Äste wachsen zu ihnen — gut für
  natürlich-lückige Kronen und Büsche
  (http://algorithmicbotany.org/papers/colonization.egwnp2007.html).
- **Selbstorganisierende Baummodelle** (Palubicki et al., SIGGRAPH 2009):
  Raumkonkurrenz um Licht, hormonaler Abtransport — schönste Kronen, teurer
  (http://algorithmicbotany.org/papers/selforg.sig2009.html).
- **Weber & Penn**, „Creation and rendering of realistic trees", SIGGRAPH
  1995 (DOI 10.1145/218380.218427): parametrische Recursion, De-facto-Standard
  der „SpeedTree-artigen" Generatoren.
- **L-Systeme**: Prusinkiewicz & Lindenmayer, „The Algorithmic Beauty of
  Plants", komplett als PDF frei (http://algorithmicbotany.org/papers/abop/abop.pdf);
  besser für Gräser/Büsche/Blüten als für harte Bäume.
- Rust/Open Source: `bevy_procedural_tree`
  (https://crates.io/crates/bevy_procedural_tree, MIT OR Apache-2.0, Port des
  JS-Projekts ez-tree) und `bevy_flora`
  (https://crates.io/crates/bevy_flora, wachsende parametrische Bäume und
  Sträucher). Blattkarten/Atlas aus prozeduralen Blättern erzeugen (Quads in
  Kronenkugeln), Nadelbäume als Karten mit Tiefenparallax, Laub als
  Blattcluster, Totholz als eigene Meshes aus den selben Astpfaden, Variation
  über Hash-Skalierung/-Rotation pro Instanz — Standardpraxis, hier als
  Entwurf markiert.

## 4. Beleuchtung

- **Laub-Transluzenz**: der „Subsurface Profile"-Shading-Modell von Unreal
  Engine existiert
  genau für Laub/Haut/Wachs (Blatt-Cards mit Zwei-Seiten-Beleuchtung und
  Transluzenzfarbe;
  https://dev.epicgames.com/documentation/en-us/unreal-engine/subsurface-profile-shading-model-in-unreal-engine).
  Ohne Zusatzaufwand übertragbar: Wrapping-Diffuse + gegen die Sonne
  durchscheinende Blattfarbe.
- **Kronen-Selbstverschattung**: pro Vertex gebackene Ambient Occlusion und
  „Kugel-Normalen" (Normals der Kronenkugel für konstantes Diffus-Licht im
  Blattinneren) sind die klassische, in vielen Talks erwähnte Kombination —
  eine einzelne verifizierbare Primärquelle habe ich dafür **nicht** gefunden
  (s. §8). Verlässlich belegt ist nur, dass GOT Gras im Nahbereich einzeln
  und Feldwirkung gezielt gestaltet (s. §5-Quelle).
- **Schatten von Millionen Bäumen**: nur noch near-field Bäume als echte
  Shadow-Caster; Fernwald wirft entweder keinen oder gebackenen/flächigen
  Schatten — die GPU-driven-Pipeline (§1, Haar & Aaltonen) cullt auch
  Shadow-Caster auf der GPU; UE 5.6 dokumentiert Voxelisierung im
  Nanite-Foliage-Pfad (§2). Wind: „Dynamic Wind for Nanite Foliage" mit
  lokalen Kräften und Push-Kapseln, die Pflanzen verbiegen
  (https://dev.epicgames.com/documentation/en-us/unreal-engine/dynamic-wind-for-nanite-foliage-in-unreal-engine);
  GOT animiert jeden Grashalm prozedural auf der GPU (s. o., §5-Quelle).

## 5. Bodenvegetation

Ghost of Tsushima rendert **jeden Grashalm einzeln auf der GPU**, mit eigener
prozeduraler Erscheinung und Animation, und zeigt Methoden, wie Tausende
Halme wie ein natürliches Feld wirken: Eric Wohllaib, „Procedural Grass in
'Ghost of Tsushima'", GDC 2021
(https://www.gdcvault.com/play/1027033/Advanced-Graphics-Summit-Procedural-Grass).
Alternative Shell-Texturing: aus dem „Fur"-Ansatz von Lengyel et al.,
„Real-time fur over arbitrary surfaces", I3D 2001
(DOI 10.1145/364338.364407) ableitbar — mehrere Schalen über dem Boden mit
aufgelöster Halmmaske; kein Geometry-Shader nötig. Für unser Sim-Modell
liegt die Stärke bei instanzierten Halmen: Dichte/Typ/Feuchte/Alter je Zelle
sind bereits vorhanden; Farbvariation nach Feuchte und Jahreszeit ist
Feld-Lookuptabelle im Shader (Entwurf, aus unseren Daten ableitbar).
Schilf am Ufer: gestaffelte Halme entlang der Wasserlinie — die
`distance-to-water`-Felder existieren in der Sim bereits.

## 6. Rangliste für unseren Fall (größter sichtbarer Gewinn je Aufwand)

Alle Kosten sind **Schätzungen** für M4 Max, 720×720, gedacht zur
Priorisierung, nicht als Messung.

1. **GPU-Platzierung + indirekte Draws (HZD-Muster).** Größter Hebel, weil
   alle Eingabefelder schon je Zelle existieren und die Platzierung die
   Fern-Sicht prägt. Skizze: 1 Compute-Pass über Kachelblöcke → Instanzliste
   (Position/Jitter/Typ/Alter/LOD) in GPU-Puffer → Frustum/Hi-Z-Cull-Pass →
   wenige `draw_indexed_indirect` pro Asset-Typ. Schätzung: eine
   Instanzliste ~100k Bäume + ~1M Grashalme ist auf dem M4 Max unkritisch
   (HZD lief auf PS4); Compute-Platzierung nur bei Feldänderung neu.
   Fallstricke (wgpu/Metal): Hi-Z braucht lineare Tiefe — Depth-Texturen sind
   in wgpu nicht als Storage bindbar, also separaten R32F-Tiefen-Pass
   rendern (eigene Einschätzung); Multi-Draw-Indirect-Unterstützung ist an
   Backend-Features geknüpft, vorab `wgpu::Features` am Gerät prüfen;
   deterministische Hashes **ganzzahlig** (WGSL-Float-Präzision).
2. **Octahedral Impostors als Mittel-LOD + Hashed Alpha/TAA.** Für
   Kartensymbol-Bäumen ideal: ein Quad pro Baum, Atlas je (Typ, Altersklasse,
   2–3 Größenstufen), Hemi-Octahedron-Mapping im Vertex-Shader (Brucks,
   §2). Skizze: Backen einmal beim Start (Render-Pass je Typ/Alter → Atlas
   + Tiefenkarte), im Vertex-Shader Kamera-Richtung → Octahedron-UV, im
   Fragment hashed alpha statt Cutout. Schätzung: Backen Minuten, Laufzeit
   fast nur Fillrate; Übergänge blendfrei, weil Silhouette und Farbe
   zwischen Mesh und Impostor fast identisch sind. Fallstricke: PDO/POM
   sind in wgpu kein Konzept (Pixel-Depth-Offset existiert nicht in WebGPU) —
   Verschnitt-Kanten dann ohne echte Verdeckung akzeptieren oder Depth-Output
   nachbauen; Atlas ohne Mip-Alias (alphatestete Mips mit Distanz
   konservativ machen).
3. **Instanzierte Grashalme im Nahbereich (GOT-Muster) + Farbfelder.**
   Skizze: pro Kachel Halme aus (Dichte, Feuchte, Typ) ziehen, 2–3
   Dreiecke pro Halm, Wind als 2D-Gust-Feld im Vertex-Shader, Farbwahl
   direkt aus den Sim-Feldern; fern wächst der Wald ins Kronendach-Feld
   (besteht in der Sim bereits). Schätzung: bei Kamerafenster ~50×50 m und
   Dichte ~100 Halmen/m² ~250k Halme — machbar; Flimmern vermeiden durch
   Hash-Streuung statt Raster und Hashed-Alpha-Silhouetten.

Kombiniert ergibt das unsere Diorama-Kette: Kronendach-Feld (Totalen) →
Impostor-Wald (Mittel) → Symbol-Meshes (nah) → Grashalme/Schilf (sehr nah);
jede Stufe ist eine reine Funktion der Sim-Felder und damit über den
Zeitraffer stabil.

## 7. Frei lizenzierte Quellen und Assets

- **Poly Haven**: CC0 (https://polyhaven.com/license) — Texturen, HDRIs,
  Modelle.
- **ambientCG**: CC0 1.0 (https://ambientcg.com/licenses) — Materialien.
- **Quaternius**: seit 28.8.2026 **nicht mehr CC0**, sondern Quaternius
  Asset License v1.0 (kostenlos, kommerziell, kein Credit, keine Weitergabe
  der Assets als Assets; https://quaternius.com/license.html) — für uns
  brauchbar, aber der verbreitete „Quaternius ist CC0" ist veraltet.
- Code: `bevy_procedural_tree` (MIT OR Apache-2.0, §3); ImpostorBaker hat
  **keine Lizenzdatei** (GitHub-Repo, Stand des Repos verifiziert) — als
  Referenzimplementierung lesen, nicht kopieren. L-System- und
  Space-Colonization-Papers sind frei zugänglich (§3, algorithmicbotany).

## 8. Nicht verifiziert / offengelegt

- Die Einheit hinter HZDs „~250–265 avg busy load on GPU" ist aus der
  Slide-Extraktion nicht sicher (vermutlich µs); Zahl daher nur mit Vorbehalt.
- Eine einzelne Primärquelle für „Kugel-Normalen + per-Vertex-AO in Kronen"
  habe ich nicht gefunden; die Kombination ist Branch-Wissen, kein
  dokumentierter Satz aus einer der Quellen.
- „Mikroflächen-Modelle für Wald-BRDF" (canopy-microfacet BRDF): ein
  real-time-Paper mit genau diesem Fokus konnte ich nicht verifizieren; die
  auffindbaren Wald-BRDF-Arbeiten sind Remote Sensing, nicht Rendering. Für
  unseren Kronendach-Teppich genügt unser eigenes Feld plus Parallax —
  kein zitiertes BRDF-Modell.
- Far Cry 5-Details jenseits des Talk-Titels (Vegetation im Speziellen)
  habe ich nicht gelesen; der Talk ist nur als Referenz genannt.
- GDC-Vault-Seiten sind teils Mitgliedskonten; Abstrakts der Talks sind
  frei verifizierbar, Slides von HZD nur über die Archiv-Kopie.
- Meine Zugriffe auf Guerrillas Site scheiterten (Timeouts), und die
  Web-Suchmaschinen blockierten Maschinenzugriffe; die PDF-Extraktion der
  HZD-Slides erfolgte über die GDC-2017-CDN-Kopie im Internet-Archiv.
