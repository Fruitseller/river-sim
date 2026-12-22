# Konzept: Die Geschichte der Aue (Issue #344)

Ziel: Im Standbild kann ein unvorbereiteter Betrachter den früheren Flusslauf
nachzeichnen und junge von alten Flächen unterscheiden. Das Mittel sind
**Isochronen**: jede Linie gleichen Bankalters ist eine frühere Lage des
Gleithang-Ufers. Der Renderer erfindet keine Kanäle, er macht diese Linien in
Relief, Material, Wasser und Baumbestand sichtbar und hält dabei fest, was echt
ist und was gestaltet.

Kurzfassung: ein gemeinsames Feld **`aue`** (CPU-Rekonstruktion der Isochronen
und Altarme in doppelter Sim-Auflösung, dazu eine globale **Hochwasser-Chronik**),
gelesen über **`common/aue.wgsl`** von allen drei Subsystemen. Scharfe Formen
(Rippen, Kanten, Altarm-Querschnitt) entstehen erst beim Lesen aus glatten
Größen, wie das Ufer im Gerinnefeld.

> **Stand der Umsetzung.** An der echten Welt trug §3.1 nicht: Rippen auf den Jahren
> einer weltweiten Chronik standen im Median 0,16 Kanalbreiten auseinander, enger als
> der Lagefehler von `barAge` (etwa eine Zelle), und zeichneten deshalb das Rauschen
> als Höhenlinien und Ringe. 43 % der Aue verschwanden unter Altarmen, die jüngere
> Betten längst gelöscht hatten. Gebaut ist stattdessen: Bankeinheiten („Lappen"),
> über die das Alter ausgeglichen wird, und in jeder Uferwälle alle halbe Kanalbreite
> auf dem WEG, den das Ufer zurückgelegt hat, bevorzugt an seinen Stillständen; die
> Altarme in der Reihenfolge, in der ein Bett das andere löscht. Beschreibung, Felder
> und Prüfung: `crates/scene/README.md` § Aue-Felder. Die Abschnitte 1, 2, 4 und 5
> gelten weiter, §3.1–3.3 nur im Grundsatz, §6 misst `floodplain::check`.
>
> Der erste Blindtest (2026-12-22) fiel durch: gleich hohe Wälle in gleichem Abstand lasen
> als Terrassen. Ursache war der Grund, nicht nur der Takt: gut die Hälfte der Bänke steigt
> quer zu den Uferlinien steiler an als ein Wall, dort wurde aus jeder Welle eine Stufe.

---

## 1. Was die Sim wirklich weiß

### 1.1 `barAge`: Jahre seit der letzten Bank-Ablagerung je Zelle

- **Bedeutung.** „Alter der Gleithang-Bank in Jahren seit ihrer Ablagerung, `-1`
  = keine Bank … die Scroll-Bars sind Isolinien dieses Felds"
  (`SimCore/Sources/SimCore/Terrain.swift:326–330`). Es ist ein **Alter**, kein
  Zeitstempel: jeder Schritt zählt `dt` dazu (`Terrain.swift:6233–6237`).
  Ablagerungsjahr = `world.year − barAge`. Das Maximum 23.000 im Export ist
  Laufzeit plus Einlauf (`SimConfig.productionSettleYears = 3000`,
  `Config.swift:2209`). Gekappt wird nichts.
- **Wann gesetzt.** Im Gürtel-Stempel, Zone innen neben dem Bett
  (`inner = −(w + barW·b)`, `barW = 0,75` Kanalbreiten, `Terrain.swift:7189`,
  `Config.swift:1917`). Eine Zelle bekommt ihr Alter, sobald sie bis auf
  0,25 Bankfull-Tiefen an die Bank-Oberkante aufgeschüttet ist
  (`barTarget = zbf − 0,15·depth`, `Terrain.swift:7186`). Neu gesetzt wird nur,
  wenn sie noch keine Bank war oder die Lücke über 0,2 Tiefen lag
  (`Terrain.swift:7222`). Im Bett (η > −0,5) wird das Alter gelöscht
  (`Terrain.swift:7206`). Das Feld ist also **„Zeit seit der Bank hier zuletzt
  nennenswert aufgewachsen ist"**, und genau das definiert eine Isochrone.
- **Zeitauflösung.** Wandernde Läufe stempeln je Teilschritt. Die Bank aus
  Teilschritt `si` trägt `dt − (si+1)·sub` (`Terrain.swift:6280`, parallel
  `6709`). Ein Teilschritt bewegt jeden Knoten höchstens einen halben
  Knotenabstand (0,75 Zellen, `meanderNodeSpacing = 1,5`, `Config.swift:1679`).
  Die Altersstufen sind damit **räumlich höchstens etwa eine Zelle breit**, auch
  bei 1000-Jahr-Schritten. Langsame Läufe (ein Teilschritt) und alle festen Läufe
  stempeln dagegen mit `ageAtEnd = 0` am Schrittende (`Terrain.swift:6310`).
  Daher kommen die **Stufen bei runden Werten** (16.000, 23.000): Plateaus
  gleichen Alters ohne Gradient. Dazu gehören die **Avulsionsnarben**: das
  verlassene Gerinne bekommt über seine ganze Breite ein einziges Alter
  (`if barAge[k] < 0 { barAge[k] = age }`, `Terrain.swift:7847–7866`).
- **Räumliche Grenzen.** Eine Zelle sind 15,6 m (0,156 Welteinheiten). In der
  Natur liegen die Rippen im Mittel **0,5 Kanalbreiten** auseinander (19 Flüsse,
  55–2042 m breit; Strick et al. 2018), bei 4–10 Zellen Breite also 2–5 Zellen.
  Ein Rücken samt Flanken ist damit ein bis zwei Zellen breit; als Höhe trägt das
  Raster ihn nicht, wohl aber seine Lage. Die Sim hält **wo** das Ufer lag
  (Isochronen mit Teilzell-Lage, wenn man interpoliert) und **wie schnell** es wanderte
  (Altersgradient). Sie hält **nicht**, wie viele Rücken dazwischen lagen, wie
  hoch sie waren und wie die Hochwasser verteilt waren. Godot zeichnet die Rippen
  mit fester Periode 400 Jahre und blendet sie unter 2–3,5 Zellen Abstand aus
  (`WaterRender.swift:1705–1735`, `BarMaterial.swift`). Der Rust-Renderer liest
  `barAge` heute als nächste Zelle (`textureLoad … sim_cell`) und legt
  `sin(bar/300)` darüber (`shaders/passes/vegetation/site.wgsl`). Daher der
  gleichmäßige helle Streifen.
- **Zweite Uhr.** Der Stempel setzt `veg = 0` (`Terrain.swift:7222`), der
  Bewuchs wächst mit τ = 250 Jahren nach (`Config.swift:1632`). `sim_veg` auf
  Bankzellen ist also ein unabhängiges, sättigendes Maß für dasselbe Alter. Das
  taugt als Plausibilitätsprüfung der Rekonstruktion, nicht als Quelle.

### 1.2 Altarme: Polylinien mit Alter seit dem Abschnüren

- `oxbowAge` ist ein **Alter** (Jahre seit dem Cutoff): bei Hals- und Chute-Cutoff
  mit 0 angehängt (`Meander.swift:1309–1310`), bei Avulsion mit dem Alter am
  Schrittende (`Meander.swift:544–546`, nur ab 5 Kanalbreiten Länge,
  `Config.swift:2008`), je Schritt `+ dt` (`Terrain.swift:6239`), je Teilschritt
  auf `ageAtEnd` gesetzt (`Terrain.swift:6291`). Ab 25.000 Jahren fallen sie aus
  der Liste (`Meander.swift:128`, `Config.swift:1703`).
- **Verlandung.** Nur die **Knotenzellen** der Achse heben sich exponentiell
  zum Rand, τ = 5500 Jahre (`Terrain.swift:6107–6134`, `Config.swift:1702`).
  Die Enden werden beim Abschnüren verkorkt (`loop[1]` und `loop[count−2]`,
  `Terrain.swift:6158–6173`). Das ist der Pfropfen der Natur (dort zuerst
  Bettmaterial, Ton nur im oberen Drittel, Holbrook 2011). Die Mulde über
  die Kanalbreite bleibt im Gelände und wird nur von der Hangdiffusion verwischt.
- **Befund im Export.** Altarm-Alter um 21.000–23.000 heißen nach dem Code:
  abgeschnürt in den ersten rund 2000 Jahren, also überwiegend im **Einlauf**,
  in dem die aus D8 gesäten Linien ihre Knicke abschnüren (s. Kommentar zu
  `meanderBeltAbandonMinWidths`, `Config.swift:2008ff`). An der Achse sind davon
  noch `e^(−21000/5500) ≈ 2 %` der Ausgangstiefe übrig. Das sind **Narben, keine
  Seen**. Junge Altarme sind selten (Zeitmittel 4–5 sichtbare je Welt,
  `Config.swift` § Mäandergürtel). Bevor jemand Altarm-Stufen kalibriert, gehört
  ein Histogramm von Alter und Knotenzahl ins Protokoll. Altarme unter 20
  Knoten sind abgeschnürte Knicke und keine Bögen (`WaterRender.oxbowMinimumNodes`,
  `WaterRender.swift:850`).
- Ein Altarm, über den später eine **jüngere Bank** gewachsen ist
  (`barAge < oxbowAge` an seinen Zellen), ist überschüttet. Godot lässt dort die
  Bank gewinnen (`BarMaterial.stampOxbows`); diese Regel übernehmen wir.

### 1.3 Was davon Geschichte ist

| Größe | echte Geschichte | nur Zeitstempel/Zustand |
| --- | --- | --- |
| Isochronen von `barAge` | frühere Gleithang-Ufer (Lage, Form, Reihenfolge) | |
| Altersgradient | Wanderungsrate je Ort (`1/|∇age|`) | |
| Altersdiskordanz (Sprung) | früheres Prallhang-Ufer, das ältere Aue anschnitt | |
| Plateau gleichen Alters | | fester Lauf oder Avulsionsnarbe; Lage echt, innere Abfolge unbekannt |
| `sim_oxbow_*` | Lage, Abschnürjahr | Breite und Ausgangstiefe fehlen |
| Resttiefe der Mulde in `sim_h` | echter Verlandungsstand | |
| `sim_hf > sim_h` | Sim sagt: hier steht Wasser | |
| Hochwasser, Rippenhöhe, Korngröße | – | – (gibt es nicht) |

### 1.4 Glaubwürdige Struktur unter der Zellgröße

1. **Isochronen als Leitkurven.** Das Altersfeld wird geglättet und kantenerhaltend
   hochgerechnet (§3.1). Seine Isolinien liegen dann mit Teilzell-Genauigkeit.
2. **Rippen nur entlang dieser Linien.** Die Phase einer Rippe hängt
   ausschließlich vom **Ablagerungsjahr** ab, nie vom Ort. Jede Rippe ist damit
   exakt eine Isochrone. Rippen kreuzen sich nie und brechen genau an den
   Diskordanzen ab, an denen die Sim ältere Aue weggeschnitten hat.
3. **Abstand aus der Wanderungsrate.** Die Rippen sitzen auf den Jahren einer
   **globalen Hochwasser-Chronik** (unregelmäßige Folge von Ereignissen mit
   Stärken). Der Abstand im Gelände ist dann *Ereignisabstand × Wanderungsrate*:
   schnelle Bögen bekommen weite Rippenfolgen, langsame enge. Nanson (1980) fand
   Scroll Bars in schnell wandernden Bögen größer und häufiger, ausgelöst von
   einem Abfluss mit rund 30 Jahren Wiederkehr. Unregelmäßigkeit und
   Verschachtelung entstehen von selbst, aus der Geometrie der Sim und nicht aus
   Rauschen.
4. **Richtung = Normale der Isochronen.** `∇Jahr` zeigt zur jüngeren Seite, also
   zum Lauf, der die Fläche gebaut hat. Daran richten sich Asymmetrie der Rücken,
   Pool-Brechung in den Senken und die Baumreihen aus.
5. **Ohne Gradient keine Rippe.** Auf Plateaus, einzelnen Zellen und in der Breite
   unter der Auflösungsgrenze fällt das Muster weg. Diese Regel bindet den Renderer.

---

## 2. Geomorphologie als Bauplan

Maßstab: 1 Welteinheit ≈ 100 m. Ein Hauptlauf ist 4–10 Zellen breit
(0,6–1,6 Welt, `meanderBeltMinCells`: 2000 Zellen ≈ 4 Zellen Breite). Bäume und
Wasser sind überhöht. Das Ufer liegt im Renderer 0,10–0,22 Welt über dem
Flussspiegel W (`scene/src/channel/station.rs:280–290`), weil W um `INCISION`
unter der Sim-Sohle liegt (`station.rs:45, 236–239`).

| Form | Natur | steuerndes Feld | Diorama-Größe |
| --- | --- | --- | --- |
| **Scroll Bar** (Rücken) und **Swale** (Senke) | Uferwälle des Innenufers, Kamm auf Höhe des Prallhang-Walls, nur die oberen ~12 % des Innenufer-Reliefs (Mason & Mohrig 2019); Abstand ≈ 0,5 Breiten, am größten und höchsten am heutigen Lauf und an Paketgrenzen (Strick et al. 2018); Hub unter 2 m. Senken tonig, humoser (2,9 % gegen 1,9 % C), Wasser bis in die Vegetationszeit; Gehölz auf den Kämmen | Isochronen, Chronik, `|∇Jahr|` | Abstand 0,3–0,8 Welt (2–5 Zellen, in `nah` 25–65 px), Hub 0,005–0,02 Welt (12 % von 0,10–0,22), Flankengefälle ≤ 0,12 |
| **Junge Fläche tiefer** | Flächen unter 50 Jahren wachsen am schnellsten auf, 2–3 m Hochflutsediment, die Rippen bleiben trotzdem (Nanson 1980) | Alter | Absenkung bis 0,008 Welt, τ = 2500 Sim-Jahre; Rippen verflachen auf 35 %, verschwinden nicht |
| **Terrassen- bzw. Erosionskante** | Prallhang-Ufer, das ältere Aue anschnitt; Böschung mit Senke am Fuß | Diskordanz im Alter | Stufe = Differenz der Absenkung, Breite 0,03–0,05 Welt |
| **Uferwall** (natural levee) | am Kamm am gröbsten, nach außen exponentiell feiner; Breite von Bruchteilen bis über 10 Kanalbreiten | Gerinnefeld (`levee_reach`, `lo`-Grenze besteht schon) | jüngster Rücken am Gleithang = Uferwall (Mason & Mohrig); keine eigene Form |
| **Hochflutrinne** (chute) | jüngste Senke hinter der Bank, bei Hochwasser durchströmt | jüngste Senke der Chronik | ersetzt die rauschgesteuerte `chute` in `section.rs` |
| **Altarm** | Pfropfen aus Bettmaterial verschließen die Arme gleich nach dem Cutoff; flacher Abzweigwinkel: nach ~10 Jahren fast Land, steiler: Jahrhunderte offen (Ain); Chute-Altarme verlanden 10× schneller als Hals-Altarme; Röhricht trägt die Verlandung (Donau: ein Drittel der Fläche); Narben bleiben Jahrtausende | `sim_oxbow_*`, Resttiefe in `sim_h`, `sim_hf` | Halbbreite 0,25–0,6 Welt, Resttiefe gemessen |
| **Verlandete Rinne** (Avulsion) | flache Rinne mit Feuchtwiese | Plateau gleichen Alters, länglich | nur Material und Bewuchs, kein Wasser |
| **Kiesbank-Sortierung** | Median-Korn fällt vom Bankkopf zum Bankende um 33 % (Rice & Church 2010), dazu feiner nach außen und nach oben | `channel.side`, Bogenphase, Alter | nur aktive Bank; ältere Bänke tragen Feinsediment |

**Sukzessionsuhr.** Die Reihenfolge ist Natur, die Dauer muss gedehnt werden. In
der Natur stehen 80 % der Pioniervegetation auf Flächen unter 14 Jahren (Allier),
die Pappel überholt die Weide nach 11–14 Jahren, Weide/Pappel stehen auf
17–25 Jahre alten Flächen (Sacramento; Fremier et al. 2009), Eiche, Esche und
Ulme ersetzen sie nach weniger als 100 Jahren (Rhein; Schnitzler 1995). Die Sim
wandert etwa so schnell wie echte Flüsse (bis 0,035–0,05 Breiten/Jahr, Mamoré
0,04–0,07). In echter Zeit wäre damit alles jenseits von zwei Kanalbreiten
Hartholzaue, und 90 % des Gürtels sind älter als 217 Sim-Jahre. Die Stufen liegen
deshalb auf der **Altersverteilung des Gürtels** (Quantile 217/3541/16.000), mit
einer Uhr, die **rund 50× gedehnt** ist. Das ist Darstellung, nicht Ökologie,
und steht so im Code; Godot hat dieselbe Entscheidung getroffen (Sand bis
400–1500 J., `WaterRender.swift`). Kahler Kies hängt zusätzlich an der
**Höhe über dem Wasser** (Vegetationslinie), nicht nur am Alter. Damit ist die
Grenze kein gleichmäßiger Streifen mehr.

| Stufe | Sim-Alter | Rücken | Senke |
| --- | --- | --- | --- |
| 0 Rohkies/Sand | < 300 oder unter der Vegetationslinie | kahl, Spülsaum | nass, Schlick |
| 1 Pionier | 300–1200 | Weidengebüsch in Reihen auf den Kämmen | Seggen, offenes Wasser in tiefen Senken |
| 2 Weichholzaue | 1200–4000 | Weide, Pappel (Stufe 2) | Röhricht, Erle am Rand |
| 3 Übergang | 4000–9000 | Pappel, Erle (Stufe 3), erste Eichen | Erlenbruch, Seggen |
| 4 Hartholzaue/Wiese | > 9000 | Eiche/Esche-Horste, sonst Mähwiese | Feuchtwiese, Rippen verflachen (Hochflutlehm) |

---

## 3. Das gemeinsame Feld `aue`

### 3.1 Erzeugung

**CPU, `crates/scene/src/floodplain/`** (wie `channel/`, ohne GPU testbar; läuft
einmal je Szene nach `channel::fields`):

1. **Isochronen** (`iso.rs`), Raster 2n (1440², 0,078 Welt):
   Ablagerungsjahr `y = year − barAge` je Bankzelle. Kanten zwischen
   4-Nachbarn klassifizieren: *stetig*, wenn `|Δy| ≤ max(3·g_lok, 150 J.)`
   (`g_lok` = Median der Nachbardifferenzen im 5×5), sonst *Diskordanz*.
   Segmente = Zusammenhangskomponenten über stetige Kanten. 8 Jacobi-Schritte
   mit Datenterm nur über stetige Kanten (`y ← (λ·y₀ + Σ y_nb)/(λ + k)`,
   λ = 1). Das glättet die Stufen weg, Plateaus bleiben flach, Brüche scharf.
   Hochrechnen auf 2n bilinear **nur aus Zellen desselben Segments**, Gewichte
   neu normiert. Dann `|∇y|` je Segment (zentral, 3×3-Median) und der
   signierte Abstand zur nächsten Diskordanz oder zum Gürtelrand
   (`channel/march.rs` wiederverwenden, Vorzeichen + auf der älteren Seite).
2. **Altarme** (`oxbow.rs`): nur Linien mit ≥ 20 Knoten, ohne die
   überschütteten Abschnitte (`barAge < oxbowAge`). Halbbreite = 0,4 × Breite
   des nächsten Mäander-Knotens (`sim_meander_width`, 3–10 Zellen geklemmt).
   **Resttiefe gemessen**: je Knoten Rand (Maximum über ±1 Breite quer) minus
   Sohle (Minimum über ±0,5 Breite) in der ungefilterten `sim_h`.
   `fill = 1 − clamp(rest / (1,5·depthK·b), 0, 1)`. Gegenprobe
   `1 − e^(−age/5500)` geht nur in den Debug-Kanal. Über 1–1,5 Breiten an den
   Enden steigt `fill` auf 1 (Tonpfropfen).
3. **Mittelform** `Δh_mittel` (Welt-Y): Absenkung junger Flächen
   `−H·e^(−age/τ)` sowie die Altarm-Mulde, **volumentreu** nachgeschärft
   (Querschnitt `−rest·(1 − q²)^1,5`, `q` = Achsabstand/Halbbreite) minus der
   Mulde, die nach der dreifachen Binomialglättung (`synth.rs:filtered_heights`)
   noch drin ist. Mulden der Sim-Seen im Gürtel (§4b) bekommen dieselbe
   Rückgabe, sonst passt der Sim-Spiegel nicht mehr auf die geglättete Fläche.
   `Δh_mittel` ist außerhalb seiner Formen exakt 0.
4. **Stillwasserspiegel** (§4b) und Einspeisung in `water_level`.
5. **Chronik** (`chron.rs`): Ereignisabstände Gamma(k = 2) mit Mittel `T0`,
   Stärken log-normal (σ = 0,5), Seed = Welt-Seed. Stufe `L` (0…3) enthält die
   Ereignisse, die in ±2^L·T0 Jahren die stärksten sind. Die Mengen sind
   verschachtelt: ein grober Rücken ist immer auch ein feiner. `|∇age|` wird
   auf Bankzellen unter 5000 Jahren gemessen, einmal je Welt. Strick et al.
   (2018) fanden drei verschachtelte Maßstäbe; die vier Stufen bilden das ab. Ziel: Rippenabstand der Stufe 1
   ≈ 0,5 Kanalbreiten, also `T0 = 0,25·b × Median(|∇age|)` (b in Zellen, Gradient
   in Jahren je Zelle). Bei 0,005–0,02 Breiten/Jahr ergibt das 12–50 Jahre je
   Ereignis der Stufe 0, im Bereich von Nansons 30 Jahren.

**GPU:** nichts Neues an Erzeugern. Die Leser werten aus.

### 3.2 Texturen (Gruppe 1, Bindungen 5–7, Weltquadrat wie `channel`)

| Feld | Format, Größe | Kanäle |
| --- | --- | --- |
| `aue_time` | Rgba32Float, 1440² (33 MB) | R Ablagerungsjahr (Sim-Jahre; außerhalb des Gürtels aus dem nächsten Gürteltexel fortgesetzt) · G `|∇Jahr|` (Jahre/Welt) · B Diskordanz-Abstand (Welt, + ältere Seite, ±1 gekappt) · A Spiegel des nächsten Gerinnes W_near (Welt-Y) |
| `aue_form` | Rgba16Float, 1440² (17 MB) | R `Δh_mittel` (Welt-Y) · G Altarm-Lage q (0 Achse, 1 Rand, 4 fern) · B Verlandung 0 offen … 1 verlandet, −1 kein Altarm · A Auen-Deckung 0…1: Bankzelle oder Altarm-Fußabdruck (bilinear weich; Altarm-Betten tragen `barAge = −1`, `Terrain.swift:7206`) |
| `aue_chron` | Rgba32Float, 4096×4 | Zeile 0: Phase φ_L(Jahr) je Stufe · Zeile 1: Jahr des letzten, Zeile 2: Jahr des nächsten Ereignisses je Stufe · Zeile 3 Texel 0: Jahr min, Jahr max, T0, Jahr heute |

Jahre brauchen f32 (f16 hat bei 16.000 eine Auflösung von 16 J., ein Fünftel
eines Rippenabstands). `Rust`: `fields/aue.rs` lädt hoch und registriert;
`frame.rs` bekommt Bindungen 5–7 in `surface` und `channel`
(`frame.rs:196–197`, additiv). Schalter: `aue` (0/1), `aue_relief`, `aue_ridge_a`,
`aue_pond`, `aue_veg`, `aue_debug`, dazu `debug_view = 11` (Falschfarbe Alter).

### 3.3 Lesefunktion

```wgsl
// common/aue.wgsl — Auengeschichte. EINE Quelle für Relief, Material, Stillwasser
// und Bewuchs der Aue. Erzeuger: scene/src/floodplain (CPU), renderer/src/fields/aue.rs.
//   aue_at(xz, px) -> Aue     alles; px = Bildpunkt in Welt, 0 = Feldauflösung (Höhe)
//   aue_relief(xz) -> f32     Höhenbeitrag, VOR channel_carve
#import "common/channel.wgsl"
#import "common/noise.wgsl"

@group(1) @binding(5) var aue_time: texture_2d<f32>;
@group(1) @binding(6) var aue_form: texture_2d<f32>;
@group(1) @binding(7) var aue_chron: texture_2d<f32>;

const AUE_A0: f32 = 0.014;          // Hub Kamm–Senke: ~12 % der Uferhöhe 0,10–0,22 (Mason & Mohrig 2019)
const AUE_SLOPE: f32 = 0.12;        // steilste Flanke; begrenzt den Hub bei engen Rippen
const AUE_MIN_SPACING: f32 = 0.14;  // = 5 Texel des Höhenfelds 4096²
const AUE_MIN_PX: f32 = 8.0;        // in Bildpunkten, gegen Flimmern im TAAU
const AUE_SWALE_AT: f32 = 0.35;     // Senke näher am älteren Kamm: steile Seite zum Lauf (Analogie Uferwall, nicht belegt)
const AUE_BURY: vec2<f32> = vec2<f32>(9000.0, 20000.0); // Hochflutlehm verflacht die Rippen auf 35 %

struct Aue {
    on: f32,            // Auen-Deckung 0…1 (Bank oder Altarm)
    age: f32,           // Jahre seit Ablagerung, rekonstruiert
    ridge: f32,         // −1 Senke … +1 Kamm, nach Auflösung und Alter geblendet
    amp: f32,           // Hub an dieser Stelle (Welt-Y)
    young_dir: vec2<f32>, // Normale der Isochrone zur jüngeren Seite (dort lag der Lauf)
    scarp: f32,         // 1 auf einer alten Uferkante, + ältere Seite, − Fuß
    oxq: f32,           // Altarm-Lage: 0 Achse, 1 Rand, 4 fern
    oxbow: f32,         // 1 Altarm-Achse … 0 Rand und außerhalb
    fill: f32,          // 0 offen … 1 verlandet
    w_near: f32,        // Spiegel des nächsten Gerinnes; Höhe über Wasser = Gelände − w_near
}

fn chron(year: f32, level: u32) -> vec3<f32> {        // φ, Jahr davor, Jahr danach
    let info = textureLoad(aue_chron, vec2<i32>(0, 3), 0);
    let w = f32(textureDimensions(aue_chron).x);
    let x = clamp((year - info.x) / (info.y - info.x), 0.0, 1.0) * (w - 1.0);
    let lo = vec2<i32>(i32(x), 0);
    let f = fract(x);
    let phi = mix(textureLoad(aue_chron, lo, 0)[level], textureLoad(aue_chron, lo + vec2<i32>(1, 0), 0)[level], f);
    return vec3<f32>(phi, textureLoad(aue_chron, lo + vec2<i32>(0, 1), 0)[level],
                     textureLoad(aue_chron, lo + vec2<i32>(0, 2), 0)[level]);
}

// Kamm bei p = 0 und 1, Senke bei AUE_SWALE_AT; runde Kämme, flache Senkenböden.
fn scroll_profile(p: f32) -> f32 {
    let t = select((1.0 - p) / (1.0 - AUE_SWALE_AT), p / AUE_SWALE_AT, p < AUE_SWALE_AT);
    let c = cos(3.14159265 * t);
    return select(-pow(-c, 1.6), pow(c, 0.8), c > 0.0);
}

fn event_strength(year: f32) -> f32 {                  // je Ereignisjahr, gleich in allen Stufen
    return 0.75 + 0.5 * hash11(i32(round(year)), 344);
}

fn ridge_level(year: f32, level: u32) -> vec2<f32> {   // Profil, Hub-Faktor
    let c = chron(year, level);
    let p = fract(c.x);
    let s = mix(event_strength(c.y), event_strength(c.z), smoothstep(0.2, 0.8, p));
    return vec2<f32>(scroll_profile(p), s * (1.0 + 0.35 * f32(level)));
}

fn aue_at(xz: vec2<f32>, px: f32) -> Aue {
    var a: Aue;
    let uv = channel_uv(xz);
    let t = textureSampleLevel(aue_time, samp_linear, uv, 0.0);
    let f = textureSampleLevel(aue_form, samp_linear, uv, 0.0);
    let now = textureLoad(aue_chron, vec2<i32>(0, 3), 0).w;
    a.on = f.a;
    a.age = max(now - t.r, 0.0);
    a.w_near = t.a;
    a.oxq = select(4.0, f.g, f.b >= 0.0);
    a.oxbow = 1.0 - clamp(a.oxq, 0.0, 1.0);
    a.fill = max(f.b, 0.0);
    let e = 1.5 / f32(textureDimensions(aue_time).x);
    let gy = vec2<f32>(textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(e, 0.0), 0.0).r
                     - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(e, 0.0), 0.0).r,
                       textureSampleLevel(aue_time, samp_linear, uv + vec2<f32>(0.0, e), 0.0).r
                     - textureSampleLevel(aue_time, samp_linear, uv - vec2<f32>(0.0, e), 0.0).r);
    a.young_dir = gy / max(length(gy), 1e-6);
    a.scarp = sign(t.b) * (1.0 - smoothstep(0.02, 0.06, abs(t.b)));
    // Rippen: Stufe nach Auflösung; ohne Gradient und am Bruch keine.
    let t0 = textureLoad(aue_chron, vec2<i32>(0, 3), 0).z;
    let spacing0 = t0 / max(t.g, 1e-3);
    let need = max(AUE_MIN_SPACING, AUE_MIN_PX * px);
    let lf = clamp(log2(need / spacing0), 0.0, 3.0);
    let l0 = u32(lf);
    let r0 = ridge_level(t.r, l0);
    let r1 = ridge_level(t.r, min(l0 + 1u, 3u));
    let r = mix(r0, r1, smoothstep(0.0, 1.0, lf - f32(l0)));
    let spacing = spacing0 * exp2(lf);
    let resolvable = smoothstep(0.7, 1.0, spacing / need) * smoothstep(0.0, 1.0, (abs(t.b) - 0.5 * e) / e);
    let alive = mix(1.0, 0.35, smoothstep(AUE_BURY.x, AUE_BURY.y, a.age)) * step(1.0, t.g) * a.on * (1.0 - a.oxbow);
    a.amp = min(AUE_A0 * r.y, AUE_SLOPE * spacing / 3.14159265) * resolvable * alive;
    a.ridge = r.x * select(0.0, 1.0, a.amp > 0.0) * resolvable * alive;
    return a;
}

fn aue_relief(xz: vec2<f32>) -> f32 {
    if (!sw_on(SW_AUE)) { return 0.0; }
    let a = aue_at(xz, 0.0);
    let f = textureSampleLevel(aue_form, samp_linear, channel_uv(xz), 0.0).r;
    return (f + 0.5 * a.amp * a.ridge) * sw(SW_AUE_RELIEF);   // amp trägt `on` schon
}
```

Zwei Kniffe tragen das: Die Phase ist eine Funktion des **Jahres**, deshalb
dürfen die Leser zwischen den Stufen frei überblenden, ohne dass eine Rippe ihre
Isochrone verlässt. Und der **Bruch** ist im Jahr unstetig: Bilinear gemischte
Jahre jagen dort durch viele Ereignisse. `resolvable` blendet deshalb im
Texelsaum um `|disc| < 1,5 Texel` und überall, wo die Rippen enger als der Bedarf
stünden, das Muster aus, statt es flimmern zu lassen.

### 3.4 Wer liest was

| Leser | liest | Zweck |
| --- | --- | --- |
| `fields/height.wgsl` (`cs_copy`, `cs_base`) | `aue_relief` | Höhe, danach `channel_carve` wie bisher |
| `scene::channel::raster` (CPU) | Stillwasserspiegel aus `floodplain` | `water_level.R = max(Fluss, Stillwasser)` |
| `passes/terrain/material.wgsl` + neues `floodplain.wgsl` | `aue_at(xz, g.px)` | Feinsediment, Senken, Rohboden, Kante |
| `passes/vegetation/site.wgsl` | `aue_at(xz, 0)` | Sukzession, Baumdichte, Röhricht |
| `passes/vegetation/place.wgsl` | `aue_at(xz, 0)` am Kandidaten | Bäume auf Kämmen, Reihen an Kanten und Altarm-Rändern |
| `passes/light` (`debug_view = 11`) | `aue_at` | Falschfarbe für die Prüfung |

---

## 4. Änderungen je Subsystem

### (a) Gelände und Material

**Höhe.** `height.wgsl:store` wird zu
`textureStore(dst, id, channel_carve(h + aue_relief(xz), xz))`. Der Vertrag hält
von selbst: `channel_carve` klemmt jede Höhe zwischen `level.g` und
`level.r − depth` (`channel.wgsl:64–72`). Jenseits des Ufers fällt das Spiegelfeld
schneller als die Untergrenze (`section.rs: level_drop` gegen `lo`), deshalb kann
eine Senke nie Flusswasser freilegen. Den Halbhub `0,5·amp` (Kamm +, Senke −)
klemmt `carve` am Uferwall nach oben. Der jüngste Rücken am Gleithang wird so
von selbst der Uferwall. Die rauschgesteuerte `chute` in `section.rs` entfällt,
wenn `aue` an ist; ihre Rolle übernimmt die jüngste Senke.

**Werte.** `AUE_A0 = 0,014` Welt (~1,4 m; Natur unter 2 m, 12 % der Uferhöhe),
Flanke ≤ 0,12 (7°). Die **Asymmetrie** ist in der Literatur nicht belegt
(Recherche ohne Befund). `AUE_SWALE_AT = 0,35` legt die steile Seite zum Lauf,
in Analogie zum Uferwall, als den Mason & Mohrig die Rücken beschreiben;
0,5 ist symmetrisch und der sichere Rückfall. Bei 15–25°
Sonnenhöhe ändert das die Bestrahlung um ±25 % (Lambert, `sin(e ± 7°)/sin e`).
Das liest man deutlich, das Gelände wird aber nicht zur Wellblechfläche.
Absenkung junger Flächen `H = 0,008`, τ = 2500 J. Kantenbreite 0,03–0,05 Welt.

**Material** (`passes/terrain/floodplain.wgsl`, eingebunden vor `shore_at`):

```wgsl
struct AueGround { fines: f32, raw: f32, wet: f32, dark: f32, gravel_keep: f32 }

fn aue_ground(xz: vec2<f32>, px: f32, y: f32) -> AueGround {
    let a = aue_at(xz, px);
    var o: AueGround;
    let swale = max(-a.ridge, 0.0);
    // Korn: am Gerinne grob (shore_at), auf der Bank landwärts und in Senken fein.
    o.fines = a.on * smoothstep(150.0, 900.0, a.age) * (0.6 + 0.4 * swale);
    o.gravel_keep = 1.0 - a.on * smoothstep(300.0, 1200.0, a.age);   // dämpft shore.gravel
    o.raw = a.on * smoothstep(250.0, 500.0, a.age) * (1.0 - smoothstep(800.0, 2500.0, a.age))
          * max(a.ridge, 0.0);                                         // Kämme: Rohboden
    o.wet = a.on * clamp(swale * (1.0 - smoothstep(2000.0, 12000.0, a.age))
          + a.oxbow * (1.0 - 0.6 * a.fill), 0.0, 1.0);
    o.dark = 0.5 * o.wet + 0.25 * max(a.scarp, 0.0);                  // Fuß der Kante feucht
    return o;
}
```

- In `ground_material`: `shore.gravel *= g.gravel_keep`. Am Stillwasser **kein
  Kies** (`shore.wgsl` setzt heute Sand und Kies an jeden Saum stehenden Wassers):
  innerhalb `a.on > 0,5` wird daraus Schlick (Albedo 0,08/0,07/0,05, Rauheit
  0,35). Feinsediment = neue Schicht „Auelehm" (0,20/0,16/0,11, Scan
  `SCAN_MEADOW` gedämpft). Nässe läuft über den bestehenden Lagarde-Zweig
  (`l.albedo *= …`, `material.wgsl:415`) mit `max(shore.wet, g.wet)`, dazu
  `l.albedo *= 1 − 0,35·g.dark` (humose Senken, Fuß der Kanten).
- `meadow()`: `wet` bekommt `+0,6·g.wet − 0,35·max(ridge,0)`. Kämme lesen als
  trockener, gelblicher Rasen, Senken satt blaugrün. Der Farbkontrast trägt die
  Rippen dort, wo Gras das Relief verdeckt.
- Godots Bank-Effekte in `f_color` (Sand in A, Rippen im Bewuchs) bleiben als
  Grundlage, werden aber auf Bankzellen mit `aue` an nicht mehr gelesen
  (`col.a *= 1 − a.on`), sonst liegt die Zellstruktur doppelt im Bild.
- **Sortierung der aktiven Bank** (Stufe 3): das Gerinnefeld bekommt die
  Bogenphase (−1 Einlauf … +1 Auslauf, aus `Station.bend` entlang `s`);
  `shore.grain += 0,25·(−Bogenphase)` grob am Bankkopf, fein am Ende.
  `lithos::GravelPatch` nur am Bankkopf, `DriftLine` auf dem jüngsten Kamm.

### (b) Wasser

**Keine Grundwasser-Ebene am Flussspiegel.** W liegt 0,10–0,22 Welt unter der
Aue (§2). Ein daran hängender Spiegel erreicht keine Senke. Stillwasser kommt
aus drei Quellen, alle im CPU-Modul, alle in **einem** Spiegelfeld:

1. **Sim-Seen in der Aue.** `sim_hf − sim_h > 0` auf Gürtel- oder
   Altarmzellen. `Lakes::new` verwirft sie heute (unter 8 Zellen oder unter 0,1
   Welt tief, `raster.rs:303–326`). Im Gürtel gelten sie als Stillwasser mit
   Spiegel `sim_waterLevel × height_scale`. Das ist echt.
2. **Altarme.** Spiegel = Flurabstand-Modell (unten) über der volumentreu
   nachgeschärften Mulde. Wasser steht nur, wo die gemessene Resttiefe reicht.
   Die Typen folgen aus `fill`: < 0,3 offener See mit Röhrichtsaum, 0,3–0,6
   Wasser nur in der Achse plus Röhricht, 0,6–0,85 Bruchwald ohne offenes
   Wasser, > 0,85 Feuchtwiese im Bogen. Die Enden (Tonpfropfen) sind immer
   trocken. Eine **Anbindung an den Hauptlauf** gibt es nur, wenn die Sim sie hat
   (`sim_hf` durchgehend); sonst endet das Wasser vor dem Pfropfen.
3. **Senken-Tümpel** (gestaltet, gebunden). Nur auf Flächen unter 1200 Jahren,
   nur in Senken, als Kette kurzer Becken: das Erlaubt-Maß wird längs der
   Isochrone (Tangente ⟂ `young_dir`) mit Rauschen der Wellenlänge
   ≈ 2 Rippenabstände zerhackt. Kein Becken ist länger als 3 Rippenabstände,
   keines liegt näher als `levee_reach` am Fluss.

**Flurabstand-Modell.** `G = F − d(Alter)`. `F` ist die Auen-Bezugsfläche, die
obere Hülle der Mittelfläche (70-%-Quantil im Fenster von 1,5 Kanalbreiten auf
der Basis aus `filtered_heights + Δh_mittel`). `d = 0,004 + 0,010·(1 −
e^(−Alter/2500))`: junge Flächen haben Grundwasser knapp unter Flur, alte tief.
Gekappt auf `G ≤ W_near + 1,2·Bankfull-Tiefe`, damit nichts über der
Hochwasserhöhe steht. Außerhalb der Erlaubt-Masken fällt `G` stetig unter das
Gelände (wie `level_drop`). Die Uferlinie entsteht auf der GPU als Schnitt mit
dem Relief, genau wie am Fluss.

**Einspeisung.** `scene::channel::raster` nimmt `max(Fluss-Spiegel,
Stillwasser)` in `level.R`. Alle Leser (`water.wgsl`, `veg_shore`, `shore_at`)
sehen die Tümpel ohne Änderung, `veg_shore` zählt sie als stehendes Wasser
(`wet && !flowing`) und setzt Schilf und Erle von selbst. Kalibrierziel:
Stillwasser 1–4 % der Gürtelfläche, davon mindestens 60 % in Altarm-Fußabdrücken
oder Sim-Seen.

### (c) Vegetation

In `site.wgsl` ersetzt `aue_at(xz, 0.0)` den Zellzugriff auf `field_bar_age`,
`bar_t = bar/5000` und `ridges = sin(bar/300 …)`:

```wgsl
let a = aue_at(xz, 0.0);
let above = h - a.w_near;                         // Höhe über dem Wasser
let stage = aue_stage(a.age) * smoothstep(0.03, 0.05, above);  // 0…4 nach §2; tief = kahl
let crest = max(a.ridge, 0.0);
let swale = max(-a.ridge, 0.0);
let rim = smoothstep(0.9, 1.05, a.oxq) * (1.0 - smoothstep(1.2, 1.5, a.oxq));   // Altarm-Rand
// Bäume auf Kämmen, Senken offen; alte Uferkante trägt einen Saum alter Bäume.
pot += a.on * (0.30 * crest - 0.45 * swale * (1.0 - smoothstep(3.0, 4.0, stage)));
pot += a.on * (0.35 * max(a.scarp, 0.0) + 0.30 * rim);
pot -= a.on * 0.40 * smoothstep(3.6, 4.0, stage) * smoothstep(0.55, 0.75, fbm(xz * 0.9, 151u)); // Mähwiesen
// Bestandsalter folgt der Isochrone (gleichaltrige Bögen), nicht der Voronoi-Zelle.
age = mix(age, aue_stand_age(a.age), a.on);
reed = max(reed, a.on * swale * smoothstep(0.5, 1.5, stage) * (1.0 - smoothstep(3.0, 4.0, stage)));
reed = max(reed, a.oxbow * smoothstep(0.25, 0.45, a.fill) * (1.0 - smoothstep(0.7, 0.9, a.fill)));
```

- **Sukzessionsbänder** laufen über `aue_stand_age` mit der Dehnung aus §2.
  `aue_stage` ist stückweise linear über die Grenzen 300/1200/4000/9000 (→ 0…4),
  `aue_stand_age = pow(smoothstep(300, 12000, age), 0,6)` füllt das bestehende
  Bestandsalter 0…1 (`stage_of` in `place.wgsl` bleibt). Stufe 0 hängt
  zusätzlich an der Höhe über dem Wasser: unter 0,03–0,05 Welt über `W_near`
  (ein Drittel der niedrigsten Uferhöhe) bleibt die Bank kahl. Dadurch franst
  die Vegetationslinie entlang der Rippen aus, statt parallel zum Ufer zu laufen.
- **`place.wgsl`:** Annahme `r.z < s.r · (1 + 0,8·crest − 0,6·swale)` am exakten
  Kandidatenort (Baumraster 0,065 Welt, 2,5–9 Kandidaten je Rippenabstand).
  Bäume reihen sich so auf den Kämmen. Art nach Stufe: 1 `SP_WILLOW` Stufe 0–1,
  2 Weide/Pappel, 3 Pappel/Erle, in Senken und am Altarm-Rand `SP_ALDER`.
- **Neue Arten** in `flora`: Stieleiche und Esche (Hartholzaue, `Form::Lobed`,
  Eiche breit-unregelmäßig, Esche licht und hoch). Ohne sie bleibt die alte Aue
  Buche/Ahorn, das liest als Bergwald.
- **Bodenpflanzen** (`meadow.wgsl`): Senken `Sedge` bzw. `Reed`, Kämme
  `GrassDry`, alte Terrassen `GrassShort` (Mähwiese).
- **Altarm-Ring:** am Rand (`q` = 1,0–1,4) ein Saum aus Erle und Weide. Er macht
  den Bogen in den Kronen von oben lesbar, auch wo kein Wasser mehr steht.

### (d) Licht

- Das Relief liegt im Höhenfeld 4096² (0,0275 Welt je Texel, Rippen ≥ 5 Texel).
  Normalen kommen je Pixel aus der Höhe (`terrain.wgsl:113`), Schatten aus
  `sun_h` gleicher Auflösung (`sun_res = 4096`). Nichts Neues nötig.
- **Streiflicht als Stimmung:** `--mood streif` = `sun_elevation 14`, Azimut wie
  Export. Prüfbilder zusätzlich mit +90° Azimut, weil Rippen parallel zur Sonne
  verschwinden; Bögen haben immer einen Abschnitt quer zum Licht.
- Wo Rippen unter die Höhenauflösung fallen (Ferne), schreibt `floodplain.wgsl`
  den Gradienten als `l.bump` mit `aue_at(xz, g.px)` (gleiche Phase, also
  deckungsgleich), sonst bricht das Muster am LOD-Übergang ab.
- Nasse Senken: Rauheit 0,2–0,35 (Lagarde) geben bei tiefer Sonne Glanzbänder.
  Das ist der stärkste Hinweis auf Senken in der Totale.
- Wiesen-Instanzen dürfen das Relief nicht zudecken: Grashöhe in Senken +30 %,
  auf Kämmen −30 %. Die Silhouette verstärkt die Form, statt sie zu glätten.
- Flimmern: `AUE_MIN_PX = 8` bezieht sich auf die interne Auflösung (0,67);
  Nachweis mit `rr flicker` auf der Fahrt `fluss`.

---

## 5. Ehrlichkeit

| im Bild | Quelle | Status |
| --- | --- | --- |
| Lage und Krümmung jeder Rippe, jeder Kante | Isochronen und Diskordanzen von `barAge` | **echt** (geglättet) |
| Zahl, Abstand und Höhe der Rippen | Chronik × Wanderungsrate | **gestaltet**, an Isochronen gebunden, Dichte durch Auflösung begrenzt |
| junge Flächen tiefer, Kanten | Alter | prozessbegründet, nicht simuliert |
| Altarme | `sim_oxbow_*`, Resttiefe aus `sim_h` | **echt**; Querschnittsform gestaltet, Volumen gemessen |
| Altarm-Wasser | Resttiefe, `sim_hf` | echt bzw. gebunden |
| Senken-Tümpel | Senkenphase, Alter < 1200 | gestaltet, gebunden |
| Sukzession | Alter, Höhe über Wasser | Reihenfolge echt, Dauer gedehnt (Faktor im Code) |

Harte Regeln (je ein Wächter in `scene/src/floodplain/tests.rs` bzw. im Bildtest):

1. Rippe nur, wo `|∇Jahr| > 0` und ein stetiges Segment vorliegt. Auf Plateaus
   und Einzelzellen nie.
2. Keine Rippe kreuzt eine Isochrone (Wächter: Phase entlang einer Isolinie
   konstant, synthetische Bögen mit bekanntem Alter).
3. **Keine neuen Kanäle:** jede Wasserkomponente außerhalb von Flussbett,
   Altarm-Fußabdruck und Sim-See ist kürzer als 3 Rippenabstände und berührt den
   Fluss nicht. Avulsionsnarben bekommen nie Wasser.
4. Altarme nur aus `sim_oxbow_*`, nicht aus Mulden im Gelände geraten.
5. Jeder Schalter (`aue`, `aue_relief`, `aue_pond`, `aue_veg`) gibt das alte Bild
   bitgleich zurück.

**Wunschliste an die Sim** (ohne sie jetzt zu ändern):

1. **Frühere Zentrumslinien mit Zeitstempel** (alle 250 Jahre ein Schnappschuss
   der Läufe). Damit wären auch die Prallhang-Ufer echt, nicht nur die
   Gleithang-Isochronen.
2. `RiverChannel.born` im Spielstand (heute nach dem Laden −∞,
   `EXPORT_FORMAT.md`).
3. Je Altarm Breite, Tiefe beim Abschnüren und Art (Hals, Chute, Avulsion).
4. Abflussschwankung bzw. eine Hochwasser-Reihe. Damit wäre die Chronik echt.
5. Je Zelle die Mächtigkeit der Hochflut-Feinsedimente (Aufwachsen nach Alter).
6. Liste der Avulsionen mit Jahr und Linie, auch unter 5 Kanalbreiten.
7. **Ohne Sim-Änderung, sofort:** Export mit `RS_STEP_CHUNK=100`. Dann tragen
   auch langsame Läufe Teilschritt-Alter statt 1000-Jahr-Plateaus.

---

## 6. Prüfverfahren

**Objektiver Test „Nachzeichnen".** Ein Bewerter ohne Vorwissen (zwei Menschen und
ein Vision-Modell ohne Zugriff auf Daten) bekommt nur das Normalbild und zeichnet
(a) alle früheren Flussläufe als Linien, (b) markiert 30 vorgegebene Punktpaare
im Gürtel: „welcher Punkt ist jünger?". Wahrheit:

- für (a) die Altarm-Achsen, die Diskordanzen (frühere Prallhänge) und die
  Isochronen bei 500/2000/8000 Jahren, projiziert mit derselben Kamera
  (`camera.rs`, Weltpunkt → Pixel). Maß: **Vollständigkeit und Korrektheit
  im Puffer** von 0,5 Kanalbreiten (Standard der Linienextraktion), Ziel je
  ≥ 0,6;
- für (b) `barAge`, nur Paare mit Altersverhältnis > 3 und beide sichtbar.
  Ziel ≥ 80 % richtig (Zufall 50 %).
- Negativprobe: Linien des Bewerters, die keine Wahrheit treffen, aber auf
  Wasser liegen, zählen als „erfundener Kanal". Ziel: 0.

**Maschinelle Gegenprobe** (in jede Abgabe, `rr aue-check <export>`): Strukturtensor
des Normalbilds im Gürtel gegen die Isochronen-Richtung (`debug_view = 11`
liefert sie). Anteil der Pixel mit Bildstruktur parallel zur Isochrone (±20°),
vorher/nachher. Ohne `aue` liegt er bei Zufall (~22 %), Ziel ≥ 50 %. Dazu die
Wasserkomponenten-Zählung aus Regel 3 und `rr flicker`.

**Falschfarbe** `debug_view = 11`: Farbton = Ablagerungsjahr (zyklisch je 2000
Jahre), Helligkeit = Rippe, Rot = Diskordanz, Blau = Altarm nach `fill`, Weiß =
Stillwasser. Neben jedem Normalbild abzugeben (`rr side`).

**Drei Pflicht-Ausschnitte** je Abgabe (dazu wie immer `nah`, `tal`, `diorama`):

1. `nah` (Export-Kamera), normal und Falschfarbe nebeneinander.
2. **Streiflicht-Bogen:** automatisch gewählt (keine Kulisse): der Bogen mit der
   größten Altersspanne im Umkreis von 3 Kanalbreiten und mindestens einer
   Diskordanz, Kamera schräg (Pitch 0,25), Abstand 6 Welt, `--mood streif`, einmal
   mit +90° Azimut.
3. **Gürtel von oben:** der längste zusammenhängende Gürtelabschnitt samt dem
   jüngsten Altarm, Pitch 1,2, Ausschnitt 4 Gürtelbreiten. Zeigt das Mosaik aus
   Rippenfolgen, Kanten und Altarmen in den Kronen.

---

## 7. Stufenplan und größtes Risiko

**Stufe A (halber Tag, sichtbar).** Ohne `scene::floodplain`. `fields/aue.rs`
lädt `sim_barAge`, ein Compute-Pass schreibt `aue_time` (Jahr kantenerhaltend
geglättet: 3× 3×3 nur über `|Δ| < 3·Median`, Gradient, Diskordanz = 0) und
`aue_form` (nur Deckung). Die Chronik baut `aue.rs` aus dem Seed mit einer Stufe
(Ereignis je `T0 ± 40 %`, Ausblenden statt Stufenwechsel).
`aue_relief` in `height.wgsl`, Kamm-/Senkenfarbe in `meadow()`, `site.wgsl` liest
`aue_at` statt `sin(bar/300)`, Bäume auf Kämmen. Ergebnis: Rippen im Streiflicht,
Baumbögen, keine Altarme. A/B über `aue`.

**Stufe B (1–2 Tage).** `scene/src/floodplain` mit Isochronen, Diskordanzen,
`|∇Jahr|`, Chronik mit vier Stufen, Altarm-Raster mit gemessener Resttiefe,
`Δh_mittel`, `debug_view = 11`, Wächter 1, 2, 4. Gelände: Kanten, junge Flächen
tiefer, Auelehm, Schlick.

**Stufe C (1–2 Tage).** Stillwasser (Flurabstand, Sim-Seen, Altarm-Typen, Tümpel)
über `water_level`; Vegetation mit Stufen, Altarm-Ring, Kantensaum, Eiche/Esche,
Bodenpflanzen; Prüfverfahren als `rr aue-check`.

**Stufe D.** Sortierung der aktiven Bank (Bogenphase), `lithos`-Haufen,
Bump-Fortsetzung in der Ferne, Export mit `RS_STEP_CHUNK=100`.

**Größtes Risiko: Jahresringe.** Konzentrische Rippen in festem Takt lesen sofort
als Baumscheibe oder Höhenlinienkarte, also als künstlich. Dazu kommt das Flimmern
enger Rippen. Die Gegenmittel sind eingebaut: unregelmäßige Chronik mit Stärken,
Abstand aus der echten Wanderungsrate, Abbruch an Diskordanzen, Ausblenden unter
der Auflösung und Verflachen mit dem Alter. Ob das reicht, entscheidet erst das
Bild. Deshalb steht der Streiflicht-Bogen in Stufe A, vor allem anderen. Das
zweite Risiko sind Daten: Plateaus und Einlauf-Altarme können weniger Geschichte
tragen als erhofft. Das Histogramm von Alter, Gradient und Altarm-Knotenzahl ist
deshalb der erste Arbeitsschritt von Stufe B.

---

## Quellen

Fluvialmorphologie:

- Strick, R. J. P., Ashworth, P. J., Awcock, G., Lewin, J. (2018): Morphology and
  spacing of river meander scrolls. *Geomorphology* 310, 57–68. Rippenabstand im
  Mittel ≈ 0,5 Kanalbreiten (19 Flüsse), drei verschachtelte Maßstäbe.
  https://doi.org/10.1016/j.geomorph.2018.03.005
- Mason, J., Mohrig, D. (2019): Scroll bars are inner bank levees along meandering
  river bends. *Earth Surface Processes and Landforms* 44. Kämme auf Höhe des
  Prallhang-Walls, ~12 % des Innenufer-Reliefs. https://doi.org/10.1002/esp.4690
- Nanson, G. C. (1980): Point bar and floodplain formation of the meandering
  Beatton River. *Sedimentology* 27. Auslösender Abfluss ~30 Jahre Wiederkehr,
  Rippen größer in schnellen Bögen, 2–3 m Hochflutsediment.
  https://onlinelibrary.wiley.com/doi/abs/10.1111/j.1365-3091.1980.tb01155.x
- Bayou Cocodrie (GSA 2022): Senken tonig, 2,88 % gegen 1,89 % organischer
  Kohlenstoff, Rippen unter 2 m. https://gsa.confex.com/gsa/2022AM/webprogram/Paper382127.html
- Constantine, J. A., Dunne, T. u. a. (2014): Sediment supply as a driver of river
  meandering. *Nature Geoscience*. Wanderung 0,001–0,07 Breiten/Jahr (Amazonas),
  Altarm-Zahl ∝ Wanderungsrate. https://escholarship.org/content/qt3dt8j507/qt3dt8j507.pdf
- Rice, S. P., Church, M. (2010), zitiert in Welber/Redolfi: Median-Korn −33 %
  vom Bankkopf zum Bankende. https://iris.unitn.it/retrieve/e03d406b-8828-439e-98d9-8504817783c9/
- Altarme: Abzweigwinkel und Verlandung (Ain, EGU 2011),
  https://meetingorganizer.copernicus.org/EGU2011/EGU2011-462-1.pdf ; Chute- gegen
  Hals-Altarm (Dieras 2013), https://orca.cardiff.ac.uk/id/eprint/49392/ ; Füllraten
  (Riquier et al. 2017), https://hal.archives-ouvertes.fr/hal-01575564/ ; Füllung
  nur im oberen Drittel tonig (Holbrook, AAPG 2011),
  https://www.searchanddiscovery.com/abstracts/html/2011/annual/abstracts/Holbrook.html ;
  Röhricht trägt die Verlandung (Donau, Kirschner 2001),
  https://works.bepress.com/bernhard-riegl/58
- Uferwälle: Breite bis über 10 Kanalbreiten, Korn exponentiell feiner,
  https://doi.org/10.1002/esp.1792 , https://doi.org/10.1016/j.geomorph.2004.07.006
- Sukzession: Fremier et al. (2009), Sacramento,
  https://humanecology.ucdavis.edu/sites/g/files/dgvnsk161/files/inline-files/37%20Fremier%20et%20al%202009%20Species%20composition.pdf ;
  Schnitzler (1995), Rhein, https://doi.org/10.2307/3236346 ; Allier (2006),
  https://doi.org/10.1007/s10750-005-1906-6 ; gleichaltrige Bögen nach Everitt (1968),
  zitiert in Scott et al. 1996, https://pubs.usgs.gov/publication/70174718
- Höhe über dem nächsten Gerinne (HAND) als Feuchtemaß: Rennó, C. D. u. a. (2008),
  *Remote Sensing of Environment* 112.

Luftbilder als Referenz (beschrieben, nicht eingebunden):

- **Little Missouri River, North Dakota** (USGS): graue, kahle Pappeln in
  Bögen, die vom Fluss weg älter werden, dazwischen dunkelgrüner Wacholder. Genau
  die gleichaltrigen Baumbögen, die §4c baut.
  https://www.usgs.gov/media/images/little-missouri-river-flood-plain
- **Congaree, South Carolina** (NASA Earth Observatory): alte Rinnen als hellere
  grüne Bögen im geschlossenen Wald, Sumpfzypresse in den Senken.
  https://science.nasa.gov/earth/earth-observatory/the-forested-floodplains-of-congaree-national-park/
- **Río Mamoré, Bolivien** (Landsat 1985/2014): helle, kahle Gleithang-Bänke an
  jedem Innenbogen, dahinter Rippenfolgen in Grüntönen und Altarm-Sicheln.
  https://science.nasa.gov/earth/earth-observatory/meandering-in-the-amazon-84833
- **Ucayali, Peru** (NASA SVS 1985–2023): Verlagerung und Abschnüren über
  Jahrzehnte; jeder neue Altarm liegt in einer älteren Rippenfolge.
  https://science.nasa.gov/svs/the-meandering-ucayali-river

Nicht belegt (Recherche ohne Befund): Asymmetrie der Rücken, Höhe des Uferwalls
relativ zur Bankfull-Tiefe, Altersgrenzen der Sukzession am Beatton River.
