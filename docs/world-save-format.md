# Welt speichern und laden (Issue #8)

Stand: August 2026 · Formatversion: `WorldSnapshot.version` · Code:
`SimCore/Sources/SimCore/WorldSnapshot.swift`, Inventar (`TerrainState`) am Ende von
`SimCore/Sources/SimCore/Terrain.swift`, Wächter: `SimCore/Tests/SimCoreTests/WorldSnapshotTests.swift`.

## Die Invariante, an der alles hängt

Eine Welt ist gespeichert, wenn sie **bit-identisch weiterläuft**. Nicht „sieht
gleich aus": das System ist chaotisch (Tropfenpfade, Becken-Rollenwechsel,
Mäander-Cutoffs), ein einziges fehlendes Feld oder ein verlorenes ULP driftet
über wenige Schritte in eine sichtbar andere Landschaft. Der Wächter
`testRoundTripContinuesBitIdentically` vergleicht deshalb nach
`speichern → laden → n Schritte` **jedes** Feld bitweise gegen eine durchgehend
simulierte Welt. Gegenprobe zur Empfindlichkeit: setzt man in `Terrain.restore`
z. B. `dropsEmitted = 0` (der Zähler ist die laufende Nummer des nächsten
Tropfens und legt damit seinen Startpunkt fest), schlägt der Test in allen
Höhenfeldern fehl — genau so soll er sich verhalten.

Die **Mäander-Historie** hat einen eigenen Round-Trip
(`testMeanderHistorySurvivesRoundTrip`): im Produktionspfad entsteht bei
Testauflösung so schnell kein Cutoff (gemessen n=256, 800 Jahre: 60 Läufe,
0 Altarme), also läuft dieser Wächter auf der gepinnten Kopplungs-Config der
Mäander-Kerntests, bis mindestens zwei Altarme MIT Alter existieren — und prüft
dann Datei-Identität und Weiterlauf.

## Was eine Welt ist (Inventar)

`TerrainState` ist die eine Stelle, an der das steht. Aufnahmekriterium: alles,
was ein `step()` LIEST, bevor es es schreibt — plus alles, was Rendering und
Diagnose sofort nach dem Laden brauchen.

Die Felder stehen nur im Code: das Inventar in `TerrainState`, Namen und Reihenfolge der
Gitterfelder in den Feldtabellen von `WorldSnapshot.swift` (`doubleFields`, `int32Fields`,
`uint8Fields`, `boolFields`), Bedeutung und Einheit in
`experiments/river-renderer/docs/EXPORT_FORMAT.md` § Zellfelder aus dem Spielstand (dort mit
Vorsilbe `sim_`). Höhenbänder, Zähler, Mäanderlinien und Altarme liegen außerhalb der Tabellen, s. Kopfkommentar von
`WorldSnapshot.swift`.

`endorheicBasin` liegt als **ein Byte je Zelle** in der Datei, obwohl der
Sim-Kern es als `[BasinRole]` führt: die Rohwerte des Enums (0 kein Becken ·
1 trockener Beckenboden · 2 Wasserfläche) SIND das Speicherformat, umgewandelt
wird beim Erzeugen bzw. Übernehmen des Zustands (`Terrain.state` /
`restore`). Ein unbekanntes Byte wird zu `.none` — dem neutralen Zustand, den
der nächste Schritt ohnehin neu bestimmt.

**Nicht** gespeichert werden reine Arbeitspuffer, die ihr Pass vor dem ersten
Lesen vollständig überschreibt (geprüft: `vegScratch`, `basinSeen`, `basinCells`,
`basinSlots`, `orderPos`, `visited`, `scratch`, `qs`, `trackBuf`, `pondSeen`,
`heap`, die Bin-Puffer des Mäander-Cutoff-Index) sowie alles, was rein aus Seed
oder Config folgt (`noise`-Permutationstabelle, `vegTypeFactor`, `mfdMinA`,
`mfdFlatCell`). Auch `runoffWeight` und `underIce` fehlen mit Absicht: Das Abfluss-Gewicht baut
der nächste Schritt neu, die Gletscher-Maske leitet `Terrain.restore` gleich aus `ice` ab, weil
der Pinsel sie schon vor dem nächsten Schritt liest.

Bewusst großzügig aufgenommen sind die Felder, die `computeFlow` im nächsten
Schritt ohnehin neu ableitet (`hf`, `receiver`, `area`, `areaMFD`, `order`,
`floodParent`, `rain`, `rainWeight`, `lithHardness`, `lithErodeK`,
`temperature`, `endorheicBasin`, `endorheicInflow`, `playaBed`). Zwei Gründe:

1. Der erste gerenderte Frame nach dem Laden ist damit korrekt, ohne einen
   Sim-Schritt zu erzwingen (Flüsse, Farben, Diagnose).
2. „Geladener Zustand == gespeicherter Zustand" wird feldweise prüfbar statt nur
   „läuft gleich weiter". Ein Neu-Ableiten beim Laden wäre außerdem gefährlich:
   `computeFlow()` mit dt = 0 SNAPPT den Bilanz-Seespiegel abflussloser Becken
   auf seinen Zielstand (so startet die Generierung) — genau das darf beim Laden
   nicht passieren.

### Warum `waterLevel` und `lakeBalance` echter Zustand sind

Beide folgen ihrem Ziel nur ratenbegrenzt (`lakeLevelResponseYears`,
`endorheicResponseYears`). Fehlten sie in der Datei, würden die Seespiegel nach
dem Laden über hunderte Jahre einschwingen oder im ersten Frame springen — das
ist Abnahmepunkt 5. Wächter ist `testRoundTripContinuesBitIdentically`: beide
Felder kommen bit-gleich zurück, und `waterLevel` steht dort nicht auf `hf` (der
Abstand ist das Gedächtnis).

## Kodierung

Eigenes Binärformat, Little-Endian, Zahlenfelder als Blocktransfer.

* **Bit-genau:** gespeichert wird das IEEE-754-Bitmuster jedes `Double`, keine
  Dezimaldarstellung. Determinismus verträgt keine Textkonversion.
* **Größe/Zeit:** eine Welt sind ~30 Felder à n² Werte (n = 720 → 518 400 Zellen,
  4,1 MB je `Double`-Feld). JSON oder XML-Plist bräuchten das Drei- bis Vierfache
  und einen Parser je Zahl; binäres Plist ist bit-genau, verpackt aber jedes
  Element als eigenes Objekt — bei 17 Mio. Zahlen unbrauchbar.
* **Konstante Felder** (überall derselbe Wert — der Normalfall für `disturb`,
  `regenPending`, `isChannel` … in einer unangetasteten Welt) stehen als EIN Wert
  in der Datei. Verlustfrei, nur weniger Bytes.
* **Keine Kompression:** eine Welt aus dem Spiel hat bei n = 720 gemessen 107,6 MB
  (Dezember 2026; die 181,8 Byte je Zelle unten stammen aus Version 3). zlib würde das
  grob halbieren, holte aber eine System-Bibliothek ins reine Swift-Package. Bewusst nicht
  getan, bis die Dateigröße real stört.

Die **Config** liegt dagegen als binäres Plist (Codable-synthetisiert) im
Container: sie ist klein, und die Synthese nimmt automatisch jede neue
Stellschraube aus `Config.swift` mit. Eine vergessene Stellschraube wäre ein
stiller Determinismus-Bruch — deshalb steht die Konformität `Codable, Equatable`
direkt an `SimConfig` (Swift synthetisiert nur in der Ursprungsdatei) und der
Wächter `testDeviatingConfigAndSeedTravelWithTheWorld` vergleicht die GANZE Config, nicht
einzelne Felder. Auch `ErosionFilter.Params` ist synthetisiert; nur seine drei
GLSL-Vektor-Gruppen (`rounding`, `onset`, `assumedSlope`) kodieren sich von
Hand als Array fester Länge, so wie früher die Tupel, die dort standen (Issue
#266, Format unverändert, Wächter `testPreErosionParamsKeepTheirFileFormat`).

Dateigröße: Version 3 lag bei 181,8 Byte je Zelle (n = 128, August 2026). Den heutigen Wert für
n = 128, hochgerechnet auf das Spielgitter, druckt `testConstantFieldsAreStoredCompactly`.

Den Aufbau der Datei beschreibt der Kopfkommentar von `WorldSnapshot.swift`. Feldnamen reisen
mit: Umbenennen oder Umsortieren im Inventar ist damit ein erkennbarer Fehler und kein stiller
Feldversatz.

## Versionierung und Ablehnung (Abnahmepunkt 2)

`WorldSnapshot.version` wird bei **jeder** Änderung an Inventar, Reihenfolge oder
Kodierung erhöht. Es gibt bewusst keine Aufwärts-Migration: eine Datei mit
abweichender Version wird abgelehnt (`SnapshotError.unsupportedVersion`), nicht
irgendwie interpretiert. Die Version wird **vor** der Prüfsumme geprüft, damit
eine alte Datei „andere Programmversion" meldet und nicht „defekt".

Weitere kontrollierte Ablehnungen, alle mit deutscher Meldung für den Dialog:

| Fall | Fehler |
| --- | --- |
| fremde/leere Datei | `badMagic` |
| abgebrochen geschrieben | `truncated` |
| gekipptes Bit | `checksumMismatch` (FNV-1a-64 über die Nutzdaten) |
| Config-Feld fehlt | `configDecodingFailed` |
| Feld umbenannt/vertauscht | `fieldNameMismatch` / `fieldCountMismatch` |
| Feldlänge passt nicht zu `n` | `fieldLengthMismatch` |
| Gitter ungültig (`n < 2`, Weltgröße nicht endlich/positiv, Zellgröße unterläuft auf 0), Mäander-Knoten nicht endlich oder auf keine Gitterzelle rundend (außerhalb (−0,5, n − 0,5)), Abfluss nicht endlich | `invalidState` |
| Zahlenfeld nicht endlich oder jenseits der Rechengrenzen (Höhen, Schnee, Eis ±100, sonst ±1e12), Zellindex oder Vegetationsklasse, die es nicht gibt, Altarm-Knoten außerhalb des Gitters, unmögliche Zähler (Jahr, Tropfen-Übertrag, Kopplungstakt) | `invalidState` |

`invalidState` (Issue #270) ist die Lade-Grenze der Welt-Invariante
(`SimConfig.gridViolation`, `WorldSnapshot.validateChannel`); `Terrain(config:)`
setzt dieselbe Gitter-Invariante per `precondition` voraus. Der Band-Bau
(`RiverRibbonRenderer`) prüft sie danach nicht mehr selbst, er hatte solche
Welten früher still ohne Flüsse gezeichnet.

Geschrieben wird **atomar** (`Data.write(options: .atomic)` → temporäre Datei +
`rename`): ein Absturz mitten im Speichern lässt den vorherigen Spielstand
intakt.

## Config und Seed (Abnahmepunkt 4)

Beides reist mit; die **Datei-Config ist autoritativ**. Eine geladene Welt läuft
mit exakt der Config, mit der sie gespeichert wurde — auch wenn `SimConfig()`
seither andere Defaults hat.

*Begründung:* Feldlängen (`n`), Kalibrierung und Bit-Determinismus hängen
zusammen. Ein Merge aus Datei- und Programm-Config wäre eine dritte, nirgends
getestete Konfiguration — und würde die Abnahme-Invariante genau dann brechen,
wenn jemand eine Stellschraube gedreht hat. *Folge:* Änderungen an
`SimConfig()`-Defaults wirken nur auf NEUE Welten. Wer eine alte Welt mit neuer
Physik weiterlaufen lassen will, braucht eine bewusste Migration.

`Terrain` wird beim Laden deshalb ERSETZT (nicht überschrieben): die Welt-Sitzung
(`WorldSession.load`, Issue #212) tauscht ihr `Terrain` aus, und der Konstruktor `Terrain(allocating:seed:)` legt nur Puffer an,
ohne zu generieren (der Snapshot bringt jedes Feld mit).

**Eine Grenze zieht das Spiel:** Eine laufende Sitzung ist auf EINE Geometrie
festgelegt. `Bridge::load` (`experiments/river-renderer/crates/sim/src/bridge.rs`) prüft
deshalb vor dem Laden Gitter und Weltgröße (`rsb_saved_grid_size`,
`rsb_saved_world_size`, lesen nur den Dateianfang) und lehnt eine abweichende Welt ab,
BEVOR die laufende ersetzt ist. Beginnt das Spiel mit einer Datei
(`riversim welt.rsworld`), bestimmt sie die Geometrie.

`n` allein genügt nicht: bei gleicher Auflösung, aber anderer Weltgröße ändert
sich die Zellgröße (`world/(n−1)`), und die geladene Simulation würde in anderen
Weltkoordinaten laufen als Darstellung und Pinsel. Dass `n` und `world` in
diesem Projekt nur zusammen geändert werden, ist eine Konvention für den
QUELLCODE — die Datei kann jede Kombination mitbringen, weil ihre Config beim
Laden autoritativ ist.

*Ablehnen statt umbauen* ist bewusst gewählt: Alles nach dem Laden neu aufzubauen wäre
ein zweiter, nur mit fremden Dateien erreichbarer Aufbaupfad. Wächter für die Weltgröße:
`a_file_with_another_world_size_is_refused` (`crates/sim/tests/check_thread.rs`).

Der Sim-Kern selbst kann jede Geometrie laden
(`testDeviatingConfigAndSeedTravelWithTheWorld` speichert mit abweichendem `n`
UND `world` und lädt reproduzierbar).

## Bedienung

* `F5` speichert, `F9` lädt (auch Cmd/Strg mit `S` und `O`). Nach dem Laden ist die
  Simulation **pausiert**.
* Datei: `welt.rsworld` im Datenordner des Systems (`crates/game/src/saves.rs`,
  `RR_SAVES` nennt einen anderen Ordner).
* Fehler zeigt das Spiel als Meldung mit dem Wortlaut der Simulation.
* Ein fester Spielstand statt Dateidialog. Daneben sichert das Spiel von selbst bis zu sieben
  Welten im selben Format (`zurueck-a.rsworld` bis `-g`), Regeln in
  `experiments/river-renderer/crates/game/README.md` § Sicherungen. Mehrere Spielstände mit Namen
  sind eine eigene UI-Frage.

Hin- und Rückweg über die Brücke prüft `save_load_continue_equals_no_break`
(`crates/simbridge/tests/check_state.rs`), beschädigte Dateien `damaged_files_are_refused`
(`crates/simbridge/tests/check_ffi.rs`).
