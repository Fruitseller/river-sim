# Gegenentwurf „Säulenwelt": ein Renderer ohne Dreiecke, dessen Licht in der Welt wohnt

Issue #344, radikaler Gegenentwurf zur Raster-Hauptlinie (`docs/ARCHITECTURE.md`).
Teilt mit ihr nur `crates/scene`. Stand 2026-12-21, geprüft gegen wgpu 31.0.1.

## 0 Kurzfassung

Die Säulenwelt rasterisiert nichts. Die Insel ist ein Gitter senkrechter
**Säulen**. Jede Säule trägt einen kurzen, sortierten Stapel von Intervallen:
Fels/Boden, Überhang, Wasser, Kronenraum, Talnebel, Wolke. **Ein** Compute-Tracer
läuft hierarchisch durch eine Min-Max-Pyramide über diese Säulen und liefert
Primärsichtbarkeit, Spiegelung, Brechung, Schatten und indirektes Licht. Weil die
Sonne fest steht und sich die Welt nur im Sim-Takt ändert, rechnet die Säulenwelt
das Licht **in Weltkoordinaten** und nicht je Bild. Sonnensichtbarkeit sowie
Himmels- und Mehrfachlicht liegen in einem Atlas über (x, z), den derselbe Tracer
mit begrenztem Budget und kohärenten Strahlbündeln nachführt. Das Bild liest diese
Felder aus und verfolgt je Pixel nur, was vom Blickwinkel abhängt: Wasser, Glanz,
Nebel. In Bewegung entsteht so ein fast deterministisches Bild. Steht die Kamera,
läuft ein eingebauter Referenz-Pfadverfolger. Es gibt keine LOD-Kacheln, kein
Popping und keine Instanzpuffer für die Millionen Bäume.

## 1 Die Wette

Eine generische Pipeline muss beliebige Szenen tragen, wir haben eine einzige.
Der Entwurf setzt darauf, dass die Besonderheiten dieser Welt keine
Einschränkungen sind, sondern die Beschleunigungsstruktur:

| Eigenschaft der Welt | Raster-Hauptlinie | Säulenwelt |
| --- | --- | --- |
| ein Höhenfeld, fast überall 2,5D | Quadtree-Kacheln mit Verschiebung, LOD-Übergänge | Das Höhenfeld *ist* die Beschleunigungsstruktur und zugleich die UV-Parametrisierung des Licht-Atlas |
| Wasser als zweite Höhenschicht | eigene Fläche, Brechung aus dem Tiefenpuffer | ein Medium-Intervall über dem Bett; Tiefe, Brechung und Trübung ergeben sich aus dem Strahl |
| Vegetation als Felder für Dichte, Art und Alter | GPU-Instanzen plus Schattenkarten | implizite Bäume aus Hash und Feldern, null Byte je Baum |
| feste Sonne, langsame Welt | Licht je Bild im Bildraum | Licht im Weltraum: es konvergiert über viele Bilder und bleibt beim Kameraflug gültig |
| alles deterministisch aus Feldern | — | gleiche Szene ergibt gleiche Pixel; ein Referenzbild prüft die Näherungen |

Die Godot-Linie hat diese Richtung schon begonnen: `SunBake.gd` backt die
Schattenhöhe je Texel, `SkyBake.gd` eine Himmelskarte des Geländes. Die
Säulenwelt führt sie zu Ende. **Alles Licht, das nicht vom Blickwinkel abhängt,
wird in der Welt gerechnet. Was davon abhängt, wird genau verfolgt.**

Verworfene Kerne (kurz, damit die Entscheidung nachvollziehbar bleibt):

| Richtung | Urteil |
| --- | --- |
| Sparse Voxel/Brick-Map der oberflächennahen Schale | als Kern verworfen. Die Welt ist 2,5D, und ein Höhenfeld ist die verlustfreie Kompression dieser Schale. Voxel kosten bei 2-cm-Auflösung Gigabytes und verlieren die (x, z)-Parametrisierung, an der das Atlas-Licht hängt. Bricks höchstens lokal als Cache der Fels-Schale. |
| Neuronale Darstellung | als Kern zu früh. wgpu ≥ 29 hat `EXPERIMENTAL_COOPERATIVE_MATRIX`, das auf Metal simdgroup-Matrizen erzeugt; kleine MLPs sind damit machbar. Training, Datensatz und Determinismus wären aber ein eigenes Projekt. Ausbaustufe: Synthese von Materialdetail aus Feldern (§ 7). |
| Raster für die Primärsicht, Licht per Höhenfeld-Pfadverfolgung | sicherer **Pivot**, falls der Primär-Trace zu teuer ist (§ 8), aber kein Gegenentwurf: Der Primärstrahl ist der billigste und kohärenteste Strahl, und die Bäume wären wieder Millionen Instanzen. |
| Hardware-Raytracing | wgpu hat seit v29 (März 2026) Beschleunigungsstrukturen und Ray Queries auf Metal, hinter `EXPERIMENTAL_RAY_QUERY`; Ray-Tracing-Pipelines kamen in v31 nur experimentell dazu. Nicht vorausgesetzt, aber Kandidat für einen A/B-Vergleich: Baum-Slots als AABB-BLAS. |
| Radiance Cascades | kein Gegensatz, sondern eine mögliche Organisation des Atlas (Kaskaden auf der Höhenfeld-Oberfläche, § 4.2); nach dem MVP prüfen. |

## 2 Kernalgorithmus und Datenstrukturen

### 2.1 Der Säulenatlas

Ein gemeinsames 2D-Gitter für alle Schichten. Level 0 hat 5760², das ist die
achtfache Sim-Auflösung, 0,0195 Einheiten je Texel. Zur Einordnung: In der
`nah`-Kamera (FOV 55° vertikal, Abstand 16, intern 2316 px breit) trifft ein
Texel auf etwa 1,6 interne Pixel. Feineres Relief kommt prozedural mit
beschränkter Amplitude hinzu (§ 3.1).

| Schicht | Inhalt | Format, Auflösung | Speicher |
| --- | --- | --- | --- |
| `bed` | verfeinerte Höhe aus Fels und Boden, Flussbett eingeschnitten | R16Unorm über 0…24 Einheiten (Schritt 3,7·10⁻⁴), 5760²; Feature `TEXTURE_FORMAT_16BIT_NORM` | 66 MB |
| `pyr` | je Knoten: `lo`, `hi` über **alle** Schichten, Medien-Majorante, maximale Steigung | RGBA16Float, ab 2880², volle Mip-Kette, konservativ gerundet | 88 MB |
| `ovh_lo`, `ovh_hi` | Unter- und Oberseite von Überhängen (Dicke 0 = keiner) | R16Unorm in einem spärlichen Kachel-Pool (≈ 10 % Steilfels) | ≈ 15 MB |
| `water` | Wasserspiegel: Meer, Seen (`filled`/`waterLevel`), Flüsse (Bänder gerastert) | R16Unorm, 2880² | 17 MB |
| `canopy_lo/hi` | Kronenraum über dem Boden | RG16Unorm, 2880² | 33 MB |
| Felder | `color`, `surface`, `cover`, `flow`, `veg`/`vegClass`/`riparian`, Lithologie, `barAge`, `sed`, `rain`, `temperature`, `plume` | 720², gemischt | ≈ 45 MB |
| Lichtsäulen | Schattenhöhe, Verdecker-Abstand, Kronen-Transmission, Wolkenschatten | RGBA16Float, 2880² | 66 MB |
| Strahlungsatlas | einfallende Strahlung SH-L1 (RGB) für Bett und Kronendach-Oberseite | 2 × 1440² × 24 B | 100 MB |
| Horizont-AO / Bent Normal | Kontaktdetail für den Atlas | RGBA8, 2880² | 33 MB |
| Bildpuffer | Treffer, Normale, Material, Bewegung, Historie, Momente; Ausgabe-Historie | 2316×1410 bzw. 3456×2104 | ≈ 650 MB |

Insgesamt ≈ 1,1 GB, auf dem M4 Max mit gemeinsamem Speicher unkritisch.
Außerhalb des Inselquadrats ist das Meer eine analytische Ebene mit
Wellennormalen, dahinter der Himmel.

### 2.2 Ein Tracer für alles

Die Traversierung ist die klassische Min-Max-Mipmap über einem Höhenfeld
(Tevs et al. 2008, Dick et al. 2009) mit einer Änderung: Ein Knoten begrenzt
nicht eine Fläche, sondern die **Vereinigung aller Intervalle** seiner Säulen.
Ein Strahl, der über `hi` hinwegläuft, überspringt den ganzen Knoten. Sonst geht
es abwärts bis zu der Stufe, die der Strahlkegel verlangt. Dort werden die
Schichten der Säule einzeln geschnitten.

```wgsl
// Säulen-Pyramide: r = lo, g = hi (über alle Schichten), b = Medien-Majorante, a = max. Steigung
@group(0) @binding(0) var pyr: texture_2d<f32>;
@group(0) @binding(1) var<uniform> W: World;   // origin, texel (Level 0), top_level, seed

fn trace(o: vec3f, d: vec3f, cone: vec2f, t_max: f32, mask: u32) -> Hit {
  var t   = enter_island(o, d);
  var lvl = W.top_level;
  for (var i = 0u; i < MAX_ITER && t < t_max; i++) {
    let size = W.texel * f32(1u << lvl);
    let p    = o + d * t;
    let c    = vec2i(floor((p.xz - W.origin) / size));
    let node = node_bounds(c, lvl);                         // lvl 0: `bed` direkt, sonst Mip lvl−1 von `pyr`
    let t1   = column_exit(o, d, c, size);                  // Austritt aus der Säule (2D-Slab)
    let y_lo = min(p.y, o.y + d.y * t1);
    if (y_lo <= node.g) {                                   // Strahl berührt die Intervalle
      let want = lod_level(cone, t);                        // Stufe aus Strahlkegel-Breite
      if (f32(lvl) > want + 1.0) { lvl -= 1u; continue; }   // abwärts
      let h = intersect_column(o, d, t, t1, c, lvl, want, mask);
      if (h.kind != HIT_NONE) { return h; }
    }
    t = t1 + 1e-4 * size;                                    // nächste Säule
    let up = vec2i(floor(((o + d * t).xz - W.origin) / (2.0 * size)));
    if (any(up != (c >> vec2u(1u)))) { lvl = min(lvl + 1u, W.top_level); } // Elternknoten verlassen
  }
  return Hit();
}
```

`intersect_column` testet die Schichten in fester Reihenfolge: Bett, Überhang
(beide Seiten), Wasser, Kronenraum, Nebel. **Bett und Wasser werden exakt
geschnitten.** Innerhalb eines Texels ist die bilineare Fläche entlang eines
Strahls ein Polynom zweiten Grades in *t*, die Strahlhöhe ist linear, also
genügt eine quadratische Gleichung statt einer Sekantensuche. Das verhindert die
Löcher an Silhouetten, die einfache Sekanten-Tracer haben. Nur das prozedurale
Feindetail darüber braucht zwei Sekantenschritte. Ein Treffer meldet die
Schicht als Medium-Grenze (`HIT_BED`, `HIT_OVH`, `HIT_WATER_TOP`,
`ENTER_CANOPY`, `ENTER_FOG`). Was dann passiert, entscheidet der Aufrufer, nicht
der Tracer.

**Kein Popping:** `lod_level` liefert eine gebrochene Stufe. Der Blatttest
interpoliert die Höhen zweier Mitteltexturen (Mean-Mips von `bed`) mit dem
Bruchteil, also Geomorphing je Strahl und ohne Kacheln. Die Schranken `lo`/`hi`
stammen aus voller Auflösung und gelten deshalb für jede gröbere Fläche. Das
LOD folgt kontinuierlich der Pixelgröße (Ray Cones, Akenine-Möller et al. 2019),
eine Kachelgrenze, an der etwas umschlagen könnte, gibt es nicht.

### 2.3 Aufbau und Aktualisierung

Alle Schichten entstehen in Compute-Stufen aus den exportierten Feldern, in
dieser Reihenfolge: `bed` (Verfeinerung 720² → 5760² mit Geologie-Detail,
Flussbett aus `corridor_*`/`ribbon_*` eingeschnitten), `water`, `ovh_*`,
`canopy_*`, Pyramide. Eine vollständige Neuberechnung kostet geschätzt 3–5 ms,
verteilt auf zwei bis drei Bilder. Im Zeitraffer wird bei jedem Sim-Stand neu
gerechnet. Eine **Änderungsmaske** (|Δh| > ε, Material- oder Wasserwechsel,
dilatiert entlang der Sonnenrichtung, weil eine neue Kante auch flussabwärts im
Licht Schatten wirft) setzt das Vertrauen der betroffenen Atlas-Kacheln zurück.
Dreiecksnetze müssen dabei nicht neu gebaut, Instanzpuffer nicht neu befüllt und
LOD-Bäume nicht umgehängt werden.

## 3 Phänomene ohne Sonderpfade

### 3.1 Fels mit Überhängen

Die Simulation kennt keine Überhänge, also erfindet sie der Renderer, aber aus
den Feldern. An Steilfels (`rock`, Steigung über einer Schwelle) schneiden die
Schichtflächen der Lithologie (`lithBed`, `lithProvince`) die Wand. Harte Bänke
(`lithHardness` hoch) springen als **Härtlinge** vor, weiche weichen zurück. Eine
vorspringende Bank wird zum Überhang-Intervall: Die Säulen vor der Wandfußlinie
bekommen `ovh_lo`/`ovh_hi`, Luft darunter, Fels darin. Für den Tracer ist das
eine weitere Höhenschicht mit nach unten zeigender Unterseite. Das entspricht
dem Schichtmodell von Peytavie et al. (*Arches*, 2009) und Beneš & Forsbach
(2001), das ursprünglich *für die Erosionssimulation* entworfen wurde. Neu
skaliert ist es gerade wieder erschienen: Nilles & Müller (VMV 2025) rendern
große dynamische Mehrschicht-Höhenfelder per Ray Marching.

Feinere Rauheit (Klüfte, Rippen) bleibt eine beschränkte 3D-Verschiebung
innerhalb einer dünnen **Fels-Schale**. Dort wird mit lokaler Lipschitz-Schranke
geschritten (Segment Tracing, Galin et al. 2020): Die Pyramide trägt dafür die
maximale Steigung je Knoten (Kanal `a`), sonst überschätzt `p.y − H(p.xz)` an
Steilwänden den Abstand.

### 3.2 Eingeschnittenes Flussbett und Wasser mit Brechung

Bett und Wasserspiegel sind zwei Höhenschichten **desselben Gitters**. Die
Wassertiefe ist damit an jedem Punkt exakt `water − bed` und muss nicht aus
einem Tiefenpuffer geschätzt werden. Trifft ein Strahl `HIT_WATER_TOP`, wählt er
nach Fresnel stochastisch Spiegelung oder Brechung, im Echtzeitmodus
deterministisch beides bei glatter Fläche. Der gebrochene Strahl läuft mit
demselben `trace` zum Bett. Die Absorption entlang des Wegs ist analytisch
(Beer-Lambert, σ aus Trübung: `sed`, `streamMap`, im Meer `plume`). Daraus folgen
ohne Malen:

- der **türkise Flachwasserverlauf** aus Vorlage d: helles Sandbett unter wenig
  Wasser gegen tiefes Wasser über dunklem Grund,
- die **Kiesbank, die unter Wasser weiterläuft**, sichtbar bis zur
  Lichtauslöschung, mit korrektem Brechungsversatz. Das ist der erste
  Schwerpunkt des Issues: vom Kolk am Prallhang über das bewegte Wasser bis zur
  trockenen Bank,
- die **Sedimentfahne** als streuendes Medium statt als Farbschicht,
- **Spiegelungen** der Gipfel im See mit richtiger Parallaxe, auch wenn der
  Gipfel außerhalb des Bildes liegt.

Die Wasserbewegung steckt in den Normalen (Strömungsfeld `flow`,
Tessendorf-Spektrum fürs Meer), nicht in der Geometrie. Stromschnellen und
Brandung sind ein Schaum-Anteil an der Oberseite des Wasser-Intervalls.
Kaustiken gibt es als optionale Lichtsäulen-Stufe: Sonnenstrahlen werden durch
die Wassernormalen gebrochen und auf dem Bett gesammelt (Prinzip wie Evan
Wallaces WebGL-Wasser).

### 3.3 Millionen Bäume

Das Baum-Slotgitter hat 2880², vier Slots je Sim-Zelle in jeder Richtung. Ob ein
Slot einen Baum trägt und wie dieser aussieht, folgt **ausschließlich** aus
Feldern und einem Hash. Gespeichert wird nichts:

```wgsl
fn tree_at(s: vec2i) -> Tree {
  let f = textureLoad(veg_tex, s >> vec2u(2u), 0);     // Dichte, Art, Alter, Auwald (720²)
  let r = pcg4(vec2u(s), W.seed);                      // deterministisch für jeden Strahl gleich
  var t: Tree;
  t.alive = r.x < f.x * W.tree_fill;
  t.pos   = slot_center(s) + (r.yz - 0.5) * 0.8 * W.slot;
  t.base  = bed_height(t.pos);
  t.h     = mix(W.h_young, W.h_old, f.z) * (0.8 + 0.4 * r.w);
  t.kind  = u32(f.y * 255.0);                          // Nadel- oder Laubform, Galeriewald
  return t;
}
// Im Kronen-Intervall [t_in, t_out]: 2D-DDA über Slots; je Slot die 2×2 Nachbarn,
// deren Krone hineinragen kann; Krone = Kegel/Ellipsoid + Büschel-Rauschen als SDF,
// ≤ 12 Sphere-Tracing-Schritte (Prinzip wie iq "Rainforest").
```

Bei einer Belegung von etwa 30 % sind das rund 2,5 Millionen individuelle Bäume
mit Schatten, ohne Instanzpuffer und ohne CPU-Arbeit. Wird der Strahlkegel
breiter als ein halber Slot-Abstand, wechselt der Kronenraum stetig zu einem
**statistischen Medium**: Kronendach-Oberfläche mit Hotspot-BRDF plus
Transmission aus der Dichte (Decaudin & Neyret 2004, SGGX für den Ausbau). Die
Auswahl je Pixel ist stochastisch mit der Wahrscheinlichkeit aus dem
Footprint-Verhältnis, TAA mittelt sie. So wird das Diorama zur Wald-Textur und
die Nahsicht zum Wald aus Einzelbäumen, ohne Umschaltkante.

### 3.4 Wolken, Talnebel, Luft

Nebel und Wolken sind Intervalle mit Dichte, die Majorante steht in der
Pyramide. Leerraum-Überspringen gibt es damit gratis, und dieselbe Traversierung
liefert Delta-/Ratio-Tracking im Referenzmodus (Novák et al. 2018) sowie
gejittertes Ray Marching in Echtzeit. Die Dichten kommen aus Feldern:

- **Wolken** über den Kämmen dort, wo die Simulation Regen ablegt (`rain` ist
  orographisch), modelliert mit 3D-Rauschen nach Schneider (Nubis).
- **Talnebel** als Kaltluftsee: Seine Dicke folgt der Talform
  (`max_R(h) − h`, gefiltert), dämpfen lassen ihn Temperatur und Wassernähe.
- **Luftperspektive und Himmel** aus Hillaires LUTs (2020).

Weil der Nebel dieselben Lichtsäulen liest wie das Gelände, entstehen
Lichtschächte durch Talkerben und Baumkronen ohne eigenes Verfahren.

### 3.5 Was das Modell nicht abbildet

Einzelne Gischt-Tropfen, Wasserfälle als echte Vorhänge, Äste und Stämme unter
einem Pixel. Gischt erscheint deshalb als Schaum- und Dunst-Medium, nicht als
Partikel. Wer Partikel will, braucht eine Raster-Überlagerung, und das wäre der
erste Sonderpfad (§ 6).

## 4 Licht: der Weltatlas

### 4.1 Lichtsäulen (Sonne)

Für jede Säule (2880²) speichert die Lichtsäule die Höhe, unterhalb derer die
Säule im Schatten undurchsichtiger Verdecker liegt (wie `SunBake`), dazu den
Abstand zum Verdecker, die optische Dicke der Kronen über der Säule entlang der
Sonne und die Wolkentransmission. Die Sonnensichtbarkeit eines **beliebigen**
Punkts (Boden, Krone, Wasserkörper, Nebel) ist damit ein einziger Lookup. Die
Halbschattenbreite folgt aus dem Verdeckerabstand und dem Sonnenradius (0,27°):
10 Einheiten Abstand ergeben in `nah` etwa 8 px weichen Rand, ein PCSS-Prinzip,
aber im Weltraum. Den Schatten einzelner Bäume auf dem Boden liefert ein kurzer
Sonnenstrahl je Pixel, der nur das Kronen-Intervall der Säulen zur Sonne hin
prüft. Er ist deterministisch und rauscht nicht. Schattenkarten und Kaskaden
gibt es nicht.

### 4.2 Strahlungsatlas (Himmel, Mehrfachlicht)

Je Atlas-Texel (Bett und Kronendach-Oberseite, 1440²) liegt die einfallende
Strahlung als SH-L1 (RGB). Der Atlas wird mit derselben `trace` nachgeführt. Am
Treffer liest er **den Atlas selbst** (Rückkopplung = unendlich viele
Reflexionen, wie DDGI oder Lumens Radiance Cache). Der Kniff gegenüber
Bildraum-GI: In Weltkoordinaten lassen sich die Strahlen **kohärent bündeln**.

```wgsl
// Ein Bild = je Kachel EINE Richtung: alle Texel einer 64²-Kachel schießen parallel
// in dieselbe (stratifizierte) Richtung → Speicherzugriffe kohärent wie bei einem Sonnen-Bake.
@compute @workgroup_size(8, 8)
fn atlas_update(@builtin(global_invocation_id) g: vec3u) {
  let tile = work[g.z];                               // Priorität: sichtbar × veraltet × geändert
  let x    = tile.origin + g.xy;
  let dir  = stratified_sphere(tile.frame, tile.id);  // gleiche Richtung für die ganze Kachel
  let s    = atlas_surface(x);                        // Bett- bzw. Kronen-Oberseite
  let h    = trace(s.p + s.n * EPS, dir, CONE_DIFFUSE, INF, OPAQUE | MEDIA);
  let L    = select(sky(dir) * sun_free(dir), atlas_exitant(h), h.kind != HIT_NONE);
  sh_ema(x, dir, L, tile.alpha);                      // α aus Kachel-Vertrauen (Änderungsmaske)
}
```

Kontaktdetail unterhalb der Atlas-Auflösung kommt aus Horizont-AO bzw. Bent
Normals auf 2880² (Line-Sweep, Timonen 2013). Ob der Atlas später als
**Radiance Cascades** auf der Höhenfeld-Oberfläche organisiert wird (feine
Kaskade mit wenigen Richtungen und kurzen Intervallen, grobe mit vielen
Richtungen und langen), ist die naheliegende Verbesserung nach dem MVP. Split
Radiance Cascades (Freeman & Sannikov 2026) zeigen 3D-Weltraum-Probes in Echtzeit.

### 4.3 Was je Pixel bleibt

Pro Pixel wird verfolgt, was vom Blickwinkel abhängt: Spiegelung und Brechung
am Wasser, Glanz auf nassem Fels und Eis, Nebel und Luft entlang des Sehstrahls.
Glatte Oberflächen bekommen einen einzigen, deterministischen Strahl. Raue
bekommen einen GGX-gejitterten, dessen Rauschen ein kleiner zeitlicher Filter
aufnimmt.

### 4.4 Rückfall an Steilwänden

Der Atlas über (x, z) hat auf fast senkrechten Wänden kaum Texel je Fläche, und
genau dort, an der Felswand am Prallhang, setzt das Issue seinen ersten
Schwerpunkt. Pixel mit |n.y| < 0,35 holen ihr indirektes Licht deshalb selbst:
ein kosinusverteilter Strahl je Pixel, am Treffer der Atlas (wie Lumens Final
Gather), zeitliche und räumliche Wiederverwendung nach ReSTIR GI (Ouyang et al.
2021). Hier lebt das meiste Restrauschen des Entwurfs (§ 6).

## 5 Echtzeit-Strategie

**Wavefront statt Megakernel.** Apple-GPUs verlieren bei langen, verzweigten
Schleifen mit vielen Registern Belegung. Die Pässe trennen deshalb Strahltypen
in Warteschlangen, deren Größe ein Zähler für indirekte Dispatches liefert. Das
Verdichten der Warteschlangen läuft über Subgroup-Operationen (`Features::SUBGROUP`
auf Metal).

```rust
pub fn encode(&mut self, enc: &mut wgpu::CommandEncoder) {
    let mut cp = enc.begin_compute_pass(&Default::default());
    self.atlas.update(&mut cp, self.budget.atlas_rays);      // Welt: Licht nachführen
    self.primary.dispatch(&mut cp, self.internal);           // Treffer + Warteschlangen
    for q in [Queue::Reflect, Queue::Refract, Queue::Steep, Queue::Volume] {
        self.secondary.dispatch_indirect(&mut cp, q);        // kompakt, kohärenter Strahltyp
    }
    self.shade.dispatch(&mut cp, self.internal);             // Material + Lichtsäule + Atlas
    self.resolve.dispatch(&mut cp, self.output);             // Akkumulation, TAAU, Tonemapping
}
```

**Samples je Pixel:** 1 Primärstrahl (Jitter für das Anti-Aliasing), 1 kurzer
Sonnenstrahl durch den Kronenraum, auf Wasser 1–2 Sekundärstrahlen, an
Steilwänden 1 Final-Gather-Strahl. Hinzu kommen rund 2 Millionen kohärente
Atlas- und Lichtsäulen-Strahlen je Bild, unabhängig von der Pixelzahl.

**Kamerafahrt.** Primärtreffer sind exakt, also sind die Bewegungsvektoren exakt
und die Reprojektion ist sauber. Sonnenlicht und Himmels-/GI-Licht sind
Weltdaten und hängen nicht von der Bildhistorie ab. Wird eine Fläche sichtbar,
die vorher verdeckt war, ist sie **im ersten Bild richtig beleuchtet**: kein
schwarzer oder rauschender Saum, wie ihn Bildraum-Akkumulation hinter
bewegten Kanten hat. Zeitlich gefiltert werden nur die stochastischen Reste
(raue Glanzlichter, Volumen, Steilwand-Rückfall), mit Historien-Verwerfung über
Gradienten nach A-SVGF (Schied et al. 2018). ReSTIR DI braucht es nicht: Es
gibt eine Sonne und den Himmel.

**Stillstand → Referenz.** Bewegt sich die Kamera nicht mehr, wächst das
Atlas-Budget auf etwa 8 Millionen Strahlen je Bild. Nach etwa 0,5 s blendet die
Akkumulation gewichtet nach Sample-Zahl zu **echter Pfadverfolgung je Pixel**
über: Flächensonne, Himmel, vier Reflexionen, Volumen mit Delta-Tracking,
Dünnlinsen-Tiefenschärfe. Nach wenigen Sekunden steht ein Referenzbild. Dieser
Modus ist zugleich die **Wahrheitsprüfung**: Die Differenz zwischen Atlas-Bild
und Referenz misst die Fehler der Näherungen, und sie misst auch die der
Raster-Hauptlinie bei gleicher Kamera.

**Zeitraffer.** Jeder Sim-Stand bringt neue Felder, die Schichten werden neu
gebaut (§ 2.3). Der Atlas wird in den Kacheln der Änderungsmaske bevorzugt
nachgeführt, sein Licht hinkt dort 0,2–0,5 s hinterher. Das ähnelt der
Schattenblende von `SunBake`, nur für das gesamte Licht.

**Upscaling.** Intern 2316×1410, eigenes TAAU in WGSL (Struktur nach FSR 2).
MetalFX ist über wgpu nicht erreichbar, höchstens über `as_hal` und eigene
Metal-Bindings, und das wäre ein Risiko. Eine eigene Option dieses Entwurfs:
Das Licht skaliert **nicht** mit der Pixelzahl. Nativ 3456×2104 kostet nur
Primär-Trace und Shading mehr (Schätzung +4–6 ms) und erspart die Artefakte
des Upscalings. Messen.

## 6 Kosten

Annahmen: Die M4-Max-GPU (40 Kerne, 5120 ALUs) hat theoretisch etwa 16–17
TFLOPS FP32 und 546 GB/s. Für verzweigte Ray-March-Schleifen setze ich
**25–35 % Auslastung** an, also etwa 4–5·10¹² einfache Operationen je Sekunde,
und rund 40 Operationen je Traversierungsschritt einschließlich Texturzugriff.
Für primäre `nah`-Strahlen erwarte ich 60–150 Knotenbesuche: Die oberen
Bildzeilen schauen nur etwa 4° unter den Horizont über eine Insel mit bis zu
24 Einheiten Relief. **Diese beiden Zahlen sind die Hauptunsicherheit und der
Zweck des MVP.**

| Posten (intern 2316×1410 = 3,27 Mpx) | Arbeit | Schätzung |
| --- | --- | --- |
| Primärstrahlen, Ø 90 Schritte | 1,2·10¹⁰ Ops | 2–4 ms |
| Wasser: Spiegelung + Brechung (≤ 25 % der Pixel) | 4·10⁹ | 0,8–1,5 ms |
| Implizite Bäume (`nah`, 40 % der Pixel im Kronenraum) inkl. Sonnenstrahl | 3–5·10⁹ | 1–2 ms |
| Fels-Schale (≈ 15 % der Pixel) | 1·10⁹ | 0,3–1 ms |
| Material + Lookups von Lichtsäule und Atlas | 3,3·10⁹ | 1–1,5 ms |
| Steilwand-Final-Gather + ReSTIR-GI-Wiederverwendung | — | 0,5–1,5 ms |
| Atlas + Lichtsäulen nachführen (≈ 2 M kohärente Strahlen) | 5·10⁹ | 1–2 ms |
| Himmel und Luft (LUTs) | — | 0,3 ms |
| Wolken + Talnebel (halbe Auflösung, 48 Schritte) | — | 1,5–2,5 ms |
| Filter für Restrauschen | — | 1–1,5 ms |
| TAAU auf 3456×2104 + Bloom/Tonemapping | — | 1,5–2 ms |
| **Summe** | | **≈ 11–23 ms** (Ziel p95 ≤ 33,3 ms) |

Speicherbandbreite: Kohärente Primärstrahlen treffen die Pyramide fast nur im
Cache. Ohne Cache wären es 2 GB je Bild, ein Risiko, das das MVP mit Zählern
und Zeitstempeln misst. Die Atlas-Strahlen sind dank der Kachelbündel kohärent.
Weltupdates (3–5 ms) laufen verteilt neben dem Bildbudget, bei eingefrorener
Szene fallen sie weg.

## 7 Stärken und Schwächen gegenüber der Hauptlinie

**Was der Entwurf kann und die Raster-Hauptlinie grundsätzlich nicht:**

1. **Spiegelung und Brechung außerhalb des Bildes**, mit Parallaxe: Der See
   spiegelt den Gipfel hinter der Kamera, das Bett unter dem Wasser ist
   Geometrie und keine Tiefenpuffer-Schätzung. SSR scheitert an genau diesen
   Fällen.
2. **Ein Schatten für alles:** Gelände auf Wald, Wald auf Wasser, Kerbe auf
   Nebel, jeder einzelne von 2,5 Millionen Bäumen auf den Boden, im Diorama
   genauso wie in der Nahsicht. Es gibt keine Kaskadengrenzen, kein Shadow
   Acne und keine Mischung aus Strahlschatten und Schattenkarten mit Naht
   dazwischen.
3. **Mehrfachlicht mit Himmelsverdeckung** in Schluchten, farbiges Streulicht
   von sonnigen Wänden ins Tal, Wasserfarbe aus physikalischer Absorption.
4. **Durchgehendes LOD vom Diorama bis zur Kiesbank**, ohne Kacheln, Morph-Zonen
   und Popping, beschränkt nur durch die Pixelgröße.
5. **Ein eingebauter Referenz-Pfadverfolger** für beide Linien: Er beantwortet
   „wie falsch ist unser Licht?" mit einer Zahl statt mit Geschmack.
6. **Zeitraffer als Normalfall:** Ein Weltupdate besteht aus Feld-Uploads und
   Compute. Netz- und Instanz-Neubau fallen weg.

**Wo er schwächer ist (ehrlich):**

1. **Steilwände:** Höhenfeld und (x, z)-Atlas sind am schwächsten, wo das Issue
   seinen ersten Schwerpunkt setzt. Die Fels-Schale rettet die Geometrie, der
   Rückfall das Licht, aber dort rauscht es zuerst.
2. **Dünne Geometrie:** Stämme, Äste, Gischt-Tropfen und Grashalme lassen sich
   kaum ray-marchen; Silhouetten der Kronen brauchen TAA.
3. **Streifende Blicke** sind teuer: Die Kosten wachsen mit Pixeln × Schritten,
   einen frühen Z-Test gibt es nicht.
4. **Divergenz auf Apple-GPUs:** Ohne Wavefront und Verdichtung bricht die
   Auslastung ein. Die 25–35 % aus § 6 sind eine Annahme.
5. **Werkzeuge:** Es gibt keine Engine, keinen Material-Editor und keine
   fertigen Profiler-Ansichten. Fehlersuche heißt Debug-Ansichten im eigenen
   Code (`--set debug=iters|layer|atlas`).
6. **Wassergeometrie ist flach.** Wellen stecken in den Normalen, deshalb sind
   Silhouetten bei sehr flachem Blick glatt.

Neuronale Materialien (Zeltner et al. 2024, Vaidyanathan et al. 2023) passen
später als Ausbaustufe: Ein winziges MLP über kooperative Matrizen
(`EXPERIMENTAL_COOPERATIVE_MATRIX`, auf Metal simdgroup-Matrizen, gemischte
Genauigkeit seit wgpu 30) synthetisiert aus Lithologie, Abfluss und Bankalter
Mikro-Albedo, Rauheit und Verschiebung. Für den Beweis ist es nicht nötig.

## 8 Kleinster lauffähiger Beweis (1–2 Tage)

Eigenes Crate `experiments/river-renderer/crates/saeule` in einem eigenen
Worktree, Binärdatei `saeule shot|view|bench`. Mit der Hauptlinie geteilt wird
nur `crates/scene`. Gerendert wird nur in Compute, präsentiert über einen
Blit-Pass.

**Tag 1: trägt die Geometrie, und was kostet sie?**

1. Export laden. `bed` = `heights` bikubisch auf 2880² (im MVP 4×) plus
   beschränktes fBm. `water` aus Meer, `filled` und den gerasterten Bändern. In
   Compute die Pyramide mit `lo`/`hi`.
2. `trace_primary.wgsl` mit exaktem bilinearen Blatttest. Ausgabe: Albedo aus
   `color`, Normale, Tiefe. Kamera aus dem Manifest, Ausgabe-PNG in der Größe
   von `godot.png`. Seite an Seite mit Godot an Flussbogen, Mündung und Gipfel
   prüfen (Spiegelung, Achsen, Höhenmaßstab).
3. Zeitstempel-Abfragen und eine Heatmap der Iterationen für `nah`, `tal` und
   `diorama` bei 2316×1410.

**Abbruch nach Tag 1**, falls der Primär-Trace im Median über **8 ms** liegt
(schlechteste der drei Kameras) oder das p99 der Iterationen je Strahl über 300.
Dann wird die Säulenwelt als Primärsicht verworfen. Pivot: Raster-Primärsicht,
Licht bleibt beim Atlas (Hybrid aus § 1).

**Tag 2: trägt das Licht in Weltkoordinaten?**

4. Lichtsäulen über 2880² durch kohärente Sonnenstrahlen. Weicher Rand aus dem
   Verdeckerabstand.
5. Strahlungsatlas 1440² SH-L1 mit Rückkopplung, analytischer Himmel,
   Kachelbündel wie in § 4.2.
6. Wasser: Brechung mit Beer-Lambert und deterministischer Fresnel-Spiegelung.
7. **Referenzmodus:** Pfadverfolgung je Pixel (Sonne, Himmel, 4 Reflexionen),
   1024 Bilder akkumuliert. Differenzbild Atlas gegen Referenz. Clip einer
   Kamerafahrt (`saeule path`) über den Fluss bis zur Übersicht.

**Abbruch nach Tag 2**, falls (a) das Atlas-Bild nach 1 s Stillstand im Mittel
mehr als 10 % Luminanzfehler gegenüber der Referenz hat oder an der Felswand in
`nah` sichtbar Licht leckt oder verschmiert, oder (b) der Clip in ruhenden
Bildbereichen flimmert (Bild-zu-Bild-Δ über einer Schwelle), weil
Kachel-Updates sichtbar werden.

**Erfolg heißt:** ein A/B/C-Paar für `nah` (Godot, Säulenwelt mit Atlas,
Säulenwelt als Referenz), Bildzeiten, Heatmap und Clip. Bäume, Überhänge und
Wolken fehlen absichtlich. Nur wenn Zeit bleibt: implizite Nadelbäume aus `veg`
in der Primärsicht plus Sonnenstrahl. Abbruchkriterium dafür sind mehr als 4 ms
in `nah`.

## 9 Was in Godot oder die Hauptlinie wandern kann, auch wenn der Entwurf scheitert

- **Atlas-Licht** (Himmel und Mehrfachlicht über (x, z)) ist die direkte
  Verallgemeinerung von `SkyBake`/`SunBake` und läuft als Compute über das
  RenderingDevice.
- **Lichtsäulen mit Kronentransmission und Verdeckerabstand:** weiche
  Geländeschatten und Wald-Licht ohne Kaskaden.
- **Höhenfeld-verfolgte Spiegelung und Brechung** im Wasser-Shader. Die
  Höhentextur ist in Godot schon gebunden, der Traversierungscode aus § 2.2
  passt in einen Fragment-Shader.
- **Der Referenz-Pfadverfolger** als Messwerkzeug für den Hill-Climber (#341):
  Er sagt, wie weit ein Bild vom physikalisch richtigen Licht entfernt ist.

## 10 Stand der Technik und Quellen

Papers: Ideen frei verwendbar, Text und Abbildungen beim Verlag. Code-Lizenzen
wie angegeben.

| Thema | Quelle | URL | Lizenz |
| --- | --- | --- | --- |
| Min-Max-Mipmaps | Tevs, Ihrke, Seidel: *Maximum Mipmaps for Fast, Accurate, and Scalable Dynamic Height Field Rendering*, I3D 2008 | https://pure.mpg.de/pubman/item/item_1325622_5/component/file_3590464/i3d08.pdf | Paper |
| GPU-Terrain-Raycasting | Dick, Krüger, Westermann: *GPU Ray-Casting for Scalable Terrain Rendering*, EG 2009 Areas | https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/2009/GPU_Ray-Casting/EG09AreasTerrain.pdf | Paper |
| Safety Shapes | Baboud, Eisemann, Seidel: *Precomputed Safety Shapes for Efficient and Accurate Height-Field Rendering*, TVCG 2011 | https://graphics.tudelft.nl/~eisemann/publications/Baboud2011HeightField/article.pdf | Paper |
| Weiche Schatten auf Terrain | Jung, Schrempp, Son: *Optimally Fast Soft Shadows on Curved Terrain with Dynamic Programming and Maximum Mipmaps*, 2020 | https://arxiv.org/abs/2005.06671 | arXiv |
| Cone Maps auf der GPU | Valasek, Bán: *Quick cone map generation on the GPU*, EG 2022 Short | https://diglib.eg.org/bitstream/handle/10.2312/egs20221021/013-016.pdf | Paper |
| **Mehrschicht-Höhenfelder** | Nilles, Müller: *Fast Rendering of Large-Scale Dynamic Multi-Layered Height Maps*, VMV 2025 | https://diglib7.eg.org/handle/10.2312/vmv20251227 | Paper |
| Schichtgelände mit Überhängen | Peytavie et al.: *Arches: a Framework for Modeling Complex Terrains*, CGF 2009; Beneš, Forsbach: *Layered Data Representation for Visual Simulation of Terrain Erosion*, SCCG 2001 | https://doi.org/10.1111/j.1467-8659.2009.01385.x | Paper |
| Lipschitz-Schritte | Galin et al.: *Segment Tracing Using Local Lipschitz Bounds*, CGF 2020 | https://doi.org/10.1111/cgf.13951 | Paper |
| Ray Cones / Textur-LOD | Akenine-Möller et al.: *Texture Level of Detail Strategies for Real-Time Ray Tracing*, Ray Tracing Gems 2019, Kap. 20 | https://link.springer.com/chapter/10.1007/978-1-4842-4427-2_20 | Open Access (CC BY-NC-ND 4.0) |
| Texel-/Object-Space-Shading | Hillesland, Yang: *Texel Shading*, EG 2016 Short; Baker: *Object Space Lighting*, GDC 2016 | https://diglib.eg.org/handle/10.2312/egsh20161018 | Paper/Vortrag |
| Radiance Cache, Weltraum-GI | Wright, Narkowicz, Kelly: *Lumen: Real-time Global Illumination in UE5*, SIGGRAPH Advances 2022; Majercik et al.: *DDGI*, JCGT 2019 | https://advances.realtimerendering.com/s2022/ ; https://jcgt.org/published/0008/02/01/ | Vortrag; JCGT (CC BY-ND) |
| Radiance Cascades | Osborne, Sannikov 2024 (arXiv 2408.14425); Freeman, Sannikov, Margel: *Holographic RC* 2025 (2505.02041); Freeman, Sannikov: *Split Radiance Cascades* 2026 (2607.20384, ID vor dem Zitieren prüfen) | https://arxiv.org/abs/2408.14425 ; https://arxiv.org/abs/2505.02041 ; https://www.alphaxiv.org/abs/2607.20384 | arXiv |
| ReSTIR | Bitterli et al. 2020; Ouyang et al.: *ReSTIR GI*, HPG 2021; Lin et al.: *GRIS/ReSTIR PT*, SIGGRAPH 2022; Wyman et al.: *A Gentle Introduction to ReSTIR*, Kurs 2023; Liu et al.: *Reservoir Splatting*, SIGGRAPH 2025; Zeng et al.: *ReSTIR PG*, SIGGRAPH Asia 2025 | https://research.nvidia.com/labs/rtr/publication/liu2025splatting ; https://research.nvidia.com/labs/rtr/publication/zeng2025restirpg ; https://intro-to-restir.cwyman.org/ | Paper |
| Denoising | Schied et al.: *SVGF*, HPG 2017; *A-SVGF*, HPG 2018; AMD FidelityFX Denoiser | https://github.com/GPUOpen-Effects/FidelityFX-Denoiser | Paper; Code MIT |
| Neural Radiance Caching | Müller et al., SIGGRAPH Asia 2021 | https://research.nvidia.com/publication/2021-06_real-time-neural-radiance-caching-path-tracing | Paper |
| Neuronale Materialien | Zeltner et al.: *Real-Time Neural Appearance Models*, TOG 43(3) 2024; Vaidyanathan et al.: *Random-Access Neural Compression of Material Textures*, SIGGRAPH 2023 | https://research.nvidia.com/labs/rtr/neural_appearance_models/ | Paper |
| Atmosphäre | Hillaire: *A Scalable and Production Ready Sky and Atmosphere Rendering Technique*, EGSR 2020 | https://github.com/sebh/UnrealEngineSkyAtmosphere | Code MIT |
| Wolken | Schneider, Vos: *Real-Time Volumetric Cloudscapes of Horizon Zero Dawn*, SIGGRAPH Advances 2015 | https://advances.realtimerendering.com/s2015/ | Vortrag |
| Volumen-Monte-Carlo | Novák et al.: *Monte Carlo Methods for Volumetric Light Transport Simulation*, EG STAR 2018 | https://doi.org/10.1111/cgf.13383 | Paper |
| Wald als Volumen | Decaudin, Neyret: *Rendering Forest Scenes in Real-Time*, EGSR 2004; Heitz et al.: *SGGX*, SIGGRAPH 2015 | https://hal.archives-ouvertes.fr/inria-00537458 | Paper |
| Horizont-AO | Timonen: *Line-Sweep Ambient Obscurance*, EGSR 2013 | https://doi.org/10.1111/cgf.12155 | Paper |
| Meer | Tessendorf: *Simulating Ocean Water*, SIGGRAPH Course 2001 | https://people.computing.clemson.edu/~jtessen/reports/papers_files/coursenotes2004.pdf | Kursnotizen |
| Kaustiken | Evan Wallace: WebGL Water | https://github.com/evanw/webgl-water | **keine Lizenzdatei**: nur als Ideenquelle |
| Rust-Pfadverfolger | Stachowiak: *kajiya* (ReSTIR GI, Irradiance Cache, Rust) | https://github.com/EmbarkStudios/kajiya | MIT/Apache-2.0 |
| Shadertoy-Belege | Quilez: *Rainforest* (implizite Bäume je Zelle, Terrain-Raymarching), *Elevated*; Artikel zum Terrain-Marching | https://www.shadertoy.com/view/4ttSWf ; https://www.shadertoy.com/view/MdX3Rr ; https://iquilezles.org/articles/terrainmarching/ | Rechte beim Autor laut Shader-Kopf: nur lesen, keinen Code übernehmen |
| wgpu-Stand | CHANGELOG: v29.0.0 (2026-03-18) Metal-Beschleunigungsstrukturen (#8071); `EXPERIMENTAL_RAY_QUERY`; v31 `EXPERIMENTAL_RAY_TRACING_PIPELINES`; `EXPERIMENTAL_COOPERATIVE_MATRIX` (Metal: simdgroup-Matrizen, Apple7+); `SUBGROUP` auf Metal | https://github.com/gfx-rs/wgpu/blob/trunk/CHANGELOG.md | MIT/Apache-2.0 |
| Zielgerät | M4 Max 40-Kern-GPU: 5120 ALUs, ≈ 16–17 TFLOPS FP32 (je nach Takt), 546 GB/s; Hardware-RT seit M3 | https://www.notebookcheck.net/Apple-M4-Max-40-core-GPU-Benchmarks-and-Specs.920457.0.html | Datenblatt |

**Hardware-Raytracing kurz:** wgpu exponiert auf Metal seit v29 Ray Queries in
Compute- und Fragment-Shadern, experimentell und nur, wenn das Gerät
`supportsRaytracing` meldet. Für die Säulenwelt ist das ein späterer A/B-Hebel
(Baum-Slots oder Fels-Bricks als AABB-BLAS mit prozeduralem Schnitt), keine
Voraussetzung. Die Höhenfeld-Traversierung ist bei dieser Welt
voraussichtlich schneller als jede allgemeine BVH, und genau das soll der
MVP am Tag 1 belegen oder widerlegen.
