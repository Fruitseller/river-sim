# Konzept: Die Sonne bricht nach einem Schauer durch

Zusätzliche Inszenierung hinter einem Schalter (`--mood schauer`), Issue #344. Abnahme-Standard
bleibt die feste Export-Sonne bei 26°. Stand des Codes: `071acedc`. Pfade sind relativ zu
`experiments/river-renderer/`. 1 Welteinheit ≈ 100 m, die Achse +x zeigt nach Osten, +z nach Süden.

## 0. Was ich vorab geprüft habe

Alles in diesem Abschnitt ist gerechnet, nichts davon habe ich im Renderer gesehen. Ich habe die
Welt Seed 1337, Jahr 20.000, mit SimCore auf der CPU erzeugt und mit einem Wegwerf-Programm (nicht
eingecheckt) aus den Kameras verfolgt: Geländeschatten, Fenster, Regen, Dampf, Spiegelwinkel,
Regenbogenwinkel. Die Großform deckt sich mit den Mac-Bildern, einzelne Flussläufe nicht (andere
libm).

Die Kamera `tal` wählt ihr Ziel nach dem größten Lauf, und der ist hier ein anderer. Ich habe sie
aus `docs/look/e-corridor/kontaktbogen-tal.jpg` geschätzt: Ziel ≈ (−37, 5), Abstand 30, Yaw ≈ −1,0,
Pitch 0,40. Verbindlich ist `camera.orbit` im Manifest.

Sechs Befunde ändern den Auftrag:

1. **In `nah` und `tal` gibt es keinen Glitzerpfad.** Die Sonne steht bei Azimut −50° (WSW), also in
   `tal` im Rücken der Kamera und in `nah` links hinten. Damit Wasser die Sonne ins Auge wirft,
   müsste seine Fläche um β = acos(h.y) geneigt sein, h = normalize(s + v). Das kleinste β aller
   Wasserpixel ist 42° in `nah`, 52° in `tal` und 22° in `diorama`. Offenes Meer hat Neigungen um
   10°. Das Glitzern in den Vorlagen d und e hat das Bildmodell dazuerfunden.
2. **Lichtschächte und leuchtender Dampf brauchen dieselbe Gegenrichtung.** Die mittlere
   Vorwärtsstreuung (g = 0,6, mal 4π) liegt in `nah` bei 0,22, in `tal` bei 0,17, gegen die Sonne
   bei 1,40.
3. Deshalb kommt eine dritte feste Kamera dazu, **`gegen`**: `--orbit 17,10,20,2.27,0.45`, dasselbe
   Ziel wie `nah`, Blick nach WSW in die Sonne. Kleinstes β 0,5°, also ein echter Glitzerpfad auf
   Fluss und Altarmen.
4. **„Vom Grat über die Aue aufs Meer" stimmt in `nah`.** Der Westwind zieht dort von links nach
   rechts über genau diese drei. In `tal` läuft derselbe Vorgang vom Meer über die Küstenebene auf
   die Wände zu. Das bleibt so, der Wind wird nicht je Kamera gedreht.
5. **Die Wolkendecke ist fast nie im Bild.** Die Oberkante von `nah` liegt 4° unter dem Horizont,
   `tal` zeigt 4,6° Himmel, `gegen` 1,7°, `diorama` keinen. Eine volumetrische Schauerwolke wäre
   unsichtbare Arbeit. Es genügen ihr Schatten, ihr Regen und ihr Spiegelbild.
6. **Ein Regenbogen ist in `nah` möglich,** als Bogenast vor der Landschaft (§ 2.4).

## 1. Zustandsmodell

### 1.1 Ein eingefrorenes Muster, das mit dem Wind zieht

Decke, Fenster und Regen sind ein festes 2D-Muster im Windsystem. Zeit verschiebt es nur (Taylors
Hypothese des eingefrorenen Felds [1]). Damit sind auch Größen mit Gedächtnis geschlossen lösbar:
Was ein Ort bisher an Sonne bekommen hat, ist das Integral über den Teil des Musters, der schon
vorbeigezogen ist. Dieses Integral steht vorgerechnet in einer Textur. Es gibt keine Simulation und
keinen Zustand zwischen Bildern.

`t ∈ [0, 1]` schiebt das Muster um 120 Einheiten:

- Weg `A(t) = −58 + 120·t` längs des Winds `(0,977; 0,215)`, derselben Richtung wie `cloud_drift()`.
  Allgemein −0,515 bis +0,55 mal Weltbreite.
- Wetterzeit: 12 km bei 10 m/s sind 20 Minuten.
- Abspielzeit: 30 s für `t` 0…1, also 4 Einheiten je Sekunde und Zeitraffer × 40. Eine Aufnahme von
  8 s zeigt gut ein Viertel des Vorgangs.

Zwei Uhren laufen nebeneinander. Decke, Regen, Nässe und Dampf hängen an `t`. Wellen, Strömung, Laub
und Schaum behalten Echtzeit (`frame.time.x`). Der Unterschied ist gewollt: Wasser im Zeitraffer
flimmert.

```rust
// fields/light/mod.rs, neben apply_sun. Rein aus Bildzeit und Schaltern.
fn shower_t(s: &Switches, time: f32) -> f32 {
    match s.get("shower_t") {
        fixed if fixed >= 0.0 => fixed.min(1.0),
        _ => ((time - s.get("shower_start")) / s.get("shower_seconds")).clamp(0.0, 1.0),
    }
}
fn shower_uniform(s: &Switches, time: f32, dt: f32, world: f32) -> Vec4 {
    let at = |time| world * (-0.515 + 1.065 * shower_t(s, time));
    // x Weg, y Querlage, z Weg seit dem vorigen Bild (Standbild: 0), w Stärke
    Vec4::new(at(time), s.get("shower_cross"), at(time) - at(time - dt), s.get("shower"))
}
```

Standbild: `rr shot … --mood schauer --set shower_t=0.4`. Fahrt: `t` kommt aus der Bildzeit.

**Falle 1.** `t` darf nicht als Schalter je Bild gesetzt werden. `Renderer::render` verwirft die
TAAU-Historie bei jedem geänderten Schalter außerhalb von `SUN_PATH`.

**Falle 2.** `rr path` und `rr flicker` rufen `settle(…, 0.0, …)`. `flicker --from` startet damit
mit der Historie eines anderen Wetters. `settle` braucht dort die Zeit des ersten geprüften Bilds.

### 1.2 Das Muster `shower_map`

1024 × 256 Texel, Rgba16Float, 256 × 128 Einheiten, Clamp, Mips. Koordinate `u` läuft längs des
Winds (positiv = voraus, Osten), `v` quer. Bezugsebene ist `y_ref` = Meer + 1.

| Kanal | Inhalt |
| --- | --- |
| r | `W`, Durchlass der Decke für direkte Sonne, 0…1 |
| g | Trocknungsdosis: Summe von `W` über alles, was seit Regenende vorbeizog, in Einheiten |
| b | `W` mit Nachlauf (12 Einheiten ≈ 2 Minuten), für den Dampf |
| a | Regenrate 0…1 |

Startform, an der Vorprüfung eingestellt:

- **Fenster:** Ellipse 18 längs × 36 quer, um 0,25·v schräg, Mitte quer bei −3. Der Rand ist mit fbm
  (Skala 7) um rund ein Drittel verbeult.
- **Davor (u > 9):** geschlossene Decke, optische Tiefe 10, bis zum Rand der Karte. Der Schauer
  liegt bei t = 0 über der ganzen Insel, alles beginnt nass.
- **Dahinter (u < −9):** Decke, die über 60 Einheiten in Lücken aufreißt. Ohne sie endete der
  Vorgang wieder im Dunkeln.
- **Regen:** setzt bei u ≈ 3 ein, voll ab 16.

Quer −3 ist für Seed 1337 gewählt, damit das Fenster Wand, Flussschleife und sichtbares Meer trifft.
Das ist der eine freie Regieparameter je Welt.

```wgsl
// fields/light/shower.wgsl, einmal gerechnet: eine Zeile je Aufruf, von vorn nach
// hinten. Was vorn liegt, ist an einem Ort schon vorbeigezogen.
@compute @workgroup_size(1, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let du = SHOWER_RECT.z / 1024.0;
    let keep = exp(-du / 12.0);
    var dose = 0.0;
    var late = 0.0;
    for (var i = 1023; i >= 0; i--) {
        let q = pattern_at(i, id.y);
        let w = exp(-deck_depth(q));
        let rain = rain_rate(q);
        dose += w * (1.0 - smoothstep(0.02, 0.2, rain)) * du;
        late = mix(w, late, keep);
        textureStore(shower_out, vec2<i32>(i, i32(id.y)), vec4<f32>(w, dose, late, rain));
    }
}
```

### 1.3 Der eine Zugriff

Licht läuft schräg, Regen fast senkrecht. Beide lesen dieselbe Karte, nur mit anderer Neigung.

```wgsl
// common/shower.wgsl
const WIND = vec2<f32>(0.9766, 0.2149);
const SHOWER_RECT = vec4<f32>(-128.0, -64.0, 256.0, 128.0);

// lean: waagerechter Versatz je Einheit Höhe über y_ref.
fn shower_at(p: vec3<f32>, lean: vec2<f32>, path: f32, lod: f32) -> vec4<f32> {
    let g = p.xz - lean * (p.y - light_info.shower_axes.x);
    let q = vec2<f32>(dot(g, WIND) - path, dot(g, vec2<f32>(-WIND.y, WIND.x)) - light_info.shower.y);
    return textureSampleLevel(shower_map, samp_linear, (q - SHOWER_RECT.xy) / SHOWER_RECT.zw, lod);
}
fn sun_lean() -> vec2<f32> { return frame.sun_dir.xz / max(frame.sun_dir.y, 0.02); }
const RAIN_LEAN = WIND * 0.4;   // Schleier hängen am Boden nach: unten bläst es schwächer
```

Eingehängt wird er in `cloud_sun_transmit` (`common/clouds.wgsl`), vor dem frühen Ausstieg bei
`clouds = 0`:
`t *= mix(1.0, shower_at(p, sun_lean(), light_info.shower.x, 0.0).r, light_info.shower.w)`. Boden,
Bäume, Meer, Dunst, Hangwolken und `sun_glint` lesen diese Funktion heute schon. Sie bekommen
dasselbe Fenster ohne eigene Änderung. Den Restwert 0,1 der Kumuli übernimmt die Decke nicht. Unter
ihr gibt es keine direkte Sonne, das Streulicht kommt aus § 1.4.

Das Loch in der Decke (Basis bei Y = 22) steht 36 Einheiten sonnenwärts von seinem Lichtfleck. Über
dem Fleck selbst hängt also noch Wolke. Wer wissen will, was über einem Punkt oder in einer
Spiegelrichtung am Himmel steht, fragt deshalb mit dem Punkt auf der Decke:

```wgsl
// Anteil offenen Himmels über p, über die Decke ringsum gemittelt.
fn sky_open(p: vec3<f32>) -> f32 {
    let deck = vec3<f32>(p.x, light_info.shower_axes.y, p.z);
    return mix(1.0, shower_at(deck, sun_lean(), light_info.shower.x, 6.0).r, light_info.shower.w);
}
```

| Weltfeld | Global |
| --- | --- |
| `shower_map` (mitziehend), `sun_h`, Material, Mulden | `t`, Weg, Wind, Sonne, Belichtung |

### 1.4 Licht unter der Decke

Bei voller Bedeckung bleiben 25 % der Globalstrahlung (Kasten und Czeplak: G/G₀ = 1 − 0,75·N^3,4
[2]). Besonnte Ebene gegen Schatten ergibt 4:1, also zwei Blenden, an sonnenzugewandten Hängen drei.
Das ist der Kontrast der ganzen Szene. Er gehört nicht nachgeregelt: `light_globals.meter` hängt
nicht am Bild, die Belichtung pumpt also nicht. Dabei bleibt es.

Der blaue SH-Himmel ist unter der Decke falsch. Dort gilt der bedeckte Normhimmel L = Lz·(1 + 2·sin
γ)/3 [3]. Seine Bestrahlung einer Fläche ist fast linear in `n.y`: eine Waagerechte bekommt 7π/9·Lz,
eine Wand 0,396 davon.

```wgsl
// in terrain_sky_light, vor dem return. e und open stehen dort schon.
let up = vec3<f32>(0.0, 1.0, 0.0);
let g0 = sun_light(world.y) * frame.sun_dir.y + sky_irradiance(up);   // E/π, wolkenlos
let grey = dot(g0, vec3<f32>(0.2126, 0.7152, 0.0722)) * vec3<f32>(0.97, 1.0, 1.05);
let overcast = 0.321 * grey * max(0.308 + 0.470 * n.y, 0.0) * open;
return mix(overcast, clear, sky_open(world));     // clear = der bisherige Rückgabewert
```

Mip 6 mittelt über 16 × 32 Einheiten, ungefähr das Stück Decke, das einen Punkt beleuchtet. Dieselbe
Mischung braucht der frühe Rückweg der Funktion für das offene Meer.

**Abpraller.** `irr_gi` und `field_rad` kennen heute keine Wolken. Das nützt uns: Sie bleiben
stehen, und wer sie liest, multipliziert mit `mix(0.2, 1.0, W aus Mip 4)`. Das betrifft
`terrain_bounce_light`, den Treffer in `scene_ray` und `ground_glow` in `march.wgsl`. Die Schalter
`shower*` gehören nicht in `INDIRECT_SWITCHES`, sonst liefe der 7-ms-Durchgang jedes Bild.

### 1.5 Ablauf in den drei Kameras

Anteil der sichtbaren Fläche in voller Sonne, aus der Vorprüfung:

| Kamera | 8 s zeigen t | Verlauf |
| --- | --- | --- |
| `nah` | 0,52…0,785 | Felswand oben links (0,53: 3 %) → linke Hänge (0,55: 10 %) → Flussschleife (0,61: 30 %) → ganze Aue (0,65: 50 %) → Hügel rechts und Meer (0,77: 22 %) |
| `gegen` | 0,52…0,785 | Licht fällt über den Grat herab, trifft den Fluss (0,61: 30 %), kommt auf die Kamera zu |
| `tal` | 0,10…0,365 | Küstenebene → Felsturm → Fuß des Massivs → Wand, stets 8…12 % |

`nah` und `gegen` zeigen denselben Augenblick von zwei Seiten.

## 2. Nässe

### 2.1 Wie nass

Die Nässe ist eine geschlossene Formel aus der Dosis im g-Kanal. Der Ort geht über seine feste
Besonnung ein (Neigung zur Sonne mal `terrain_sun_visibility`).

```wgsl
// 1 Einheit Weg = 100 m bei 10 m/s = 1/6 Minute Wetterzeit.
fn rain_wetness(p: vec3<f32>, sun_open: f32, minutes: f32) -> f32 {
    let dose = shower_at(p, sun_lean(), light_info.shower.x, 0.0).g;
    return light_info.shower.w * exp(-dose * (0.15 + 0.85 * sun_open) / (6.0 * minutes));
}
```

Die Zeitkonstanten folgen aus der Energie. Senkrecht besonnter Boden verdunstet bei rund 700 W/m²
etwa 0,01 mm je Minute, wenn 60 % der Energie ins Verdunsten gehen (Annahme). Der Wasserfilm geteilt
durch diese Rate ergibt `minutes`:

| Fläche | Film | `minutes` | nach dem Fenster (Dosis 18) |
| --- | --- | --- | --- |
| Fels, Platte | 0,04 mm | 4 | 0,47 |
| Kies, Schutt, Sand (obere Körner) | 0,06 mm | 6 | 0,61 |
| Wiese | 0,3 mm | 30 | 0,90 |
| Laub, Stamm | 0,2…1 mm | 40 | 0,93 |
| Lehm, Rohboden, Senken | Vorrat im Boden | 200 | 0,99 |

In 8 s Film trocknen also nur Fels und Kies sichtbar. Alles andere bleibt nass, und das ist richtig
so. Für die erste Stufe reichen zwei Klassen: 5 Minuten für Fels und Loses, sonst konstant nass.

### 2.2 Wo es angewendet wird

In `passes/light/light.wgsl`, hinter dem `switch` für `debug_view` und vor der ersten Lichtrechnung.
Die Prüfbilder zeigen damit weiter den trockenen G-Buffer. Die Geometrie-Stufe bindet Gruppe 4 nicht
und kennt weder `sun_h` noch die Karte. Der Vorteil wiegt schwerer als der Grund: Der G-Buffer
bleibt vom Wetter unberührt. Materialgrenzen und Formen *können* sich nicht bewegen, und das lässt
sich bitgenau prüfen (§ 7).

Die Formel gibt es schon am Ende von `ground_material` für das Ufer. Sie zieht nach
`common/wet.wgsl` um und bekommt zwei Leser. Lagarde begründet sie genauso: poröse Flächen dunkeln
stark, glatte kaum, und die Rauheit ersetzt die fehlende Porosität [4]. Den Mechanismus beschreiben
Jensen, Legakis und Dorsey [5].

```wgsl
fn wet_surface(s: ptr<function, Surface>, wet: f32, film: f32) {
    let porous = clamp(((*s).roughness - 0.4) * 1.6, 0.0, 1.0);
    (*s).albedo *= mix(1.0, mix(0.75, 0.42, porous), wet);
    (*s).roughness = mix((*s).roughness, mix(0.35, 0.20, film), wet * 0.85);
}
```

| Klasse, Flag | Wirkung bei Nässe 1 |
| --- | --- |
| `rock`, `terrain` | `wet_surface` |
| `GROUND_WET` | nichts, das Ufer ist schon nass |
| `GROUND_SNOW`, `GROUND_ICE` | nichts |
| Laub (`FLAG_FOLIAGE`) | Albedo × 0,92, Rauheit 0,75 → 0,45 |
| Bodendecker, Wiese | Albedo × 0,8, Rauheit → 0,5 |
| Holz (Vegetation ohne Flags) | Albedo × 0,55, Rauheit → 0,5 |

Glanz braucht in `nah` um 59° geneigte Flächen mit Blick nach Südwesten. Die steile Wand oben links
hat sie. Dort ist der nasse Stein zu sehen, auf flachen Bänken nicht.

Einzelne Tropfen sind bei 1,2 m je Pixel (`nah`) nicht darstellbar. Glitzerpunkte im Laub wären
Rauschen, das der TAAU bekämpft. „Tropfnass" heißt hier: dunkle Stämme, glatteres Laub und
durchscheinende Kronen in `gegen`.

### 2.3 Klüfte, Rinnsale, Pfützen (Stufe 3)

`Surface.instance` hat 24 Bit und ist im Gelände immer 0. `ground_material` schreibt dort acht Bit
`hold`: wie lange die Stelle Wasser hält, aus Klufttiefe (`g.form.crack`), Schichthöhe, Mulde
(`0.5 − maps.b`) und Abfluss (`maps.r`). Die Licht-Stufe rechnet `minutes *= mix(0.5, 6.0, hold)`.
Der Fels trocknet dadurch fleckig, von den Kanten her, und Rinnsale in den Klüften bleiben als
dunkle glänzende Adern stehen.

Pfützen lohnen ab etwa 3 m. Bedingung: flach (`n.y > 0.97`), Mulde im verfeinerten Höhenfeld
(`surface_height_lod(xz, 3) − surface_height_lod(xz, 0.5) > 0`), kein Loses, `hold` hoch. Dort
Normale nach oben, Rauheit 0,08, Albedo × 0,5. Unter der Decke spiegeln sie Grau und lesen sich als
helle Flecken. Mehr als 2 % der Aue sollten es nicht sein.

### 2.4 Regenbogen: ja in `nah`, sonst nein

Der Hauptbogen liegt 42° um den Gegenpunkt der Sonne [6]. Der steht hier 26° unter dem Horizont in
Richtung ONO.

- **`nah`:** Der Bogen schneidet das Bild als fast senkrechter Ast, etwas rechts der Mitte, vor
  Fluss und Hängen. Nötig ist besonnter Regen auf der Sichtlinie. Endet der Regen erst 4 Einheiten
  hinter der Fenstermitte (statt 3 davor), liegt bei t ≈ 0,63 im Mittel eine optische Tiefe von 0,06
  im Bogen, im Maximum 0,21. Vor beschatteter Aue ist das nach meiner Abschätzung gut sichtbar, vor
  besonnter um 10 % Kontrast.
- **`tal`:** Der rechte Ast steht geometrisch bei 80…90 % der Bildbreite. Im geplanten Ablauf ist
  die Luft davor nie besonnt. Kein Bogen.
- **`diorama`:** rechts über dem Ostmeer, nur mit besonntem Regen dort. Nicht geplant.
- **`gegen`:** unmöglich, die Kamera schaut in die Sonne. Bogen und Glitzern schließen sich in einem
  Bild aus.

Umsetzung ohne Volumenfarbe: `air_scatter.a` ist frei (heute konstant 1) und nimmt die besonnte
Regentiefe auf. `apply_air` rechnet daraus je Pixel die Farbe allein aus dem Winkel zum Gegenpunkt.
Der Bogen ist damit scharf, obwohl das Volumen nur Bild/9 hat. Schalter `shower_bow`, Standard 0.

## 3. Luft

Alles steht in `air_at` (`fields/light/air.wgsl`), also im vorhandenen Froxel-Volumen. Kein neuer
Marsch.

**Lichtschächte** entstehen aus § 1.3 von selbst, weil `v` dort `cloud_sun_transmit` enthält. In
`nah` und `tal` sieht man statt heller Strahlen einen dunklen Raum unter der Decke. Das ist
physikalisch richtig. Die Mehrfachstreuung `multi` wird unter der Decke mit
`mix(0.45, 1.0, sky_open(p))` gedämpft, sonst leuchtet die Luft im Schatten blau.

**Regenschleier.** Aus der Sichtweite V = 11,6·R^−0,63 km (Atlas 1953, zitiert nach [7]) folgt die
Extinktion je Einheit: 0,06 bei 4 mm/h, 0,11 bei 10, 0,20 bei 25. Über der Aue gilt der kleine Wert,
der Kern steht weit draußen im Osten. Mehr als 0,06 vor der Kamera löscht das Bild: `nah` blickt
durch 16 Einheiten.

**Dampf.** Sichtbare Schwaden über nassem Wald sind bis 100 m Höhe belegt, dort während des Regens
[8]. 30 m Schichtdicke sind also vertretbar. Über Wiesen übertreiben wir.

```wgsl
fn steam_at(p: vec3<f32>) -> f32 {
    let above = p.y - surface_height_lod(p.xz, 3.0);
    if (above > 1.5) { return 0.0; }
    let late = shower_at(p, sun_lean(), light_info.shower.x, 0.0).b;    // Sonne mit Nachlauf
    let lit = sun_visibility_lod(vec3<f32>(p.x, p.y - above, p.z), 2.0); // nur besonnter Boden dampft
    let wind = vec3<f32>(0.03, 0.0, 0.02) * frame.time.x;
    let n = textureSampleLevel(noise_volume, samp_wrap, (p + wind) / 9.0, 0.0).a;
    return 0.9 * exp(-max(above, 0.0) / 0.3) * smoothstep(0.15, 0.6, late)
        * lit * smoothstep(0.50, 0.72, n) * light_field_weight(p.xz);
}

// in air_at, hinter dem Bodennebel; `sky` dort unter der Decke dämpfen wie `multi`
let rain = 0.06 * sw(SW_SHOWER_RAIN) * streaks(p) * shower_at(p, RAIN_LEAN, light_info.shower.x, 0.0).a;
let steam = steam_at(p) * sw(SW_SHOWER_STEAM);
s.source += rain * (sun * v * phase_mie(mu, 0.75) + sky) + steam * (sun * v * phase_mie(mu, 0.6) + sky);
s.extinction += vec3<f32>(rain + steam);
```

`streaks` ist Rauschen im Muster, das mit dem Regen zieht und nicht fällt. Der Nachlauf lässt Fetzen
rund 12 Einheiten hinter dem Licht stehen. Im tiefen Schatten liegt weiter der Bodennebel aus
`mist_at`. Er bleibt, wie er ist: Er braucht keine Sonne.

Die Hangwolken (`cloud_banks`) bleiben an, sie sind die Wolkenfetzen der Vorlagen. Die Kumuli gehen
aus (`clouds = 0`): Unter einer Schauerdecke stehen keine, und ihr Zug mit 0,35 Einheiten je Sekunde
widerspräche dem Fenster.

## 4. Wasser

- **Glitzern** (`sun_glint`): keine Änderung. In `gegen` wandert der Pfad mit dem Fenster über den
  Fluss. In `nah` und `tal` verrät das Wasser die Sonne durch hellere Körperfarbe und Schaum. Mehr
  dort zu erzwingen hieße, die Sonne zu fälschen.
- **Spiegelung:** `scene_ray` endet ohne Treffer in `cloud_mirror`. Dort kommt vor den Kumuli die
  Decke hinein: Strahl mit der Ebene Y = 22 schneiden, `shower_at(treffer, sun_lean(), …, lod)`
  lesen (wie `sky_open`), zwischen klarem Himmel und Lz·(1 + 2·sin γ)/3 mischen. Am Rand
  (`4·W·(1 − W)`) kommt etwas Vorwärtsstreuung dazu. Die LOD folgt aus `spread`. Dieselbe Funktion
  `shower_sky(p, dir)` nutzen der Himmelsglanz nasser Flächen in `light.wgsl` und der
  Himmelsstreifen in `sky_pixel`. In `gegen` liegen gespiegeltes Fenster und Glitzerpfad am selben
  Fleck.
- **Regenringe** sind Dezimeter groß, ein Pixel 1,2 m und mehr. Gezeichnete Ringe wären falsch.
  Stattdessen `slope2 += 0.008 * regen` in `water.wgsl`: Der Spiegel wird unter der Zelle matt und
  klart hinter ihr auf.
- **Trübung:** Der Hauptfluss trübt nicht in 20 Minuten, sein Hochwasser kommt Stunden später.
  Kleine Zuflüsse reagieren sofort, sind aber wenige Pixel breit. Vorschlag: ein fester Wert
  `water_silt` in der Stimmung, der `body.scatter` und die Sedimentfahne leicht anhebt, ohne
  Animation. Erst Stufe 3, und ich würde ihn nicht vermissen.
- **Schaum:** unverändert, er wird über `irradiance` beleuchtet und folgt dem Fenster.

## 5. Ruhe

**Fest stehen** Geländeform, Normalen, Materialgrenzen, Baumstandorte, Mulden, Uferlinie,
Belichtung, Weißabgleich, der Abpraller als Feld, der Bodennebel im Schatten.

| Bewegung | Tempo |
| --- | --- |
| Lichtfleck | 4 Einheiten/s, in `nah` 15 % der Bildbreite je Sekunde, 5…6 Pixel je Bild |
| Halbschatten der Decke | 1,5…2,5 Einheiten breit, ein Ort braucht rund 0,5 s |
| Aufsteigen des Dampfs | 1…2 s, klingt über 3 s ab, treibt mit 0,03 Einheiten/s |
| Regenschleier | zieht mit dem Fenster, kein eigenes Fallen |
| Trocknen von Fels | über den ganzen Clip, nie als Kante |

Schneller als 20 % der Bildbreite je Sekunde wird der Fleck zum Suchscheinwerfer. Dann
`shower_seconds` erhöhen, nicht die Kante weicher machen.

Zu jedem Zeitpunkt ändern sich in `nah` höchstens 8 % der Pixel durch das Fenster, in `tal` 4 %. Der
Rest des Bilds muss stehen. Das ist die Reserve, aus der die Szene lebt.

**TAAU.** Der Lichtfleck bekommt keine Bewegungsvektoren: Die Fläche ruht, nur ihr Licht ändert
sich, und mit einem Vektor verlöre sie ihr gesammeltes Detail. Gemeldet wird die tatsächliche
Änderung in HDR.a, als Ersatz für `cloud_shade_trust`:

```wgsl
fn light_trust(p: vec3<f32>) -> f32 {
    let now = shower_at(p, sun_lean(), light_info.shower.x, 0.0).r;
    let before = shower_at(p, sun_lean(), light_info.shower.x - light_info.shower.z, 0.0).r;
    // Standbild: shower.z = 0, volle Verlässlichkeit. Kern des Halbschattens: rund 0,06 je Bild.
    return 1.0 - min(10.0 * abs(now - before) * light_info.shower.w, 0.7);
}
```

Der Kumulus-Anteil der alten Funktion bleibt für `shower = 0` stehen. Volle Reaktivität wäre falsch:
Die Kante ist weich, die Klammer des TAAU hält den Fehler klein. Dampf und Schleier ändern sich
langsam und melden nichts.

**Was nachhinken darf.** Direkte Sonne, Schächte und Glitzern dürfen es nicht, sie lesen dieselbe
Karte im selben Bild. Himmelslicht und Abpraller sind räumlich verwischt (Mip 6 und 4), zeitlich
aber exakt. Das verteilte indirekte Licht läuft gar nicht, solange die Sonne steht.

## 6. Schnittstellen

### 6.1 Neue Daten

| Name | Format, Größe | Erzeuger | Leser |
| --- | --- | --- | --- |
| `shower_map` | Rgba16F 1024 × 256, 7 Mips, Gruppe 4 Binding 29 | `fields/light/shower.wgsl`, neue Stufe `fields/shower` in `STAGES`, hängt nur an `shower_length`, `shower_width`, `shower_rain_edge` | alles über `common/shower.wgsl` |
| `LightInfo.shower` | vec4: Weg, Querlage, Weg seit vorigem Bild, Stärke | `shower_uniform` | wie oben |
| `LightInfo.shower_axes` | vec4: `y_ref`, Deckenbasis, frei, frei | ebenda | wie oben |
| `air_scatter.a` | vorhandener Kanal | `air.wgsl` | `apply_air`, nur Bogen |
| `Surface.instance`, Bits 0…7 im Gelände | vorhanden | `material.wgsl` | `light.wgsl` |

Beim Einhängen von Binding 29 sind `light_layout`, `Slot`, `Bank::group` und `light_fields.wgsl`
zusammen zu ändern, dazu `LightUniforms` und `LightInfo`.

### 6.2 Schalter (in `fields/light/mod.rs`)

`shower` (0), `shower_t` (−1 = aus der Zeit), `shower_start` (0 s), `shower_seconds` (30),
`shower_cross` (−3), `shower_length` (18), `shower_width` (36), `shower_rain_edge` (3),
`shower_rain` (1), `shower_wet` (1), `shower_steam` (1), `shower_bow` (0). Stimmung:
`("schauer", &[("shower", 1.0), ("clouds", 0.0), ("cloud_banks", 1.4)])`.

### 6.3 Änderungen je Gewerk

| Gewerk | Datei, Stelle | Änderung |
| --- | --- | --- |
| Licht, Luft, Wolken | `common/clouds.wgsl` `cloud_sun_transmit` | Fenster einmultiplizieren |
| | `common/light.wgsl` `terrain_sky_light`, `terrain_bounce_light`, `scene_ray`, `cloud_mirror` | bedeckter Himmel, Abpraller skalieren, Decke im Spiegel |
| | `fields/light/air.wgsl` `air_at` | Regen, Dampf, `multi` dämpfen |
| | `passes/clouds/march.wgsl` `ground_glow` | skalieren |
| Gelände, Material | `passes/light/light.wgsl` `fs_main` | Nässe hinter dem `debug_view`-Zweig, `s` wird dafür `var` |
| | `passes/terrain/material.wgsl`, Ende `ground_material` | Uferformel nach `common/wet.wgsl`, später `hold` |
| Wasser | `passes/water/water.wgsl` bei `slope2` | Regen als Varianz |
| Vegetation | keine | Nässe kommt aus der Licht-Stufe |
| TAAU | `light.wgsl` `cloud_shade_trust` | durch `light_trust` ergänzen |
| Werkzeuge | `viewer/src/path.rs`, `flicker.rs` | `settle` mit Startzeit, `paths/schauer-{nah,tal,gegen}.json` |

Eine Fahrt mit fester Kamera sind zwei gleiche Stützpunkte bei 0 und 8 s. `shower_start` holt den
Ausschnitt: −15,6 für `nah` und `gegen` (t = 0,52), −3 für `tal` (t = 0,10).

### 6.4 Kosten

Schätzungen aus der Zahl der Texturzugriffe, nicht gemessen. Vor dem Übernehmen mit `rr bench` gegen
`shower = 0` prüfen.

| Posten | wann | geschätzt | für die Hauptlinie |
| --- | --- | --- | --- |
| `shower_map` samt Mips | einmal | unter 1 ms | weglassen |
| Fenster, Himmel, Abpraller, Nässe im Licht-Pass | je Bild | 0,3…0,6 ms | bedeckter Himmel auch für Kumulusschatten brauchbar |
| Regen, Dampf im Luft-Volumen | je Bild | 0,2…0,5 ms | weglassen |
| Decke im Wasserspiegel | je Bild | 0,1 ms | weglassen |
| Kumuli aus | je Bild | spart einen Teil der 1,9 / 5,1 / 3,2 ms (`nah` / `tal` / `diorama`, Marsch mit Hangwolken) | |

Ein `t`-Schritt löst keine Neuberechnung aus. In der Summe erwarte ich, dass die Stimmung nicht
teurer ist als der Standard. Mit `shower = 0` steigt jede Funktion vor dem ersten Zugriff aus. Mehr
als 0,05 ms Unterschied im Standardbild wären ein Fehler.

In `diorama` liegt die Kamera über der Decke. Sie wird dort nicht gezeichnet, gezeigt werden
Schatten, Regen und Licht. Das ist ein Modell-Blick und kein ehrliches Wetterbild, deshalb ist
`diorama` keine Prüfkamera.

## 7. Prüfverfahren

**Clips:** 8 s, 60 Bilder/s, `nah`, `tal`, `gegen`. Ein Betrachter ohne Vorwissen muss danach sagen
können: Es hat geregnet, die Sonne kommt von links (`nah`), das Wetter zieht nach rechts ab. Im
Einzelnen:

- `nah`: Die Wand oben links leuchtet zuerst. Der Fleck hat eine weiche, unregelmäßige Kante und
  folgt dem Relief. Fluss und Wiese hellen im selben Bild auf. Dahinter stehen Dampffetzen, davor
  bleibt es grau.
- `tal`: Ebene, Felsturm und Wand werden nacheinander hell. Der Vordergrund ruht.
- `gegen`: Der Fluss blitzt von hinten nach vorn auf. Dampf leuchtet nur im Licht.

**Standbilder:** t = 0 / 0,25 / 0,5 / 0,75 / 1 nur für `diorama`. In `nah` wären die ersten drei
gleich dunkel (0 %, 0 %, 1 % Sonne). Für die anderen Kameras gilt die Reihe je Ausschnitt: `nah` und
`gegen` bei 0,52 / 0,586 / 0,653 / 0,719 / 0,785, `tal` bei 0,10 / 0,166 / 0,233 / 0,299 / 0,365.
Jedes Bild auch mit `--accumulate 128`.

**Ruhe, vier Prüfungen:**

1. Geometrie und Material: `debug_view=1`, `2` und `5` bei `shower_t=0` und `1`, gleiche `--time`.
   Die PNGs müssen byte-gleich sein. Wasser, Wolken, TAAU und Belichtung sind mit `debug_view` schon
   aus.
2. Wiederholbarkeit: zwei Prozesse, `shower_t=0.4`, byte-gleich. Dazu Standbild gegen das
   entsprechende Bild einer Fahrt mit `--accumulate 32`. Mittlerer Unterschied unter 0,5 von 255.
3. Ruhemaß: `rr flicker` bekommt eine Zeile `ruhe`: Klassen `rock` und `terrain`, Pixel mit |W(t) −
   W(t − dt)| < 0,002. Dort darf `flimmern` (Referenz 32) höchstens 0,1 Stufen über demselben Pfad
   mit `shower = 0` liegen. Gemessen auf drei Abschnitten von je 0,3 s.
4. Anteil bewegter Fläche: Pixel ohne Wasser und Laub, die sich je Bild um mehr als eine Stufe
   ändern, höchstens 12 % in jedem Bild (Vorprüfung: 8 % allein durch das Fenster).

**Gegenprobe zum Modell:** ein Rust-Test, der W längs einer Zeile numerisch über `t` integriert und
mit dem g-Kanal vergleicht.

## 8. Stufenplan, Risiko, Urteil

**Stufe 1, ein halber Tag.** `shower_map` mit allen vier Kanälen, `shower_t`, Fenster in
`cloud_sun_transmit`, bedeckter Himmel, Abpraller-Skalierung, einfache Nässe in `light.wgsl` (zwei
Klassen), `light_trust`, drei Pfade. Sichtbar ist damit schon der ganze Vorgang: graue nasse
Landschaft, wanderndes Licht, in `gegen` das Aufblitzen des Flusses. Wer nur eine Stufe baut, baut
diese.

**Stufe 2.** Dampf und Regenschleier im Luft-Volumen, Decke im Spiegel und im Himmelsstreifen, Regen
als Wellenvarianz, Nässe je Vegetationsklasse, Zeile `ruhe` in `rr flicker`.

**Stufe 3, jeder Punkt einzeln und nur nach einem Bildvergleich.** `hold` mit Rinnsalen und
fleckigem Trocknen, Pfützen, Regenbogen in `nah`, Trübung.

**Größtes Risiko: Es sieht aus wie ein Suchscheinwerfer.** Ein heller Fleck, der im Zeitraffer über
eine flach graue Insel fährt, ist ein Theatereffekt. Dagegen stehen die unregelmäßige Kante mit
echtem Dichteverlauf, die Lücken der nachfolgenden Decke, ein Schatten mit Form (Himmelssicht
`open`, nasse Kontraste, Bodennebel) und das Tempo. Prüfen lässt es sich nach Stufe 1 am Clip `nah`.
Hält der Schatten allein als Bild nicht (Standbild t = 0,45), hilft kein Effekt aus Stufe 2. Dann
zuerst am bedeckten Licht arbeiten.

Das zweite Risiko ist die Erwartung. Der Auftraggeber wünscht sich Glitzern, und die beiden
Prüfkameras können es nicht zeigen. Das sollte vor dem ersten Clip ausgesprochen sein.

**Der stärkste Moment** ist `gegen` bei t ≈ 0,61. Das Licht fällt gerade über den Grat, die
Flussschleife liegt als silbernes Band halb im Licht und halb im Regengrau, an der Schattenkante
leuchtet der Dampf, der Vordergrund ist noch dunkel und nass. Alles, was der Auftrag nennt, reagiert
dort auf dieselbe Kante. Müsste es eine der beiden vorgegebenen Kameras sein, nähme ich `nah` zum
selben Zeitpunkt: Wand, linke Hänge und Schleife im Licht, rechts die Aue im Schatten und das Meer
hinter Regen.

## Quellen

Auf der Seite selbst nachgelesen habe ich die Stellen aus [1] (Penn State), [3], [4], [6], [8] und
dem zweiten Beleg in [7]. Mol u. a. in [1], [2], [5] und die Atlas-Formel in [7] kenne ich nur aus
Suchauszügen und Zitaten.

1. Taylors Hypothese, Penn State EME 810: <https://courses.ems.psu.edu/eme810/node/583>. Einordnung
   für Wolkenschatten: Mol u. a. 2022, <https://arxiv.org/pdf/2209.10284>
2. Kasten, Czeplak 1980, Solar Energy 24(2), 177-189:
   <https://doi.org/10.1016/0038-092X(80)90391-6>. Prüfung an Messreihen:
   <https://library.csbe-scgab.ca/docs/meetings/2017/CSBE17057.pdf>. Den Exponenten 3,4 habe ich
   nicht am Original geprüft.
3. CIE, bedeckter Himmel: <https://cie.co.at/eilvterm/17-29-111>. Die Faktoren 7π/9, 0,396 und die
   lineare Näherung sind daraus selbst hergeleitet.
4. Lagarde, Water drop 3b:
   <https://seblagarde.wordpress.com/2013/04/14/water-drop-3b-physically-based-wet-surfaces/>,
   Theorie in 3a:
   <https://seblagarde.wordpress.com/2013/03/19/water-drop-3a-physically-based-wet-surfaces/>,
   Pfützen in 2b:
   <https://seblagarde.wordpress.com/2013/01/03/water-drop-2b-dynamic-rain-and-its-effects/>
5. Jensen, Legakis, Dorsey 1999, Rendering of Wet Materials:
   <https://graphics.stanford.edu/~henrik/papers/egwr99/>
6. Atmospheric Optics, Kegel des Hauptbogens: <https://atoptics.co.uk/blog/primary-rainbow-cone/>.
   Fallstreifen und Windscherung: <https://atoptics.co.uk/blog/virga-fallstreaks/>
7. Atlas 1953, Optical Extinction by Rainfall, zitiert in:
   <https://apps.dtic.mil/sti/pdfs/ADA132659.pdf>. Mit 5 % Kontrastschwelle heißt sie σ =
   0,26·R^0,63 je km, mit 2 % wären es 0,34. Beides liegt in den Spannen 0,15…0,38 und 0,55…0,70,
   die eine neuere Messreihe für Atlas und Miers nennt:
   <https://scielo.org.mx/j/atm/a/PgTvDyPxczk3vbRSX37fkSq/?lang=en>
8. Vapor plumes in a tropical wet forest, HESS 25, 619 (2021):
   <https://hess.copernicus.org/articles/25/619/2021/>
