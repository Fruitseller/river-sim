# Wasser, das sein Bett kennt – Entwurf des Wassersystems (#344)

Graphics Architecture, Vorschlag für `experiments/river-renderer`. Stand 2026-12-21.
Bezug: `docs/ARCHITECTURE.md`, `docs/EXPORT_FORMAT.md`, Godot-Stand `498f1055`
(`water.gdshader`, `corridor*.gdshaderinc`, `ocean*.gdshader*`, `spray.gdshader`,
`WaterRender.swift`, `RiverRibbonRenderer.swift`, `RiverCorridor.swift`).

## 0. Kernentscheidungen

1. **Der Wasserspiegel ist ein Feld, keine Geometrie.** Flüsse, Seen und Meer
   schreiben in EIN Weltraum-Feld `W(x,z)`. Die Wasserfläche wird nicht als Mesh
   gezeichnet, sondern als **Deferred-Pass über dem Tiefenpuffer**: Wo der
   gezeichnete Bettpunkt `P` unter `W(P.xz)` liegt, sucht der Pass je Pixel den
   Eintrittspunkt des Sehstrahls in die Fläche. Die Uferlinie ist damit der
   Schnitt von `W` mit dem tatsächlich gezeichneten Bett, auf das Pixel genau.
   Es gibt keine Mesh-Kante, keinen Deckel-Trick (`corridor_lid`) und keine Naht
   zwischen Band und Raster mehr.
2. **Strömung: analytisch aus der Sim (Hauptlinie).** Die Lateralverteilung nach
   Manning, die Stromfunktion je Gerinne, Sekundärströmung im Bogen und
   eingesetzte Wirbel liefern ein stetiges Geschwindigkeitsfeld. Eine echte 2D-
   Flachwassersimulation (SWE) ist das benannte **Experiment
   „Strömungsfenster“** (Stufe 3), ausdrücklich als Detailschicht über dem
   analytischen Feld, nicht als dessen Ersatz.
3. **Was stillsteht, steht still; was fließt, fließt.** Stehende Wellen,
   V-Wellen an Engstellen und Walzen an Stufen sind am Bett verankert. Schaum,
   Kräuselung und Kaustiken werden mit der Strömung transportiert. Die heutigen
   Flow-Map-Shader (auch der in Godot) lassen alles mitfließen; an genau diesem
   Unterschied erkennt das Auge echte Stromschnellen.
4. **Optik aus der echten Wassersäule:** Beer-Lambert mit Einfachstreuung je
   Wassertyp (klar, trüb, Gletschermilch, See, Schelf). Für die Spiegelung
   gibt es drei Stufen: SSR, dann ein Strahl über die Höhenpyramide des
   Geländes, dann der Himmel.

## 1. Maßstab: was wir eigentlich zeichnen

Die Zahlen bestimmen die Auflösungen weiter unten. Kamera `fov_y` 55°
(`Main.gd`), Viewport 3456×2104:

| Größe | Wert |
| --- | --- |
| Zelle | 0,156 Welt |
| Fluss-Halbbreite | 0,12 … 3,2 Zellen → volle Breite 0,04 … 1,0 Welt (`WaterRender.ribbonHalfWidth*`) |
| Bett-Tiefe im Thalweg | `0,025 + 0,26·Breite`, höchstens 0,2 Welt (`CorridorProfile.depth*`) |
| Pixel bei Abstand 16 (Nahsicht) | ≈ 0,0079 Welt → Zelle ≈ 20 px, größter Fluss ≈ 126 px, kleinstes Band ≈ 5 px |
| Pixel in der Totale (Abstand ~150) | ≈ 0,074 Welt → größter Fluss ≈ 13 px, 1-Zellen-Fluss ≈ 2 px, Oberläufe unter 1 px |

Daraus folgen zwei Dinge. In der Nahsicht ist ein Fluss eine Fläche von
hundert Pixeln mit sichtbarem Querprofil; da trägt nur echte Optik über echter
Tiefe. In der Totale ist er ein Faden aus wenigen Pixeln; da tragen Glanz,
Kontrast und eine stabile Abdeckung, nicht die Geometrie. Das Verfahren muss
zwischen beiden ohne Umschalt-Kante wechseln (§8).

Was am Godot-Weg strukturell bremst:
- Das Band liegt `riverLift = 0,35` über dem Gelände und gewinnt nur über die
  Deckel-Tiefe.
- Binnenwasser hat zwei Pfade mit der Naht `lakeRawWetDepth`.
- Riffel und Weißwasser sind Heuristiken aus der Bandform (`flowAttributes`),
  nicht Hydraulik.
- Die Kräuselung läuft in Band-UVs und reißt an Zusammenflüssen ab.

## 2. Datenfluss und Vertrag mit dem Bett

### 2.1 Wer besitzt was

```
Export (frame + sim)          CPU, crates/scene (einmal je Szene)
  ribbon_*/corridor_* ──┐     Gerinne-Polylinien  ──►  PAVA-Spiegel η(s), Querschnitt,
  filled, heights ──────┤     (Stufe 2: simexport)      ψ-Tabellen, Wirbel, Wassertyp
  sim_area, sim_* ──────┘                │
                                         ▼
GPU, passes/water_fields (bei Szenenwechsel / Fokuswechsel)
  Streifen-Raster → W, chan_geo, chan_attr, flow (Clipmap L0/L1)
  Seen/Meer-Merge, Küsten-Laufzeitfeld
        │                     ▲
        ▼                     │ bed(x) hochaufgelöst (Kollege)
  Gelände-Pass schneidet das Bett:  bed ≤ W − D(n) im Gerinne
        │
GPU je Frame: foam_step → caustic_tile → G-Buffer/Licht (Kaustik, Nässe lesen W)
        → water_resolve (compute) → Gischt-Partikel → Atmosphäre → TAA
```

**Vertrag (wichtigster Punkt der Integration):** Primär ist der Wasserspiegel
`W`; das Bett wird darunter geschnitten. Beide Entwürfe nutzen DIESELBE
Querschnittsfunktion `section(Q, w, S, β, riffle, n) → (Tiefe unter W)`. Innerhalb
der Uferlinie gilt `bed < W`, außerhalb `bed > W + ε`. Hält das Bett den
Vertrag nicht ein, überflutet der Deferred-Pass die Aue oder lässt Wasser weg.
Debug-Ansicht `--set water.debug=w_minus_bed` von Anfang an.

Liegt das Bett des Kollegen zu Stufe 1 noch nicht vor, schneidet ein
**Notbett** im Feld-Pass `h_hi = min(h_hi, W − D·profile(n))` innerhalb des
Gerinnes (abschaltbar, ~30 Zeilen WGSL).

### 2.2 Wasserspiegel je Quelle

- **Flüsse:** Stufe 1 rekonstruiert die Zentrumslinie aus `corridor_*`:
  `c = p − t⊥·custom.z`, die Tangente aus `COLOR.rg`, die Wasser-Halbbreite aus
  `custom.w` und Bogenstärke und Bank aus `uv2`. Stufe 2 bekommt die Polylinien
  direkt von `simexport`: die Mäander-Läufe (`RiverChannel.nodes`,
  `discharge`, `bendStrength`) **plus das D8-Netz** ab einer Abfluss-Schwelle
  (Empfängerketten zwischen Zusammenflüssen, Chaikin-geglättet). Damit werden
  auch die heutigen Raster-Zubringer Gerinne mit Mittellinie. Die Zweiteilung
  Band ↔ Raster verschwindet so an der Quelle, nicht erst im Shader.
  Der Spiegel `η(s)` ist die Sim-Höhe an der Mittellinie (bilinear,
  × `height_scale`), stromab **monoton gemacht** per isotoner Regression (Pool
  Adjacent Violators). Wasser fließt dann nie bergauf. Lokale Buckel der
  Sim-Höhe werden zu flachen Kolken vor einer Stufe, also dem Kolk-Riffel-Bild,
  und echte Stufen der Sim bleiben Stufen.

```rust
/// η stromab nicht steigend; w = Gewicht je Stützpunkt (Bogenlänge).
fn monotone_downstream(h: &[f32], w: &[f32]) -> Vec<f32> {
    let mut b: Vec<(f32, f32, usize)> = Vec::new(); // (Mittel, Gewicht, Länge)
    for (&x, &wt) in h.iter().zip(w) {
        b.push((x, wt, 1));
        while b.len() > 1 && b[b.len() - 2].0 < b[b.len() - 1].0 {
            let (m2, w2, l2) = b.pop().unwrap();
            let a = b.last_mut().unwrap();
            a.0 = (a.0 * a.1 + m2 * w2) / (a.1 + w2);
            a.1 += w2;
            a.2 += l2;
        }
    }
    b.iter().flat_map(|&(m, _, l)| std::iter::repeat(m).take(l)).collect()
}
```

- **Seen:** `filled` (Priority-Flood-Spiegel) dort, wo `filled − heights >
  lakeRawWetDepth`. Die Seemaske bekommt ein Abstandsfeld (dieselbe JFA wie die
  Küste). Damit fällt `W` außerhalb des Sees unter das Gelände, und Senken der
  hochaufgelösten Fläche außerhalb des Sees laufen nicht voll.
- **Meer:** `sea_level`, im Küstensaum plus Dünungshöhe (§7). Jenseits des
  Gelände-Meshes schneidet der Resolve den Strahl mit der Ebene `y = sea_level`.
- **Mündung:** `η` wird auf `sea_level` bzw. den Seespiegel geklemmt und läuft
  dort stetig ein. `W = max(W_fluss, W_see, W_meer)`.

### 2.3 Wasserfelder (Clipmap, Weltraum)

| Textur | Format | Inhalt |
| --- | --- | --- |
| `W` | R32Float | Wasserspiegel (Welt-Y); außerhalb des Nassen abfallend (§3.2) |
| `chan_geo` | Rgba16Float | Versatz zum nächsten Mittellinienpunkt (dx, dz), Ufer-Halbbreite, Bogenstärke β |
| `chan_attr` | Rgba8Unorm | Rang/Tiefenmaß, Froude-Zahl (skaliert), Trübung, Gletscheranteil |
| `flow` | Rgba16Float | Oberflächengeschwindigkeit (u, v), Turbulenz k, Schaumquelle S |
| `foam` | Rgba16Float ×2 | Zustand: Schaum, Nässe-Gedächtnis, Gischt-Antrieb, frei |

Es gibt zwei Ebenen: **L0** 1024² über 25,6 Welt um den Kamerafokus (0,025
je Texel, ≈ 6 je Sim-Zelle) und **L1** 2048² über 115 Welt, die ganze Insel
(0,056 je Texel). L0 wird neu gerastert, wenn der Fokus mehr als ¼ der Ausdehnung
wandert. Das kostet wenig, weil die Streifen zusammen nur ~10⁵ Vertices haben.
`W` braucht 32 Bit: Bei f16 und Y ≈ 16 ist die Auflösung 0,008, also ein Drittel
der Tiefe eines Bachs. Gefiltert wird über `Features::FLOAT32_FILTERABLE` (auf
Apple-GPUs vorhanden), als Rückfall mit vier `textureLoad` und eigener
Bilinear-Interpolation. Speicher gut 200 MB (40 B je Texel), auf dem M4 Max
unkritisch.

**Rastern der Gerinne:** Jeder Stützpunkt erzeugt zwei Vertices bei
`±reach·Halbbreite` mit `reach ≈ 2,5`, gezeichnet in einer Orthokamera von oben
mit MRT. Zwei Kniffe tragen das Verfahren:

- **Versatz zum nächsten Mittellinienpunkt statt Distanz.** Beide Vertices
  eines Querschnitts tragen den Mittellinienpunkt `c` als Attribut. Interpoliert
  ergibt `c − x` je Fragment den Versatz, und der ist für gerade Segmente
  linear in `x`, also unter bilinearer Filterung exakt. Eine gespeicherte
  Distanz hätte an der Mittellinie einen Knick, den die Filterung verschmiert:
  Fäden unter einem Texel verlören ihre Mitte.
- **Distanz als Tiefe:** Die Tiefe ist `|n|/reach − Rang·ε`. Der Tiefentest
  ergibt so ein Voronoi nach dem nächsten Gerinne, und der größere Lauf gewinnt
  den Zusammenfluss. Die Geschwindigkeit wird dagegen NICHT per Voronoi
  gewählt, sonst springt sie an der Grenze. Sie geht additiv mit
  Gewicht `smoothstep(reach, 1, |n|)` in einen eigenen Puffer, normiert über
  das Gewicht (§4.1).

## 3. Die Wasserfläche: Deferred über dem Bett

### 3.1 Eintrittspunkt je Pixel

Der Pass läuft als Compute nach dem Licht. Er liest Tiefe (Reverse-Z) und das
beleuchtete HDR-Bild und schreibt ein zweites HDR-Ziel (Ping-Pong). Das spart
die Kopie für die Brechung.

Die Kamera liegt über dem Gelände und Strahlen unter dem Horizont fallen
monoton. Dann gilt: **der erste Treffer `P` liegt genau dann unter Wasser,
wenn der Strahl vorher in Wasser eingetreten ist.** Wer über Wasser trifft
(Baum am anderen Ufer, Hang hinter dem See), war nie im Wasser, sonst hätte er
zuerst das Bett getroffen. Es reicht also, von `P` aus rückwärts zu suchen.
Strahlen ohne Gelände (Himmel) schneiden die Meeresebene analytisch.

```wgsl
// Eintritt des Sehstrahls cam→P in den Wasserspiegel W. w = Weglänge im Wasser.
fn water_entry(cam: vec3f, P: vec3f) -> vec4f {
    let d = normalize(P - cam);
    let wp = water_level(P.xz);
    if (wp <= P.y || d.y > -1e-4) { return vec4f(P, 0.0); }
    let tp = distance(cam, P);
    // Ebene durch W(P), dann zwei Newton-Schritte auf f(t) = y(t) − W(xz(t)).
    // ∇W ist klein (Spiegelgefälle), f' ≈ d.y genügt.
    var t = tp - (wp - P.y) / -d.y;
    for (var i = 0; i < 2; i++) {
        let x = cam + d * t;
        t -= (x.y - water_level(x.xz)) / d.y;
        t = clamp(t, tp - MAX_WATER_PATH, tp);   // Stufen: nie hinter P, nie beliebig weit
    }
    return vec4f(cam + d * t, tp - t);
}
```

Der Pass schreibt die Wassertiefe und Bewegungsvektoren der Wasseroberfläche
(nicht des Betts) in eigene Ziele. TAA und Luftperspektive lesen
`min(Wasser, Szene)`.

### 3.2 Saubere Uferlinie

Die Uferlinie ergibt sich, weil `W` über das Ufer hinaus definiert ist: Der
Querschnitt ist eben, also wird `η` seitlich fortgesetzt und erst jenseits der
Uferlinie abgesenkt:
`W = η − k·max(0, |n| − n_ufer)²`. An steilen Ufern schneidet das Bett die
ebene Fläche (scharfe Linie). An flachen Ufern schneidet die abfallende Fläche
das Gelände in flachem Winkel, sodass die Wassersäule über mehrere Pixel gegen
null geht. Beer-Lambert macht daraus den weichen Übergang, den heute
Rausch-Zungen und `smoothstep` vortäuschen. Die Ufer-Unregelmäßigkeit kommt aus
dem Bett, nicht aus Rauschen auf einer Bandkante.

### 3.3 Grenzen des Verfahrens

- **Stufen/Wasserfälle:** `W` springt. Der Eintritt wird auf `MAX_WATER_PATH`
  geklemmt, die senkrechte Fallfläche zeichnet ein kleiner „Schleier“ aus
  Quad-Streifen an Stellen mit `Δη > Schwelle` (Stufe 2), dazu Gischt (§6.4).
- **Steigende Strahlen** (Kamera tief am Wasser, künftig): Dann braucht es einen
  echten Marsch durch die `W`-Pyramide. Heute nicht nötig; als Grenze im Code
  vermerken.
- **Wellen als Geometrie:** Nur über `W` (Swash, §7). Silhouetten-Wellen gibt es
  in diesem Maßstab nicht.

## 4. Strömung als Feld

### 4.1 Hauptlinie: Hydraulik in geschlossener Form

**Querschnitt und Geschwindigkeit aus EINEM Gesetz.** Manning ergibt
`U ∝ D^{2/3} S^{1/2}`, die Kontinuität `Q = w·D·U`, zusammen
`D ∝ (Q / (w·S^{1/2}))^{3/5}`. Die Breite `w(Q)` hält die Sim schon
(Leopold/Maddock, `ribbonHalfWidthCells`), `S` kommt aus dem PAVA-Spiegel. Steile
Strecken werden damit flacher und schneller, Kolke tief und langsam. Das
Bett des Kollegen verwendet dieses `D`, das Wasser leitet daraus die
Geschwindigkeit ab. Bett und Strömung widersprechen sich also nicht.

**Lateralverteilung über die Stromfunktion.** Lokal gilt Manning
`q = u·h ∝ h^{5/3}`. Je Querschnitt wird tabelliert:

```
Φ(s, n) = ∫_{−n_l}^{n} h^{5/3} dn' / ∫_{−n_l}^{n_r} h^{5/3} dn'      ψ = Q(s)·Φ(s, n)
q_s = ∂ψ/∂n = Q·h^{5/3}/I(s)        q_n = −∂ψ/∂s        u = q / h
```

Was dabei ohne Zusatzlogik herauskommt:

- Der **Stromstrich** liegt über dem Thalweg, im Bogen also am Prallhang.
  Am Gleithang über der Bank ist das Wasser langsam.
- Über der **Furt** wechselt der Stromstrich die Seite. Das liefert `q_n`, weil
  sich Φ entlang s verschiebt.
- Engstellen und Riffel **beschleunigen**, weil Q konstant und der Querschnitt
  kleiner ist.
- Das Feld ist divergenzfrei, die Ufer sind Stromlinien.

Die Φ-Tabellen (16 Spalten je Stützpunkt) entstehen auf der CPU und liegen in
einem Atlas. Das Raster-Fragment liest `Φ(s, n)` bilinear und wertet `q` aus.
An Zusammenflüssen wird `q` gewichtet summiert.

**Sekundärströmung (nur Oberfläche).** Im Bogen läuft das Oberflächenwasser
nach außen, am Grund nach innen (Rozovskii-Spirale). Angesetzt wird
`u_n,surf = k_sec·U·D/R` mit `R` aus der Mittellinien-Krümmung und `k_sec` als
Stellschraube (Literatur: proportional zu D/R mit Sättigung; Start bei 6).
Dieser Anteil ist **nicht** divergenzfrei, und das ist gewollt: Die
Oberfläche konvergiert am Prallhang, dort sammelt sich Schaum zur typischen
Schaumlinie am Außenufer (§6.2).

**Kehrwasser und Wirbel als ψ-Beulen.** Die CPU setzt Wirbel an bekannte
Stellen:

1. stromab des Bogenscheitels am Gleithang bei |β| > 0,6,
2. an abrupten Aufweitungen mit `dw/ds` > 0,15,
3. in der Ablösezone stromab eines Zusammenflusses auf der Seite des
   Zubringers,
4. an Seezuflüssen links und rechts des Strahls.

Jeder Wirbel ist `ψ_e = Γ·exp(−r²/2σ²)·ramp(Abstand zum Ufer)`. Der
Ufer-Faktor sorgt nach Bridson (Curl-Noise) dafür, dass kein Fluss durch die
Wand geht. Das Feld bleibt divergenzfrei und dreht wirklich. Die Wirbel
pulsieren mit der Strouhal-Frequenz `f = 0,2·U/L` (Lage und Stärke ±20 %),
das reicht für den Eindruck einer Wirbelstraße.

**Froude-Zahl** `Fr = U/√(g_vis·D)`. Die Optik hat eine eigene Zeitskala, also
wird `g_vis` so gewählt, dass die Referenzstrecke bei `Fr ≈ 0,3` liegt. Mit
`U_ref = 0,35 Welt/s` und `D = 0,1` ergibt das `g_vis ≈ 10`. Stufen und Kaskaden
gehen dann über `Fr > 1` (Schießen). Das ersetzt die Riffel- und
Weißwasser-Heuristik aus `flowAttributes` durch Hydraulik.

**Seen und Meer:** Ein Zufluss läuft als ebener Strahl weiter. Die Halbbreite
wächst mit `b = b0 + 0,1·x`, die Mittengeschwindigkeit fällt mit
`U0·√(b0/b)` (Impulserhaltung). Dazu kommen eine Winddrift und an der Küste
eine Längsströmung entlang der Küsten-Isolinien.

### 4.2 Experiment „Strömungsfenster“: SWE auf dem echten Bett

**Aufbau:** Kurganov–Petrova (2007, zweite Ordnung, well-balanced,
positivitätserhaltend, schockfangend), so auf der GPU umgesetzt wie bei
Brodtkorb et al. (2012: 530 Mzellen/s, f32 genügt). Fenster 768² mit
`dx = 0,025` (≈ Auflösung des Kollegen-Betts, 40 Zellen über den größten Fluss),
Zustand `rgba32float (h, hu, hv, –)` als Ping-Pong, Bett an den Zellecken.
Reibung semi-implizit nach Manning:
`hu ← hu / (1 + dt·g·n²·|u|/h^{4/3})`. CFL bei `g_vis = 10`: etwa 2–3
Teilschritte je 60-Hz-Frame.

**Kein Einschwingen, keine Drift:**

- Neue Zellen (Start, Fensterverschiebung, Kameraschnitt) werden aus dem
  analytischen Feld belegt: `h = W − bed`, `hu = q_analytisch`.
- 32 Randzellen relaxieren mit τ = 0,1 s auf das analytische Feld und sind
  damit Zufluss- und Abflussrand mit dem Sim-Abfluss.
- Das Innere wird schwach genudgt, mit τ = 8 s. Die mittlere Strömung bleibt
  so an der Sim, Wirbel leben trotzdem mehrere Sekunden.
- `rr shot` rechnet vor der Aufnahme deterministisch 3 s vor.

**Ausgabe:** `u` ersetzt im Fenster die analytische Geschwindigkeit, am Rand
überblendet. `η' = h + bed − W` geht als Normalenstörung ein. Konvergenz
(`∇·u < 0`) und Fr-Sprünge speisen die Schaumquelle.

**Ehrliche Bewertung, was es über die analytische Lösung hinaus zeigt:**

| Phänomen | analytisch | SWE |
| --- | --- | --- |
| Stromstrich, Furt-Wechsel, Beschleunigung | ja (§4.1) | ja |
| Kehrwasser an Bögen, Aufweitungen, Zusammenflüssen | gesetzt, plausibel | entsteht selbst, Form folgt dem Bett |
| Wirbel hinter Kiesbänken und Blöcken, die nur das hochaufgelöste Bett kennt | nein, die Sim kennt sie nicht | **ja**; der eigentliche Gewinn |
| schräge Stoßwellen (Rauten) bei Fr > 1 | als V-Muster angenähert (§6.3) | **ja**, mit richtigem Winkel und Reflexion an Ufern |
| Wechselsprung an Stufen | Schaumband an fester Stelle | wandert mit dem Abfluss, hat eine Walze |
| Wirbelablösung (Kármán) | Strouhal-Pulsieren | nur bei 2. Ordnung und ≥ 30 Zellen je Hindernis, sonst numerisch gedämpft |

Die Höhenstörungen selbst sind in diesem Maßstab bei Abstand 16 kaum zu sehen.
Sichtbar wird die SWE vor allem über den **Schaum als Tracer**, der um echte
Wirbel zieht und sich an echten Scherlinien sammelt. Darum ist sie Experiment
und nicht Hauptlinie.

**Abbruchkriterien:**
- Ein Blindvergleich (Video Nahsicht, mit/ohne) findet keinen Unterschied.
- Mehr als 2,5 ms je Frame.
- Instabilitäten an Nass/Trocken-Rändern oder nach Kameraschnitten.

## 5. Optik

### 5.1 Wasserkörper: Beer-Lambert mit Einfachstreuung

Je Pixel ist bekannt: Weglänge `L` (aus `water_entry`), Tiefe am Bettpunkt
`d = W(P) − P.y` und die Wassertyp-Parameter Absorption `a`, Streuung `b`,
`c = a + b`. Das Bett wird bereits im Licht-Pass mit
`T_sun = exp(−c·d/cos θ_t)` und Kaustik beleuchtet (§5.4).

```wgsl
fn water_body(bed_rad: vec3f, L: f32, d: f32, wt: WaterType, sun: vec3f, sky: vec3f, mu_t: f32) -> vec3f {
    let c = wt.a + wt.b;
    let Tv = exp(-c * L);
    // In-Streuung: Sonne bis in mittlere Tiefe gedämpft, isotrope Phase.
    let e_in = sun * exp(-c * 0.5 * d / max(mu_t, 0.2)) + sky;
    let albedo = wt.b / max(c, vec3f(1e-4));
    return bed_rad * Tv + albedo * e_in * (1.0 / PI) * (1.0 - Tv);
}
```

Die Wassertypen werden je Texel über `chan_attr` gemischt:

- **Klar** und **See:** Startwerte aus den Godot-Konstanten des #341-Hill-Climbers.
  Fluss `a ≈ RIVER_ABSORB·RIVER_TAU/0,2 = (32, 13, 9,8)` je Welteinheit, Meer
  `SEA_EXTINCTION = (4,6, 0,72, 0,42)`. Dass Flüsse siebenfach stärker
  dämpfen, kommt aus Trübung und überhöhter Tiefe.
- **Trübung** (Fracht): `b` hoch mit gelbbrauner Albedo. Die Quelle ist der
  Abtrag im Einzugsgebiet, schon in `SedimentPlume` als Stellvertreter
  Abfluss × Relief verwendet.
- **Gletschermilch:** `b` hoch und neutral, `a` klein. Das übrige Rot schluckt
  das Wasser selbst, so entsteht milchiges Türkis. Die Quelle ist der
  Schmelzanteil am Abfluss (`flowWeight`: Ablation / (Regen + Ablation)), stromab
  mitgeführt.

### 5.2 Brechung mit Prüfung

Gelesen wird `P_r = E + refract(v, N)·(d/cos θ_t)`, projiziert ins Bild. Liegt
der Treffer dort nicht unter Wasser (`P2.y > W(P2.xz)`) oder vor `E`, fällt der
Pass auf das ungebrochene Pixel zurück. Damit fehlt der bekannte Fehler, dass
Ufer und Bäume ins Wasser gezogen werden. Das Wabern des Kieses unter der
Kräuselung ist ein starkes Signal dafür, dass Wasser im Bild ist.

### 5.3 Spiegelung, Fresnel, Glanz

- **Fresnel:** Schlick mit `F0 = 0,02`. Bei flachem Blick spiegelt das Wasser
  fast vollständig.
- **Stufe A, SSR:** Hi-Z/DDA über den opaken Tiefenpuffer (McGuire & Mara 2014)
  in halber Auflösung, Rauheit über die Mip-Stufe.
- **Stufe B, Höhenfeld-Strahl:** Was SSR verfehlt (Gipfel außerhalb des Bildes,
  verdeckte Hänge), läuft gegen die Max-Pyramide des Geländes. Die baut der
  Kollege für den Sonnenschatten ohnehin. Der Treffer wird grob schattiert
  (Makrofarbe × Sonne × Schatten aus derselben Pyramide + Himmel). So spiegeln
  sich die Schneegipfel im Bergsee, auch wenn sie außerhalb des Bildes liegen.
  Eine generische Engine kann das nicht.
- **Stufe C:** Himmel und Wolken aus der Atmosphäre (Sky-View-LUT).
- **Glanz der tiefen Sonne:** GGX mit LEAN-artiger Rauheit. Die Steigungsvarianz
  der Wellen-Oktaven unter der Pixelgröße geht in `α² = α0² + 2σ²_verloren`
  (Bruneton/Neyret/Holzschuch 2010: Geometrie → Normale → BRDF), dadurch
  bekommt die Glitzerstraße in der Ferne die richtige Breite. Darauf kommt
  **binomiales Funkeln**: Im Footprint liegen `N` Facetten, jede spiegelt mit
  `p ≈ D(h)·Ω_sonne/(4·v·h)`. Die Zahl `k` folgt `Binomial(N, p)`, gezogen per
  Hash je Zelle und Zeit-Tick, und `L = L_glatt·k/(N·p)`. Im Mittel bleibt die
  Energie gleich. Das Funkeln verteilt sie nur um und konvergiert in der Ferne
  stetig zum glatten Glanz (vgl. Deliot & Belcour 2023). Das heutige
  `pow(…, 900)` mit fester Emission addiert dagegen Energie.

### 5.4 Kaustiken

Je Frame entsteht eine periodische Kachel (512², Compute) aus derselben
Wellenfunktion wie die Normalen. Für jedes Texel wird der Sonnenstrahl auf eine
Ebene in Tiefe `z0` gebrochen und die Intensität als Flächenverhältnis
`I = 1/|det(I + z0·∇offset)|` berechnet (Evan Wallace, „Rendering Realtime
Caustics in WebGL“), dazu zwei Tiefenschichten. Der Licht-Pass liest die Kachel
mit den Flow-Map-Koordinaten der Oberfläche, die Kaustik fließt also mit. Das
Gewicht steigt von 0 an der Wasserlinie bis zur Fokustiefe, die Trübung
dämpft (`exp(−b·d)`), Kaustik gibt es nur auf sonnenbeschienenem Bett. Am
meisten bringt sie auf Kiesbänken im Flachwasser und auf dem Sandschelf.

### 5.5 Nässe und weiche Ufer

Der Gelände-Shader liest `W`: Punkte unter
`W + Saum` werden nass. Der Saum ist bei Flüssen der Kapillarsaum (≈ 0,01),
an der Küste der Swash-Auflauf (§7). Nass heißt: Albedo dunkler über Porosität
(`albedo^(1+φ)`), Rauheit runter, Spekular rauf (vgl. Lagardes
Wet-Surface-Serie). Das **Nässe-Gedächtnis** im `foam`-Zustand
(`max(nass_jetzt, alt·exp(−dt/τ_trocken))`) lässt den Strand nach jeder Welle
langsam abtrocknen. Trockene Kiesbänke im Gerinne über `W`, aber unter
`W + 0,03`, bleiben dunkel-feucht mit einem glänzenden Rand.

## 6. Bewegung

### 6.1 Kräuselung: Flow-Map ohne Pulsieren

Es gibt drei Phasen statt zwei, die Gewichte sind `sin²`, und der Blend
erhält die Varianz (Heitz & Neyret 2018: für Gauß-artiges Rauschen genügt das
Erhalten von Mittel und Varianz). Das Kontrast-Pulsieren der Valve-Technik
verschwindet damit.

```wgsl
// Gradient des Kräusel-Höhenfelds, mit der Strömung transportiert.
fn flow_ripple(p: vec2f, vel: vec2f, t: f32, fp: f32) -> vec2f {
    var g = vec2f(0.0);
    var w2 = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let ph = fract(t / FLOW_PERIOD + f32(i) / 3.0);
        let w = sin(PI * ph) * sin(PI * ph) / 1.5;          // Σ = 1
        let q = p - vel * (ph - 0.5) * FLOW_PERIOD + PHASE_OFFSET[i];
        g += w * ripple_grad(q, fp);                          // Oktaven unter fp blenden aus
        w2 += w * w;
    }
    return g * inverseSqrt(w2);   // Mittel 0: Varianz bleibt, kein Kontrastverlust
}
```

`FLOW_PERIOD` wird global gewählt, so dass `|u_max|·T/2` unter einer halben
Wellenlänge der größten Oktave bleibt. Global deshalb, weil eine räumlich
wechselnde Periode Nähte erzeugt. Die Oktaven folgen dem Footprint;
`ripple_grad` gibt die verlorene Varianz für §5.3 mit aus. Die Amplitude
skaliert mit Turbulenz `k` und Froude.

### 6.2 Schaum als transportiertes Feld

Der Schaum `F` liegt in L0 und L1 und wird je Frame per Compute fortgeschrieben,
in **konservativer** Form, damit er sich an Konvergenzen sammelt:

```
F_t + ∇·(F·u_surf) = S − F/τ_F        (τ_F ≈ 4 s Fluss, 8 s Meer)
```

Umsetzung: semi-Lagrange-Rückverfolgung (MacCormack mit Min/Max-Klemmung nach
Selle u. a. 2008) und danach der Kompressionsfaktor `exp(−(∇·u_surf)·dt)`.
Weil das analytische Hauptfeld divergenzfrei ist, sammeln sich Schaumlinien
**nur** dort, wo die Physik es sagt: am Prallhang (Sekundärströmung), an
Scherlinien zum Kehrwasser und an Zusammenflüssen.

Quellen `S`:
- `smoothstep(0,8, 1,6, Fr)` (Riffel, Schießen),
- Stufen über `|∇η|`,
- Scherung `|ω|·h`,
- Zusammenfluss-Überdeckung,
- Brechen (§7).

Wenn L0 mit dem Fokus wandert, kopiert `copy_texture_to_texture` den Zustand
um den Versatz; neue Texel starten im Gleichgewicht `F = S·τ_F` statt leer.
Gezeichnet wird `F` nicht direkt: Es steuert die Dichte eines mittransportierten
Worley-Geflechts (Zellwände wie `foam_cells` in `ocean_coast.gdshaderinc`).
Damit sieht man Flocken und Fäden statt Nebel.

### 6.3 Stehende Wellen am Bett

Aufbauend auf Neyret & Praizelin (2001) werden quasi-stationäre Muster
**im Bezugssystem des Betts** gezeichnet:

- **Riffel-Wellenzug:** stromab einer Furt-Kante liegen Kämme quer zum Lauf.
  Die Wellenlänge ist die stationäre Schwerewelle zur Strömung,
  `λ ≈ 2π·U²/g_vis` (gedeckelt durch `2π·D`), die Amplitude folgt `Fr`, die
  Phase ist fest in `s`.
- **V-Wellen bei Fr > 1:** An Engstellen, Bankspitzen und Blöcken öffnen zwei
  Kammlinien mit dem Mach-Winkel `μ = asin(1/Fr)` stromab, in
  Gerinnekoordinaten `|n − n0| = (s − s0)·tan μ`. An den Ufern werden sie
  reflektiert (gespiegelt, gedämpft), das gibt die Rauten der Stromschnellen.
- **Walze an Stufen:** eine stehende helle Linie quer zum Lauf. Die Flocken
  stromab davon transportiert §6.2.

Die Wellen stören nur Normalen und Schaumquelle. Zusammen mit der fließenden
Kräuselung ergibt sich, was Rapids auf Fotos tragen: **ein stehendes Muster,
durch das der Schaum hindurchzieht.**

### 6.4 Gischt

GPU-Partikel (Compute, ballistisch mit Luftwiderstand, bis ~10⁵). Emitter
sind in Stufe 1 der vorhandene `spray`-Export (`RiverSpray`), ab Stufe 2 die
Felder (`Fr > 1,3`, Stufen, Brecher). Gezeichnet werden weiche Billboards mit
Tiefen-Ausblendung, beleuchtet mit Henyey-Greenstein `g ≈ 0,7`. Gegen die tiefe
Sonne leuchtet Gischt dann von hinten auf, und das trägt weit mehr als jede
Partikelzahl.

## 7. Meer und Küste

- **Laufzeitfeld statt Abstand:** Die CPU löst die Eikonal-Gleichung
  `|∇τ| = 1/c(x)` mit `c = √(g_vis·max(h, h_min))`, gedeckelt auf die
  Tiefwasser-Geschwindigkeit. Verfahren ist Fast Marching auf 720², das
  dauert Millisekunden und läuft einmal je Szene. Wellenkämme sind die
  Isolinien von τ. Weil Wellen in flachem Wasser langsamer werden, **biegen sich
  die Kämme zur Küste** (Refraktion), wickeln sich um Landspitzen und laufen in
  Buchten parallel zum Strand. Die heutige JFA-Distanz in Godot folgt nur der
  Geometrie, nicht der Tiefe. Die JFA bleibt für Säume und Masken.
- **Profilpuffer:** Die Phase ist `φ = ω·(τ + t)` (τ = 0 an der Küste,
  wachsend seewärts; konstante Phase wandert so zur Küste). Das Profil kommt aus einer
  2D-Tabelle `P(φ, Steilheit)` (Summe von Harmonischen; bei steigender
  Steilheit wird die Front steil und die Rückseite flach), angelehnt an Jeschkes
  Wave Profile Buffers. Zwei bis drei Wellenzüge mit eigener Periode erzeugen
  Interferenz (Sets), Rauschen längs der Kämme bricht die Ringe auf.
- **Shoaling und Brechen:** `H ∝ h^{−1/4}` (Green), bis `H/h = 0,78`, danach
  `H = 0,78·h`. Der Übergang über die Schwelle speist Schaum, der mit Orbital-
  und Längsströmung weiterzieht und als Geflecht zerfällt.
- **Swash ohne Zusatzaufwand:** Im Küstensaum ist `W = sea_level + η_welle`.
  Der Deferred-Schnitt mit dem echten Strandgefälle lässt die Wasserlinie den
  Strand hinauf- und hinunterlaufen; das Nässe-Gedächtnis hält dahinter den
  dunklen Streifen.
- **Schelf-Türkis entsteht von selbst:** Das Gelände setzt sich unter dem Meer
  fort (Bathymetrie der Sim), Beer-Lambert über hellem Sand liefert den
  Verlauf aus Bild d/e. Eine eigene Farbrampe ist nicht nötig.
- **Sedimentfahne:** Der `plume`-Export wird als Trübung im Wassertyp gelesen
  und mit Längsströmung und Rauschen bewegt.
- **Übergang Fluss → Meer:** `η` mündet stetig in `sea_level`. Der Wassertyp
  mischt sich über die Fahne, der Mündungsstrahl nach §4.1. Wo Dünung gegen
  den Abfluss läuft (`u·k̂ < 0`), werden die Wellen steiler und brechen auf der
  Mündungsbarre.

## 8. Aus der Totalen

Fällt ein Fluss unter etwa 6 px Breite, kennt der Tiefenpuffer ihn nicht
mehr: Die Pixelmitte trifft das Ufer, und der Lauf flackert unter TAA-Jitter.
Deshalb wird je Pixel zwischen zwei Abdeckungen überblendet, gesteuert von
der Breite in Pixeln `k = smoothstep(3, 6, 2·n_ufer/px)`:

- **nah (k = 1):** Schnitt mit dem Bett (§3).
- **fern (k = 0):** analytische Abdeckung aus `chan_geo`, unabhängig von der
  Tiefe. Die Optik nutzt dann die Querschnittstiefe `D(n)` statt der
  Wassersäule aus dem Tiefenpuffer.

```wgsl
let off = chan_geo.xy;             // exakt interpoliert (§2.3)
let r = length(off);
let w_eff = max(shore, 0.5 * MIN_PX * px);              // Mindestbreite ~1,5 px
let cov = saturate((w_eff - r) / px + 0.5)
        * min(1.0, 2.0 * shore / (MIN_PX * px));        // darunter: Deckung ∝ Breite
```

Unterhalb der Mindestbreite deckt der Lauf anteilig, statt bis Faktor 3,5
verbreitert zu werden wie in Godot. Lesbar bleibt er über den
**Himmelsglanz**: Bei schrägem Blick spiegelt das Wasser den hellen Himmel,
und der Fluss erscheint als silberner Faden. Dank LEAN-Rauheit glänzt er in
der Ferne, statt zu funkeln, und die analytische Abdeckung bleibt unter
Jitter stabil. Das Meer in der Totale trägt die Glitzerstraße aus §5.3.

## 9. Kosten (Planungsschätzung, mit `rr bench` zu messen)

Annahmen: M4 Max, Stufe `balanced` (0,67 je Achse, ≈ 3,3 MP intern), Wasseranteil
im Bild 30–60 %.

| Pass | Takt | Schätzung |
| --- | --- | --- |
| Gerinne-Raster, Seen/Meer-Merge, Eikonal (CPU) | je Szene/Fokuswechsel | < 3 ms einmalig, 0 je Frame |
| Schaum L0+L1 (MacCormack, 2 Pässe) | je Frame | ~0,15 ms |
| Kaustik-Kachel 512² ×2 | je Frame | ~0,05 ms |
| `water_resolve` (Eintritt, Optik, 3-Phasen-Normale, Brechung, Glanz) | je Frame | ~0,8–1,3 ms |
| SSR halbe Auflösung + Höhenfeld-Rückfall | je Frame | ~0,6–1,0 ms |
| Gischt 10⁵ Partikel | je Frame | ~0,3 ms |
| **Summe ohne SWE** |  | **~2–3 ms** |
| Strömungsfenster 768², 2–3 Schritte | je Frame | ~1–2 ms (Experiment) |

Diese Zahlen sind Planung, nicht Messung. Die Projektregel gilt: Jede
Abgabe bringt die `rr bench`-Zahlen mit/ohne den Pass (`--set water.*=0`).

**wgpu-Hinweise:**
- Storage-Writes `rgba16float`/`rgba32float`/`r32float` sind Core.
- Schaum in `rgba16float` packen, weil `r16float` als Storage nicht Core ist.
- Ping-Pong statt `read_write`; für r32float wäre das erlaubt, aber
  Ping-Pong vermeidet Rennen.
- `FLOAT32_FILTERABLE` anfordern.
- Tiefe als `texture_depth_2d` im Compute lesen, dann gibt es keinen
  Attachment-Konflikt.
- Für die Maximum-Reduktion der SWE-CFL optional `Features::SUBGROUP`.

## 10. Was nach Godot zurück kann

| Baustein | Godot | Weg |
| --- | --- | --- |
| 3-Phasen-Flow-Map mit Varianz-Blend | **ja, sofort** | nur `water.gdshader` |
| Stehende Riffel/V-Wellen in Gerinnekoordinaten | **ja** | Band-UVs (`UV.y` Bogenlänge, `UV.x` quer) gibt es schon |
| Binomiales Funkeln + LEAN-Rauheit | **ja** | ersetzt `pow(…, 900)`-Glitzern |
| PAVA-Spiegel, Manning-Querschnitt, Froude statt Heuristik | **ja** | CPU in `RiverRibbonRenderer`/`RiverCorridor` (`flowAttributes`) |
| Geschwindigkeitsfeld als Textur | ja | `SimRender` rastert 1440² auf der CPU, Frame-Schlüssel `flow_field` |
| Eikonal-Laufzeit für Wellenkämme | ja | ersetzt den Abstand in `CoastField` |
| Kaustik auf Schelf und Seegrund | teilweise | `terrain.gdshader` `light()` unter `sea_level`; im Fluss fehlt die echte Tiefe |
| Schaum-Transport | teilweise | RenderingDevice-Compute (Infrastruktur da: Amplify, SunBake); mittlerer Aufwand |
| Deferred-Wasser über dem Bett | **nein** (vorerst) | Godot-Gelände ist nicht eingeschnitten, deshalb gibt es den Deckel. Ginge als CompositorEffect, aber mit TAA, Transparenzen und Deckel-Tiefe in Konflikt |
| Höhenfeld-Spiegelung, eigene SSR | nein | Godots SSR wirkt nicht auf transparente Flächen |
| Strömungsfenster (SWE) | nein | |

## 11. Stufenplan

### Stufe 1 (1–2 Tage Agentenarbeit): sichtbar besser als Godot

- `passes/water_fields`: Mittellinien aus `corridor_*` (§2.2), PAVA-`η`,
  Streifen-Raster in L1 (eine Ebene genügt), Seen aus `filled`, Meer aus
  `sea_level`. `flow` = Tangente × `U` aus Breite und `ribbon_flows` (Riffel,
  Gefälle), noch ohne ψ.
- Notbett, solange das Bett des Kollegen fehlt.
- `passes/water`: `water_entry`, Beer-Lambert mit drei Typen (Fluss, See,
  Meer), Schlick-Fresnel, Himmel aus der Atmosphäre (sonst konstante
  Umgebung), GGX-Sonne mit LEAN-Rauheit, `flow_ripple` aus §6.1, Brechung mit
  Prüfung, Abdeckung in der Totale (§8).
- Schalter `--set water=0|1`, Bilder für `nah`/`tal`/`diorama` gegen `godot.png`.

Warum das schon sichtbar besser ist: Die Uferlinie liegt pixelgenau am Bett,
und das Bett ist durch echte Tiefe sichtbar und wabert. Fluss, See und Meer
sind EINE Fläche, und die Kräuselung folgt der Strömung auch über
Zusammenflüsse.

### Stufe 2 (~1 Woche): Wasser, das sein Bett kennt

- `simexport`: Gerinne-Polylinien inkl. D8-Netz, Schmelzanteil, Frachtmaß.
- Gemeinsames `section()` mit dem Bett; ψ-Strömung, Sekundärströmung,
  Wirbel, Froude.
- Schaum-Transport mit Nässe-Gedächtnis.
- Stehende Wellen (§6.3) und Stufen-Schleier.
- Kaustiken.
- SSR + Höhenfeld-Spiegelung, binomiales Funkeln.
- Küste mit Eikonal, Profilpuffer, Brechen und Swash; Fahne; Gischt aus
  den Feldern.

### Stufe 3: Experimente und Zeitraffer

- Strömungsfenster (§4.2).
- Überblendung der Felder, sobald der Export live wird: Band-Bauten im
  Zeitraffer erzeugen alle ~1 s ein neues Feld; `W` und `flow` blenden wie
  heute `ribbon_blend`.
- Unterwasser-Himmelslicht am Bett.

### Die eine spektakuläre Idee

**Das Strömungsfenster auf dem echten Bett mit Schaum als Tracer.** Fährt die
Kamera an eine Flussschleife heran, wechselt die Strömung im Fenster nahtlos
vom analytischen Feld zur Flachwassersimulation über dem hochaufgelösten Bett.
Hinter jeder Kiesbank dreht sich ein Kehrwasser, Schaumfäden wickeln sich
hinein, an der Engstelle stehen Stoßwellen-Rauten, und die Walze an der Stufe
wandert, wenn der Zeitraffer den Abfluss ändert. Der Zuschauer sieht dann,
dass die Landschaft simuliert ist, bis hinunter zum Wirbel.

Das kann scheitern, wenn numerische Dämpfung die Wirbel tötet oder ein
Kollegen-Bett ohne Hindernisdetail sie nicht erzeugt. Die Abbruchkriterien
stehen in §4.2. Der Rückfall kostet nichts, weil das analytische Feld
darunter weiterläuft.

## 12. Risiken (nach Gewicht)

1. **Vertrag Bett ↔ Wasser (§2.1).** Jede Abweichung überflutet oder leert.
   Gegenmittel: gemeinsames `section()`, Absenkung von `W` jenseits des
   Ufers, Debug-Ansicht `W − bed`, ein Test in `crates/scene`
   (`bed < η` entlang aller Mittellinien).
2. **Mittlere Distanz (3–8 px Breite).** Schnitt ↔ Abdeckung kann springen.
   Gegenmittel: dasselbe `η` und dieselbe Uferlinie in beiden Modi,
   Kamerafahrt `rr path` als Gegenprobe.
3. **Stufen in `η`.** Eintrittssuche und Schleier müssen zusammenpassen; die
   Kaskaden der Sim nicht wegglätten, sondern zeigen.
4. **Nähte im Geschwindigkeitsfeld** an Zusammenflüssen. Gegenmittel: additive
   Gewichtung statt Voronoi. Schaum zeigt jede Naht sofort und dient deshalb
   als Prüfwerkzeug.
5. **Kosten der Spiegelung** bei 7 MP nativ (`quality`). Gegenmittel: halbe
   Auflösung, Höhenfeld-Strahl nur für glattes Wasser.

## Quellen

- Vlachos, *Water Flow in Portal 2*, SIGGRAPH 2010 Advances. https://www.advances.realtimerendering.com/s2010/Vlachos-Waterflow(SIGGRAPH%202010%20Advanced%20RealTime%20Rendering%20Course).pdf
- Yu, Neyret, Bruneton, Holzschuch, *Scalable Real-Time Animation of Rivers*, CGF 28(2), 2009 (Strömung lokal aus Randbedingungen, Detail-Advektion). https://hal.archives-ouvertes.fr/inria-00345903
- Neyret, Praizelin, *Phenomenological Simulation of Brooks*, EG CAS 2001 (quasi-stationäre Wellen, Stoßwellen an Hindernissen). https://core.ac.uk/download/50039176.pdf
- Bridson, Hourihan, Nordenstam, *Curl-Noise for Procedural Fluid Flow*, SIGGRAPH 2007. https://www.dneg.com/wp-content/uploads/2022/11/2007.pdf
- Heitz, Neyret, *High-Performance By-Example Noise using a Histogram-Preserving Blending Operator*, HPG 2018. https://hal.archives-ouvertes.fr/LJK/hal-01824773v1 ; Burley, *On Histogram-Preserving Blending for Randomized Texture Tiling*, JCGT 2019. https://www.jcgt.org/published/0008/04/02/paper.pdf
- Bruneton, Neyret, Holzschuch, *Real-time Realistic Ocean Lighting using Seamless Transitions from Geometry to BRDF*, CGF 2010. https://hal.archives-ouvertes.fr/inria-00443630v3
- Deliot, Belcour, *Real-Time Rendering of Glinty Appearances using Distributed Binomial Laws on Anisotropic Grids*, HPG 2023. https://arxiv.org/pdf/2306.05051
- McGuire, Mara, *Efficient GPU Screen-Space Ray Tracing*, JCGT 3(4), 2014. https://jcgt.org/published/0003/04/04/paper.pdf
- Wallace, *Rendering Realtime Caustics in WebGL*. https://medium.com/@evanwallace/rendering-realtime-caustics-in-webgl-2a99a29a0b2c
- Jeschke et al., *Water Surface Wavelets*, SIGGRAPH 2018. https://pub.ista.ac.at/group_wojtan/projects/2018_Jeschke_WaterSurfaceWavelets/WaterSurfaceWavelets.pdf ; Darstellung des Profilpuffers: https://kuiwuchn.github.io/profilebuffer.pdf
- Kurganov, Petrova, *A second-order well-balanced positivity preserving central-upwind scheme for the Saint-Venant system*, Commun. Math. Sci. 5 (2007); GPU-Umsetzung: Brodtkorb, Sætra, Altinakar, *Efficient shallow water simulations on GPUs*, Computers & Fluids 55 (2012). https://andreas.folk.ntnu.no/papers/sw10.pdf
- Chentanez, Müller, *Real-time Simulation of Large Bodies of Water with Small Scale Details*, SCA 2010 (SWE + Partikel, advektierte Detailwellen). https://matthias-research.github.io/pages/publications/hfFluid.pdf
- Gonzalez-Ochoa, *Rendering Rapids in Uncharted 4*, SIGGRAPH 2016 Advances. https://advances.realtimerendering.com/s2016/
- Bowles, Zimmermann, *Crest: Novel Ocean Rendering Techniques in an Open Source Framework*, SIGGRAPH 2017 Advances (Schaum als LOD-Simulation). https://github.com/ivdstudios/crest-oceanrender
- Leopold, Maddock, *The Hydraulic Geometry of Stream Channels*, USGS PP 252, 1953. https://pubs.usgs.gov/publication/pp252
- Sekundärströmung im Bogen (Rozovskii, Skalierung mit H/R und Sättigung): Lazzarin, Viero, *Curvature-induced secondary flow in 2D depth-averaged models*, AWR 2023. https://www.research.unipd.it/retrieve/e550b20f-234d-4f3a-9bb0-ae35134b461c/2023_Lazzarin%26Viero_AWR_Curvature-inducedSecondaryFlowIn2dDepth-averagedModels_LQ.pdf
- Nasse Oberflächen (dunkler und glänzender mit Sättigung): *Real-time wetting of porous media*. https://hal.archives-ouvertes.fr/hal-01026512
- WebGPU: filterbare 32-Bit-Floats https://developer.chrome.com/blog/new-in-webgpu-119 ; Read-only/Read-write-Storage-Texturen https://developer.chrome.com/blog/new-in-webgpu-124
