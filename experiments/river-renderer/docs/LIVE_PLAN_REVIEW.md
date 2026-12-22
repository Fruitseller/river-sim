Gegenlesen von `LIVE_PLAN.md` @ `50986859`, gelesen gegen `402d6786` und `t3/sim-bridge` @ `c941bb66`, 2026-12-22; nichts gebaut, nichts gemessen

# Gegenlesen LIVE_PLAN.md (`50986859`)

Gelesen gegen `origin/t3/rust-landscape-renderer` (`402d6786`). `origin/t3/sim-bridge` (`c941bb66`) setzt Teile des Plans schon um und floss mit ein. Ich habe nichts gebaut und nichts gemessen.

**[B]** = am Code belegt oder aus ihm gerechnet, **[V]** = Vermutung. Kürzel wie im Plan, `P:` = Zeile im Plan, `sh/` = `experiments/river-renderer/shaders/`.

## Die fünf schwersten Einwände

### 1. `V` sitzt an der falschen Stelle: In `surface.wgsl` addiert, bricht es Schatten, Backen und Meer

Der Plan will `V` in `surface.wgsl` addieren und hält vier Ausnahmegruppen fest (P:319–328). Das reicht nicht:

- **Falsche Schatten [B].**
  - `sun_h` speichert absolute Schattenhöhen in Welt-Y und entsteht nur bei neuem Gelände (`R/fields/light/mod.rs:124`, `sh/fields/light/sun.wgsl:66–70`). Verglichen wird mit der aktuellen Punkthöhe (`sh/common/light.wgsl:89–107`).
  - Eine ebene Fläche, die um mehr als rund 0,04 sinkt, liegt damit unter der Schattenhöhe ihres eigenen Nachbartexels und wird schwarz. Rechnung: Texel 0,039 × tan 26° + 0,02 Vorhalt.
  - Anhang A nennt nach 4 Takten bei 60 J./s 23 % der Kacheln mit einer Zelle über 0,05. Erosion senkt, also trifft es genau diesen Fall. Gehobenes Gelände wirft umgekehrt keinen Schatten.
- **`V` wird mitgebacken [B].**
  - Die Erzeuger lesen dieselbe Funktion: `bake.wgsl:84–85,168`, `top.wgsl:26`, `boulders.wgsl:68`, `shelter.wgsl:33`, `bounce.wgsl:35`.
  - Relief-Fenster backen bei Kamerafahrt nur neue Streifen (`R/fields/relief/mod.rs:6–9`). Alte Streifen tragen dann Normalen ohne `V`, neue mit. Das gibt Nähte.
  - `surface_top` enthält `V` nach einem Backen und bekäme es beim Lesen noch einmal.
- **Das Meer verliert seine Eigenschaft [B].**
  - „Wasserspiegel um dasselbe `V` heben" (P:326) hebt auch Meer und Seen, sobald sich ihr Grund ändert (Delta, Brandung).
  - Was Meer ist, entscheidet der Shader am Abstand zum Meeresspiegel: `water.wgsl:664` (0,03 bis 0,12) und `sim.wgsl:48` (0,02 bis 0,06).
- **Schichten wandern [B].** Bänke und Scans hängen an der Welthöhe (`terrain.wgsl:166`, `geology.wgsl:259`), das Relief darunter nicht. Mit `V` rutschen sie gegeneinander.
- **CPU-Kopien der Höhe fehlen im Plan [B].**
  - Es sind Gelände-LOD samt Ausblenden mit festem Rand 0,8 (`R/passes/terrain/mod.rs:41,91–96`), `Relief::ground` (`relief/mod.rs:448`) und `TreeShadow::heights` (`tree_shadow.rs:76`).
  - „Anheben" hebt in der Pinselmitte 0,006 × 24 = 0,144 Einheiten je Bild bei 60 Hz. Der Rand von 0,8 ist nach rund 0,1 s aufgebraucht, danach können Blätter am Bildrand fehlen.
- **TAA [B].** Das Gelände schreibt „ruhend" in den Bewegungspuffer (`gbuffer_write.wgsl:25–28`, `terrain.wgsl:243`). Bleibt der Verlauf erhalten und `V` bewegt die Fläche, zieht der Pinsel Geister.

**Gegenvorschlag:** `V` nur am Ausgang der Geometrie addieren (Gelände, Pflanzen, Blöcke).
- Alles Gebackene fragt man im Bezugsraum von A ab, also mit `p.y − V`. `surface.wgsl` bleibt unverändert, Erzeuger sehen `V` nie.
- Wasser bekommt eine eigene Differenz aus dem Seespiegel, am Meer 0.
- Dazu `world_prev` mit dem `V` des Vorbilds und LOD-Schranken je Takt.

Auch dann bleibt offen, was der Plan selbst nennt: Flüsse, die ihr Bett verlegen.

### 2. M2 kann ohne M3 nicht bestehen, und M1 friert je Stand sekundenlang ein

- **M2 [B].**
  - Die Abnahme verlangt „kein Bild > 100 ms". Relief, Pflanzen und Wasser kommen aber erst in M3 in den zweiten Satz.
  - Mit den Zahlen des Plans bleiben in M2 je Stand 53 ms Relief, 7 ms Pflanzen und 1,8 s Wassereinlauf. Die Kachelliste liegt fest in `Sim::new` (`R/passes/water/sim.rs:63–92`), ein neuer Stand braucht also eine neue Simulation samt Einlauf.
- **M1 [B].**
  - „Der Renderer baut die Pässe neu wie bei `R`" funktioniert nicht. `R` behält Szene und Feldspeicher, `register` kehrt früh zurück (`R/fields/water.rs:35`, `aue.rs:23`, `wind.rs:177`).
  - Nötig ist ein neuer `Renderer`. Alle Pipelines entstehen neu, ein Pipeline-Cache fehlt im Code. Danach rechnet `world_dirty` alles in einem Bild.
  - Das sind über 2 s GPU am Stück je Stand, und während des Tauschs liegen zwei Renderer im Speicher.

**Gegenvorschlag:**
- Den Rückfall aus § 3.6 (Wasser nur analytisch im Zeitraffer) nach M1 ziehen. `water_sim=0` gibt es schon.
- M2 und M3 anders schneiden: M2 bringt Tausch und Scheiben für alle Weltfelder, aber mit hartem Wechsel. M3 bringt Überblenden, Wasser-Warmstart und Übergänge der Flüsse.

### 3. Das Budget geht nicht auf, auch nicht mit den Zahlen des Plans

- **Synthese: 63 Bilder statt 37 [B, aus `synth.rs` nachgerechnet].**
  - Ein Dispatch bei 4096² hat 16,8 Mio. Texel. Zwei davon überschreiten 24 Mio., also passt nur einer je Bild (`synth.rs:284–294`). Diese Stufe allein hat 42 solche Dispatches.
  - Insgesamt sind es rund 1.170 Mio. Texelschritte, nicht 870. Mit 24 Bildern Kopieren und dem Rest komme ich auf rund 100 statt 77 Bilder, bei 25 ms etwa 2,5 s.
- **Alter des Details [B].**
  - CPU und GPU laufen für denselben Stand nacheinander. Mit 2 s CPU, 2 s GPU und 0,5 s Blende ist er beim vollen Zeigen 4,5 s alt und altert bis zur nächsten Übernahme weiter. Die Grenze von 4 s in M3 ist damit schon rechnerisch verfehlt.
  - A wird erst nach der Blende frei, sie verlängert also auch die Periode.
- **Licht fehlt in der Summe [B].**
  - Indirektes Licht kostet laut README 7 ms je Bild bei `light_budget=4` oder 29 ms am Stück (`README.md:241`). Der Plan gibt ihm „was übrig bleibt". Im Dauerlauf ist das nichts.
  - `sun_h`, Nebelbecken und Wolkenbank rechnen je in einem Bild (`light/mod.rs:118–130`) und stehen ohne Zahl da.
- **Überblenden kostet [V].** Im Blendfenster liest jeder Pixel zwei Sätze Relief, Höhe und Wasser. Der Plan nennt dafür keine Kosten.
- **Speicher [B, aus Formaten gerechnet, nicht gemessen].** Die 468 MiB sind nur der Zuwachs für einen Teil. Schon heute liegen etwa:

| Posten | MiB |
| --- | ---: |
| Arbeitstexturen der Synthese | 1.320 |
| Relief samt Fenstern | 700 |
| Wassersimulation (Texturen) | 380 |
| `sun_h` | 340 |
| Kronenfeld | über 128 |

Mit den Feldern des Plans sind das über 3 GiB vor dem zweiten Satz. `channel_res 2048` allein rettet einen 8-GB-Mac nicht.

**Gegenvorschlag:** eine Zeitrafferstufe mit 2048² für Höhe und Gerinne.
- Sie spart rund 60 % der Synthese und drei Viertel der Rasterfläche im Gerinne.
- Bei Pause und Strichende folgt die volle Stufe.
- Der Plan nennt 2048 nur als Speicher-Notnagel.

### 4. Ob das Detail pumpt, ist ungeprüft, und die einfachere Bauform fehlt

- **Es gibt Messungen im Repo, die der Plan nicht nennt [B].**
  - `docs/look/d-amplify/README.md:141–170` misst für Godots Verfeinerung die Antwort je Takt. Das Detail änderte sich um das 1,0- bis 2,6-Fache der Sim-Höhe, das Flimmern war nicht schlechter als vorher. Die Werkzeuge liegen bereit (`scripts/look/flimmern.py`).
  - Das spricht gegen starkes Pumpen, gilt aber nicht ohne Weiteres für die Rust-Synthese.
- **Diese hat mehr harte Schalter [B].**
  - Einzugsgebiete ab 48 Zellen (`synth.rs:458–529`), ein See-Schwellwert (`:434`) und der Start mit `sim_area` (`synth.wgsl:147`).
  - Laut Anhang A ändert sich der Abfluss nach 4 Takten in rund 31 % der Kacheln merklich.
- **Folge [V]:** Rinnen können zwischen zwei Ständen umspringen. Eine Blende von 0,5 s alle 2 bis 4 s läse sich dann als Atmen.

**Gegenvorschlag:** Das Detail als Abweichung fortführen.
- `cs_refine` tut das schon zwischen Stufen: „Verfeinert wird die ABWEICHUNG, die Sim-Fläche kommt frisch" (`synth.wgsl:152–177`). Zwischen Ständen ginge dasselbe: `h = base_neu + (h_A − base_A)`, dann ein Block statt aller, dazu leichtes Vergessen.
- Das kostet grob ein Sechstel und bleibt örtlich stabil **[V, ungetestet]**. Das Ergebnis hängt dann vom Weg ab, der Test „A → B gleich frisch gebaut" (P:708) gälte nur nach Pause.

**Vor jedem Umbau:** zwei bis fünf Exporte derselben Welt im Abstand von 60 bis 240 Jahren durch die heutige Synthese schicken und Δ(Detail) gegen Δ(Sim) messen. Der Versuch steht im Plan nur in der Risikotabelle und gehört in M0.

### 5. „Pinsel im nächsten Bild sichtbar" widerspricht dem Sim-Thread

- **Das Threadmodell hält [B].** `WorldSession` verlangt einen Besitzer-Thread, nicht einen bestimmten (`WorldSession.swift:27–28`). Thread-gebundenen Zustand oder `MainActor` habe ich nicht gefunden. Die synchronen Einstiege genügen.
- **Für den Pinsel wird genau dieser Thread zum Engpass [B].**
  - § 4.1 lässt im Strich alle 0,15 s Abfluss (35 ms) und Frame (31–37 ms) rechnen. Rund 45 % der Zeit kommen also keine Höhen.
  - Godot misst dieselbe Summe als „das Stocken unter dem Pinsel" (`Main.gd:2028–2033`) und verteilt sie deshalb auf zwei Bilder.
  - Beginnt der Strich im Zeitraffer, wartet er laut Plan bis zu rund 94 ms.
- **Der Strich endet nicht scharf [B].** Schatten, Material und Bäume folgen erst mit Stand B, also nach mehreren Sekunden. Godots Verfeinerung hat dafür einen eigenen Takt von 0,2 s (`Main.gd:366`).

**Gegenvorschlag:**
- Im Strich keinen Frame rechnen, Abfluss seltener oder erst am Ende. `sim-bridge` lässt den Frame schon weg.
- Anheben, Absenken und Einebnen im Renderer sofort vorhersagen. Das Profil (1 − d²)² braucht die Kuppel ohnehin. Das Sim-Paket ersetzt die Vorhersage.
- Für den Pinselkreis einen eigenen Kachelweg vorsehen. Dort lohnt er sich, auch nach dem Plan.

## Kleinere Punkte

**Threads und Fehler**
- **Beenden fehlt in § 1.5 [B].** `rsb_create` und `generate` haben keinen Abbruch. Wer beim Start schließt, wartet die ganze Erzeugung ab (VM 18–25 s), so steht es auch in `sim-bridge` (`engine.rs:41–43`). Besser: Ohne offenes Speichern den Prozess ohne Warten beenden.
- **Swift-Trap:** Die Einschätzung stimmt. Autosave steht aber in keinem Meilenstein, es gehört in M5.
- **Rust-Threads auf macOS [V]:** In `SimCore` gibt es kein `autoreleasepool` **[B]**. `BackgroundJob` läuft auf einer Dispatch-Queue, ein eigener Thread hat keinen Pool, der je Aufruf leert. Speichern mit 108 MB könnte sich aufstauen. Jeden ABI-Aufruf einklammern und den Speichertest auch auf dem Mac fahren.
- **Kernlast:** Die Sim belegt über `concurrentPerform` alle Kerne, Gerinne und Aue nehmen `available_parallelism` (`raster.rs:116`, `floodplain/mod.rs:341`). M0 muss unter laufender Sim messen.

**Datenvertrag**
- Die Tabelle Feld → Quelle stimmt. Ich habe keinen Leser gefunden, der fehlt, und kein Godot-Feld, das fälschlich als Sim-Feld geführt wird.
- `flowWeight`: `sim-bridge` rechnet es auf einer Kopie der ganzen Welt nach (`nextFlowWeight`). Das ist teurer als im Plan gedacht und ungemessen.
- `.settled` umgeht neben der Wasserblende auch den 1-Hz-Deckel der Bänder (`RenderState.swift:225–229`). Der G-Kanal des Wassers wird in der Synthese hart bei 90 geschnitten (`synth.rs:434`). Ohne Glättung können Seeufer zwischen Ständen umschalten **[V]**.

**Funktionsparität:** Die Liste ist nicht vollständig. Es fehlen (alles **[B]**, `Main.gd`):
1. Animationszeit läuft im Zeitraffer mit Faktor 2,5, sonst 0,7 (Z. 1918).
2. Sperren im Zeitsprung: kein zweiter Sprung, kein Speichern, kein Laden (Z. 1665, 1699, 1719). In `sim-bridge` addieren sich Sprünge.
3. „Neue Insel" pausiert den Zeitraffer nicht (Z. 2224–2227). `sim-bridge` setzt das Tempo auf 0.
4. Nach dem Laden steht dort „geladene Welt", und die nächste Insel folgt aus dem alten Sitzungs-Seed (Z. 1659, 1688).
5. Startzustand: Pause, letztes Tempo 30, Abstand 1,35 × Weltbreite, Gier 0,7, Neigung 0,85 (Z. 401–402, 437, 448, 638).
6. Das Kameraziel bleibt beim Schwenk in 92 % der halben Welt (Z. 2090–2093). Presets drehen über den kürzeren Bogen (Z. 1447).
7. Warnung vor ungültigen Höhen, Magenta in der Δ-Karte (Z. 2128, `TerrainDiagnostics.swift:150`).
8. Aufwachen aus dem Leerlauf durch UI-Klicks, Größen- und Fokuswechsel (Z. 2603–2630).
9. Vom Alter abhängige Darstellung (`detail_strength`, `sim_year`, Z. 2220–2221). Der Rust-Renderer kennt das Jahr nur in der Aue. Hier entscheidet der Eigner.
10. Der Sprung zeigt jedes 2.000-Jahre-Stück (Z. 1679). § 3 sagt nicht, was der Renderer dabei zeigt; `V` taugt für solche Abstände nicht.

**Meilensteine und Stand**
- **M1 ist nicht der kleinste Schnitt.** Die beiden Hälften lassen sich trennen: Brücke und Sim-Thread headless (in `sim-bridge` weitgehend da) und eine aufgezeichnete Folge von Ständen durch den Renderer. Diese Folge braucht § 8.2 ohnehin, sie gehört an den Anfang.
- **Überholt [B]:**
  - `past` wird auf `sim-bridge` nur noch einmal gerechnet (`3a4a06cc`).
  - § 6.3 passt nicht zu `release.yml`, `package-macos.sh` und `RELEASE.md` auf dem Renderer-Branch.
  - Offene Frage 2 ist beantwortet: Es soll kein Entwicklerkonto geben (`RELEASE.md`, § Öffnen ohne Notarisierung).
  - ABI und Feldzugriff heißen auf `sim-bridge` anders als in § 1.4 und § 2.6.
- **Fehlende Risiken:** Schatten unter `V`, Detail-Stabilität der Synthese, Blendkosten, Speicher der heutigen Fassung, Bildgröße. Die Messungen im README liefen bei 3456 × 2104, der große Referenzschirm hat 6016 × 3260 und damit 2,7-mal so viele Pixel.

## Urteil: so bauen mit Änderungen

Prozessmodell, eigener Sim-Thread, C-ABI, Datenvertrag und „Stände anfordern statt schicken" tragen. § 3 und die Reihenfolge in § 7 sollten so nicht in die Umsetzung. Vor dem Umbau der Pässe:

1. **M0 erweitern:** Detail-Stabilität an einer Folge von Exporten, `V`-Versuch mit Schatten, CPU-Zeiten unter Sim-Last, tatsächlicher GPU-Speicher.
2. **`V` nur am Geometrie-Ausgang**, Gebackenes im Bezugsraum von A, eigene Differenz fürs Wasser.
3. **Zeitrafferstufe 2048²** und Budget neu rechnen, mit Licht und Blende.
4. **Fortgeführte Abweichung** gegen „neu rechnen und blenden" testen, bevor der zweite Satz quer durch alle Pässe gebaut wird. Trägt sie, wird der zweite Satz kleiner.
5. **M2 und M3 neu schneiden**, analytisches Wasser schon in M1, Pinsel mit örtlicher Vorhersage.

Fällt der Versuch zu Punkt 2 oder 4 schlecht aus, ist § 3 neu zu entwerfen. Brücke, Sim-Thread, Bedienung und Release sind davon unabhängig und können weiterlaufen.
