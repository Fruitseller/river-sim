# Wasser als Geometrie: Mündungen, Deltas, Altarme (Issue #34)

Messprotokoll zum Abschluss des Geometrie-Umbaus (#31 Ribbons, #32 Seeufer, #34
Mündungen/Deltas/Altarme + Ablösung des Raster-Stempels), gemessen am früheren
Godot-Client auf `n = 832`, `world = 130`. Dass Band und Raster ohne Spalt und
ohne doppeltes Wasser übergeben, prüft `WaterRendererTests`
(`testBuiltBandsAndRasterHandOverWithoutGapOrDoubleWater`,
`testProductionWorldRibbonsHoldGeometryAndHandover`).

Im Spiel zeichnet `crates/scene/src/channel` alles Wasser; Band und Raster bestimmen nur noch
das Feld `water` und die Masken.

---

## A. Was die Sim an einer Mündung wirklich baut

Vor dem ersten Codezeilen-Schreiben gemessen (Ausgangsfrage: „woran erkennt man
ein Delta?"). Profil der Wassersäule entlang der Empfänger-Kette ab der
Uferlinie, an den 14 größten Mündungen, Seed 1337, Jahr 20.000:

| Mündung (i,j) | Einzugsgebiet (Zellen) | Wassersäule ab Ufer (16 Zellen) |
|---|---|---|
| (305,813) | 96.890 | 0.005 0.000 0.005 0.008 0.007 0.013 … 0.069 |
| (264,669) | 82.837 | 0.003 0.003 0.002 0.001 … 0.009 |
| (271,649) | 81.560 | 0.017 0.018 0.014 0.011 … 0.018 |
| (340,615) | 65.630 | **0.049** 0.046 0.044 0.038 … 0.023 |
| (354,595) | 65.416 | **0.037** 0.039 0.044 0.048 … 0.048 |
| (468,582) | 63.990 | **0.026** 0.023 0.023 0.015 … 0.022 |

Zwei Befunde, die den Entwurf bestimmt haben:

1. **Es gibt keine scharfe geologische Delta-Front.** Die Wassersäule steigt
   entweder langsam über viele Zellen (flacher Ablagerungskörper) oder liegt
   sofort bei 0.03–0.05 (Steilufer). Eine Schwelle „Delta = Tiefe < x" wäre
   also willkürlich gewesen — sie hätte auf jeder flachen Bucht ausgelöst.
   Kontrollgruppe (12 zufällige Küstenpunkte OHNE Fluss): im Mittel 48 Zellen
   unter 0.02 Wassersäule, also genauso flach wie an Mündungen.
2. **Es gibt eine scharfe RENDER-Grenze.** Das Raster-Wasserfeld malt eine
   Fläche erst ab `rawWet` = 0.03 Wassersäule als See (seichteres Ponding
   bleibt bewusst trocken, sonst „zu viele Seen"). Genau davor liegt eine Zone,
   die bisher **niemand** gemalt hat — der Saum zwischen Uferlinie und offenem
   Wasser.

Daraus die Leitregel von #34: **die Geometrie malt genau diese Zone, und hört
auf, wo das Raster übernimmt.** `WaterRender.deltaFrontDepth` IST deshalb
`WaterRender.lakeRawWetDepth` und keine zweite Kalibrierung daneben. Kein Spalt
(dazwischen liegt nichts Ungemaltes), kein doppeltes Wasser (übereinander liegt
nichts doppelt Gemaltes).

Das Meer folgt einer eigenen Regel: es ist keine Feld-Fläche, sondern eine
eigene Wasser-EBENE über der ganzen Karte, die ab der ersten Zelle unter `sea`
deckt. Dort gibt es nichts zu überbrücken — das Band blendet nach der STRECKE
aus (`mouthOverlapCells` = 2 Zellen), gerade genug, um den Diskretisierungs-
Versatz zwischen zell-gerundeter Zentrumslinie und per-Pixel-Uferkontur zu
schließen.

## C. Drei Fehlerbilder, die erst der A/B-Screenshot gezeigt hat

Keines davon stand in einer Kennzahl:

1. **Dunkle Altarm-Haken auf der Seefläche.** Ein Altarm unter einem späteren See
   wurde vom Band UND vom See-Kanal gemalt. Fix: die See-Übergabe
   (`lakeHandoverFade`) gilt auch für Altarme.
2. **Schwebende Platte vor jeder Meeres-Mündung.** Das Band lag über der
   Meeres-Ebene, und der Korridor-Halo stempelte den Ufer-Saum auf den
   Meeresgrund. Fix damals: das Band lag am Meer knapp unter dem Spiegel, heute
   genau darauf (`openWaterSurface`). Der Korridor stempelt nicht unter die
   Meeresoberfläche.
3. **Drei helle Strahlen statt eines Fächers.** Fix: Mindest-Armbreite,
   Deckkraft 0.55 → 0.35, Längen-Deckel 14 → 10 Zellen.

## D. Was BEWUSST Raster bleibt

| Anteil | Pfad | Begründung |
|---|---|---|
| Mäander-Hauptläufe, Deltas, Altarme | **Geometrie** | Persistente Entitäten mit Zentrumslinie; Breite ∝ √Abfluss statt Zell-Quantisierung |
| Dendritische Zubringer unter der Mäander-Schwelle (Stream-Map × MFD) | **Raster** | Sie haben keine Zentrumslinien-Entität, aus der ein Band entstehen könnte — und sie tragen den größten Teil der Talzeichnung. Ein Band je Rinnsal wäre die alte „zu viele Flüsse"-Optik in teuer. |
| Braid-Sprenkel (Nebenarme aus dem MFD-Netz) | **Raster** | Dasselbe Argument; Braiding ist eine FLÄCHEN-Eigenschaft (Bänke/Arme), keine Linie |
| Seen und Meer | **Raster + Shader** | Die Uferlinie entsteht seit #32 PRO PIXEL aus der Wassersäule — feiner, als eine Kontur-Triangulierung es könnte |
| Nass-Saum (`shore`) um alles | **Raster** | Er ist ein LAND-Effekt auf der Terrain-Farbe, keine Wasserfläche |

Was **abgelöst** ist: der Zentrumslinien-Stempel (malte den Lauf ins Wasserfeld;
trägt jetzt nur noch Saum-Intensität als Nass-Halo unter dem Band) und das
Altarm-Overlay im See-Kanal.

## H. Raster-Läufe ohne Kästen (Issue #174)

Messung am 18.10.2026 auf dem M4 Max, 16 CPU-Kerne, macOS 26.7,
Release / Swift-5-Sprachmodus. Ausgangsstand ist `ea85a7c`, übernommener
Entwurf `9acb962`. Der Cherry-Pick auf den neueren Delta-Stand war konfliktfrei.

### Befund und Verfahren

Die auffälligen dunklen Rechtecke auf den Ebenen tragen den Raster-Fluss-Kanal.
Die alte Verbreiterung las vier Nachbarn in zwei Pässen. Auf einer geraden
D8-/MFD-Linie entstehen so Streifen mit konstanter Breite, stumpfen Köpfen
und Achs- bzw. 45°-Kanten. Echte Seen und Altarme müssen sichtbar bleiben;
dunkles Wasser allein ist kein Kriterium zum Entfernen einer Fläche.

`RiverWidening` stempelt stattdessen runde Querschnitte. Ihr Radius wächst mit
der Intensität. Die ersten sechs kräftigen Zellen am Laufkopf verjüngen ihn;
statisches Gitterrauschen verändert Breite und Lage. Bei vielen benachbarten
kräftigen Zellen sinkt die Verbreiterung, damit ein Bündel nicht noch über
seinen äußersten Strang hinaus zur Fläche wächst. Die ursprüngliche Linie
bleibt erhalten. Unterhalb der Verbreiterungsschwelle entsteht keine neue
Breite. Alle Werte stehen in `WaterRender.widen*`.

Die Bank-Schranke bleibt symmetrisch und fest bei 0,004 Sim-Höhen Abstand
zwischen Zielbett und Quell-Wasserspiegel. Der übernommene Entwurf
multiplizierte diese Toleranz mit dem Abstand. Das ließ niedrige Bänke und
Zellen unter Geländestufen nass werden. Der neue Wächter
`testWideningKeepsLowBanksAndSteepDropsDry` prüft beide Vorzeichen mit 0,006
Höhenunterschied; der unveränderte Entwurf malt dabei 388 verbotene Zellen.
Mit der festen Schranke sind es 0.

Die Verbreiterung schreibt sequenziell per Maximum. Es gibt keine konkurrierenden
Stempel und keine Abhängigkeit von der Thread-Zahl. Die Sim-Physik und die
See-Übergabe `lakeRawWetDepth` bleiben unverändert.

### Kalibrierung und verworfene Varianten

| Größe | Wert | Wirkung |
|---|---:|---|
| Intensitäts-Stützstellen | 0,55 / 0,8 | Bäche unter der ersten bleiben unverbreitert |
| Kernradius an erster / zweiter Stützstelle / bei Intensität 1 | 1 / 1,1 / 1,35 Zellen | stetige Breitenhierarchie oberhalb der Schwelle |
| Schulter | 1 Zelle | Intensität fällt außerhalb des Kerns auf 0 |
| Radius-Schwankung / Rausch-Gitterabstand | ±40 % / 12 Zellen | variable Breite ohne zeitliches Rauschen |
| Mittelpunktversatz | 2,4 Grundradien × Rauschen | lockert die zellgerade Kontur |
| Kopf-Verjüngung | 0,35 → 1 über 6 kräftige Vorgänger | schmaler Beginn; die Originallinie bleibt |
| Dichte-Fenster / Rampe / kleinster Faktor | 7×7 / 0,2…0,5 / 0,55 | weniger zusätzliches Wasser in dichten Bündeln |
| Intensitätsverlust je Zelle / Bank-Toleranz | 0,09 / 0,004 | lesbare Ufer; feste Höhen-Schranke |

Verworfen sind die alte Diamant-Dilatation und die mit dem Abstand wachsende
Bank-Toleranz aus dem Entwurf. Die Radien, Schulter und Formvariation des
Entwurfs bleiben nach dem Bildvergleich erhalten. Der Kommentar über eine
angeblich gemessene Simplex-Variante wurde entfernt: im übernommenen Stand
lag dazu kein reproduzierbares Vergleichsprotokoll vor.

### Kosten

`testRectWaterCostDiagnostic` erzeugt je Seed frisch eine Produktionswelt:
`n = 720`, `world = 112,4789`, Produktions-Einlauf 3000 Jahre, danach
20 × 1000 Jahre. Keine Wiederverwendung alter `/tmp`-Snapshots. Bänder einmal
bauen, beide Renderer aufwärmen, dann 40 Paare mit wechselnder Reihenfolge
AB/BA. Gemessen wird jeder einzelne vollständige `bytes`-Aufruf einschließlich
Blur, EWMA, Quantisierung, Komponenten und Bank-Schranke; `blend = 1`,
Geometrie-Modus. Die Headless-Welt zeigt den Zustand nach dem letzten Schritt,
ohne den zusätzlichen manuellen Abfluss-/Seespiegel-Neuaufbau der Screenshot-Bühne.
Während dieser Messung liefen keine eigenen Screenshot-, Build- oder Suite-Prozesse.

| Seed | Diamant, Median ms | Scheibe, Median ms | Mehrkosten ms | Anteil der Mehrkosten an 33,3 ms |
|---|---:|---:|---:|---:|
| 1337 | 11,18 | 12,55 | +1,37 | 4,1 % |
| 42 | 8,40 | 8,94 | +0,54 | 1,6 % |
| 20 | 8,67 | 9,68 | +1,01 | 3,0 % |

Das ist eine Mehrlast, keine Optimierung. Die Tabelle ist auch keine
Bildraten-Messung: die Wasser-Aufbereitung läuft im Zeitraffer im Hintergrund
und die Overlays wurden damals gedrosselt. Der vollständige Frame mit GPU und Upload
wurde hier nicht vermessen.

Reproduktion in einem Checkout von `9b200936` (`SimCore/Tests/SimCoreTests/RectWater.swift` braucht
die dort noch vorhandene alte Verbreiterung):

```sh
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testRectWaterCostDiagnostic
RS_MEASURE=1 swift test -c release --package-path SimCore \
    --filter testRectWaterDiagnostic
```

Den alten Arm (`WaterFieldRenderer.legacyWiden`, `RS_WIDEN_DIAMOND=1`) gibt es
seitdem nicht mehr.

### Formmessung und Grenzen

`testRectWaterDiagnostic` liest die tatsächlichen Renderer-Bytes durch die
Fluss- und See-Fenster des Shaders, ab Maskenwert 0,5, außerhalb der Banddeckung
von 0,3. Komponenten sind über vier Nachbarn verbunden. Ein Kasten ist hier
rein geometrisch definiert: mindestens 30 Zellen, Füllgrad des kleinsten
Rechtecks im 5°-Raster mindestens 0,75, Streckung mindestens 2. Eine Komponente
mit überwiegend gerader Kante hat mindestens 20 Zellen und mindestens 50 %
ihrer Randkanten in achsparallelen Läufen von mindestens sechs Zellen.

| Seed | Kasten-Komponenten / Zellen alt → neu | Komponenten / Zellen mit überwiegend gerader Kante alt → neu |
|---|---|---|
| 1337 | 1 / 70 → 1 / 30 | 4 / 226 → 1 / 26 |
| 42 | 1 / 67 → 0 / 0 | 3 / 121 → 2 / 54 |
| 20 | 0 / 0 → 0 / 0 | 0 / 0 → 0 / 0 |

Die Konturen werden weniger rechteckig, die Drainage bleibt ein Raster.
Die Messung verspricht deshalb keine vollständige Beseitigung gerader Stücke.
Bei 1337 bleibt ein anderer kleiner Kasten bei Zelle 59/370 mit 30 Zellen
übrig. Auch ein echter länglicher See erfüllt je nach Form ein Streifenmaß.
Über beide Wasserkanäle sind 124 / 10 / 81 früher sichtbare Zellen in den
Seeds 1337 / 42 / 20 weiter als drei Zellen von neu sichtbarem Wasser entfernt;
davon liegen 59 / 10 / 56 nahe einem Band. Das ist ein Grenzwertvergleich von
Komponenten und Konturen, keine Zusage über identische Wasserfläche.
Die Tests prüfen die erhaltene Originallinie, schwache Läufe, spitze Köpfe,
variable Breite, Dichte-Dämpfung, Bank-Schranke und die Band/See-Übergabe direkt.
