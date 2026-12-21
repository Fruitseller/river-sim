# Eine Oberfläche: Gelände, Fels, Flussbett und Aue (Entwurf zu #344)

Stand 21. Dezember 2026. Entwurf des Graphics Architect für den Rust/wgpu-Renderer
(`experiments/river-renderer`). Grundlage: `AGENTS.md`, `docs/ARCHITECTURE.md`,
`docs/EXPORT_FORMAT.md`, Vorlagen d/e/f, der heutige Godot-Weg (`terrain.gdshader`,
`amplify/*.glsl` mit `docs/look/d-amplify/README.md`, `corridor*.gdshaderinc` mit
`RiverCorridor.swift`, `MaterialRender.swift`, `ReliefRender.swift`,
`rock_geology.gdshaderinc`). Alle Zeit- und Speicherangaben unten sind
**Schätzungen**, keine Messungen. Jede davon wird in ihrer Ausbaustufe mit `rr bench`
gemessen, bevor sie als Zahl gilt (Projektregel).

## 0. Entscheidungen auf einen Blick

1. **Das Bett ist Teil der Höhe.** Ein Höhenfeld trägt Gelände, Böschung, Bett,
   Kiesbank und Aue. Es gibt kein Korridor-Mesh, keinen Deckel, keine Schutzmaske
   mehr. Das Wasser ist eine Ebene, die bis zur Uferkante reicht. Die Uferlinie
   entsteht dort, wo der Tiefentest diese Ebene mit dem Gelände schneidet.
2. **Geometrie: CDLOD-Quadtree** (Strugar) mit einem einzigen instanzierten Patch,
   Auswahl auf der CPU, Höhe und Verschiebung im Vertex-Shader, Normalen aus dem
   Feld statt aus der Geometrie. Keine Tessellation, keine Mesh-Shader.
3. **Felder: berechnen statt cachen.** Statt virtueller Kacheln gibt es ein
   globales Meso-Feld (4096², 2,75 m je Texel) und eine kamerazentrierte
   Feld-Clipmap (4 Stufen à 1536², bis 17 cm). Beide sind eine **reine Funktion**
   der Sim-Felder und der Weltposition und werden komplett neu gerechnet, sobald
   sich der Eingang ändert. Bei 11 km Weltgröße ist das billiger und stabiler als
   jeder Kachel-Cache (§2.1).
4. **Fels in drei Schichten.** (a) Horizontale Vektor-Verschiebung entlang der
   geglätteten Falllinie: echte Leisten, Hohlkehlen und Überhänge im Meso-Bereich,
   nachweisbar selbstschnittfrei (§4.2). (b) Schalen-Ray-March nur in der Nähe:
   Klüfte, Fugen und Blockkanten unterhalb des Vertexabstands. (c) Instanzierte
   Blöcke für Halden, Wandfuß und Riffel. Volumetrische Bricks mit Surface Nets
   habe ich geprüft und für jetzt verworfen.
5. **Material als mittelwerterhaltende Kette** Makro → Meso → Mikro.
   Mikrotexturen werden auf ihren Mittelwert normiert und mit der Makrofarbe
   multipliziert, so läuft die Ferne exakt in die Sim-Farbe aus und es entsteht
   kein Bruch zwischen den Skalen. Nässe kommt aus der Höhe über dem lokalen
   Wasserspiegel, die Korngröße aus dem Shields-Kriterium, die Sukzession aus
   `barAge`.

**Widerspruch zur Leitidee in `ARCHITECTURE.md`:** „Fels mit Vektor-Verschiebung“
allein liefert keine räumliche Tiefe. Ein XZ-Gitter tastet steile Wände zu grob ab.
Fugen und Klüfte, also das, was Fels als Fels lesbar macht, liegen unter dem
Vertexabstand. Es braucht die Schale (§4.3). Den „Quadtree-Kachel-Cache“ ersetze
ich durch Neuberechnung (§2.1). Und die Schutzmaske, die in Godot jede
Verfeinerung am Wasser auf null zwingt, entfällt: Gerade am Prallhang soll der
Fels bis ins Wasser reichen.

## 1. Maßstab: was muss die Nahsicht auflösen?

Eine Welteinheit entspricht 100 m (horizontal; die Höhe ist mit `heightScale = 24`
rund sechsfach überhöht). Eine Zelle sind 0,156 Einheiten (15,6 m). Kamera:
`fov = 55°` vertikal, Viewport 3456×2104, `balanced` intern ×0,67 = 1410 Zeilen,
also 7,4·10⁻⁴ rad je internem Pixel.

| Abstand | Fußabdruck je Pixel (intern) | Beispiel |
| --- | ---: | --- |
| 150 (Diorama) | 0,11 (11 m) | Sim-Zelle ≈ 1,4 px |
| 40 | 0,030 (3,0 m) | Talrand in `nah` |
| 16 (`nah`, Blickpunkt) | 0,0118 (1,2 m) | Sim-Zelle = 13 px |
| 8,4 (`nah`, Kamerahöhe) | 0,0062 (0,6 m) | unterer Bildrand |
| 4 („künftig näher“) | 0,0030 (0,3 m) | |
| 1,5 | 0,0011 (11 cm) | Grenze dieser Stufe |

Das heißt:

- Godot zeichnet einen Vertex je Zelle, in `nah` also alle **13 px**, und das
  2880²-Feld der Verfeinerung liegt dort bei 3,3 px je Texel. Daher rühren ein
  Teil der „Knete“ und die Kanten des Korridors.
- Für die heutige `nah`-Kamera reicht ein globales Feld von **4096² (0,0275 je
  Texel, 2,3 px bei Abstand 16)** mit einem Vertex alle zwei Texel (4–5 px).
  Mehr Geometrie bringt dort nichts. Der Gewinn kommt aus Bett, Fels und Material.
- Die Clipmap-Stufen unter 2,75 m braucht erst eine Kamera unter ~9 Einheiten
  Abstand zum Boden. Sie stehen deshalb in Stufe 2, nicht in Stufe 1.
- Kiesel (2–6 cm) sind in keiner Kamera Geometrie. Sie gehören zum Mikro-Material
  und, als Blöcke ab ~0,5 m, zu den Instanzen.

## 2. Feld-Pipeline

### 2.1 Drei Ebenen, alle aus derselben Funktion

```
Sim 720² (Export: heights, surface, cover, color, filled, sim_*)      ── Makro
   │  + river_stations (Mittellinien, §2.3)  + optional godot_relief 2880²
   ▼
synth(x, Stufe)  ── reine WGSL-Funktion der Weltposition x und der Eingänge
   ├─► Meso-Feld 4096² (global, eine Dispatch-Kette, Mip- + Min/Max-Pyramide)
   └─► Clipmap 4 × 1536² (Texel 1,37 m … 17 cm, toroidal, um die Kamera)
            │
            ├─► CDLOD-Patches (Vertex: Höhe + Verschiebung, Morph)
            ├─► G-Buffer-Material (Fragment: Normale, Gewichte, Nässe, Korn)
            └─► andere Pässe: Wasser (Bett-Tiefe), Bewuchs (Sukzession, Nässe),
                Sonne (Min/Max-Pyramide = Höhen-Pyramide der Strahl-Schatten)
```

**Warum kein virtueller Kachel-Cache:** Virtuelles Texturieren (Far Cry 4,
Proland) lohnt sich bei teurem, nicht wiederholbarem Inhalt oder bei Welten, die
nicht in den Speicher passen. Beides trifft hier nicht zu. Bei geschätzt 2–4 k
ALU-Operationen je Texel kostet das ganze Meso-Feld (16,8 M Texel) ~10 ms, eine
Clipmap-Stufe ~1–2 ms. Ein Cache bräuchte Seitentabelle, Residenz-Feedback und
vor allem eine **Versionsverwaltung im Zeitraffer**: Nachbarkacheln aus
verschiedenen Sim-Ständen ergeben Risse. Neu gerechnet tragen alle Stufen
denselben Eingang und werden gemeinsam getauscht.

**Clipmap-Größe, hergeleitet statt geraten.** Ein CDLOD-Knoten der Stufe L ist 64
Feldtexel breit (32 Quads × 2 Texel). Bei 4 px je Vertex reicht Stufe L bis
r_L ≈ 10,6 Knotenbreiten. Damit jeder Knoten vollständig in seiner Feldstufe
liegt, braucht die Stufe eine halbe Kantenlänge von ≥ (10,6 + 1) × 64 = 742
Texeln, also **1536²**. Bei 1024² müsste man den Morph zusätzlich an den
Clipmap-Rand koppeln (ein zweiter Morph-Term, machbar, aber eine zweite
Fehlerquelle).

**Adressierung.** Das Meso-Feld nutzt `uv = (x − origin) / extent`. Clipmap-Stufe k
hat die Texelgröße t_k = 0,0275 / 2^k (k = 1…4) und einen Ursprung, der auf
2·t_k einrastet, damit die Stufen ineinander verschachtelt bleiben. Texel werden
toroidal über ein **globales Ganzzahlgitter** adressiert: `I = floor((x − w0) / t_k)`,
`slot = I mod 1536`. Bewegt sich die Kamera, rechnet ein Dispatch nur die neu
sichtbaren L-förmigen Streifen nach. Weltkoordinaten entstehen immer als
`f32(I) * t_k + w0`, nie inkrementell, damit gleiche Orte bitgleich gleiche Werte
liefern. Für alle anderen Pässe gibt es genau einen Lesezugang:

```wgsl
// Feinste gültige Stufe an x (Clipmap innen, sonst Meso-Feld). EINE Stelle für
// Wasser, Bewuchs, Pinsel-Raycast, Kameraziel.
fn surface_height(x: vec2f) -> f32 {
  for (var k = clip.count; k >= 1u; k--) {
    let q = (x - clip.center[k]) / clip.half_extent[k];
    if (max(abs(q.x), abs(q.y)) < 0.98) { return clip_sample_h(x, k); }
  }
  return textureSampleLevel(meso_h, lin_clamp, meso_uv(x), 0.0).r;
}
```

### 2.2 Der Synthese-Kern

Ein Compute-Kern, `@workgroup_size(8, 8)`, für Meso-Feld und Clipmap gleich. Er
schreibt in Storage-Texturen in Kern-Formaten von WebGPU (`r32float`,
`rgba16float`, `rgba8unorm`). `r16float` ist dort kein Storage-Format.

```wgsl
@compute @workgroup_size(8, 8)
fn synth(@builtin(global_invocation_id) id: vec3u) {
  let I = lv.lattice_base + vec2i(id.xy);          // globales Gitter (toroidal)
  let x = vec2f(I) * lv.texel + world.origin;
  var s = meso(x);            // bikubische Sim-Höhe (+ dekodiertes godot_relief),
                              // geglätteter Gradient über 3 Zellen, Material-Gewichte
  s.h += erosion_detail(x, s, lv.texel);           // runevision-Filter, nur Oktaven ≥ 2 Texel
  let r = carve(x, s.h, lv.texel);                 // §2.3: Ziel-Höhe, Gewicht, Spiegel
  s.h = mix(s.h, r.target, r.w);
  let g = geology(x, s.h, s);                      // Schichtkoordinate, Härte, Kluftblock
  let d = rock_offset(x, s, g);                    // §4.2, rein horizontal
  let m = meso_material(x, s, g, r);               // §5.2
  let slot = vec2i((I % lv.n + lv.n) % lv.n);
  textureStore(o_h, slot, lv.layer, vec4f(s.h));
  textureStore(o_disp, slot, lv.layer, vec4f(d, g.shell_depth));
  textureStore(o_m0, slot, lv.layer, m.m0);
  textureStore(o_m1, slot, lv.layer, m.m1);
  textureStore(o_river, slot, lv.layer, vec4f(s.h - r.water, r.u, r.bar, r.riffle));
}
```

**Bandbegrenzung je Stufe** ist die Regel, die alles ruhig hält. Jede Stufe enthält
nur Frequenzen, die sie abtasten kann. Erosions-Oktaven unter 2 Texeln fallen weg,
und jede Kante (Uferkante, Schichtfuge, Kluft) hat eine Mindestbreite von 2 Texeln
(`smooth_ramp` unten). Feinere Stufen *ergänzen*, sie verschieben nichts. Deshalb
kann der Morph der Geometrie zwischen zwei Stufen blenden, ohne dass etwas springt.

**Erosionsdetail:** Port des runevision-Filters (`ErosionFilter.swift` bzw.
`erosion_filter.gdshaderinc`, MPL-2.0, die WGSL-Datei bleibt MPL). Er ist lokal und
braucht keine Flusssummen, passt also in einen Texel-Kern. Die globale
Fluss-Verfeinerung nach Schott u. a. (Godot `amplify/`, 46 ms je Update) bleibt
optional als Meso-Eingang: In Stufe 1 übernehmen wir sie aus dem Export
(`godot_relief`), in Stufe 3 portieren wir sie nur, wenn der A/B-Vergleich sie
gegen den lokalen Filter rechtfertigt.

### 2.3 Das eingeschnittene Bett

**Stufe 1: die vorhandenen Querschnitte von oben rastern.** Das Korridor-Mesh aus
dem Export (`corridor_*`, 11 Spalten je Station: Fuß, Uferkante, Böschung,
Uferlinie, Bett, Thalweg, …) trägt bereits die im Hill-Climber abgestimmte Form:
Prallhang steil, Gleithang mit Kiesbank, Riffel flacher, Schluchtkappung. Wir
zeichnen es orthografisch von oben in ein 4096²-Ziel:

- Tiefe: `Depth32Float`, Vergleich `Less`, Wert = normierte Höhe. Bei
  Überlappung (Zusammenfluss) gewinnt das tiefere Bett.
- Farbe `Rgba16Float`: `(y, w, u, bar)` mit w = 0 an den Fußspalten 0 und 10, 1
  sonst. Die Spalte ist `vertex_index % 11`: `emitRibbon` schreibt je Station genau
  11 Vertices am Stück. Die lineare Interpolation über das Fußdreieck ergibt die
  Rampe ins Gelände.
- Zweites Ziel `R32Float`: Wasserspiegel `y + custom.x` (custom.x ist die Tiefe
  unter Wasser, über Wasser negativ).

Ein Compute-Pass mischt dann `h = mix(h_meso, y, w)`. Das sind ~150 Zeilen Rust und
~60 Zeilen WGSL. Ohne Deckel, ohne Sägezahn und ohne frei hängende Stücke liegt
das Bett damit in der Fläche. Der Fuß des Korridors lag in Godot auf der
unverfeinerten Fläche (`BankSurface`). `godot_relief` ist innerhalb der
Schutzmaske exakt null, die Naht passt also. Den kleinen Unterschied zwischen
bikubischer Höhe und Godots Dreiecksfläche nimmt die Fuß-Rampe auf.

**Stufe 2: analytisch aus den Mittellinien.** Elf Spalten ergeben unter 1 m Texel
sichtbare Facetten. Außerdem kann eine gerasterte Form keine stufenabhängige
Bandbegrenzung. Deshalb:

*Eingang:* ein neuer Export-Puffer `river_stations` (f32 [N, 12]: x, z,
Wasserspiegel, Wasser-Halbbreite, Bogen, Riffel, Weißwasser, Gefälle,
Bank-Gewicht, Bogenlänge, Band-Id, Deckkraft inkl. Ein-/Auswachsen). Er kommt aus
denselben Größen, aus denen `RiverCorridor` seine Schnitte baut. Ableiten aus den
Paaren in `ribbon_*` geht nur halb, denn die Bandkanten folgen dem Gelände nach
unten. Den Spiegel liefert dann `corridor_*`.

*Binning (Rust, beim Laden bzw. je Band-Update):* Segmente benachbarter Stationen
kommen in ein Raster von 180² Behältern (0,625 Einheiten). Jedes Segment landet in
allen Behältern, die seine Kapsel mit Radius `hw + Reichweite` berührt. Die Listen
liegen als CSR vor und sind **nach Band-Id sortiert**.

```rust
for (si, s) in segs.iter().enumerate() {
    let r = s.hw_max + reach_cells(s.hw_max) * cell;      // wie maxReachCells
    for b in bins_touching_capsule(s.a, s.b, r) { lists[b].push((s.band, si as u32)); }
}
for l in &mut lists { l.sort_unstable(); }                 // Band-Id zuerst
let (offsets, indices) = to_csr(&lists);                   // zwei Storage-Buffer
```

*Je Texel:* Je Band zählt nur das nächste Segment. Sonst zählen am Knick zwei
Segmente desselben Laufs doppelt, und im Innenbogen entstehen Falten. Über die
Läufe hinweg wird weich gewichtet, im nassen Teil gewinnt das tiefere Bett:

```wgsl
fn carve(x: vec2f, h_t: f32, texel: f32) -> Carve {
  let b = bin_index(x);
  var acc = CarveAcc();  var cur = ChanBest(); cur.band = 0xffffffffu;
  for (var i = bin_off[b]; i < bin_off[b + 1u]; i++) {
    let s = segs[bin_seg[i]];
    if (s.band != cur.band) { acc_commit(&acc, cur, x, h_t, texel); cur = chan_none(s.band); }
    let ab = s.b - s.a;
    let t = clamp(dot(x - s.a, ab) / dot(ab, ab), 0.0, 1.0);
    let dist = distance(x, s.a + ab * t);
    if (dist < cur.dist) { cur = chan_from(s, t, dist, sign(cross2(ab, x - s.a))); }
  }
  acc_commit(&acc, cur, x, h_t, texel);
  return acc_resolve(acc, h_t);   // W = max w_i; T = Σ w_i⁸ T_i / Σ w_i⁸; nass: min der Betten
}
```

*Querprofil:* Es übernimmt Form und Zahlen von `CorridorProfile.section` und wird
als glatte Funktion ausgewertet: u = Querlage / Wasser-Halbbreite (±1 =
Uferlinie), γ = −sign(u)·bend (+1 Prallhang, −1 Gleithang), Thalweg bei
u = −0,5·bend, Bett-Tiefe aus der Breite (`depthBase + depthPerWidth·Breite`, an
Riffeln ×(1 − 0,45)), Kiesbank am Gleithang knapp über dem Spiegel. Die
Uferkantenhöhe ist ein **zweiter Abgriff** der Meso-Höhe an der Kante. Damit
entfällt die schrittweise Ufersuche: Liegt das Gelände dort unter dem Wasser, wird
die Böschung auf Spiegel + Freibord aufgefüllt, und der Graben der D8-Rinne neben
der Lagrange-Mittellinie verschwindet. Die Kanten werden je Stufe weich gemacht:

```wgsl
fn smooth_ramp(v: f32, a: f32, b: f32, soft: f32) -> f32 {   // Kante nie schärfer als 2 Texel
  let m = 0.5 * (a + b);  let w = max(0.5 * abs(b - a), soft);
  return smoothstep(m - w, m + w, v);
}
// soft = 2 * texel / hw  → auf 1,37-m-Texeln scharf, im Diorama weich
```

Längs des Laufs moduliert `riffle` (Kolk ↔ Furt) die Tiefe. Die Deckkraft der
Station (`ribbonGrowYears`/`ribbonGhostYears`) skaliert w. Ein neuer Arm schneidet
sich also langsam ein, ein verlassener läuft als flache Rinne aus und bleibt kein
trockener Graben.

*Wasserspiegel:* `river.r` speichert `h − W`, die Höhe über dem lokalen Spiegel W
(Maximum aus Fluss-Stationen, See aus `filled`/`waterLevel` und Meer). Negativ
heißt unter Wasser. Daraus lesen der Wasser-Pass die Tiefe, das Material die Nässe
und der Bewuchs die Auen-Feuchte. Die Wasserfläche wird damit eine Ebene bis zur
**Uferkante**. Die sichtbare Uferlinie ist ihr Schnitt mit dem Gelände im
Tiefentest, also pixelgenau. Die verrauschte Wasserlinie aus `water.gdshader`
entfällt.

*Stufe 3:* Zubringer aus dem D8-Netz (`sim_receiver`, Fläche über einer Schwelle)
kommen als Polylinien mit hydraulischer Geometrie dazu (Breite ∝ Q^0,5,
Tiefe ∝ Q^0,4). Dann gibt es nur noch **ein** Wasser. Vorbilder: Génevaux u. a.
2013 und Peytavie u. a. 2019 (Querprofile entlang von Läufen, ins Höhenfeld
eingeschrieben), Bruneton & Neyret 2008 (Vektordaten in GPU-Geländekacheln).

### 2.4 Formate und Speicher

| Textur | Format | Inhalt | Meso 4096² (+Mips) | Clipmap 4×1536² |
| --- | --- | --- | ---: | ---: |
| `h` | R32Float | Höhe (Welt-Y, absolut) | 85 MB | 38 MB |
| `disp` | Rgba16Float | xyz Fels-Verschiebung (Welt), w Schalentiefe | 170 MB | 75 MB |
| `m0` | Rgba8Unorm | Fels, Schutt, Bewuchs, Schnee/Eis | 85 MB | 38 MB |
| `m1` | Rgba8Unorm | Nässe, log₂-Korn, Sukzession, Schichthärte | 85 MB | 38 MB |
| `river` | Rgba16Float | h − Spiegel, Querlage u, Bank, Riffel | 170 MB | 75 MB |
| Min/Max | Rg32Float | Pyramide ab 2048² (CDLOD-Schranken, Sonnenstrahlen) | 45 MB | – |

Summe ~1 GB. Für den M4 Max ist das unkritisch. Der Hebel für kleinere Geräte:
Meso-Feld 2880² (Godot-gleich, halbiert den Speicher). In f16 stehen nur
**relative** Größen. Absolute Höhen bleiben f32, denn f16 hätte bei Höhe 16 nur
1 m Auflösung.

### 2.5 Stabilität im Zeitraffer

- **Kein Zustand.** Gleiche Eingänge ergeben gleiche Felder. Rauschen hängt nur
  von der Weltposition ab, nie von Zeit oder Bild.
- **Schichten stehen im Raum fest.** Die Schichtkoordinate ist
  ζ = (y + G(x))/GEO_BED mit der *Weltposition* y des Punktes. Trägt die Erosion
  die Wand ab, schneidet die Fläche neue Bänke an. Die Bänke selbst wandern nicht
  mit der Fläche.
- **Antwort proportional zum Eingang.** Es gibt keine harten Schwellen, jede Kante
  hat die Mindestbreite aus §2.2. Godot hat 0,006 Einheiten Höhenänderung je Takt
  (p99) gemessen, das ist in `nah` rund ½ px.
- **Ein Stand für alle Stufen.** Ein Sim-Takt rechnet Meso-Feld und Clipmap in
  Scheiben über mehrere Bilder in den hinteren Puffer (~10–15 ms GPU je Takt, bei
  4 Takten/s 4–6 % GPU; wgpu hat nur eine Queue, kein asynchrones Compute). Danach
  wird **gemeinsam** getauscht. Eine Überblendung wie Godots `bake_blend` kommt
  erst, wenn `scripts/look/flimmern.py` sie verlangt.
- Später: nur Behälter mit |Δh| > ε oder bewegter Mittellinie neu rechnen.

## 3. Geometrie: CDLOD

- **Ein Patch:** 33×33 Vertices (32² Quads, 2048 Dreiecke) als Index-Puffer.
  **Instanzen** sind die gewählten Knoten (`origin`, `size`, `level`) in einem
  Storage-Buffer, gezeichnet mit einem einzigen `draw_indexed_indirect` (WebGPU
  Kern, kein `multi_draw` nötig).
- **Stufen:** Wurzel = Welt (112,48). Knotenstufe L hat S_L = 112,48/2^L.
  L ≤ 6 liest das Meso-Feld auf Mip `6 − L` (bei L6 sind 64 Texel ein Knoten),
  L7…L10 lesen die Clipmap-Stufen 1…4. Reichweite r_L = 10,6·S_L (4 px je Vertex).
  In `nah` (Abstand 8–40) sind damit L4–L6 im Bild, bei ~250 Knoten nach
  Frustum-Culling entspricht das ~0,5 M Dreiecken.
- **Auswahl auf der CPU** nach Strugars Rekursion mit 3D-Abstand und
  Frustum-Test gegen Knoten-AABBs. Die Höhengrenzen kommen aus der
  Min/Max-Pyramide plus dem Betrag der Fels-Verschiebung. Die Pyramide wird nach
  jedem Feld-Update asynchron zurückgelesen (bis 64², wenige KB). Rechenzeit
  ~0,1 ms. GPU-Auswahl lohnt erst für die Schattenkaskaden.

```rust
fn select(n: &Node, l: u32, eye: Vec3, out: &mut Vec<Inst>) -> bool {
    let b = n.bounds(&minmax, disp_max);
    if !frustum.intersects(&b) { return true; }                // erledigt, unsichtbar
    if !b.intersects_sphere(eye, range[l as usize]) { return false; } // Elter zeichnet
    if l == max_level || !b.intersects_sphere(eye, range[l as usize + 1]) {
        out.push(Inst::full(n, l)); return true;
    }
    for c in n.children() { if !select(&c, l + 1, eye, out) { out.push(Inst::quarter(n, l, &c)); } }
    true
}
```

- **Morph statt Risse:** Ungerade Gitterpunkte wandern im Morph-Bereich (die
  letzten 30 % der Reichweite) auf ihre geraden Nachbarn. Die Höhe blendet
  zwischen **eigener Stufe und der gröberen Stufe, gelesen aus deren Textur**. Am
  Knotenrand (m = 1) lesen beide Nachbarn also dasselbe Texel derselben Textur.
  Die Ränder stimmen damit per Konstruktion bitgleich überein und hängen nicht
  davon ab, dass zwei Dispatches gleich runden. Voraussetzung: Auch die
  Vertex-Lagen entstehen aus dem globalen Ganzzahlgitter (`f32(I) * t + w0`),
  sonst runden `origin + g·q` zweier Stufen verschieden. Feldtexel sind
  Abtastpunkte genau auf den Vertex-Lagen (Abtastung mit +½ Texel). Dann braucht
  es keine Schürzen.

```wgsl
@vertex fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
  let n = nodes[ii];
  let g = vec2f(f32(vi % 33u), f32(vi / 33u));
  let q = n.size / 32.0;
  let p0 = n.origin + g * q;
  let lc = max(n.level, 1u) - 1u;                           // gröbere Stufe (Wurzel: sich selbst)
  let d = distance(cam.eye, vec3f(p0.x, field_h(p0, lc), p0.y));
  let m = clamp((d - lod.morph_start[n.level]) * lod.morph_inv[n.level], 0.0, 1.0);
  let p = n.origin + (g - fract(g * 0.5) * 2.0 * m) * q;   // Strugar: ungerade → gerade
  let h  = mix(field_h(p, n.level),    field_h(p, lc), m);
  let dv = mix(field_disp(p, n.level), field_disp(p, lc), m);
  var o: VOut;
  o.param = vec3f(p, m);                                   // unverschobene Lage fürs Fragment
  let wp = vec3f(p.x, h, p.y) + dv.xyz;
  o.clip = cam.view_proj * vec4f(wp - cam.origin, 1.0);    // kamerarelativ (f32-Präzision)
  return o;
}
```

- **Normalen aus dem Feld:** Das Fragment bekommt die unverschobene Lage `param`
  und rechnet die Normale aus vier Abgriffen von `h` und `disp`, gemischt über
  dieselbe Morph-Größe m:
  P(x) = (x + d.x, h + d.y, z + d.z), n = normalize(∂P/∂z × ∂P/∂x).
  Das Feld ist 2× dichter als die Vertices, Schattierung und Silhouette sind
  entkoppelt. Gegen Glanz-Flimmern in der Ferne hilft Toksvig: Aus der
  Normalen-Varianz der Mip-Stufe wird Rauheit.
- **Steile Wände:** Ein XZ-Gitter tastet eine Wand mit 70° um den Faktor 2,9
  gröber ab als flaches Gelände. Gegenmittel ist zuerst das Feld (Normalen) und
  später ein Abstandsmaß d/(1 + s̄), wobei s̄ ein stark geglättetes Gefälle ist.
  Es muss glatt sein, sonst kippt die 2:1-Eigenschaft der Knoten. Das kommt erst,
  wenn Bilder zeigen, dass es nötig ist.

## 4. Fels mit räumlicher Tiefe

### 4.1 Alternativen, ehrlich bewertet

| Verfahren | Kann | Kann nicht | Kosten | Urteil |
| --- | --- | --- | --- | --- |
| Nur Höhe (Godot heute: Felsform als Rückversatz × Gefälle) | Bänke als Stufen, Couloirs | Überhang, scharfe Kehle, Kluft | ≈ 0 | Basis, reicht nicht |
| **Horizontale Vektor-Verschiebung** des Gitters | Leisten, Hohlkehlen, Überhänge ≥ 2 Vertexabstände; echte Silhouette, Schattenkarten | Details unter dem Vertexabstand, Höhlen | ≈ 0 (Feld + Vertex) | **ja, Meso** |
| **Schale mit Ray-March** (Relief-Mapping auf Hülle, schreibt Tiefe) | scharfe Fugen, offene Klüfte, Blockkanten, Selbstschatten, Silhouette über `discard` | große Formen (Schalendicke begrenzt), billig in der Ferne | 1–3 ms (nur nahe Fels-Pixel) | **ja, nah** |
| **Instanzierte Felskörper** | Blöcke, Halden, Bachsteine | Wände (Nähte, Kulissen-Wirkung) | 0,3–1 ms | **ja, Blöcke** |
| Volumen-Bricks + Surface Nets/Transvoxel (Paris u. a. 2019) | alles inkl. Bögen, Höhlen | LOD-Nähte, Speicher, Extraktion je Update; die Sim erzeugt keine Höhlen | hoch | nein (Stufe 4+) |

### 4.2 Meso: horizontale Verschiebung entlang der Falllinie

Die Verschiebung wirkt nur waagrecht, entlang der aus der Wand zeigenden
Richtung o = −∇h̄/|∇h̄|. Dabei ist h̄ die über ~3 Zellen geglättete Meso-Höhe.
**Begründung der Selbstschnittfreiheit:** Entlang der Falllinie steigt h̄ monoton.
Der Profilpunkt (u + d(u), h̄(u)) hat deshalb zu jeder Höhe genau einen Ort. Die
Kurve kann zurückspringen (Überhang), sich aber nicht selbst schneiden, egal wie
groß d ist. Nur dort, wo o quer zur Falllinie dreht (konkave Rinnen, Couloirs),
können sich benachbarte Profile kreuzen. Dagegen hilft ein Deckel bei der Hälfte
des Krümmungsradius der Höhenlinie, κ = div(∇h̄/|∇h̄|).

```wgsl
fn rock_offset(x: vec2f, s: Meso, g: Geo) -> vec3f {
  let sl = length(s.grad_smooth);
  let wall = smoothstep(WALL_LO, WALL_HI, sl) * s.rock;        // MaterialRender: 1,5 … 2,6
  if (wall <= 0.0) { return vec3f(0.0); }
  let o = -s.grad_smooth / sl;
  // g.f = fract(ζ), g.hard = Härte der Bank (Hash je Bank × Sim-Lithologie)
  let kehle  = (1.0 - g.hard) * smooth_ramp(g.f, 0.1, 0.35, g.soft) * (1.0 - smooth_ramp(g.f, 0.65, 0.95, g.soft));
  let leiste = g.hard * (1.0 - smooth_ramp(g.f, 0.8, 1.0, g.soft));
  let block  = g.block_recess;                                  // je Kluftblock versetzt (Mauerwerk)
  var r = RECESS * (0.7 * kehle - 0.5 * leiste + 0.3 * block);  // > 0: in die Wand
  r = min(r, 0.5 / max(abs(s.contour_curv), 1e-3));
  return vec3f(o.x, 0.0, o.y) * (-r * wall);
}
```

`geology` ist der WGSL-Port von `rock_geology.gdshaderinc`: Potential G(x) mit
Einfallen von 10–30° und Falten, Bänke von 0,24 Einheiten, Pakete von 0,85,
Klüfte als Voronoi je Bank versetzt. Neu ist, dass die Härte je Bank aus
`sim_lith_hardness`/`lith_province` gemischt wird. Harte Gesteinsprovinzen tragen
damit Leisten, weiche haben Kehlen, und das folgt aus der Sim, nicht aus dem
Zufall. Die Leisten sind Geometrie, landen in den nahen Schattenkaskaden und
werfen Schlagschatten. Erste Bewertung bei 1,37 m Texel: Eine 24-m-Bank auf einer
70°-Wand hat dort ~6 Vertices, das reicht für Leiste und Kehle.

### 4.3 Nah: die Schale

Dort, wo der Fels mehr als ~2 px Schalendicke projiziert (Abstand < ~10), zeichnet
der G-Buffer-Pass die Felsknoten mit einem eigenen Fragment-Shader. Die
gerasterte, verschobene Fläche S ist die **äußere Hülle**. Die Feinform schneidet
nur nach innen ein, um c(p) ∈ [0, T] mit T ≈ 0,04 (4 m), aus `disp.w`. Der Shader
marschiert vom Hülltreffer entlang des Sehstrahls:

```wgsl
// f < 0: im Fels.  f(p) = Abstand unter S entlang n − c(p); c aus Schichtfuge, Kluft, Blockfase
fn shell_march(p0: vec3f, dir: vec3f, frame: ShellFrame) -> Hit {
  var t = 0.0;  var prev = shell_f(p0, frame);
  for (var i = 0u; i < 24u; i++) {
    let step = max(0.6 * abs(prev), frame.min_step);           // f ist Lipschitz-gedeckelt
    t += step;
    let p = p0 + dir * t;
    let f = shell_f(p, frame);
    if (f < 0.0) { return refine(p0, dir, t - step, t, frame); } // 4× Bisektion
    if (frame_depth(p, frame) < 0.0) { return Hit(false); }      // seitlich aus S raus: Silhouette
    prev = f;
  }
  return Hit(true, p0 + dir * t);                              // Boden der Schale (c ≤ T)
}
```

- Trifft der Strahl, schreibt er `@builtin(frag_depth)`. Die Normale kommt aus vier
  Abgriffen von f (Tetraeder), dazu ein Sonnenstrahl mit 8 Schritten in der Schale
  für den Selbstschatten in Fugen. AO kommt billig aus c/T.
- Verlässt der Strahl die Schale seitlich, folgt `discard`. Das ergibt echte
  Lücken in der Silhouette an Graten und Kanten.
- Kosten: Wer Tiefe schreibt, verliert Early-Z für diese Pipeline. WGSL kennt im
  Kern kein konservatives Tiefen-Schreiben. Deshalb läuft der Pass nur auf
  Felsknoten ab L6 und nach dem übrigen Gelände. Geschätzt ~1 M Pixel × 24
  Schritte × ~150 ALU ergeben 1–3 ms.
- In der Ferne wird c(p) als Normale und Höhlungsgrad ins Feld gebacken
  (`m1`/Normalen). So gibt es einen stetigen Übergang ohne Sprung.

### 4.4 Blöcke

Ein Compute-Pass je Clipmap-Stufe streut Blockinstanzen. Die Größen folgen der
Geologie: Ein Block, der aus der Wand bricht, hat die Größe des Kluftblocks
(`GEO_FINE_JOINT` ~9 m bis zur Bankmächtigkeit). **Halden sortieren nach unten
grob**, die großen Blöcke rollen am weitesten. Im Bett liegen Steine dort, wo
D50 (§5.3) über ~0,3 m liegt: in Riffeln und am Thalweg in Schluchten. Als
Formen dienen 8–16 Varianten verrauschter Ikosaeder, beim Start in Rust erzeugt,
mit 3 LOD-Stufen. Gezeichnet wird über denselben Indirekt-Mechanismus wie der
Bewuchs. Die Instanzliste muss sich mit dem Vegetations-Pass abstimmen.

## 5. Material über alle Größenordnungen

### 5.1 Die Kette Makro → Meso → Mikro

- **Makro (Sim, 720²):** Was wo liegt, kommt aus `surface` (Bewuchs, Fels,
  Schnee, Lithologie), `cover` (Schutt, Eis, Rohboden, Wiese) und `color`
  (Makrofarbe + Sand). Diese Logik (`TerrainColorRenderer`,
  `MaterialRender`) bleibt unverändert auf der CPU.
- **Meso (Feld, 2,75 m … 17 cm):** Die Synthese verfeinert die Gewichte nach Form
  (Fels auf Rippen und Leisten, Schutt in Rinnen und am Wandfuß, Schnee in Mulden)
  und schreibt Nässe, Korn und Sukzession (`m0`/`m1`).
- **Mikro (je Pixel):** Gescannte CC0-Arrays aus `assets/materials` (Fels,
  Schutt, Kies, Sand) plus prozedurales Gras und Boden, je Schicht Albedo, Normale
  und Höhe.

**Kein Kachelmuster:** Hex-Tiling nach Mikkelsen (3 Abgriffe, varianzerhaltendes
Mischen) für alle Weltraum-Texturen. Auf Fels Biplanar (Quilez, 2 Abgriffe statt
3) in den lokalen Rahmen aus Wandnormale und Streichen. So laufen die Fugen der
Textur mit den Schichten und nicht mit den Weltachsen.

**Kein Bruch zwischen den Skalen.** Jede Mikrotextur wird auf ihren Mittelwert
normiert (kleinste Mip-Stufe, beim Laden berechnet). Die Pixelfarbe ist
`albedo = makro_ton_schicht × mikro / mittel_mikro`. Mit wachsendem Fußabdruck
läuft der Bruch gegen 1 (Mip), und das Bild läuft exakt in die Sim-Farbe aus.
Diorama und Nahsicht stimmen damit ohne Überblend-Abstand überein. Es ist dasselbe
Prinzip wie die Mittelwert-Bindung der Godot-Verfeinerung, nur auf Farbe
angewandt.

**Mischen nach Höhe statt Überblenden:** Die Meso-Gewichte wählen die Schicht
über die Höhenkarte der Schicht (`argmax(w_i + height_i·k)` mit weichem Rand).
Sand füllt die Lücken zwischen den Kieseln, Gras wächst aus Fugen, Schnee liegt
zuerst in den Vertiefungen.

### 5.2 Nässe am Ufer

Aus `river.r` = h − W:

- unter Wasser: nass, das Bett schimmert im Flachwasser durch (Tiefe wird
  gelesen, nicht geraten);
- bis ~0,3 m real über dem Spiegel (in Welt-Y mal Überhöhung umrechnen):
  Spritz- und Kapillarsaum, voll nass;
- bis zur Bankoberkante: abnehmend. Dazu ein **Spülsaum** als dunkles Band auf
  Hochwasserhöhe (Spiegel + Bankhöhe am Gleithang) mit Treibgut-Flecken;
- an Stufen und Gischt (`spray`): zusätzlich nass.

Die Shading-Regel folgt Lagarde: Je poröser und rauer das Material, desto stärker
dunkelt Nässe die Albedo ab und desto glatter wird es (Sand und Boden stark, Fels
schwach). Kleine Mulden der Mikro-Höhenkarte unter einer Schwelle füllen sich zu
Pfützen.

### 5.3 Geschiebe-Sortierung auf Kiesbänken

Das Shields-Kriterium liefert die Korngröße, die eine Strömung gerade noch bewegt:
D ≈ τ/((ρs − ρ)·g·θc) = h·S/(1,65·0,047) ≈ **13·h·S** (h Wassertiefe,
S Gefälle, beides real, also Höhen durch die Überhöhung geteilt). Im Feld:

- **Bett:** h bei bordvollem Abfluss (Spiegel + Bankhöhe − Bett), S aus der
  Station. Am Thalweg und in Riffeln liegt damit grobes Geröll, in Kolken und
  Stillwasser Sand.
- **Bank:** am Bankkopf (stromauf vom Bogenscheitel, also d(bend)/ds > 0) grob, am
  Bankende fein, quer zum Innenufer hinauf abnehmend (seitliche Feinung). Oben auf
  der Bank Sandlinsen.
- **Delta und Küste:** fein. **Schuttfächer:** grob unten (s. 4.4).

`m1.g = log₂(D/1 mm)`. Daraus wählt der Mikro-Pass zwischen Sand-, Kies- und
Geröllschicht und skaliert deren Hex-Kachelgröße. Stromlinien aus der
Stationstangente orientieren Rippel und die **Dachziegellagerung** der Kiesel
(Imbrikation, ein Normalen-Bias stromauf).

### 5.4 Sukzession nach Bankalter

Aus `sim_bar_age` (Jahre seit Bildung, −1 = keine Bank), dem Abstand über dem
Spiegel und den Isolinien des Bankalters (Scroll-Bars):

| Alter | Stufe | Material/Bewuchs-Signal |
| --- | --- | --- |
| < 5 J. | Rohkies/-sand | Korn aus 5.3, nass im Saum |
| 5–20 | Pionierflur, Weiden-Anflug | Grasschicht lückig, Busch-Gewicht für den Bewuchs |
| 20–60 | Weichholz-Aue | geschlossene Kraut-Schicht, Weiden/Pappeln |
| > 60 | Hartholz-Aue | Waldboden |

Rücken der Scroll-Bars sind höher und trockener und wachsen deshalb früher zu,
Senken bleiben Ried. Der Index geht als `m1.b` an den Bewuchs-Pass. `BarMaterial`
macht das heute in Zellen, hier passiert es je Texel und mit der echten Höhe über
dem Spiegel.

## 6. Was geht nach Godot zurück, was nicht?

**Rückportierbar (geschätzt 70 % des Oberflächen-Entwurfs):** das analytische
Einschneiden in die Ausgabe der Godot-Verfeinerung (`amplify/` als weiterer Pass,
danach ist der Korridor überflüssig), sobald die dichteren Kacheln aus #238
Phase 2 kommen; die horizontale Fels-Verschiebung (Godot-Vertex-Shader können
Texturen lesen); Nässe aus h − W, Shields-Korn, Sukzession, Hex-Tiling,
Mittelwert-Normierung. Selbst CDLOD ginge über MultiMesh mit `INSTANCE_CUSTOM`.
Die Schale ginge mit `DEPTH`-Schreiben im Fragment ebenfalls, nur teuer im
Forward+-Pfad.

**Nicht sinnvoll in Godot, und das ist die eigentliche Begründung:**

1. **Kein eigener Bildaufbau.** Forward+ kennt keinen G-Buffer mit eigenen
   Kanälen. Wasser, Licht und Atmosphäre können Nässe, Korngröße und Betttiefe
   nicht lesen, jeder Shader rechnet sie neu. Das Repo belegt die Grenze selbst:
   `sun_bake.gdshaderinc` enthält eine Abschrift von Godots `light()`, weil Godot
   nur die ganze Lichtformel ersetzen lässt.
2. **Spatial-Shader haben keine Storage-Buffer.** Knotenlisten, Segment-Behälter
   und Instanzdaten gehen nur über Texturen oder 4 Floats je Instanz. Das
   analytische Bett braucht CSR-Listen im Fragment- und Compute-Pfad.
3. **Schatten:** Kaskaden sehen nur Dreiecke. Ein Strahl-Schatten über die eigene
   Höhenpyramide, der mit Schalen-Tiefe und Verschiebung zusammenpasst, muss an
   Godot vorbei gebaut werden (vgl. den Umweg über `SunBake.gd`).
4. **Iteration:** WGSL wird ohne Neubau neu geladen, ein Kaltbau der
   SwiftGodot-Extension kostet dagegen 21 min.

Ehrlich gesagt: **Die Oberfläche allein rechtfertigt den eigenen Renderer nicht,
der Bildaufbau drumherum schon.** Deshalb soll der Oberflächen-Code nach
`amplify/` zurückwandern können: reine Funktionen mit denselben Zahlen.

## 7. Stufenplan

Vorausgesetzt wird der Grundrahmen aus `ARCHITECTURE.md` (Kontext, Export-Kamera,
G-Buffer, Sonne, Tonemapping, `rr shot`).

**Stufe 1 (1–2 Agententage): „Das Bett liegt im Gelände.“**

1. `passes/surface/field.rs`: Sim-Höhe 720² bikubisch auf 4096² (Catmull-Rom),
   + dekodiertes `godot_relief`, falls exportiert (`relief_height_code` aus
   `calibration.relief`); Mip-Kette (Mittel), Min/Max-Pyramide.
2. Korridor-Raster von oben (§2.3, Stufe 1) + Mischpass; `river.r` aus dem
   gerasterten Spiegel.
3. CDLOD L0–L6 (CPU-Auswahl, 33²-Patch, Morph, kamerarelativ), Normalen aus dem
   Feld.
4. Material minimal: Makrofarbe + Fels/Bewuchs/Schnee aus `surface`/`cover`,
   Kiesbank (Port von `river_gravel.gdshaderinc`, Bank-Gewicht aus dem Raster),
   Nässe aus `river.r`.
5. Wasser: das Band aus `ribbon_*` als einfache transparente Fläche ohne Deckel
   (bis der Wasser-Strang übernimmt).
6. Schalter `surface.carve=0|1`, `surface.relief=0|1`; Aufnahmen `nah`/`tal`/`diorama`
   neben `godot.png`.

Sichtbar besser als Godot heißt hier: Vertices alle 4–5 px statt 13 px; Bett,
Böschung und Bank geschlossen beleuchtet, ohne Deckel-Sägezahn, ohne frei hängende
Stücke, ohne Gelände, das durch das Wasser sticht; die Uferlinie ist der echte
Schnitt; Wassertiefe aus der Geometrie.

**Stufe 2 (~1 Woche): „Nahsicht und Fels.“** `river_stations` im Export,
analytisches Bett mit Behältern; `geology`-Port + horizontale Verschiebung, Fels in
den nahen Kaskaden; Clipmap 4 × 1536² toroidal, runevision-Port; `m0`/`m1` mit
Korn, Nässe, Sukzession; Mikro-Material mit Hex-Tiling, Höhenmischung und
Mittelwert-Normierung. Prüfung bei Abstand 4 und 16.

**Stufe 3 (~2 Wochen): „Tiefe und Zeit.“** Schalen-Ray-March, Blockinstanzen,
Zubringer aus D8 (ein Wasser), Takt-Folgen im Export und Tausch aller Stufen,
Flimmer-Messung, Budgets mit `rr bench`.

**Die spektakuläre Idee: Die Sim schreibt ihre Ablagerungsgeschichte mit, der
Renderer schneidet sie an.** Jede Bettbewegung läuft durch einen einzigen Funnel
(`Terrain.Bed.erode/deposit`). Dort lässt sich je Zelle ein Schichtstapel
mitschreiben: K = 8 Lagen mit Oberkante, Jahr, Kornklasse und Art (Flusskies,
Hochflutlehm, Seeton, Moräne, Schutt). Abtrag nimmt von oben weg, Ablagerungen
innerhalb von ~200 Jahren werden zusammengelegt. Das sind 33 MB Render-Zustand
ohne Wirkung auf die Physik. Im Renderer wird der Stapel eine 3D-Textur, und
jede Fläche zeigt die Lage, in der sie liegt: Prallhänge zeigen die **schräg
geschichteten Gleithang-Ablagerungen, die die Mäanderwanderung wirklich gebaut
hat**, Terrassen tragen Bodenprofile, verlandete Altarme feinen Ton. In der Schale
stehen die Lagen räumlich, mit dem echten Einfallen der früheren Oberflächen.
Scheitern kann das an zu dünnen oder unruhigen Lagen (Hin und Her von Abtrag und
Ablagerung), an der nötigen Sim-Änderung (gehört der Stapel in den Spielstand?)
und daran, dass Uferwände in `nah` nur 10–20 px hoch sind. Gelingt es, ist es
genau der „Moment mal“-Effekt: Das Bild zeigt Geschichte, die keine generische
Engine kennen kann.

## 8. Kosten (Schätzung) und Risiken

| Posten | Wann | GPU (geschätzt) |
| --- | --- | ---: |
| Synthese Meso 4096² | Laden / je Takt (in Scheiben) | 5–12 ms |
| Korridor-Raster (Stufe 1) | Laden / je Band-Bau | < 1 ms |
| Mips + Min/Max | je Takt | ~1 ms |
| Clipmap 4 × 1536², voll | je Takt | 3–6 ms |
| Clipmap toroidal bei Kamerafahrt | je Bild | 0,1–0,3 ms |
| CDLOD-Raster (~0,5–1,5 M Dreiecke) | je Bild | 0,5–1,5 ms |
| Material je Pixel (Hex 3 Abgriffe × 3–4 Schichten) | je Bild | 2–4 ms |
| Schale (nahe Fels-Pixel) | je Bild | 1–3 ms |
| Blöcke | je Bild | 0,3–1 ms |

Risiken und was dagegen hilft:

1. **Mittellinie ≠ D8-Rinne** (oft eine Zelle daneben, ergibt Doppelrinnen):
   Auffüllen auf Spiegel + Freibord in der Reichweite, Debug-Ansicht
   „Restgraben“ (Gelände < W außerhalb aller Läufe). Das größte Risiko für Stufe 2.
2. **Zusammenflüsse, Bandenden:** w⁸-Gewichte, Minimum der Betten, Enden über die
   Stations-Deckkraft.
3. **Selbstschnitt in Rinnen:** Deckel am Krümmungsradius, Debug-Ansicht mit dem
   Vorzeichen der Jacobi-Determinante.
4. **Material-Pass zu teuer:** höchstens zwei Schichten je Pixel, Mikro nach
   Fußabdruck ausblenden.
5. **Eine Queue:** Synthese in Scheiben mit festem Budget je Bild.
6. **Schale:** Early-Z fehlt (nur nahe Felsknoten). Wegen c ≤ T trifft jeder
   Strahl den Boden der Schale, es entstehen keine Löcher.
7. **Glanz-Aliasing in der Ferne:** Toksvig aus der Mip-Varianz der Feldnormalen.

## 9. Was der Export zusätzlich liefern muss

- `river_stations` (s. 2.3), aus dem Godot-Exporter;
- `sim_lith_hardness`, `sim_lith_province`, `sim_bar_age`, `sim_area_mfd`,
  `sim_receiver`, `sim_water_level`, `sim_oxbow_*` aus `simexport`;
- optional `godot_relief` (2880², RGBA16F, Vertrag der Backtextur) als Meso-Eingang
  und für den Vergleich.

## Quellen

- F. Strugar, *Continuous Distance-Dependent Level of Detail for Rendering
  Heightmaps* (CDLOD), 2009/2010, Paper und Code: https://github.com/fstrugar/CDLOD
- F. Losasso, H. Hoppe, *Geometry Clipmaps*, SIGGRAPH 2004:
  https://hhoppe.com/proj/geomclipmap/ ; A. Asirvatham, H. Hoppe, GPU Gems 2,
  Kap. 2: https://developer.nvidia.com/gpugems/gpugems2/part-i-geometric-complexity/chapter-2-terrain-rendering-using-gpu-based-geometry
- E. Bruneton, F. Neyret, *Real-time rendering and editing of vector-based
  terrains*, Eurographics 2008 (Flüsse und Straßen als Vektordaten in
  Quadtree-Kacheln): https://evasion.inrialpes.fr/Publications/2008/BN08 ;
  Proland: https://proland.inrialpes.fr/doc/proland-4.0/terrain/html/classproland_1_1ElevationProducer.html
- K. Chen, *Adaptive Virtual Texture Rendering in Far Cry 4*, GDC 2015 (als
  Gegenentwurf): https://gdcvault.com/play/1021761/Adaptive-Virtual-Texture-Rendering-in
- J.-D. Génevaux u. a., *Terrain Generation Using Procedural Models Based on
  Hydrology*, SIGGRAPH 2013: https://www.cs.purdue.edu/homes/bbenes/papers/Genevaux13ToG.pdf
- A. Peytavie u. a., *Procedural Riverscapes*, CGF 2019 (Bettquerschnitte aus
  Flusstyp, eingeschrieben ins Höhenfeld): https://www.cs.purdue.edu/homes/bbenes/papers/Peytavie19CGF.pdf
- A. Paris u. a., *Terrain Amplification with Implicit 3D Features*, ACM TOG 2019:
  https://perso.liris.cnrs.fr/aparis/public_html/projects/paris2019_3D.html
- A. Paris u. a., *Modeling Rocky Scenery using Implicit Blocks*, Visual Computer
  2020 (Klüfte → Blöcke, an Schichten gebunden): https://hal.archives-ouvertes.fr/hal-02926218
- H. Schott u. a., *Terrain Amplification using Multi-scale Erosion*, 2024, Code
  (MIT): https://github.com/H-Schott/MultiScaleErosion
- R. S. Johansen (runevision), Erosionsfilter und Phacelle-Rauschen:
  https://blog.runevision.com/2026/03/ , https://blog.runevision.com/2026/01/ ;
  Shadertoy wXcfWn (MPL-2.0)
- M. S. Mikkelsen, *Practical Real-Time Hex-Tiling*, JCGT 2022:
  https://jcgt.org/published/0011/03/05/paper.pdf , Demo: https://github.com/mmikk/hextile-demo
- I. Quilez, *Biplanar Mapping*: https://iquilezles.org/articles/biplanar
- S. Lagarde, *Water drop 3b – Physically based wet surfaces*, 2013:
  https://seblagarde.wordpress.com/2013/04/14/water-drop-3b-physically-based-wet-surfaces/
