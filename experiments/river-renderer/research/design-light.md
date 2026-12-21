# Licht-Entwurf: EIN Licht für Gelände, Vegetation, Wasser und Luft (#344)

Entwurf des Graphics Architect für `experiments/river-renderer`. Grundlage sind
`docs/ARCHITECTURE.md`, `docs/EXPORT_FORMAT.md`, die Zielbilder d/e/f und der
heutige Godot-Weg (`SunBake.gd`/`bake.glsl`, `SkyBake.gd`/`sky.glsl`, `Air.gd`
mit `air_model.gdshaderinc` und `air/pass_skysea.glsl`, `Atmosphere.gd`,
`valley_fog.gdshader`). Alle Kosten sind **Schätzungen für den M4 Max**, bis
`rr bench` sie je Pass misst.

## 0. Kernentscheidung

Wir bauen kein Schattenkarten-, SSAO-, Probe- und Nebel-Patchwork. Unser
Licht besteht aus **Weltraum-Feldern über dem Grundriss**, die jede Fläche
gleich liest: Gelände, Baumkrone, Wasserspiegel, Nebel-Froxel und Wolkenbasis.

1. **Sonne:** eine *Schattenhöhen-Klammer* (`SunH`) mit vier Schattenhöhen je
   Texel für vier Sonnenhöhen über die Sonnenscheibe. Sie liefert für jeden
   Punkt in beliebiger Höhe den sichtbaren Anteil der Scheibe. Der
   Halbschatten wird dadurch physikalisch breiter, je weiter der Werfer
   entfernt ist. Dazu kommen ein Kronen-Durchlassfeld (`CanopyT`) und eine
   Wolken-Schattenkarte als getrennte Verdecker-Klassen.
2. **Alles andere Licht:** ein *Lichtfeld* `Irr` mit L1-SH der einfallenden
   Strahldichte (Himmel plus Abpraller) je Texel, in drei Höhenlagen über
   Grund. Es entsteht aus Horizont-Slices im Höhenfeld und wird progressiv
   als Höhenfeld-Radiosity mit beliebig vielen Abprallern iteriert.
3. **Luft:** Hillaire-LUTs für Himmel und Luftperspektive, dazu Froxel-Nebel
   und Wolken. Sie beziehen ihre Sonnen-Sichtbarkeit aus **derselben**
   Klammer, ihr Himmelslicht aus **demselben** Lichtfeld.

Der Bildschirmraum ergänzt nur, was unter einem Feld-Texel liegt:
Kontaktschatten, kurzes GTAO, SSR.

## 1. Maßstab: was ist wo sichtbar?

1 Welteinheit ≈ 100 m, die Insel misst 112,48 Einheiten (11,2 km),
`heightScale` 24. Vertikales FOV 55°, intern 2316×1410 (0,67 je Achse von
3456×2104).

| Kamera | Abstand | Pixel am Boden | Feld 2880² (3,9 m) | Feld 1440² (7,8 m) |
| --- | ---: | ---: | --- | --- |
| `nah` | 16 | ≈ 1,2 m | 3 px je Texel | 6 px je Texel |
| `tal` | ≈ 45 | ≈ 3,3 m | ≈ 1 px | 2 px |
| `diorama` | ≈ 130 | ≈ 10 m | ⅓ px | ¾ px |

Daraus folgen drei Regeln:

- **Felder in 2880² oder 1440² tragen `tal` und `diorama` allein.** Der
  Bildschirmraum ist nur für `nah` nötig (Kontaktschatten, Uferkanten des
  Korridor-Meshes, Stämme).
- **Ein Effekt unter der Pixelgröße wird zu seinem Mittelwert**, nicht zu
  Flimmern. Beispiele: Kaustiken (§6), Glitzern, Blattlücken.
- **Ein Bergschatten bei 26° Sonnenhöhe hat einen echten Halbschatten von
  Dutzenden Metern.** Für einen Grat 1 km über dem Empfänger gilt
  Δx ≈ h·2r/sin²θ = 10 · 0,00931 / 0,192 ≈ 0,48 Einheiten ≈ 48 m: 12 Texel,
  in `nah` rund 40 px. Das ist der Effekt, den Schattenkaskaden nicht
  liefern.

Godot hat heute schon eine Schattenhöhe (1440²) mit Halbschatten nach
Werferabstand, eine Himmelskarte (720², skalar, ein ungerichteter Abpraller)
und eine Streuformel für Himmel und Ferne. Der Entwurf macht daraus exakte,
gerichtete und mehrfache Fassungen.

## 2. Die gemeinsamen Felder

| Feld | Auflösung | Format | Inhalt | Neu bei |
| --- | --- | --- | --- | --- |
| `height` | 2880² (Stufe 1: 720² Export, bikubisch) | R32Float | sichtbare Geländehöhe, Welt-Y | Gelände |
| `pyr` | 2880² → 1 | Rg32Float | Mittel- und Max-Mips von `height`+Krone | Gelände, Wald |
| `SunH` | Sonnenraum 4096² (Stufe 1: 1440² Welt) | Rgba16Float relativ zu `height` (Stufe 1: Rgba32Float) | Schattenhöhen für θ+r·(−1, −⅓, +⅓, +1) | Gelände, Sonne |
| `crown` | 2880² | Rgba8Unorm | Kronenbasis, -dach über Grund, Blattdichte, Deckung | Wald |
| `CanopyT` | 1440² | Rgba8Unorm | Sonnen-Durchlass durch Kronen in 4 Höhen über Grund | Wald, Sonne |
| `horizon` | 1440² | Rgba32Uint | 16 Horizont-Elevationen à u8 | Gelände, Wald |
| `Rad` | 720² + Mips | Rgba16Float | diffuse Abstrahlung (Radiosity), A = Wassermaske | progressiv |
| `Irr` | 1440² Grund, 720² für +0,5 und +3 Einheiten | 3 Höhenlagen × 3 Rgba16Float | SH L1 je Farbkanal: Himmel plus Abpraller | Himmel, progressiv |
| `cloudSh` | 1024², Sonnen-Ortho über 600² Einheiten | Rgba16Float | Eintrittshöhe, mittlere Extinktion, optische Tiefe (Frostbite „beer shadow map") | je Bild |

Zusammen sind das etwa 0,5 GB. Auf dem M4 Max ist das unkritisch, im
Speicher-Budget des Exports aber zu nennen.

Alle Felder sind **doppelt gepuffert mit Blende**, wie in `SunBake.gd`: ein
neuer Stand blendet über die Dauer des Sim-Takts ein, und ein Pinselstrich
setzt ihn sofort. Teure Neuberechnungen laufen gekachelt unter einem
Zeitbudget je Bild. Gezeigt wird ein Stand erst, wenn er vollständig ist.
Damit entstehen im Zeitraffer keine Bildzeitspitzen. Das ist für p95 wichtig.

```rust
// crates/renderer/src/light/fields.rs
pub struct FieldSet { pub front: wgpu::Texture, pub back: wgpu::Texture, pub blend: f32, pub epoch: u64 }

pub struct LightFields {
    pub sun_h: FieldSet, pub crown: FieldSet, pub canopy_t: FieldSet,
    pub horizon: FieldSet, pub rad: FieldSet, pub irr: [FieldSet; 3], pub cloud_sh: wgpu::Texture,
}

/// Kachel-Jobs mit Zeitbudget; eine Epoche gilt erst, wenn alle ihre Kacheln fertig sind.
pub struct Amortizer { budget_ms: f32, jobs: std::collections::VecDeque<FieldJob> }
pub enum FieldJob { SunH { rows: std::ops::Range<u32> }, Horizon { tile: u32 }, CanopyT { tile: u32 },
                    Radiosity { phase: u8 /* 0..8, verschränkt */ }, SkySh, Swap(FieldId) }
```

Weil die Kachelgröße an der Uhr hängt, misst der Amortizer selbst mit
`TIMESTAMP_QUERY` an den Pass-Grenzen. Das geht in wgpu auf Metal. Zeitstempel
**innerhalb** von Pässen (`TIMESTAMP_QUERY_INSIDE_PASSES`) gibt es auf
Apple-GPUs nicht. Die Regel „ein Pass = ein Modul" passt dazu, und `rr bench`
bekommt die Zerlegung je Pass, die Godot unter Metal nicht liefert.

## 3. Direkte Sonne über alle Größenordnungen

### 3.1 Schattenhöhen-Klammer (Gelände, Bergschatten)

Godots Bake rechnet je Texel H(p) = max_k S(p+k·e) − k·Δ·tanθ. Ein Punkt in
Höhe y liegt im Schatten, wenn y < H. Wir rechnen dasselbe für **vier**
Sonnenhöhen θ_k = θ + r·u_k mit u_k ∈ {−1, −⅓, +⅓, +1} (r = Winkelradius der
Sonne, physikalisch 0,267°). H_k fällt mit θ_k. Liegt y zwischen zwei
Stützstellen, steht der Horizont des Empfängers zwischen den zugehörigen
Sonnenhöhen. Der sichtbare Teil der Scheibe ist dann ein Kreissegment. Das
gilt für **jeden** Empfänger in jeder Höhe: Boden, Krone, Wasser, Froxel,
Wolkenbasis.

```wgsl
const U_K = vec4<f32>(-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0);

fn disc_above(u: f32) -> f32 {                 // Anteil der Scheibe über einem Horizont bei u·r
    let x = clamp(u, -1.0, 1.0);
    return (acos(x) - x * sqrt(1.0 - x * x)) / PI;
}

// h: Schattenhöhen (absolut, Welt-Y), h.x ≥ h.y ≥ h.z ≥ h.w. y: Empfängerhöhe minus Bias.
fn sun_disc_visible(h: vec4<f32>, y: f32) -> f32 {
    if (y >= h.x) { return 1.0; }               // Horizont unter dem unteren Scheibenrand
    if (y <= h.w) { return 0.0; }               // Horizont über dem oberen Rand
    var u: f32;
    if (y >= h.y)      { u = mix(U_K.y, U_K.x, (y - h.y) / max(h.x - h.y, 1e-5)); }
    else if (y >= h.z) { u = mix(U_K.z, U_K.y, (y - h.z) / max(h.y - h.z, 1e-5)); }
    else               { u = mix(U_K.w, U_K.z, (y - h.w) / max(h.z - h.w, 1e-5)); }
    return disc_above(u);
}
```

Die Breite des Halbschattens folgt aus H_{−1} − H_{+1} ≈ d·2r/cos²θ, also
proportional zum Werferabstand d. Kein Abstandskanal, keine `smoothstep`-Konstante.
`sun.radius_deg` ist der einzige Regler. Ein künstlerisch größerer Wert (bis
etwa 0,8°) bleibt physikalisch konsistent. Die seitliche Ausdehnung der
Scheibe (quer zum Azimut) vernachlässigen wir. Sie ließe sich als Weichzeichnung
quer zur Sonne mit Breite d·r nachrüsten.

**Berechnung, Stufe 1:** Verdopplung wie `bake.glsl`, vier Kanäle,
⌈log₂(Reichweite/Texel)⌉ Pässe. Bei 1440² und 16 Einheiten Gipfelhöhe sind
das 9 Pässe, unter 1 ms je Neuberechnung.

**Berechnung, Stufe 2: Sonnenraum-Scan.** Entlang eines Sonnenstrahls im
Grundriss ist die Schattenhöhe eine (max,+)-lineare Rekursion:
H_i = max(S_{i−1}, H_{i−1}) − d. Der Operator x ↦ max(a, x − c) ist unter
Verkettung abgeschlossen und assoziativ, also als paralleler Präfix-Scan
lösbar. Das ist dieselbe Struktur wie Timonens Line-Sweep. Wir drehen das
Höhenfeld einmal in eine sonnenausgerichtete Textur (4096², deckt das um −50°
gedrehte Quadrat ab), scannen Zeile für Zeile und lesen beim Schattieren
direkt mit gedrehter UV. Ein Rückdrehen ist nicht nötig. Der Aufwand ist O(n)
statt O(n log n): ein Lesen, ein Schreiben, unter 0,5 ms bei 2880²-Detail.
Damit ist sogar eine **wandernde Sonne** je Bild bezahlbar (§11).

```wgsl
struct Op { a: vec4<f32>, c: vec4<f32> }     // x ↦ max(a, x − c), je Sonnenhöhe ein Kanal
fn then_(inner: Op, outer: Op) -> Op {       // erst inner (sonnenseitig), dann outer
    return Op(max(outer.a, inner.a - outer.c), inner.c + outer.c);
}
var<workgroup> wg: array<Op, 256>;

@compute @workgroup_size(256)                // eine Workgroup = eine Sonnenzeile (≤ 4096 Texel)
fn scan_row(@builtin(workgroup_id) row: vec3<u32>, @builtin(local_invocation_index) t: u32) {
    let base = t * 16u;                      // Spalte 0 liegt sonnenseitig
    var acc = Op(vec4(-1e30), vec4(0.0));
    for (var i = 0u; i < 16u; i++) {
        let s = textureLoad(sun_height, vec2(base + i, row.x), 0).r;
        acc = then_(acc, Op(vec4(s) - u.drop, u.drop));   // drop = Texel · tan θ_k
    }
    wg[t] = acc;
    workgroupBarrier();
    for (var off = 1u; off < 256u; off <<= 1u) {          // Hillis-Steele, 8 Runden
        var prev = Op(vec4(-1e30), vec4(0.0));
        if (t >= off) { prev = wg[t - off]; }
        workgroupBarrier();
        wg[t] = then_(prev, wg[t]);
        workgroupBarrier();
    }
    var h = vec4(-1e30);
    if (t > 0u) { h = wg[t - 1u].a; }        // Präfix angewandt auf −∞ ergibt a
    for (var i = 0u; i < 16u; i++) {
        let s = textureLoad(sun_height, vec2(base + i, row.x), 0).r;
        textureStore(sun_h, vec2(base + i, row.x), h - vec4(s));   // relativ speichern (f16)
        h = max(vec4(s), h) - u.drop;
    }
}
```

Mit `Features::SUBGROUP` (Metal: simdgroup) ersetzt `subgroupShuffleUp` die
ersten fünf Runden.

### 3.2 Bäume: Kronenfeld plus Schattenkarte in der Nähe

Godot hat „Wald als Kronenhöhe in die Karte" verworfen: harte, zu dunkle
Ränder, keine Einzelschatten (`perf-measurements.md` § XXI). Der Grund: ein
Max-Höhenfeld kann nicht halbdurchlässig sein. Deshalb ist die Krone bei uns
eine **eigene Verdecker-Klasse mit Dichte**:

- **`crown`** wertet dieselbe Platzierungsfunktion aus wie der Baum-Compute-Pass:
  jitterndes Raster plus Hash, Prüfung der 3×3 Nachbarzellen wie bei Worley.
  Es ist also kein Splat, sondern **dieselben Bäume** analytisch. Bei 3,9 m je
  Texel und 6–10 m Kronendurchmesser löst das Feld einzelne Kronen auf.
- **`CanopyT`** ist der Durchlass exp(−∫σ) entlang des Sonnenstrahls durch die
  Kronen, je Texel für 4 Höhen über Grund (0, ⅓, ⅔, 1 × max. Kronenhöhe). Der
  Strahl durchquert die Kronenschicht bei 26° auf etwa 2× ihrer Höhe:
  0,5 Einheiten, 13 Texel, 16 Schritte. σ = G·LAD mit einem Clumping-Faktor
  nach Nilson (Gap-Fraction-Modell der Fernerkundung). So entstehen
  Waldrand-Schatten auf der Wiese, der dunkle Waldboden mit Lichtflecken im
  Mittel, die Selbstverschattung im Bestand und die Einzelschatten in `tal` /
  `diorama`.
- **Nah** (Pixel unter 2 m) kommt eine ortho Schattenkarte nur der Bäume
  dazu (4096² über 40×40 Einheiten, 1 m je Texel, Godots Schattenliste mit 54
  Dreiecken je Baum). Sie schreibt je Krone denselben Blatt-Durchlass, den das
  Feld als Dichte führt. Das Mittel stimmt also beim Übergang
  `mix(T_feld, T_karte, w)` über die letzten 30 % der Reichweite.

### 3.3 Kontaktschatten und Mikroschatten

Unter einem Texel bleibt Geometrie, die in keinem Feld steht: das
Korridor-Mesh der Uferböschung, die Fels-Vektorverschiebung, Stämme. Ein
Bend-Studio-Screen-Space-Schatten liefert sie: ein Strahl zur Sonne im
Tiefenpuffer, Länge zwei `SunH`-Texel, Baum-Pixel ignoriert (die gehören dem
Kronenfeld). Er läuft nur in `nah` (Pixel unter 2 m), sonst nicht. Material-AO
der Scan-Texturen geht als Mikroschatten nach Uncharted 4 ein
(`saturate(|n·l| + 2·ao² − 1)`).

### 3.4 Die Skalen nahtlos verbinden

Die Regel: **Verdecker derselben Klasse werden mit `min` vereint,
verschiedene Klassen multipliziert.** Kontaktschatten und `SunH` sehen beide
Gelände, Kronenfeld, Baumschattenkarte und Wolken sind dagegen disjunkt.

```wgsl
let v_ground = min(sun_disc_visible(sun_h_at(wp.xz) + height_at(wp.xz), wp.y - bias), contact);
let v_sun    = v_ground * canopy_t(wp) * cloud_t(wp);        // alle Empfänger gleich
```

## 4. Himmelslicht und indirektes Licht: das Lichtfeld

### 4.1 Darstellung: Horizont als Grunddaten, SH der Strahldichte zum Schattieren

Drei Darstellungen standen zur Wahl:

- **Bent Cone** (Oat & Sander 2007): 4 Werte, aber ein einzelner Kegel. Ein
  Talboden sieht zwei Hänge, das kann er nicht abbilden.
- **SH der Sichtbarkeit:** braucht zum Schattieren das Tripel-Produkt mit dem
  Himmel.
- **Horizont-Winkel** (16 Richtungen, Timonen & Westerholm 2010): exakt im
  Höhenfeld, 16 Byte je Texel. Daraus wird je Texel direkt die **SH L1 der
  einfallenden Strahldichte** integriert.

Die Strahldichte ist schon mit dem Himmel und dem Abpraller verrechnet. Der
Pixel braucht dann nur 3 Fetches und ein Skalarprodukt mit seiner
**Detailnormale**: E(n) = π·c₀·Y₀₀ + (2π/3)·Y₁·(c·n). Damit ist das Licht
gerichtet: Ein Nordhang im Schatten bekommt Zenitblau, ein Hang gegenüber
einer besonnten Wand dessen Orange.

Für ein Elevationsintervall [θ₀, θ₁] im Azimut φ mit konstanter Strahldichte
ist die Projektion geschlossen lösbar (Raumwinkel cosθ dθ dφ). Das ist der
Kern des Gathers:

```wgsl
// SH L1 (Y-up): Basis (0.282095, 0.488603·x, 0.488603·y, 0.488603·z)
fn sh_wedge(phi: f32, t0: f32, t1: f32, dphi: f32) -> vec4<f32> {
    let s = sin(t1) - sin(t0);                                        // ∫cosθ
    let c2 = 0.5 * (t1 - t0) + 0.25 * (sin(2.0 * t1) - sin(2.0 * t0)); // ∫cos²θ
    let sc = 0.5 * (sin(t1) * sin(t1) - sin(t0) * sin(t0));           // ∫sinθ cosθ
    return dphi * vec4(0.282095 * s, 0.488603 * cos(phi) * c2, 0.488603 * sc, 0.488603 * sin(phi) * c2);
}
```

### 4.2 Passkette

1. **`horizon`** (bei Gelände- oder Wald-Änderung, gekachelt): je Texel 16
   Slices, 16 logarithmisch verteilte Schritte gegen die Max-Mips von `pyr`.
   Max-Mips sind konservativ und übersehen keinen Gipfel (Tevs u. a. 2008).
   Die Fläche ist `height` + Kronendach × Deckung: Der Wald verdeckt den
   Himmel der Lichtung.
2. **`SkySH`** (bei Himmelsänderung, also bei Sonne oder Bewölkung): aus der
   Sky-View-LUT je Bild eine kumulative Tabelle T(φ_i, α) = ∫_α^{90°} L·Y·cosθ dθ
   (16 Azimute × 64 Stufen × 4 Koeffizienten × RGB). Je Texel sind das dann
   nur 16 Fetches, etwa 0,2 ms für 1440². Weil die Horizonte nicht von der
   Sonne abhängen, kostet ein neuer Himmel fast nichts.
3. **Abpraller-Gather** (progressiv, 1/8 der Texel je Bild verschränkt): je
   Slice nach außen laufen und die laufende Maximal-Elevation führen. Jeder
   Punkt, der darüber steigt, ist sichtbar und belegt das Intervall von der
   bisherigen Maximal-Elevation bis zu seiner eigenen. Seine Abstrahlung kommt
   aus `Rad` auf der Mip-Stufe des Slice-Querschnitts (Kegel statt Strahl).
   Das ist die Visibility-Bitmask-Idee von Therrien u. a. 2023 im Weltraum.
4. **`Rad`-Update:** Rad = Albedo · (E_Sonne · V_Sonne + E(Irr))/π. Das
   nächste Gather liest den neuen Stand, so konvergiert die Jacobi-Iteration
   über die Bilder zu beliebig vielen Abprallern. Schnee (Albedo 0,8) hellt
   damit auf, heller Kies hellt die Böschung auf, ein grüner Hang färbt die
   Felswand.
5. **Wasser als gerichteter Strahler:** Ist ein Gather-Punkt Wasser (Maske in
   `Rad.a`), kommt nicht die diffuse Abstrahlung, sondern die gespiegelte
   Sonne in Richtung Empfänger: E_Sonne · V_Sonne(Wasser) · F(64°) ·
   D_GGX(Rauheit aus `flow`). F(64°) ≈ 0,075, das ist bei tiefer Sonne mehr
   als das Himmelslicht einer Schattenseite. So entsteht das **Wasser-Reflexlicht**
   an Prallhängen und Uferwänden gegenüber der Sonne, ohne eigenen Pass.
6. **Höhenlagen:** Derselbe Marsch rechnet die Winkel zusätzlich für
   Empfänger +0,5 und +3 Einheiten über Grund. Die Samples werden geteilt,
   nur `y0` ändert sich. Kronen, Nebel-Froxel und Wasser interpolieren
   trilinear in (x, z, Höhe über Grund). Das ist ein geländefolgendes
   2,5D-Probe-Volumen ohne Lecks über Grate.

```wgsl
fn gather_slice(p: vec2<f32>, y0: f32, n: vec3<f32>, phi: f32) -> Slice {
    let e = vec2(cos(phi), sin(phi));
    var top = tangent_elevation(n, e);          // unter der Tangentialebene zählt nichts
    var acc = array<vec4<f32>, 3>();            // SH L1 je Farbkanal
    for (var k = 0u; k < 16u; k++) {
        let d = RADII[k] * u.texel;             // 1, 2, 3, 4, 6, … Texel
        let q = p + e * d;
        let lod = log2(max(d * SLICE_W / u.texel, 1.0));
        let hq = textureSampleLevel(pyr_mean, lin, uv(q), lod).r;
        let el = atan2(hq - y0, d);
        if (el > top) {
            let l = radiance_toward(q, hq, vec3(p.x, y0, p.y), lod);  // Rad-Mip oder Spiegel-Sonne
            let w = sh_wedge(phi, top, el, DPHI);
            acc[0] += l.r * w; acc[1] += l.g * w; acc[2] += l.b * w;
            top = el;
        }
    }
    return Slice(acc, top);                     // top = Horizont für horizon/SkySH
}
```

Kosten: 1440² × 16 × 16 ≈ 530 Mio. Doppel-Fetches für einen vollen Stand,
geschätzt 5–8 ms, auf 8 Bilder verteilt etwa 1 ms. Unterhalb eines Texels
(7,8 m) ergänzt in `nah` ein kurzes GTAO bzw. eine Visibility-Bitmask mit
Radius unter 8 m multiplikativ. Das ist übliche Multi-Scale-AO und
verdoppelt nur, was keine der beiden Skalen allein sieht.

### 4.3 Warum diese Hauptlinie und nicht …

| Verfahren | Stärke | Für uns entscheidend |
| --- | --- | --- |
| **Höhenfeld-Radiosity in Slices (gewählt)** | exakte Sichtbarkeit je Texel, keine Lecks, blickunabhängig, also stabil und ohne Rauschen, Licht von Hängen außerhalb des Bilds, Mehrfachabpraller durch Iteration | 15–8 m Auflösung genau dort, wo der Abpraller wirkt (Talflanke zu Talflanke). Nur Höhenfeld: Überhänge fehlen, die hat die Welt nicht |
| Radiance Cascades 2,5D (Sannikov; PoE2 im Bildschirmraum) | wirklich gute Halbschatten vieler lokaler Strahler | Unser Hauptlicht ist eine gerichtete Sonne (analytisch gelöst), der Himmel ist fern. RC in 3D über einem Höhenfeld ist teuer, die Merge-Artefakte sind offen. Die Kaskaden-Idee steckt schon in den Mip-Kegeln des Gathers |
| DDGI mit Höhenfeld-Strahlen (Majercik u. a. 2019) | volles 3D, auch Luft | 64² Proben = 175 m Abstand: zu grob für Talflanken, Chebyshev-Lecks an Graten, viel Infrastruktur. Die Höhenlagen von `Irr` decken den Luftraum geländefolgend ab |
| Screen-Space-GI (Visibility Bitmask) | Nahfeld unter einem Texel | nur als Ergänzung in `nah`, Stufe 3. Allein flackert es an Bildrändern und vergisst Hänge außerhalb des Bilds |

## 5. Vegetation im Licht

Die Baum-Fragmente lesen dieselben Felder wie das Gelände, dazu drei eigene
Terme:

- **Volumen-Schattierung:** Die Normale wird zwischen der Dreiecksnormale und
  der Kugelnormale der Krone gemischt (Kronenmittelpunkt aus der Instanz-ID im
  G-Buffer). Die Selbstverschattung der eigenen Krone kommt analytisch aus der
  Strahl-Ellipsoid-Länge zur Sonne: exp(−σ·L). `CanopyT` wird dafür um einen
  Kronenradius zur Sonne versetzt gelesen, damit die eigene Krone nicht
  doppelt zählt.
- **Transluzenz:** τ_Blatt (gelbgrün) · E_Sonne · `CanopyT` ·
  HG(g ≈ 0,4, Blick zur Sonne). Im Gegenlicht (Kamera-Yaw entgegen dem
  Sonnen-Azimut) leuchten die Kronenränder.
- **Hotspot:** Steht die Sonne im Rücken, verschwinden die Schatten im
  Bestand, und der Wald wird heller. Das ist ein statistischer Term nach
  Bruneton & Neyret 2012, als Funktion des Winkels zwischen Blick und Sonne.
- **Waldboden:** Sonne · `CanopyT(h=0)` plus Himmelslicht · Gap-Fraction (aus
  `crown`, nach oben) plus **grünes Durchlicht** E·(1 − T)·τ_Blatt·½. Der
  Boden ist dunkel, grünlich, mit Lichtflecken (nah aus der Schattenkarte,
  fern als Mittel).
- **Kronendach als Verdecker:** in `horizon` und im Gather als Fläche, in
  `CanopyT` als Dichte. Eine Lichtung bekommt dadurch weniger Himmel, und ein
  Waldrand wirft seinen Schatten auf die Wiese davor.

## 6. Wasser im Licht

- **Spiegelung, dreistufig:** Zuerst SSR in halber Auflösung über Hi-Z. Wo
  SSR verfehlt (Bildrand: der Berg über dem oberen Rand, der im See steht),
  folgt der **Höhenfeld-Strahl** durch die Max-Mips (Tevs u. a. 2008). Der
  Treffer wird mit einem Fetch aus `Rad` schattiert, das schon Sonne, Himmel
  und Abpraller enthält. Für raues Wasser (Stromschnellen) liest er eine
  gröbere Mip-Stufe, also glänzend statt spiegelnd. Trifft der Strahl nichts,
  kommen Sky-View plus ein Wolken-Panorama (256², oktaedrisch, alle paar Bilder
  aus dem Wolkenpass). Die Wolken im Wasser sind damit dieselben wie am Himmel.
- **Schatten und Lichtschächte im Wasser:** Die Sonne auf der Oberfläche
  (Glanz) nutzt V_Sonne am Spiegel. Der **Wasserkörper** (Streuung in trübem
  Fluss- oder Küstenwasser) nimmt drei Samples entlang des gebrochenen
  Blickstrahls, jedes mit `sun_disc_visible` in seiner Tiefe und `cloud_t`.
  Der Uferschatten liegt dann **im** türkisen Wasser, während die Spiegelung
  darüber unberührt bleibt, wie in der Natur. Über dem Meer zeigen Wolkenlücken
  Lichtsäulen im Flachwasser.
- **Kaustiken ohne Extra-Pass:** Die Brechung durch ein Wellen-Höhenfeld w ist
  linearisiert eine Abbildung mit Jacobi-Matrix I + z·k·∇²w. Die Intensität am
  Grund ist ihr Kehrwert (Flächenverhältnis wie bei Evan Wallace, aber
  analytisch aus der Hesse-Matrix der prozeduralen Wellen). Dazu kommt das
  Maßstabs-Gesetz aus §1: Das Muster mittelt zu 1, sobald es kleiner als
  Pixel oder Sonnenscheibe wird. In `tal`/`diorama` bleibt so nur die
  gemittelte Aufhellung der Untiefe.

```wgsl
let J = mat2x2<f32>(1.0, 0.0, 0.0, 1.0) + depth * K_REFR * wave_hessian(xz, t);
let focus = clamp(1.0 / max(abs(determinant(J)), 0.25), 0.0, 4.0);
let smear = saturate(max(depth * SUN_RADIUS_RAD, pixel_footprint) / CAUSTIC_SCALE);
let caustic = mix(focus, 1.0, smear);          // energieerhaltend: Mittel bleibt 1
```

- **Glitzerpfad:** Zielbild d zeigt links den Sonnenpfad auf dem Meer.
  Stufe 2 setzt ihn über eine Beckmann-NDF mit Wind-Steigungsvarianz um,
  Stufe 3 über diskrete Glints (Deliot & Belcour 2023), die am Fußabdruck des
  Pixels korrekt zählen und deshalb nicht flimmern.

## 7. Luft

- **Himmel:** Hillaire 2020: Transmittance 256×64 (einmal), Multi-Scattering
  32×32 (einmal), Sky-View 192×108 (je Bild, unter 0,1 ms), Luftperspektive
  32³ für alles hinter dem Froxel-Bereich. Die Sonnenfarbe kommt aus der
  Transmittance-LUT, damit sind Himmel, Licht und Ferne eine Formel. Die
  warme Tönung kommt über die Trübung (Mie-Dichte, Ozon), nicht über eine
  zweite Konstante.
- **Diorama-Maßstab:** Der Himmel bleibt physikalisch. Strecken **vor dem
  Gelände** gehen mit k_Luft ≈ 0,24 in die LUTs ein (Godots
  `AIR_SCENE_DENSITY`, am Zielbild geeicht). Mit voller Dichte stünde die
  Totale hinter einem blauen Schleier. Godots Look-Logbuch belegt mehrfach,
  dass dichterer Dunst verliert.
- **Froxel-Nebel** (Wronski 2014, Hillaire 2015): 160×88×96, exponentielle
  Tiefe bis 400 Einheiten, Rgba16Float. Er trägt drei Medien:
  - Mie-Grunddunst mit Höhenabfall,
  - **Talnebel** als Dichte über dem Minimum der Umgebungshöhe (wie
    `valley_fog.gdshader`, aber volumetrisch statt in Lagen),
  - Feuchte über Wasser.

  Die Einstreuung je Froxel ist σ_s · (Sonne · `sun_disc_visible(SunH, y)` ·
  `cloud_t` · `canopy_t` · Phase + L₀(`Irr` in Höhenlage)/4π). **Die
  Lichtschächte und die Bergschatten im Dunst kommen damit aus demselben
  Höhenfeld-Strahl wie der Schatten am Boden**, mit einem Fetch je Froxel
  statt eines Schattenkarten-Marsches. Dazu kommen Jitter je Bild aus
  raumzeitlichem Blue Noise (Wolfe u. a. 2022), Reprojektion des Volumens mit
  einem Verlauf von 0,9 und eine Integration von vorn nach hinten. Die
  Qualitätsvariante setzt Schächte in halber Auflösung je Pixel mit 32
  Schritten gegen `SunH` darauf.
- **Wolkenkörper:** eine Portierung von `pass_skysea.glsl` und
  `cloud_map_skysea.glsl`. Das ist die Wolke, die der Eigner abgenommen hat:
  Quellkuppen, dichter Kumulus, `ground_clear`. Gerechnet wird sie in halber
  Auflösung mit Schachbrett-Update (¼ je Bild) und Reprojektion wie bei
  Horizon Zero Dawn. Neu ist die Umgebung von unten: `Rad` auf grober Mip-Stufe
  unter der Wolke. Wolkenböden über grüner Insel, hellem Strand und Meer
  bekommen dadurch verschiedene Farben.
- **Wolkenfetzen an Hängen** (Zielbilder d/e/f): eine zweite Dichteschicht im
  selben Wolkenmarsch, **geländefolgend** im Band [Grund + a, Grund + b].
  Dichte = Rauschen, entlang der Höhenlinien gestreckt (die Fetzen liegen am
  Hang) × Steigungsmaske × Feuchte (Tal, Wasser) × 3D-Rauschen. Die Fetzen
  lesen `SunH`: Liegen sie im Bergschatten, sind sie blau statt weiß. Das ist
  der Unterschied zwischen aufgeklebt und Teil der Landschaft.
- **Wolkenschatten:** `cloudSh` als Sonnen-Ortho, je Bild ein Marsch mit
  32 Schritten durch **dieselbe** Dichtefunktion, etwa 0,3 ms. Gelände,
  Wasser, Bäume, Froxel und Fetzen lesen sie. Körper und Schatten können
  damit nicht auseinanderlaufen, auch nicht beim Driften.

## 8. Bildkette und Stabilität

- **Belichtung:** fest je Szene in physikalisch relativen Einheiten
  (Sonnen-Beleuchtungsstärke aus der LUT), dazu ±1 EV Anpassung über ein
  Luminanz-Histogramm (Compute). Die Kamera-Presets bekommen eine feste
  Korrektur.
- **Tonemapping:** AgX in der Polynomnäherung (Wrensch/iolite), dazu ein
  „Punchy"-Look mit Kontrast und Sättigung als Startwerte aus Godots
  `AIR_AGX_CONTRAST` 1,5 / `AIR_SATURATION` 1,22.
- **Bloom:** Abwärts- und Aufwärtskette wie in Call of Duty: Advanced Warfare
  (Jimenez 2014), ohne Schwelle, Gewicht etwa 3 %. Getroffen werden
  Glitzerpfad, Schnee, Gischt.
- **TAA/Upscaling:** wgpu bietet keinen Upscaler. **Hauptlinie ist ein eigenes
  TAAU in WGSL:**
  - Halton-Jitter mit 8 Phasen,
  - Verlauf in Ausgabeauflösung, Catmull-Rom-Abtastung,
  - Varianz-Clipping in YCoCg (Karis 2014, Salvi 2016).

  Es läuft auch in der Linux-CI. **MetalFX Temporal** kommt erst in Stufe 3,
  über wgpu-hal-Interop: `as_hal` liefert `MTLTexture`/`MTLCommandQueue`, und
  ein eigener Command Buffer läuft zwischen zwei Submits. Hazard-Tracking und
  Fences an dieser Naht sind undokumentiert, deshalb nur hinter einem Schalter
  mit A/B gegen das eigene TAAU.
- **Bewegungsvektoren auch im Zeitraffer:** Das Gelände morpht zwischen zwei
  Ständen. Der Vertex-Shader rechnet die Vorjahres-Position aus der Blende
  des **vorigen** Bilds. Godot berücksichtigt bei Bewegungsvektoren keine
  Shader-Verschiebung, und genau das verschmiert dort im Zeitraffer.
- **Tilt-Shift:** Der CoC kommt aus dem Abstand zu einer **gekippten
  Fokusebene** (Scheimpflug) durch den Fokuspunkt, nicht aus einem
  Tiefenband. Die Ebene enthält die Kamera-Rechte und ist gegen den Boden
  gekippt. Nur so entsteht das scharfe Querband der echten Miniatur-Optik.
  Gerechnet wird ein Gather in halber Auflösung nach dem TAAU. Die Kopplung
  an Abstand und Neigung kommt aus `Atmosphere.gd`.
- **Stabilität der stochastischen Teile:** Jedes Verfahren entrauscht in
  seinem eigenen Raum, bevor TAA es sieht: Froxel im Volumen, Wolken in
  Viertelauflösung, SSR bilateral und zeitlich. Die Felder in §2 sind
  deterministisch und rauschfrei, das ist der Hauptgewinn gegen SSAO/SSGI.
  Alle Jitter kommen aus *einer* raumzeitlichen Blue-Noise-Quelle mit
  Bildindex, damit TAA nicht gegen sich überlagernde Muster arbeitet.

## 9. Architektur und Budget

**TBDR:** Auf dem M4 Max entfernt die Hardware verdeckte opake Fragmente
(HSR). Forward hätte also kaum Überzeichnungskosten, solange nichts mit
`discard` arbeitet. Godots Kronen sind deshalb ohne Alpha, das bleibt so.
wgpu bietet weder Tile-Shader noch Framebuffer-Fetch, ein „Deferred im Tile"
geht also nicht. Die Bandbreite ist trotzdem kein Problem: 20 B/px bei
3,27 MP sind 65 MB, also unter 0,3 ms bei bis zu 546 GB/s.

**Entscheidung: schmaler G-Buffer plus Licht als Compute-Pass.** Damit gibt
es einen Lichtcode für alle Flächenarten, der die Felder einmal je Pixel
liest. Die Bäume brauchen keinen eigenen Licht-Pfad, und die
Baumschattenkarte wird einmal ausgewertet. Ein Visibility-Buffer lohnt
nicht: Die Gelände-Attribute sind ohnehin Funktionen von xz und liegen in
Feldern.

| Ziel | Format | Inhalt |
| --- | --- | --- |
| Tiefe | Depth32Float, Reverse-Z | |
| `gb_albedo` | Rgba8UnormSrgb | Albedo, A = Rauheit |
| `gb_normal` | Rg16Float | oktaedrische Shading-Normale mit Detail |
| `gb_id` | R32Uint | Klasse (4 Bit) · Flags (4) · Instanz (24) |
| `gb_motion` | Rg16Float | Bewegung inklusive Gelände-Morph |

Wasser, Gischt und Nebel-Anwendung laufen danach forward und lesen das
beleuchtete HDR-Bild und die Tiefe.

```
Feld-Stufen (amortisiert): height → pyr → SunH · crown → CanopyT · horizon
Je Bild: Himmel-LUTs → SkySH → Radiosity ⅛ → Irr │ cloudSh
         G-Buffer (Gelände, Korridor, Bäume indirekt) │ Baumschattenkarte (nur nah)
         Licht (Compute) → Wasser (forward) → Froxel → Wolken ½ + Fetzen → Komposit
         → TAAU → Tilt-Shift → Bloom → Belichtung → AgX
```

**Bildzeit-Budget** (intern 2316×1410, Ausgabe 3456×2104; Schätzungen gegen
Godots heutige 11,6 ms Bildabstand in `tal`, § XXI):

| Pass | Hauptlinie ms | Qualität ms |
| --- | ---: | ---: |
| Feld-Stufen amortisiert (`SunH`, `CanopyT`, `horizon`, Radiosity, `cloudSh`) | 1,5 | 5 |
| G-Buffer Gelände + Korridor | 2,5 | 4 |
| Bäume (Platzierung + indirekt) + Schattenkarte nah | 4,0 | 8 |
| Licht inklusive Kontaktschatten | 1,5 | 3,5 |
| Wasser (SSR, Höhenfeld-Spiegelung) | 1,5 | 3 |
| Froxel-Nebel | 1,2 | 3 |
| Wolken + Fetzen | 2,5 | 7 |
| TAAU, Tilt-Shift, Bloom, AgX | 2,2 | 3,5 |
| **Summe** | **≈ 17** | **≈ 37** |

Bis zur Grenze p95 ≤ 33 ms bleibt damit Luft für Fehlschätzungen. Spitzen
verhindert der Amortizer: Keine Feld-Stufe darf mehr als ihr Budget je Bild
nehmen.

**Qualitätsvariante „Studio"** (über Budget, für `shot`/`path`):

- native Auflösung,
- `horizon` mit 32 Richtungen bei 2880²,
- Radiosity jedes Bild,
- SH L2,
- Wolken in voller Auflösung ohne Reprojektion,
- Schächte je Pixel,
- Baumschattenkarte 8192²,
- Screen-Space-GI in `nah`,
- und `rr shot --accumulate 64`: 64 gejitterte Bilder werden gemittelt statt
  TAA, also ein Referenzbild ohne zeitliche Artefakte. Es ist zugleich die
  Gegenprobe für die Hauptlinie.

**wgpu-Fähigkeiten:**

- anfordern: `FLOAT32_FILTERABLE` (R32-Höhe linear lesen, macOS ja),
  `TIMESTAMP_QUERY`, `SHADER_F16` (Register in Nebel- und Wolkenmärschen),
  `SUBGROUP`, Adapter-Limits statt WebGPU-Defaults (Default sind 4
  Storage-Texturen je Stufe).
- bewusst **nicht** voraussetzen: Textur-Atomics (Metal erst ab MSL 3.1,
  wgpu-seitig unsicher), `read_write`-Storage außer r32 (Ping-Pong statt
  dessen).

## 10. Was nach Godot zurück kann

| Idee | Rücktrag | Wie |
| --- | --- | --- |
| Schattenhöhen-Klammer (4 Sonnenhöhen) | **ja, klein** | `bake.glsl` RG→RGBA, `sun_bake_lit` durch `sun_disc_visible`; ersetzt den Abstands-Halbschatten |
| Sonnenraum-(max,+)-Scan | ja | RD-Compute, eigene Sonnenraum-Textur; macht das Backen billig genug für Pinsel-Sofortstände |
| SH-L1-Lichtfeld statt skalarem `sky_bake` | ja, mittel | `ambient_light_disabled`, Licht über `EMISSION` = Albedo·E(n); `light()` ist schon ersetzt |
| Progressive Mehrfach-Abpraller, Wasser-Reflexlicht | ja | in `sky.glsl` (Ping-Pong mit `Rad`) |
| Kronen-Durchlass als Dichte | ja | behebt Godots verworfene „harte, zu dunkle Waldränder"; Kaskaden bleiben für die Einzelbäume nah |
| Froxel-Schächte aus `SunH` | teilweise | Godots Volumetric Fog nimmt keine fremde Schattenquelle; ein `FogVolume`-Shader kann aber Einstreuung als Emission mit eigener Sichtbarkeit schreiben |
| Kaustiken über die Hesse-Matrix, Wasserkörper-Schatten | ja | Fragment-Code in `water.gdshader`/`ocean.gdshader` |
| Höhenfeld-Spiegelung | ja | Max-Mip-Textur per Compute, Marsch im Wasser-Shader |
| Gekippte Fokusebene | ja | Compositor-Effekt statt `CameraAttributesPractical` |
| eigenes TAAU mit Morph-Bewegungsvektoren, schmaler G-Buffer, Compute-Licht, Zeitstempel je Pass, Wolken-Reprojektion im eigenen TAA | **nein** | gehören zur Pipeline, die Godot nicht offenlegt |

## 11. Stufenplan

**Voraussetzung:** Der Zweig enthält bisher nur Dokumente. Stufe 1 setzt
`frame.rs` mit Kamera und Sonne, den Szenen-Loader und einen Gelände-G-Buffer
voraus. Fehlt er, bringt sie eine Minimalfassung mit: ein Grid-Draw über
720² `heights`, Albedo aus `color`/`surface`.

**Stufe 1 (1–2 Tage, sichtbar besser als Godot):**

1. `SunH` als Klammer per Verdopplung, 1440², Rgba32Float, aus `heights`
   (Godot-2880² aus dem Export, wenn vorhanden).
2. `horizon` + Gather mit **einem** Abpraller + `SkySH` → `Irr` (Bodenlage),
   720², Albedo aus `color`/`surface`, Wasser als Spiegel-Sonne.
3. Hillaire Transmittance/Multi-Scattering/Sky-View + Luftperspektive 32³ mit
   k_Luft.
4. Licht-Compute (Lambert + GGX, Klammer, SH-Irradianz mit Detailnormale), AgX.
5. Schalter `sun.penumbra`, `sky.sh`, `gi.bounce`, `air.ap`; `rr shot` für
   `nah`/`tal`/`diorama` neben `godot.png`.

Sichtbar wird: Lange Schatten mit wachsendem Halbschatten. Blau-violette
Schattenseiten, in die der besonnte Gegenhang warm hineinstreut. Talböden
dunkler als Grate. Wasser-Reflexlicht an Prallhängen. Ein Dunst aus derselben
Formel wie der Himmel. Keine Kaskaden-Kanten, kein Flimmern.

**Stufe 2 (etwa eine Woche):**

- progressive Mehrfach-Radiosity und Höhenlagen,
- `crown` + `CanopyT` + Baum-Licht (Transluzenz, Waldboden, Hotspot) +
  Baumschattenkarte nah,
- Sonnenraum-Scan bei 2880²,
- Froxel-Nebel mit Talnebel und Klammer-Schächten,
- Wolken-Portierung + `cloudSh`,
- TAAU, Bloom,
- Kontaktschatten.

**Stufe 3:**

- Wasser komplett (SSR + Höhenfeld-Spiegelung, Glitzerpfad, Körper-Schatten,
  Kaustiken),
- Wolkenfetzen an Hängen,
- Tilt-Shift,
- MetalFX-Interop,
- Studio-Variante mit Akkumulation,
- Rücktrag nach Godot (Klammer und Lichtfeld zuerst).

**Die spektakuläre Idee: Alpenglühen in Echtzeit, die Sonne darf wandern.**
Godot hat die Sonne festgenagelt, weil das Backen sonst zu teuer war. Mit dem
Sonnenraum-Scan (unter 0,5 ms), sonnenunabhängigen Horizonten (ein neuer
Himmel kostet 0,2 ms `SkySH`), progressiver Radiosity und je Bild erneuerter
Wolken-Schattenkarte kostet eine wandernde Sonne etwa 1–2 ms zusätzlich.
Ein Zeit-Regler fährt dann von 26° zu 2°:

- Bergschatten kriechen über die Täler, Halbschatten werden breit wie in der
  Natur.
- Täler liegen im blauen Himmelslicht, während die Schneegipfel über der
  Schattenhöhe rot glühen. Das ist Alpenglühen, und es fällt ohne eigenen
  Code aus Transmittance-LUT plus Klammer heraus.
- Talnebel steht als blaue Bank im Schatten, darüber Lichtfinger aus den
  Scharten.
- Die Wolkenböden färben sich vom Abpraller.

Kein Betrachter hält das für ein gemaltes Bild.

Woran es scheitern kann:

- Die Radiosity hinkt dem Licht 8 Bilder nach und „atmet". Gegenmittel: das
  Budget hochsetzen, solange die Sonne läuft.
- f16-Klammern bei streifender Sonne: Reichweite 24/tan 2° ≈ 690 Einheiten,
  also Klemmen am Inselrand und relative Höhen in f32.
- TAA-Ghosting an wandernden Schächten.
- Die Entscheidung von 2026-10-08 für eine feste Sonne. Im Renderer ist das
  ein Schalter, kein Umbau.

## 12. Risiken (nach Gewicht)

1. **Milchiges Bild:** Godots Look-Iterationen 9 und 17 verloren mit mehr
   Dunst. Froxel-Dichte und k_Luft brauchen A/B an allen drei Kameras.
2. **Kronenfeld ↔ Instanzen:** Weichen die Platzierungs-Hashes ab, stehen
   Schatten neben Bäumen. Gegenmittel: eine gemeinsame
   `common/forest_place.wgsl` und ein Test, der Feld-Kronen gegen den
   Instanzpuffer zählt.
3. **Halbschatten-Akne** an steilen Graten durch bilineare Klammer:
   Normal-Offset-Bias, auf Felsrippen die Max-Mip der Nachbarn.
4. **Progressives Licht im Zeitraffer:** Der Amortizer darf nie eine halbe
   Epoche zeigen.
5. **wgpu ↔ Metal-Interop** (nur MetalFX): Das eigene TAAU bleibt die
   Referenz.

## Quellen

- Timonen & Westerholm 2010, Scalable Height Field Self-Shadowing: <https://diglib.eg.org/handle/10.2312/CGF.v29i2pp723-731>
- Timonen 2013, Line-Sweep Ambient Obscurance: <https://diglib.eg.org/items/15b59d27-b234-4406-a50a-f4031d335895>
- Tevs, Ihrke, Seidel 2008, Maximum Mipmaps for Fast, Accurate, and Scalable Dynamic Height Field Rendering: <https://pure.mpg.de/pubman/item/item_1325622_5/component/file_3590464/i3d08.pdf>
- Jung, Schrempp, Son 2020, Optimally Fast Soft Shadows on Curved Terrain …: <https://arxiv.org/abs/2005.06671>
- Hillaire 2020, A Scalable and Production Ready Sky and Atmosphere Rendering Technique: <https://diglib7.eg.org/bitstream/handle/10.1111/cgf14050/v39i4pp013-022.pdf>
- Hillaire 2016, Physically Based Sky, Atmosphere and Cloud Rendering in Frostbite: <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016_pbs_frostbite_sky_clouds.pdf>
- Hillaire 2015, Physically Based and Unified Volumetric Rendering in Frostbite: <https://www.ea.com/news/physically-based-unified-volumetric-rendering-in-frostbite>
- Wronski 2014, Volumetric Fog: <https://www.advances.realtimerendering.com/s2014/wronski/bwronski_volumetric_fog_siggraph2014.pdf>
- Schneider & Vos 2015, The Real-time Volumetric Cloudscapes of Horizon Zero Dawn: <https://www.advances.realtimerendering.com/s2015/The%20Real-time%20Volumetric%20Cloudscapes%20of%20Horizon%20-%20Zero%20Dawn%20-%20ARTR.pdf>
- Schneider 2023, Nubis Cubed: <https://advances.realtimerendering.com/s2023/Nubis%20Cubed%20(Advances%202023).pdf>
- Oat & Sander 2007, Ambient Aperture Lighting: <https://cse.hkust.edu.hk/~psander/docs/aperture.pdf>
- Jimenez u. a. 2016, Practical Realtime Strategies for Accurate Indirect Occlusion (GTAO): <https://www.iryoku.com/downloads/Practical-Realtime-Strategies-for-Accurate-Indirect-Occlusion.pdf>
- Therrien, Levesque, Gilet 2023, Screen Space Indirect Lighting with Visibility Bitmask: <https://arxiv.org/abs/2301.11376>
- Majercik u. a. 2019, DDGI: <https://research.nvidia.com/publication/2019-05_dynamic-diffuse-global-illumination-ray-traced-irradiance-fields>
- Radiance Cascades (Sannikov), Überblick: <https://80.lv/articles/radiance-cascades-new-approach-to-calculating-global-illumination>; Holographic Radiance Cascades 2025: <https://arxiv.org/abs/2505.02041>
- Bruneton & Neyret 2012, Real-time Realistic Rendering and Lighting of Forests: <https://diglib.eg.org/handle/10.1111/v31i2pp373-382>
- Nilson 1971, A theoretical analysis of the frequency of gaps in plant stands, doi:10.1016/0002-1571(71)90092-6: <https://www.scilit.net/publications/39e7e06c238f1fdf3b39e1e7904f0729>
- Bend Studio, Screen Space Shadows: <https://bendstudio.com/blog/inside-bend-screen-space-shadows>
- Brinck, Jiang, Maximov 2016, The Technical Art of Uncharted 4: <https://advances.realtimerendering.com/other/2016/naughty_dog>
- Wallace 2016, Rendering Realtime Caustics in WebGL: <https://medium.com/@evanwallace/rendering-realtime-caustics-in-webgl-2a99a29a0b2c>
- Deliot & Belcour 2023, Real-Time Rendering of Glinty Appearances …: <https://arxiv.org/abs/2306.05051>
- Wolfe u. a. 2022, Spatiotemporal Blue Noise Masks: <https://research.nvidia.com/publication/2022-07_spatiotemporal-blue-noise-masks>
- Karis 2014, High Quality Temporal Supersampling (Kurs-Seite): <https://advances.realtimerendering.com/s2014/index.html>; Salvi 2016, An Excursion in Temporal Supersampling: <https://developer.download.nvidia.com/gameworks/events/GDC2016/msalvi_temporal_supersampling.pdf>
- Jimenez 2014, Next Generation Post Processing in Call of Duty: Advanced Warfare: <https://www.iryoku.com/next-generation-post-processing-in-call-of-duty-advanced-warfare/>
- AgX-Polynomnäherung (Sammlung mit Verweis auf iolite/Wrensch): <https://dmnsgn.github.io/glsl-tone-map>
- MetalFX Temporal Scaler: <https://developer.apple.com/documentation/metalfx/mtlfxtemporalscaler>
- wgpu `Features` (FLOAT32_FILTERABLE, TIMESTAMP_QUERY, …): <https://docs.rs/wgpu-types/latest/wgpu_types/struct.Features.html>
