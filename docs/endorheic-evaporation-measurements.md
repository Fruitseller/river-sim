# Verdunstung in abflusslosen Becken — Messreihe (Issue #11)

Belegt den Becken-Wasserhaushalt aus `Terrain.capEndorheicBasins`: ein
geschlossenes Becken füllt sich nur so weit, wie sein **Zufluss** die
**Verdunstung über der Seefläche** trägt. Kalibrier-Logbuch mit den gewählten
Werten: `SimConfig.endorheicEvaporation` … `endorheicSaltMinDepth`.
Die Messläufe sind beantwortet und stehen in
`git show 9b200936:SimCore/Tests/SimCoreTests/EndorheicEvaporation.swift`
(`RS_EVAP_N=832` schaltete die Ratio-Messung auf Produktionsauflösung).

## Bilanz in einer Zeile

    Zufluss  A_zu = max(area) über die Beckenzellen
    Bedarf   D(z) = κ · Σ_{h < z} cellArea · aridity(k)
    Spiegel  = höchster Stand z mit D(z) ≤ A_zu   (sonst: Sill = unverändert)

`area` trägt seit #10 **Abfluss** (niederschlagsgewichtet, auf das
Regen-Landmittel normiert). Deshalb ist κ dimensionslos interpretierbar:

    κ = Seeverdunstung / mittlere Abflusshöhe des Landes
      = das nötige Verhältnis Einzugsgebiet : Seefläche eines abflusslosen Sees

und deshalb ist **κ der Klima-Regler**: die Normierung teilt die absolute Nässe
heraus (ein global doppelt so feuchtes Klima liefert dasselbe `rainWeight`),
„feucht vs. trocken" ist also klein vs. groß κ. Der Regen, der auf den See
selbst fällt, steckt schon in `A_zu` → der Bedarf ist die BRUTTO-Verdunstung.

## §A Welche Verhältnisse hat die Landschaft überhaupt?

`testBasinRatioMeasurementDiagnostic` maß je gefülltem Becken (Verdunstung
aus, Becken also auf Vollstand) `Zufluss / Seefläche` in Zellen — genau die
Größe, gegen die κ antritt. Die zehn größten Becken:

n=256, Jahr 0 → 10k (Seed 1337):

| Becken | Zellen | Ratio | max. Tiefe |
|---|---|---|---|
| J0, größtes   | 2194 | 3.02 | 0.086 |
| J0, 2.        |   93 | 7.73 | 0.023 |
| J0, 3.        |   85 | 86.9 | 0.010 |
| J10k, größtes | 5172 | 1.74 | 0.121 |
| J10k, 2.      |  488 | 11.9 | 0.018 |
| J10k, 3.      |  287 | 2.29 | 0.032 |

n=832 (Produktion), Jahr 5k, Seed 1337: 39996 Z / 1.93 / 0.117 · 20429 Z /
1.63 / 0.151 · 13091 Z / 5.33 / 0.018 · 4823 Z / 0.99 / 0.081 · 4013 Z / 2.20 /
0.017 · 3786 Z / 4.71 / 0.018 …

**Die zentrale Beobachtung:** die Verteilung ist zweigeteilt.

* **Tiefe Becken liegen dicht über 1** (1.63 … 3.0): eine breite Senke ist der
  größte Teil ihres eigenen Einzugsgebiets. Sie sind genau die Becken, die der
  Priority-Flood „einfach voll" macht — der Missstand aus dem Ticket.
* **Flache Pools liegen bei 5 … 800**: sie sitzen IM Flusslauf und bekommen den
  ganzen Trunk-Abfluss. Sie sind per Bilanz unantastbar, egal wie klein sie sind
  (deshalb ist `endorheicMinBasinCells` nur ein Rausch-Deckel, kein Auswahl-
  Kriterium).

Anteil der Ponding-FLÄCHE, die ein gegebenes κ deckeln würde (n=832, J5k):

| κ | 0.75 | 1.0 | 1.25 | 1.5 | 2.0 | 3.0 |
|---|---|---|---|---|---|---|
| Seed 1337 | 8 % | 15 % | 17 % | 22 % | 44 % | 56 % |
| Seed 42   | 7 % | 12 % | 18 % | 22 % | 31 % | 51 % |
| Seed 2024 | 7 % | 12 % | 16 % | 24 % | 35 % | 51 % |

## §B κ-Sweep in Produktionsauflösung (die Kalibrier-Entscheidung)

n=832, Seed 1337, Produktionspfad. Spalten: See-Anteil am Land / davon
sichtbar (Tiefe > 0.03) / Zahl der verdunstungs-limitierten Becken /
Salzpfannen-Zellen.

| κ | Jahr 0 | Jahr 5k | Jahr 20k |
|---|---|---|---|
| 0 (aus) | 4.99 / 2.61 / 0 / 0 | 13.76 / 9.58 / 0 / 0 | 13.89 / 10.36 / 0 / 0 |
| 1.0 | 4.99 / 2.61 / 4 / 0 | 10.29 / 5.57 / 4 / 2807 | 13.28 / 9.66 / 1 / 3495 |
| 1.25 (gewählt) | 4.99 / 2.61 / 9 / 0 | 13.09 / 5.54 / 6 / 2975 | 13.33 / 10.04 / 2 / 3625 |
| 1.5 | 4.88 / 2.77 / 12 / 0 | 2.43 / 0.51 / 9 / 44211 | — |
| 2.0 | 4.55 / 2.06 / 21 / 0 | 0.85 / 0.00 / 10 / 55154 | — |
| 3.0 | 2.68 / 0.81 / 27 / 0 | 0.76 / 0.00 / 15 / 54590 | — |

Der Sprung zwischen 1.25 und 1.5 ist die Ratio-Verteilung aus §A: ab 1.5 kippen
**alle tiefen Becken gleichzeitig** — sichtbare Seefläche 10.4 → 0.5 %, ein
Viertel des Landes Salzpfanne. Das wäre nicht „endorheische Becken sind
möglich", sondern „es gibt keine Seen mehr", und widerspricht dem Ziel-Look
(diskrete blaue Seen auf verschiedenen Ebenen). κ = 1.25 trifft die
überfüllten Becken und lässt die gespeisten stehen: sichtbare Seefläche
10.04 gegen 10.36 % (−3 %), dabei 2 abflusslose Becken mit 3625 Salzpfannen-
Zellen (~1 % des Landes). Relief 0.1704 gegen 0.1831 (−7 %), also weit über der
Einebnungs-Schwelle des `LongRunCollapse`-Wächters.

n=256, 10k Jahre, Seeds 1337/42/2024 (dieselben Spalten) — zur Kontrolle, dass
die Wahl nicht an einem Seed hängt:

| κ | 1337 | 42 | 2024 |
|---|---|---|---|
| 0 (aus) | 12.57 / 6.52 / 0 | 1.87 / 0.31 / 0 | 1.28 / 0.16 / 0 |
| ≤ 0.5 | bit-identisch mit „aus" | bit-identisch | bit-identisch |
| 1.5 | 11.24 / 5.29 / 0 | wie aus | 1.24 / 0.17 / 1 |
| 2.0 | 1.41 / 0.13 / 5 | 2.68 / 0.31 / 0 | 1.03 / 0.14 / 3 |
| 3.0 | 1.56 / 0.09 / 5 | 3.00 / 0.31 / 2 | 0.70 / 0.13 / 6 |

## §C Verworfene Wege (gemessen)

**Deckel schon im Breach-Spin-up.** Der Generierungs-Breach
(`breachBasins`) misst seinen Fortschritt am See-Anteil (`lakeStats`). Mit
gedeckelten Spiegeln SIEHT er die Becken nicht mehr, bricht nach der ersten
Runde ab und lässt genau die geschlossenen Becken stehen, die er durchschneiden
soll. Gemessen (n=832, Seed 1337, κ=1.0): **87684 trockengefallene Zellen schon
bei der Generierung** — mehr als die gesamte Ponding-Fläche des gebreachten
Terrains (41648 Zellen); sichtbare Seefläche 2.61 → 1.04 %, 71863 Salz-Zellen.
Der Breach ist deshalb verdunstungs-BLIND (`floodAndRoute(applyBalance: false)`)
und der Deckel kommt erst im abschließenden `computeFlow`. Physisch sind das
zwei Zeitebenen: der Breach ist die antezedente Entwässerungsgeschichte, der
Wasserhaushalt das heutige Klima.

**Zufluss auf dem gedeckelten Netz messen.** Erste Fassung: Pass 1 lief mit den
Becken-Rollen des VORIGEN Schritts. Dann sind die Seeflächen schon terminal, die
Akkumulation kommt an der Auslasszelle nie an, der gemessene Zufluss ist zu
klein — und senkt den Spiegel im nächsten Schritt weiter (Hysterese). Jetzt
löscht `floodAndRoute` die Rollen vor der Messung; Pass 1 ist immer die
vollständige, verdunstungs-freie Entwässerung.

**Salzkruste = jede trockengefallene Zelle.** Der Priority-Flood flutet den
ganzen flachen Beckenboden; von 9788 trockengefallenen Zellen (n=256, Seed 1337)
stand auf der großen Mehrheit nie mehr als ein Millimeter Wasser. Als Salzweiß
gemalt wäre das die halbe Insel. Die Kruste braucht deshalb eine Mindest-
Vollstand-Tiefe (`endorheicSaltMinDepth` = 0.03 = die Render-Seetiefe).

**κ ≥ 8** (frühe Messung, n=256): 23 Becken bei Seed 1337, jede Auen-Pfütze
fällt trocken, See-Anteil 0.37 %. Die Bilanz greift dann in die Fluss-Auen,
statt Becken zu unterscheiden.

## §D Ratenbegrenzung

`endorheicResponseYears` = 500 J. (EWMA in Sim-Zeit, dt-invariant). Der
Zielstand springt, wenn ein Becken kippt (Deposition hebt die Sill → andere
Seefläche → anderes Budget); ohne Begrenzung flackerte der Spiegel zwischen
Sill und Bilanzstand. Der DARSTELLUNGS-Spiegel (`lakeLevelResponseYears` = 250)
hängt in Serie dahinter. Wächter:
`EndorheicEvaporation.testBasinLevelFollowsTargetRateLimited` (Stufenantwort
eines 20-Jahres-Schritts, τ=500 gegen τ=0),
`testBalanceLevelIsFramerateIndependent` (50 × 20 J. = 1 × 1000 J.) und der
bestehende `LakeLevelStability`.

## §E Offene Punkte

* Die J5k/J20k-Zeilen in §B sind vor dem Zufluss-Fix aus §C entstanden. Der Fix
  erhöht den gemessenen Zufluss, deckelt also weniger — die Wahl κ = 1.25 liegt
  damit auf der sicheren Seite, aber die Spätphase gehört nachgemessen
  (Jahr-0-Zeilen sind unberührt: bei der Generierung startet die Maske leer).
* **Wechselwirkung mit dem Braiding: geschlossen (Issue #279), s. §F.**
  `testBraidingBuildsBars` pinnte den Wasserhaushalt aus, weil die Seed-Mehrheit
  seines Langlauf-Vergleichs mit Verdunstung riss (damals an=124 / aus=84 bei
  6 : 5 statt 160 / 81 bei 9 : 3). Der Pass war nicht schwächer, die Messgröße
  war es. Der Wächter misst jetzt eine Gabel und läuft mit Wasserhaushalt.
* Sediment-Haushalt der Playa: ein trockengefallenes Becken ist von der
  Pfützen-Verlandung ausgenommen (`fillShallowPonds`), und seine Sill wird nicht
  mehr eingeschnitten (kein Abfluss → kein A^m). Real füllt eine Playa mit
  Evaporiten und Schwemmfächern auf; bei uns tun das nur die Droplet-Deltas.
* `endorheicAridity` (Klima-Kopplung der Verdunstung ans Regenfeld) ist
  mechanisch belegt, aber nicht seed-breit gemessen: offen ist eine Luv/Lee-
  Messreihe wie in `docs/rain-weighted-flow-measurements.md` §E.

## §F Braiding × Verdunstung × Gestein: die Gabel-Messung (Issue #279)

`RiverDynamicsTests.testBraidingBuildsBars` verglich je Seed zwei getrennte
30.000-Jahre-Läufe, einen mit `braidPass`, einen ohne, und forderte eine
Seed-Mehrheit bei den Inseln (Abstand 3). Die zwei Welten laufen dabei
auseinander, die Insel-Zahl je Seed (0…29) ist dann vor allem Trajektorien-Glück.
Seit #11 und #12 lief der Wächter deshalb ohne Becken-Verdunstung und ohne
Gesteinsfeld. Dieselbe Frage hat `docs/lithology-measurements.md` §E gestellt;
die Antwort steht für beide hier.

Alle Zahlen: Mac (M4 Max), n = 256, `calibrationWorld`, Schrittweite 500 J.,
„an / aus" heißt mit / ohne `braidPass`, in Klammern Seeds dafür : dagegen.

### Arbeitspunkt des alten Langlauf-Vergleichs auf `main`

16 Wächter-Seeds, Summe der Stichproben alle 2000 J. über 30.000 J. (Splits:
Summe der Maxima je Seed):

| #11 Verdunstung | #12 Gestein | Bank-Fläche | Inseln | Splits |
| --- | --- | --- | --- | --- |
| aus | aus (alter Wächter) | 272 / 204 (7:7) | 94 / 64 (7:3) | 3796 / 3178 (15:1) |
| an | aus | 215 / 215 (7:6) | 90 / 67 (8:4) | 3793 / 3048 (15:1) |
| aus | an | 341 / 230 (10:4) | 117 / 70 (12:2) | 3698 / 3195 (14:2) |
| an | an (Produktion) | 317 / 189 (8:6) | 112 / 66 (8:4) | 3711 / 3196 (13:3) |

Linux-CI, alter Wächter (Zeile 1): 334 / 178, 119 / 66 (10:3), 3818 / 3140. Die
im Test früher notierten 160 / 81 bei 9 : 3 und 132 / 119 bei 8 : 2 gelten
nicht mehr. In drei der vier Zeilen ist es EIN Seed-Flip bis zur Schranke
„Abstand 3", mit Verdunstung allein steht die Bank-Summe gleich. Der Vergleich
trennt den Pass, aber knapp und je nach Welt verschieden.

### Die Gabel

Die Welt läuft ohne den Pass. Bei 10k, 20k und 30k Jahren wird ihr Zustand
festgehalten (`Terrain.state`) und mit Pass neu geladen; dieser Arm und die
Welt selbst rechnen 16 Schritte (8000 J.), nach jedem Schritt zählt
`braidMetrics` Inseln, Bank-Fläche und Splits. Beide Arme teilen Gelände,
Flussnetz, Seen, Klima und Gestein. Der Arm ohne Pass ist die Welt selbst:
Laden und Weiterrechnen ist bit-gleich zum Weiterrechnen
(`WorldSnapshotTests.testRoundTripContinuesBitIdentically`), ein zweites Laden
wäre dieselbe Rechnung noch einmal (gemessen: beide Fassungen liefern dieselben
Summen, die mit zweitem Laden braucht 26 s statt 21 s).

16 Wächter-Seeds, Summe über 3 Gabeln × 16 Schritte:

| #11 | #12 | Inseln | Bank-Fläche | Splits |
| --- | --- | --- | --- | --- |
| aus | aus | 384 / 182 = 2.11× (11:2) | 1147 / 557 = 2.06× (12:2) | 1.168× (13:3) |
| an | aus | 429 / 199 = 2.16× (11:1) | 1333 / 735 = 1.81× (12:1) | 1.176× (14:2) |
| aus | an | 395 / 233 = 1.70× (14:0) | 1116 / 764 = 1.46× (13:1) | 1.151× (16:0) |
| an | an (Produktion) | **443 / 237 = 1.87× (12:1)** | **1172 / 656 = 1.79× (12:2)** | **1.175× (16:0)** |

Der Pass baut in allen vier Welten 1.7- bis 2.2-mal so viele Inseln. Verdunstung
und Gestein schwächen ihn nicht.

Gegenprobe auf 24 Seeds, die der Wächter nie sieht (Produktion, zwei
16er-Blöcke, die sich in 8 Seeds überlappen, also nur zum Teil unabhängige
Gegenproben; `testBraidingForkSpreadDiagnostic`, zuletzt
`git show 9b200936:SimCore/Tests/SimCoreTests/RiverDynamicsTests.swift`):

| Seeds | #11 / #12 | Inseln | Bank-Fläche | Splits |
| --- | --- | --- | --- | --- |
| 17–32 | an / an | 465 / 284 = 1.64× (13:3) | 1147 / 798 = 1.44× (9:6) | 1.159× (16:0) |
| 25–40 | an / an | 484 / 284 = 1.70× (14:1) | 1322 / 969 = 1.36× (10:6) | 1.170× (16:0) |
| alle 40 | an / an | 1151 / 647 = 1.78× (32:4) | 3100 / 1925 = 1.61× (27:10) | 1.166× (40:0) |
| alle 40 | aus / aus | 1092 / 535 = 2.04× (33:4) | 3049 / 1644 = 1.85× (32:6) | 1.156× (37:3) |
| alle 40 | an / aus | 1138 / 553 = 2.06× (34:2) | 3224 / 1809 = 1.78× (34:3) | 1.168× (38:2) |
| alle 40 | aus / an | 1159 / 626 = 1.85× (36:2) | 3130 / 1902 = 1.65× (30:6) | 1.166× (40:0) |

Auf den fremden Seeds hält jede Schranke des Wächters. Am knappsten ist die
Bank-Fläche je Seed (9:6 und 10:6): deshalb sichert der Wächter bei der Fläche
nur die Summe zu, die Seed-Mehrheit bei den Inseln.

### Warum diese Form

| Variante (Produktion, 16 Seeds) | Inseln | Seeds |
| --- | --- | --- |
| Arm-Länge 4 Schritte (2000 J.) | 86 / 61 = 1.41× | 10:2 |
| Arm-Länge 8 Schritte (4000 J.) | 207 / 127 = 1.63× | 9:2 |
| Arm-Länge 16 Schritte (8000 J.) | 443 / 237 = 1.87× | 12:1 |
| 16 Schritte, nur jeder 2. gezählt | 230 / 123 = 1.87× | 11:3 |
| 16 Schritte, nur jeder 4. gezählt | 124 / 64 = 1.94× | 11:2 |
| Gegenrichtung: Welt MIT Pass gabeln, Pass im Arm abschalten | 494 / 277 = 1.78× | 14:1 |

Die Wirkung baut sich über die Arm-Länge auf, deshalb 16 Schritte. Gezählt wird
nach jedem Schritt, weil Bänke transient sind und die Seed-Mehrheit mit weniger
Stichproben wieder wackelt (Seeds 11:3 statt 12:1, Tabelle oben). Die Gegenrichtung misst dasselbe von der anderen Seite (ohne
Pass gehen die Inseln zurück); der Wächter gabelt die Welt ohne Pass, weil das
die Aussage „der Pass BAUT Bänke" direkt prüft.

### Schranken

| Zusicherung | gemessen | Schranke | Ausfallrate |
| --- | --- | --- | --- |
| Splits: Seeds dafür | 16 von 16 | ≥ 12 | 0.00 % |
| Insel-Summe an / aus | 1.87× | > 1.25× | 0.1–0.2 % |
| (zum Vergleich: Insel-Summe bei 1.4× / 1.5×) | | | 1,35 % / 4,2 % (Linux 0,51 % / 2,1 %) |
| Insel-Mehrheit dafür − dagegen | 11 | ≥ 3 | 0.1 % |
| Bank-Fläche an / aus | 1.79× | > 1× | 0.01 % |

Ausfallrate: Anteil von 20.000 Stichproben, in denen die Zusicherung reißt,
wenn man die 16 Seeds mit Zurücklegen neu zieht. Das ist der Ersatz für eine
fremde Realisierung (die Linux-CI rechnet mit der glibc-libm eine andere Welt
je Seed; Docker stand bei dieser Messung nicht zur Verfügung). Der alte
Langlauf-Vergleich im selben Verfahren: seine Insel-Mehrheit (Abstand 3) reißt
in 32 % der Stichproben (Produktion) bzw. 31 % (alter Wächter ohne #11/#12),
seine Bank-Summe an > aus in 3 % bzw. 17 %.

Die Insel-Schranke bleibt bewusst bei 1.25×: 1.5× finge die halbierte
Wirkung (`braidBarHeight` 0, 1.35×) über die Summe, risse aber in 4,2 % der
Stichproben (Linux-Seeds aus dem `test`-Job von PR #331: 2,1 %); 1.4× fängt
dieselbe Mutation nur knapp (1.35× gegen 1.4×) bei 1,35 % / 0,51 %. Der
Wächter soll den fehlenden Pass fangen, ohne bei der nächsten Realisierung
einen Pin zu brauchen.

Mutationsproben in `braidPass` (lokal, nicht eingecheckt):

| Mutation | Inseln | Seeds | Bank-Fläche | Splits | Test |
| --- | --- | --- | --- | --- | --- |
| Pass tut nichts | 237 / 237 = 1.00× | 0:0 | 656 / 656 | 0:0 | rot (alle vier) |
| Bänke nicht über den Spiegel (`braidBarHeight` 0) | 321 / 237 = 1.35× | 8:5 | 1018 / 656 | 15:1 | grün, Insel-Mehrheit genau auf der Schranke |
| lineare Kapazität (`braidExponent` 1) | 410 / 237 = 1.73× | 11:2 | 1178 / 656 | 16:0 | grün |

Der Wächter fängt den fehlenden Pass, eine halbierte Wirkung nicht (sie
besteht knapp, s. Tabelle), die Form der Kapazitätskurve gar nicht. Die Insel-Zählung liest „trocken und vom
Kanalnetz umschlossen", nicht „über dem Wasserspiegel".

Laufzeit des Wächters (release, M4-Max-Referenz-Mac, 4 Runden alt / neu
abwechselnd, fremde Agenten-Last, Load 2…6): Median **12,9 s → 21,3 s**
(alt 12,5…13,7 s, neu 20,2…22,7 s). Die Gabel kostet je Seed 48 Schritte und
88 Zählungen mehr, der Lauf ohne Pass 16 Schritte. Gezählt in `braidMetrics`-
Aufrufen: alt 2 × 15 = 30; neu 15 (Langlauf mit Pass) + 55 (Welt ohne Pass:
15 Stichproben + 48 Kontrollschritte − 8, die auf beides fallen, 12k…18k und
22k…28k teilen sich einen Aufruf) + 48 (Arme) = 118. Inzwischen misst der
Wächter nur noch die Gabel, 48 + 48 = 96 Aufrufe ohne den Langlauf mit Pass;
die 21,3 s gelten für die Fassung davor. Budget:
`docs/ci-measurements.md` § Nachtrag #279.

