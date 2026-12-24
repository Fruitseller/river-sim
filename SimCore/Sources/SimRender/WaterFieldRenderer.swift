import Foundation
import SimCore

/// RASTER-Pfad des Wassers: baut aus den Sim-Feldern das Wasserfeld des
/// Frames (`RenderFrame.water`) — dendritische Zubringer, Seen und der
/// Nass-Saum unter den Fluss-Bändern.
///
/// Die andere Hälfte des Wassers trägt `RiverRibbonRenderer` als Bänder; die
/// Grenze zwischen beiden ist die Wassersäule `WaterRender.lakeRawWetDepth`
/// (Issue #34). Alle Schwellen dieses Pfads stehen im Kalibrier-Vertrag
/// `SimCore.WaterRender`; sein Verhalten wird headless in `SimCoreTests`
/// zusammen mit diesem Renderer ausgeführt.
///
/// Eigene Klasse statt freier Funktion wegen der Arbeitspuffer der vielen
/// Vollbild-Pässe. Keine Sim-Rückwirkung.
final class WaterFieldRenderer {
    /// Blur-Pässe des FLUSS-Kanals: EIN Pass. Die Kern-Intensität dünner Läufe
    /// muss voll bleiben, nur die Ränder bekommen einen weichen Saum; ein
    /// zweiter Pass würde auch den Kern verbreitern.
    static let streamBlurPasses = 1
    /// Blur-Pässe des SEE-Kanals: ZWEI Pässe. Das Gate muss den seichten
    /// Ufersaum überdecken (Wassersäule unter der `rawWet`-Schwelle), sonst
    /// schneidet es die Uferkontur ab, die der Renderer aus der Wassersäule
    /// zeichnet; der Überstand aufs Trockene ist unsichtbar, weil die
    /// Wassersäule dort 0 ist.
    static let lakeBlurPasses = 2

    /// A/B-Arm der Verbreiterung (Issue #174): `true` = die alte Diamant-
    /// Dilatation (zwei Pässe), `false` = Scheibenstempel (Standard). Nur für
    /// Messläufe und Wächter, die beide Fassungen im selben Build vergleichen
    /// (`RectWaterTests`); der Betrieb läuft immer auf dem Standard.
    var legacyWiden = ProcessInfo.processInfo.environment["RS_WIDEN_DIAMOND"] != nil

    /// Baut die Diagnose-Meldung für einen Feldgrößen-Mismatch (Bug: Feld-Korruption).
    /// Bewusst REIN (kein Trap, keine Assertion): Der Mismatch-Pfad ist unter
    /// `swift test` (Debug-Build) sonst nicht testbar — ein Guard mit `assertionFailure`
    /// würde den Test-Runner mitten im Frame trappen. Nur `internal` (Tests kommen
    /// über `@testable` herein): reines Diagnose-Format für einen Pfad, der im
    /// Betrieb eigentlich nie erreicht wird.
    static func fieldSizeMismatchDetail(n: Int, cnt: Int,
                                        fieldCounts: [(name: String, count: Int)]) -> String? {
        guard fieldCounts.contains(where: { $0.count != cnt }) else { return nil }
        let fields = fieldCounts.map { "\($0.name)=\($0.count)" }.joined(separator: ", ")
        return "Feldgrößen-Mismatch: n=\(n), cnt=\(cnt), \(fields)"
    }

    /// Prüft die Feldgrößen der direkt gelesenen Felder gegen `cnt`, um
    /// Out-of-Bounds-Zugriffe und Traps auf 0-zähligen Pufferzeigern sicher
    /// auszuschließen. Rückgabe nil = alle stimmig, sonst die Diagnose-Meldung
    /// aus `fieldSizeMismatchDetail`.
    ///
    /// Die Entscheidung steht HIER an EINER Stelle, weil sie beide Guards
    /// (`flowDetailField` und `bytes`) betrifft: DEBUG bricht bewusst LAUT ab
    /// (`assertionFailure` ist genau dort aktiv); der RELEASE-Pfad liefert still
    /// einen leeren Puffer zurück statt laut zu scheitern (preconditionFailure):
    /// ein harter Crash mitten im Frame ist ein größerer Schaden als ein leeres
    /// Render-Ergebnis.
    private static func validateFields(n: Int, cnt: Int,
                                       fields: [(name: String, count: Int)]) -> String? {
        fieldSizeMismatchDetail(n: n, cnt: cnt, fieldCounts: fields)
    }


    // Die Wasseraufbereitung läuft über viele Vollbild-Pässe. Diese temporären
    // Felder gehören deshalb zum Renderer statt bei jedem Render-Tick neu zu
    // allokieren.
    private var waterStream: [Double] = []
    private var waterWiden: [Double] = []
    private var waterLake: [Double] = []
    private var waterBlur: [Double] = []
    private var waterRawWet: [Bool] = []
    private var waterMask: [Bool] = []
    private var waterComponentFade: [Double] = []
    private var waterSeen: [Bool] = []
    private var waterMDX: [Double] = []
    private var waterMDZ: [Double] = []
    private var waterStamp: [Bool] = []
    private var waterCapped: [Bool] = []
    private var waterBytes: [UInt8] = []
    private var waterComponent: [Int] = []
    private var waterStack: [Int] = []
    /// Abfluss der sichtbaren Bänder je Zentrumslinien-Zelle — für die
    /// Bank-Schranke des Raster-Flusses (`WaterRender.rasterBarBandReachCells`).
    private var waterBandQ: [Double] = []
    /// Fluss-Intensität je Zelle eines Abzweigs (0 = keiner): der Lauf hat ein
    /// Band verlassen und kehrt nicht zu ihm zurück
    /// (`WaterRender.departureReturnCells`).
    private(set) var waterDeparture: [Double] = []
    /// Abzweig-Zellen, deren Weg im Meer endet (s. Kohärenz-Gate).
    private var waterDepartureOpen: [Bool] = []
    private var waterDeparturePath: [Int] = []
    /// Wo die Kontinuitäts-Kette an einem Tümpel-Rand endete (Zelle und
    /// Intensität dort) — für die Fortsetzung durch nasse Wiese.
    private var waterPondEntries: [(cell: Int, value: Double)] = []
    /// Nasse Wiese (Issue #174, Paket C) des letzten `bytes`-Laufs: Zellen
    /// kleiner See-Komponenten, die das Raster NICHT als Wasser malt
    /// (`WaterRender.isWetMeadow`). `RenderState` reicht die Maske an
    /// Material und Schutzmaske weiter; leer bis zum ersten Lauf.
    private(set) var wetMeadow: [Bool] = []
    /// Kennzahlen der Tümpel (See-Komponenten) des letzten Laufs — nur für die
    /// Messreihe (`RiverCoastRenderTests`), kein Render-Zustand.
    struct ComponentStat {
        /// Zellen des Tümpels (stehendes Wasser, 4er-Nachbarschaft).
        let cells: Int
        /// Hängt an einem Band-/Altarm-Korridor.
        let banded: Bool
        /// Vor #174 sichtbar (Komponenten-Fade der Wasser-Komponente > 0).
        let visible: Bool
    }
    private(set) var componentStats: [ComponentStat] = []
    /// Größen der Rest-Flecken am Band, die der letzte Lauf zurückgenommen hat.
    private(set) var remnantStats: [Int] = []
    // Persistenter Ausgabepuffer des Abfluss-Felds (R8).
    private var flowDetail: [UInt8] = []

    /// R8-Feld (n×n) der log-normierten MFD-Abflussdichte unterhalb der
    /// Sichtbarkeits-Schwelle des Wassers (`RenderFrame.flowDetail`): bündelt
    /// die kosmetischen Erosionsrinnen des Renderers in echten Abflussbahnen,
    /// statt sie als uniformes Muster zu wiederholen.
    /// Kalibrierung und Begründung: `WaterRender.flowDetailIntensity` ff.
    /// Per-Zelle unabhängig → parallel, bit-identisch zur sequenziellen Schleife.
    func flowDetailField(_ terrain: Terrain) -> [UInt8] {
        let n = terrain.cfg.n
        // n == 0 ist der etablierte Vertrag für leere Texturen (vgl. #122, #123).
        guard n > 0 else { return [] }
        let cnt = n * n
        let h = terrain.h, area = terrain.areaMFD
        // Begründung der Entscheidung (Debug laut / Release still `[]`) steht am
        // gemeinsamen Helfer `validateFields` — EINE Stelle statt driftender
        // Doppel-Pflege. Der Guard selbst würde unter `swift test` (Debug) den
        // Runner trappen, die Diagnose ist deshalb über den trap-freien Helfer
        // `fieldSizeMismatchDetail` headless testbar.
        if let mismatch = Self.validateFields(
            n: n, cnt: cnt, fields: [("h", h.count), ("areaMFD", area.count)]) {
            assertionFailure(mismatch)
            return []
        }
        let sea = terrain.cfg.sea
        let cellArea = terrain.cfg.cellSize * terrain.cfg.cellSize
        let creek = terrain.cfg.renderMinCells
        if flowDetail.count != cnt { flowDetail = [UInt8](repeating: 0, count: cnt) }
        var out: [UInt8] = []; swap(&out, &flowDetail)
        defer { swap(&out, &flowDetail) }
        // cellSize 0 (keine definierte Schrittweite): kein Detail-Overlay ohne Zellfläche,
        // sonst pa[k] / 0 = inf und fehlerhafte Vollaussteuerung 255 auf allen Landzellen.
        guard cellArea > 0, cellArea.isFinite else {
            out.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
            return out
        }
        out.withUnsafeMutableBufferPointer { ob in
        h.withUnsafeBufferPointer { hb in area.withUnsafeBufferPointer { ab in
            let po = ob.baseAddress!, ph = hb.baseAddress!, pa = ab.baseAddress!
            parallelChunks(cnt) { lo, hi in
                for k in lo..<hi {
                    guard ph[k] > sea else { po[k] = 0; continue }
                    let v = WaterRender.flowDetailIntensity(
                        dischargeCells: pa[k] / cellArea, creekCells: creek)
                    po[k] = UInt8(v * 255.0 + 0.5)
                }
            }
        }}}
        return out
    }

    /// Kontinuierliches Wasser-Feld als RGBA8-Puffer (n×n). Kanäle:
    ///   R = Fluss-Intensität (Stream-Map: log-skalierter, dilatierter Abfluss)
    ///   G = See-GATE (wo Seen sichtbar sind: Komponenten-Fade, geblurt — die
    ///       Ufer-KONTUR und die Tiefe zeichnet der Renderer aus
    ///       waterLevel − h, Issue #32)
    ///   B,A = Fließrichtung (aus dem Empfänger, kodiert *0.5+0.5)
    ///
    /// Die Mäander-Hauptläufe und Altarme tragen die Bänder; dieses Feld führt
    /// sie nur als Nass-Saum.
    /// `bandChannelFlags` = das ECHTE Bau-Ergebnis des letzten Band-Baus je
    /// Kanal-Index (`RiverRibbonRenderer.bandChannelFlags`): nur Kanäle, die
    /// wirklich ein Band bekamen, stempeln einen Saum-Korridor samt Raster-
    /// Deckel. Die vom Strahler-/Kohärenz-Gate verworfenen stempeln NICHTS —
    /// ihr Wasser malt das D8/MFD-Raster wie bei den dendritischen Zubringern.
    /// Vorher deckelte der Korridor ALLE Kanäle und die verworfenen renderten
    /// als Saum ohne Wasser darin (52 % der sichtbaren Zentrumslinien-Zellen).
    /// `blurred: false` lässt die räumliche Glättung am Ende weg: die Wächter
    /// messen damit Zell-Muster, die der Blur verschmiert.
    func bytes(_ terrain: Terrain, bandChannelFlags: [Bool], bandCoverage: [Double],
               bandOwner: [Int32] = [], blurred: Bool = true) -> [UInt8] {
        let n = terrain.cfg.n
        // n == 0 ist der etablierte Vertrag für leere Texturen (vgl. #122, #123).
        guard n > 0 else { return [] }
        let cnt = n * n
        let h = terrain.h, hf = terrain.waterLevel, area = terrain.areaMFD, rec = terrain.receiver
        // Derselbe gemeinsame Helfer wie in `flowDetailField` (Begründung und
        // Diagnose an EINER Stelle, s. dort).
        if let mismatch = Self.validateFields(
            n: n, cnt: cnt,
            fields: [("h", h.count), ("waterLevel", hf.count),
                     ("areaMFD", area.count), ("receiver", rec.count),
                     ("streamMap", terrain.streamMap.count)]) {
            assertionFailure(mismatch)
            return []
        }
        let sea = terrain.cfg.sea
        let cellArea = terrain.cfg.cellSize * terrain.cfg.cellSize
        let creek = terrain.cfg.renderMinCells // Render-Schwelle sichtbarer Läufe — ENTKOPPELT vom Braid-Physik-Gate (braidMinCells): 30→120→280 erhöht (User: „zu viele Flüsse"), die Braiding-Physik behält ihr eigenes Gate. Die Mäander-Hauptläufe kommen ohnehin direkt aus den Zentrumslinien.
        // areaMFD (Multi-Flow): stetige Fluss-Intensität → Läufe gleiten statt zu
        // springen und können sich um Bänke teilen. Erosion nutzt weiter D8-`area`.
        // See-Nässe aus dem ratenbegrenzten Seespiegel statt hf — das Overlay
        // muss zur (ebenfalls waterLevel-gehobenen) See-Geometrie passen und nicht
        // mit jedem hf-Sprung flackern (s. Terrain.waterLevel). Seit Issue #32
        // trägt der G-Kanal das Sichtbarkeits-GATE, keine Tiefe: die Tiefe rechnet
        // der Renderer aus derselben Wassersäule.

        if waterStream.count != cnt {
            waterStream = [Double](repeating: 0, count: cnt)
            waterWiden = [Double](repeating: 0, count: cnt)
            waterLake = [Double](repeating: 0, count: cnt)
            waterBlur = [Double](repeating: 0, count: cnt)
            waterMDX = [Double](repeating: 0, count: cnt)
            waterMDZ = [Double](repeating: 0, count: cnt)
            waterRawWet = [Bool](repeating: false, count: cnt)
            waterMask = [Bool](repeating: false, count: cnt)
            waterComponentFade = [Double](repeating: 0, count: cnt)
            waterSeen = [Bool](repeating: false, count: cnt)
            waterStamp = [Bool](repeating: false, count: cnt)
            waterCapped = [Bool](repeating: false, count: cnt)
            waterBytes = [UInt8](repeating: 0, count: cnt * 4)
            wetMeadow = [Bool](repeating: false, count: cnt)
            waterComponent.removeAll(keepingCapacity: false)
            waterStack.removeAll(keepingCapacity: false)
        }

        // Lokale Variablen halten die Hot-Loops schnell; durch das Tauschen mit
        // persistentem Speicher bleiben sie dabei über Render-Ticks allokationsfrei.
        var sd: [Double] = []; swap(&sd, &waterStream)
        var b: [Double] = []; swap(&b, &waterWiden)
        var lk: [Double] = []; swap(&lk, &waterLake)
        var blur: [Double] = []; swap(&blur, &waterBlur)
        var rawWet: [Bool] = []; swap(&rawWet, &waterRawWet)
        var mask: [Bool] = []; swap(&mask, &waterMask)
        var componentFade: [Double] = []; swap(&componentFade, &waterComponentFade)
        var seen: [Bool] = []; swap(&seen, &waterSeen)
        var mdx: [Double] = []; swap(&mdx, &waterMDX)
        var mdz: [Double] = []; swap(&mdz, &waterMDZ)
        var mstamp: [Bool] = []; swap(&mstamp, &waterStamp)
        var capped: [Bool] = []; swap(&capped, &waterCapped)
        var out: [UInt8] = []; swap(&out, &waterBytes)
        defer {
            swap(&sd, &waterStream); swap(&b, &waterWiden)
            swap(&lk, &waterLake); swap(&blur, &waterBlur)
            swap(&rawWet, &waterRawWet); swap(&mask, &waterMask)
            swap(&componentFade, &waterComponentFade); swap(&seen, &waterSeen)
            swap(&mdx, &waterMDX); swap(&mdz, &waterMDZ)
            swap(&mstamp, &waterStamp); swap(&capped, &waterCapped)
            swap(&out, &waterBytes)
        }

        // Stream-Map mit ABFLUSS-ABHÄNGIGER BREITE: ein Fluss wird stromab breiter &
        // kräftiger (Hauptflüsse breit + tiefblau, Bäche dünn). Die Intensität
        // folgt log(Einzugsgebiet); nur kräftige Zellen verbreitern sich danach
        // als Scheiben mit variabler Breite (`RiverWidening`).
        sd.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        // nickmcd-Rendering: gemalt wird die STREAM-MAP (zeitgemittelte Tropfen-
        // Pfade = wo Wasser wirklich fließt, scharfe Fäden), die Intensität/
        // Breiten-Hierarchie kommt weiter aus dem Abfluss (areaMFD). Die reine
        // Abflussfläche als Maske malte dispergierten Sheet-Flow auf frisch
        // entwässerte Ebenen als flächigen Wash. Nicht unter substanziellen Seen
        // (Tiefe > 0.03) malen: dort deckt die Seefläche.
        let smap = terrain.streamMap
        // Band in der Nähe (Abfluss-Vertrauen nur in Band-Lücken, s.
        // `WaterRender.ribbonTrustBandClearanceCells`): größte Band-Deckung im
        // Quadrat ±Abstand um jede Zelle, separabel (Zeilen nach `blur`, dann
        // Spalten nach `b`). Beide Puffer sind hier nur Zwischenspeicher: `b`
        // überschreiben die Verbreiterungs-Pässe, `blur` der Rand-Blur, beide
        // vollständig. Ohne gebautes Band (erster Frame) bleibt
        // das Feld 0, das Vertrauen gilt dann überall.
        let clearance = WaterRender.ribbonTrustBandClearanceCells
        let bandNearby = bandCoverage.count == cnt
        b.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        if bandNearby {
            bandCoverage.withUnsafeBufferPointer { cb in
            blur.withUnsafeMutableBufferPointer { rb in
                let pc = cb.baseAddress!, pr = rb.baseAddress!
                parallelChunks(n) { jLo, jHi in
                    for j in jLo..<jHi {
                        for i in 0..<n {
                            var m = 0.0
                            for di in max(0, i - clearance)...min(n - 1, i + clearance) {
                                m = max(m, pc[j * n + di])
                            }
                            pr[j * n + i] = m
                        }
                    }
                }
            }}
            blur.withUnsafeBufferPointer { rb in
            b.withUnsafeMutableBufferPointer { nb in
                let pr = rb.baseAddress!, pn = nb.baseAddress!
                parallelChunks(n) { jLo, jHi in
                    for j in jLo..<jHi {
                        for i in 0..<n {
                            var m = 0.0
                            for dj in max(0, j - clearance)...min(n - 1, j + clearance) {
                                m = max(m, pr[dj * n + i])
                            }
                            pn[j * n + i] = m
                        }
                    }
                }
            }}
        }
        // ABZWEIGE (Befund des Eigners 2026-10-18, „der Fluss fließt durchgehend
        // weiter, aber man sieht das Wasser nicht durchgehend"): Gürtel-Linie
        // und D8-Netz koppeln nur im Takt `meanderBeltCouplingYears`. Dazwischen
        // verlässt der D8-Lauf ein Band und fließt woanders weiter (Avulsion,
        // die der Gürtel noch nicht nachgezogen hat, oder das Bandende vor
        // einer Strecke ohne Stream-Map-Spur). Dort trug bisher niemand das
        // Wasser: das Vertrauen schweigt unter dem 3-fachen Referenz-Abfluss,
        // die Kette hat stromauf keine Quelle (unter dem Band ist das Raster
        // leer), und auf einer Gleithang-Bank nahm die Bank-Schranke den Lauf
        // als „Abkürzung" weg. Ein Abzweig ist der D8-Pfad ab der Zelle, an der
        // er das Band (± Abstand wie oben) verlässt, bis er im offenen Wasser
        // endet, ein ANDERES Fluss-Band erreicht oder nach `departureMaxCells`
        // die Kette übernimmt. Kehrt er dagegen zum selben Band zurück, ist er
        // die Abkürzung über die Bank, und das Band malt den Fluss
        // (`RiverRibbonRenderer.bandOwner`). Abzweig-Zellen malt das Raster wie einen
        // getrackten Lauf, und die Bank-Schranke lässt sie stehen.
        if waterDeparture.count != cnt {
            waterDeparture = [Double](repeating: 0, count: cnt)
            waterDepartureOpen = [Bool](repeating: false, count: cnt)
        }
        waterDeparture.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        waterDepartureOpen.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        let d8Area = terrain.area
        if bandNearby && cellArea > 0 && cellArea.isFinite && d8Area.count == cnt {
            let inBand = WaterRender.rasterBarBandCoverage
            let maxSteps = WaterRender.departureMaxCells
            let owned = bandOwner.count == cnt
            // Fluss-Band, das um `k` (±1) am stärksten deckt; −1 = keins,
            // Delta, Altarm oder versiegender Arm.
            func ownerNear(_ k: Int) -> Int32 {
                guard owned else { return -1 }
                let i = k % n, j = k / n
                var best = -1.0, who: Int32 = -1
                for jj in max(0, j - clearance)...min(n - 1, j + clearance) {
                    for ii in max(0, i - clearance)...min(n - 1, i + clearance) where bandCoverage[jj * n + ii] > best {
                        best = bandCoverage[jj * n + ii]; who = bandOwner[jj * n + ii]
                    }
                }
                return who
            }
            b.withUnsafeBufferPointer { nb in
            waterDeparture.withUnsafeMutableBufferPointer { db in
            waterDepartureOpen.withUnsafeMutableBufferPointer { ob in
                let pnear = nb.baseAddress!, pd = db.baseAddress!, popen = ob.baseAddress!
                for k in 0..<cnt where pnear[k] >= inBand && h[k] > sea {
                    let r = Int(rec[k])
                    guard r >= 0, r < cnt, pnear[r] < inBand, h[r] > sea, pd[r] == 0,
                          d8Area[r] / cellArea >= creek else { continue }
                    waterDeparturePath.removeAll(keepingCapacity: true)
                    // Die Austrittszelle selbst noch mit: dort läuft die
                    // Bandkante aus, und der Abzweig schließt an sie an.
                    if bandCoverage[k] < WaterRender.departureEdgeCoverage { waterDeparturePath.append(k) }
                    let from = ownerNear(k)
                    var x = r, returned = false, open = false
                    while waterDeparturePath.count < maxSteps {
                        waterDeparturePath.append(x)
                        let nx = Int(rec[x])
                        // Senke, Meer oder See: der Lauf endet im offenen Wasser.
                        if nx < 0 || nx >= cnt || h[nx] <= sea
                            || hf[nx] - h[nx] > WaterRender.lakeRawWetDepth {
                            // Ins Meer: das Meer gehört nicht zur Kohärenz-Maske,
                            // der Abzweig bleibt dort eine eigene Komponente (s.
                            // Gate unten). Ein See gehört dazu und trägt ihn.
                            open = nx >= 0 && nx < cnt && h[nx] <= sea
                            // Auch der letzte Schritt ins Wasser braucht seine
                            // Brücke (s. unten), sonst hängt der Abzweig nur
                            // über Eck am See.
                            if nx >= 0 && nx < cnt { waterDeparturePath.append(nx) }
                            break
                        }
                        if pd[nx] > 0 { break }   // trifft einen Abzweig: ebenfalls einer
                        if pnear[nx] >= inBand {
                            // Zurück zum selben Band (oder zu einem ohne Kanal,
                            // etwa dem Delta) ist die Abkürzung; mündet der Lauf
                            // in ein ANDERES Fluss-Band, ist er ein Abzweig.
                            let to = ownerNear(nx)
                            returned = !owned || from < 0 || to < 0 || to == from
                            break
                        }
                        x = nx
                    }
                    if returned { continue }
                    // Intensität wie ein getrackter Lauf aus dem Abfluss der
                    // D8-Zelle. Ein Diagonalschritt bekommt eine Brückenzelle
                    // (die tiefere der beiden Ecken): die Kohärenz-Maske zählt
                    // 4er-Nachbarn, ein Faden aus Diagonalschritten zerfiele dort
                    // in Ein-Zell-Stücke unter dem Gate.
                    var previous = -1
                    for c in waterDeparturePath {
                        let v = WaterRender.streamIntensity(dischargeCells: d8Area[c] / cellArea,
                                                            creekCells: creek)
                        // Die Wasserzelle am Ende malt der See-Kanal bzw. das Meer.
                        let water = h[c] <= sea || hf[c] - h[c] > WaterRender.lakeRawWetDepth
                        if !water { pd[c] = max(pd[c], v) }
                        if open && !water { popen[c] = true }
                        if previous >= 0, previous % n != c % n, previous / n != c / n {
                            let a = (previous / n) * n + c % n, b2 = (c / n) * n + previous % n
                            let bridge = h[a] <= h[b2] ? a : b2
                            pd[bridge] = max(pd[bridge], v)
                            if open { popen[bridge] = true }
                        }
                        previous = c
                    }
                }
            }}}
        }
        // cellSize 0 (keine definierte Schrittweite): keine Fluss-Intensität ohne Zellfläche,
        // sonst pa[k] / 0 = inf >= creek und fehlerhafte Vollaussteuerung auf allen Stream-Map-Zellen.
        if cellArea > 0, cellArea.isFinite {
            // Per-Zelle unabhängig → parallel (bit-identisch zur sequenziellen Schleife).
            sd.withUnsafeMutableBufferPointer { sdb in
            h.withUnsafeBufferPointer { hb in hf.withUnsafeBufferPointer { hfb in
            area.withUnsafeBufferPointer { ab in smap.withUnsafeBufferPointer { smb in
            b.withUnsafeBufferPointer { nb in
            waterDeparture.withUnsafeBufferPointer { db in
                let psd = sdb.baseAddress!, ph = hb.baseAddress!, phf = hfb.baseAddress!
                let pa = ab.baseAddress!, psm = smb.baseAddress!, pnear = nb.baseAddress!
                let pdep = db.baseAddress!
                parallelChunks(cnt) { lo, hi in
                    for k in lo..<hi where phf[k] > sea && ph[k] > sea
                                           && phf[k] - ph[k] <= WaterRender.streamPondTolerance {
                        // Ein Abzweig (s. oben) ist Wasser wie ein getrackter Lauf.
                        psd[k] = pdep[k]
                        let cu = pa[k] / cellArea
                        if cu < creek { continue }
                        // Track-Maske und Abfluss-Abstufung stehen im Kalibrier-
                        // Vertrag (`WaterRender`) statt hier und werden zusammen mit
                        // diesem ausführbaren Pfad headless geprüft (Issues #51/#82).
                        // Abfluss-Vertrauen (#174 C2, wie im Band): ein großer
                        // D8-Lauf ist Wasser, auch wo die Stream-Map ihn nicht
                        // trackt — sonst riss der Hauptlauf in der Übersicht ab.
                        // Nur in den LÜCKEN des Bands: wo ein Band in der Nähe
                        // malt, trägt es den Lauf, und das Vertrauen malte die
                        // D8-Treppe als zweites Wasser daneben und darunter.
                        let trust = WaterRender.ribbonTrust(dischargeCells: cu, referenceCells: creek)
                            * (1 - min(1, pnear[k]))
                        let m = max(WaterRender.trackMask(streamMap: psm[k]), trust)
                        if m <= 0 { continue }
                        psd[k] = max(pdep[k], WaterRender.streamIntensity(dischargeCells: cu, creekCells: creek)
                            * WaterRender.trackWeight(mask: m))
                    }
                }
            }}}}}}}
        }
        // WASSERSPIEGEL-BEWUSST dilatieren: Wasser verbreitert sich nur auf Zellen,
        // deren Bett NAHE am WASSERSPIEGEL (hf) des Nachbarlaufs liegt
        // (|Δ| < barTol, barTol < braidBarHeight — Begründung der Symmetrie am
        // Pass unten). Mittelbänke (Braiding!) und Ufer-/Talkanten
        // bleiben trocken, statt von der Kosmetik-Breite übermalt zu werden —
        // flache Auen und geflutete Ebenen tragen weiter die volle Breiten-
        // Hierarchie (hf, nicht h: seichtes Ponding blockt die Breite nicht).
        // KONTINUITÄT: Intensität dem D8-Empfänger entlang bergab propagieren
        // (leichter Abfall je Zelle, GEKLEMMT auf `continuityFloor`). Die
        // Track-Maske lässt sonst Lücken — seit der Alle-Zellen-Dilatations-Pass
        // weg ist (der überbrückte sie), zerfielen gealterte Läufe in
        // Punktketten. Die Kette endet erst am offenen Wasser (See-Kanal/Meer
        // übernimmt) oder am Kettenende — NICHT mehr, wenn der Abfall die
        // Untergrenze erreicht: mit dem Abbruch dort trug eine Quelle knapp
        // über dem Boden nur (val − floor)/decay ≈ 7 Zellen weit, und der
        // „garantiert durchgängige" Lauf riss in der Praxis genau dann ab, wenn
        // die Track-Maske ohnehin dünn war (User: „kein zusammenhängender
        // Lauf"). Quellen UNTER dem Boden propagieren weiterhin nicht — sonst
        // würde die Klemme isolierten Speckle zu langen Fäden verstärken.
        // 1 Zelle breit; die Verbreiterung darunter gibt nur kräftigen
        // Läufen zusätzliche Breite.
        // TÜMPEL-EINTRITT: ob der Tümpel unter der Kette nasse Wiese ist (dann
        // malt der See-Kanal ihn nicht und der Bach hätte dort eine Lücke),
        // steht erst nach den Komponenten unten fest. Die Kette merkt sich
        // deshalb, wo und mit welchem Wert sie am Tümpel-Rand endet, und läuft
        // dort weiter (`pondEntries`, s. nach der nassen Wiese).
        waterPondEntries.removeAll(keepingCapacity: true)
        for start in 0..<(n * n) where sd[start] > WaterRender.continuityFloor {
            var val = max(sd[start] - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
            var r = rec[start]
            while r >= 0 && r < cnt {
                let ri = Int(r)
                if sd[ri] >= val { break }   // Kette ab hier schon (stärker) gemalt
                // Offenes Wasser erreicht: ab hier malen See-Kanal bzw. Meer.
                if h[ri] <= sea { break }
                if hf[ri] - h[ri] > WaterRender.lakeRawWetDepth {
                    waterPondEntries.append((cell: ri, value: val))
                    break
                }
                sd[ri] = val
                val = max(val - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
                r = rec[ri]
            }
        }
        let barTol = WaterRender.widenBarTolerance
        // Nur kräftige Läufe verbreitern: Bäche bleiben fadendünn (1 Zelle).
        // Der Messarm hält die alte Diamant-Dilatation zum A/B-Vergleich vor;
        // der Betrieb stempelt Scheiben (`RiverWidening`).
        // Die Bank-Toleranz gilt SYMMETRISCH (|Bett − Nachbar-Spiegel| < barTol):
        // einseitig („nicht nennenswert DARÜBER") durfte sich Wasser bergab
        // unbegrenzt verbreitern — an Steilwänden liegt jede Zelle unter dem
        // Spiegel des Laufs darüber, die Dilatation fächerte hangabwärts als
        // Dreiecks-Federn aus, und das gröbere Render-Gitter streckt genau
        // diese Zellen zu großen Splittern (User-Screenshot Jahr 0, steile
        // Canyons). Physisch steht Wasser nie an einer Wand UNTER dem Fluss;
        // auf Ebenen ändert die zweite Schranke nichts (Differenzen ≪ barTol).
        if legacyWiden {
            let widenThresh = WaterRender.widenThresholds
            let widenFalloff = WaterRender.widenFalloff
            for thresh in widenThresh {
                // Liest sd/h/hf, schreibt nur b[k] → zeilenparallel, bit-identisch.
                sd.withUnsafeBufferPointer { sdb in
                b.withUnsafeMutableBufferPointer { bb in
                h.withUnsafeBufferPointer { hb in hf.withUnsafeBufferPointer { hfb in
                    let psd = sdb.baseAddress!, pb = bb.baseAddress!
                    let ph = hb.baseAddress!, phf = hfb.baseAddress!
                    parallelChunks(n) { jLo, jHi in
                    for j in jLo..<jHi {
                        for i in 0..<n {
                            let k = j * n + i
                            var m = psd[k]
                            if i > 0 && psd[k - 1] > thresh && abs(ph[k] - phf[k - 1]) < barTol { m = max(m, psd[k - 1] - widenFalloff) }
                            if i < n - 1 && psd[k + 1] > thresh && abs(ph[k] - phf[k + 1]) < barTol { m = max(m, psd[k + 1] - widenFalloff) }
                            if j > 0 && psd[k - n] > thresh && abs(ph[k] - phf[k - n]) < barTol { m = max(m, psd[k - n] - widenFalloff) }
                            if j < n - 1 && psd[k + n] > thresh && abs(ph[k] - phf[k + n]) < barTol { m = max(m, psd[k + n] - widenFalloff) }
                            pb[k] = m
                        }
                    }
                    }
                }}}}
                swap(&sd, &b)
            }

        } else {
            // Scheibenstempel statt Diamant-Dilatation (Issue #174, „Kästen"):
            // `WaterRender` § „Verbreiterung als Scheibe".
            RiverWidening.widen(sd, into: &b, h: h, hf: hf, receiver: rec, n: n)
            swap(&sd, &b)
        }

        // KORRIDOR unter den Bändern (Issue #31): das Wasser der Mäander und
        // Altarme tragen die Bänder, dieses Feld stempelt dort nur SAUM-
        // Intensität: unter der Wasser-Schwelle (`riverMaskLo`, derselbe Wert ist
        // unten die Kohärenz-Schwelle der Komponenten-Maske), über der
        // Ufer-Schwelle (`shoreLo`). Beide Schwellen und der Saum stehen zusammen
        // in `WaterRender`, damit man sie nicht einzeln verschieben kann. Das Band
        // liegt so in einem weichen Nass-Saum statt an einer harten Kante (die
        // dokumentierte Rückbau-Ursache von f3556c8).
        let haloIntensity = WaterRender.ribbonHaloIntensity
        mdx.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        mdz.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        mstamp.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        // Stempelt den Saum um eine Rasterposition. Als lokale Funktion, weil sie
        // sd/mstamp/mdx/mdz schreibt. `mstamp` ist zugleich die Maske des
        // Raster-Deckels unten.
        func stampCorridor(cx: Int, cy: Int, rad: Int, dirX: Double, dirZ: Double) {
            let jLo = max(0, cy - rad), jHi = min(n - 1, cy + rad)
            let iLo = max(0, cx - rad), iHi = min(n - 1, cx + rad)
            if jLo > jHi || iLo > iHi { return }
            for jj in jLo...jHi {
                for ii in iLo...iHi {
                    let dd = (ii - cx) * (ii - cx) + (jj - cy) * (jj - cy)
                    if dd > rad * rad { continue }
                    let kk = jj * n + ii
                    // Nicht unter die Meeresoberfläche stempeln (Issue #34).
                    // Dort ist die Wassersäule per Definition 0 (Priority-Flood
                    // füllt das Meer nicht auf), der Ufer-Saum also voll
                    // eingeschaltet: der Korridor malte eine HELLE Sandplatte auf
                    // den Meeresgrund, die als rechteckiger Ausleger vor jeder
                    // Mündung stand (im A/B-Screenshot gefunden). Der
                    // Abfluss-Stempel selbst hält sich schon ans Land
                    // (`ph[k] > sea`).
                    if h[kk] <= sea { continue }
                    // Intensität mit der Stream-Map gewichten: wo dem gestempelten
                    // Bett real kein Wasser folgt (verwaiste/verknäulte Linien),
                    // verblasst der Stempel, statt voll zu leuchten.
                    let mM = WaterRender.corridorMask(streamMap: smap[kk])
                    let iM = haloIntensity * WaterRender.corridorWeight(mask: mM)
                    if sd[kk] < iM { sd[kk] = iM }
                    mstamp[kk] = true; mdx[kk] = dirX; mdz[kk] = dirZ
                }
            }
        }
        for (chIndex, ch) in terrain.meander.channels.enumerated() {
            let nodes = ch.nodes
            if nodes.count < 2 { continue }
            // Wie das Band: ohne das lange Endsegment zum Anschluss im
            // Hauptlauf (`renderNodeCount`), sonst lag der Saum als gerade
            // dunkle Linie quer über der Wiese.
            // Ohne Haarnadel-Knoten wie das Band (`hairpinFreeIndices`), sonst
            // lag der Rücklauf-Strich einer Z-Wende als Saum neben dem Band
            // (Review #248).
            let keep = hairpinFreeIndices(nodes, count: renderNodeCount(nodes))
            // Kanäle mit unvollständigem/nicht-endlichem Abfluss oder extremen Koordinaten
            // überspringen, um OOB-Traps und Double-to-Int-Konvertierungsfehler zu verhindern (analog RiverRibbonRenderer).
            guard ch.discharge.count >= nodes.count else { continue }
            guard !nodes.contains(where: {
                !$0.x.isFinite || !$0.z.isFinite || abs($0.x) > 1e9 || abs($0.z) > 1e9
            }) else { continue }
            guard !ch.discharge.prefix(nodes.count).contains(where: { !$0.isFinite || abs($0) > 1e9 }) else { continue }
            // Korridor nur unter einem ECHTEN Band (Bau-Ergebnis des letzten
            // Ribbon-Builds, s. Doc-Kommentar von `bytes`): Saum + Raster-Deckel.
            // Kanäle OHNE Band werden hier GAR NICHT gestempelt — ihr Wasser
            // malt das D8/MFD-Raster oben mit derselben Track-Masken-Disziplin
            // wie die dendritischen Zubringer. Ein voller Stempel wäre die falsche
            // Alternative: sein `corridorWeight`-Boden (0.3 × 0.6 = 0.18) läge
            // ÜBER der Wasser-Schwelle 0.16 und malte in frischen Welten
            // (Stream-Map leer) jede getrasste Linie als blaue Splitter in die
            // Canyonwände. Ohne Eintrag (Struktur-Änderung der Kanalliste seit
            // dem letzten Bau): Saum, der nächste Bau korrigiert.
            guard chIndex >= bandChannelFlags.count || bandChannelFlags[chIndex] else { continue }
            for k in 0..<(keep.count - 1) {
                let i = keep[k], i1 = keep[k + 1]
                let ax = nodes[i].x, az = nodes[i].z, bx = nodes[i1].x, bz = nodes[i1].z
                let q = 0.5 * (ch.discharge[i] + ch.discharge[i1])   // Abfluss (Zellen) am Segment
                // Render-Gate wie beim Abfluss-Feld: Mäander-ENTITÄTEN existieren ab
                // meanderMinCells (85) und migrieren weiter, GEMALT werden Segmente
                // erst ab der Render-Schwelle — sonst stempeln hunderte Mini-Läufe
                // an renderMinCells vorbei (User: „zu viele Flüsse").
                if q < creek { continue }
                // Band-Halbbreite + Rand, damit der Saum das Band ganz umfasst.
                let rad = Int((ribbonHalfWidthCells(q, cfg: terrain.cfg)
                               + WaterRender.ribbonHaloMarginCells).rounded())
                var tx = bx - ax, tz = bz - az
                let tl = (tx * tx + tz * tz).squareRoot(); if tl > 1e-6 { tx /= tl; tz /= tl }
                let steps = max(1, Int(tl.rounded()))
                for s in 0...steps {
                    let t = Double(s) / Double(steps)
                    let cx = Int((ax + (bx - ax) * t).rounded()), cy = Int((az + (bz - az) * t).rounded())
                    stampCorridor(cx: cx, cy: cy, rad: rad, dirX: tx, dirZ: tz)
                }
            }
            // MÜNDUNGS-KORRIDOR (Issue #34): das Band läuft über die
            // Zentrumslinie hinaus bis in die Wasserfläche. Ohne den
            // Saum-Stempel auf demselben Stück malte das D8-Raster dort unter
            // dem Band die sprenklige Raster-Version des Laufs.
            let last = nodes[keep[keep.count - 1]]
            let q = ch.discharge[keep[keep.count - 1]]
            if q >= creek {
                let rad = Int((ribbonHalfWidthCells(q, cfg: terrain.cfg)
                               + WaterRender.ribbonHaloMarginCells).rounded())
                var previousX = last.x, previousZ = last.z
                let prior = nodes[keep[max(0, keep.count - 2)]]
                for point in mouthPath(terrain, fromX: last.x, fromZ: last.z,
                                       dirX: last.x - prior.x, dirZ: last.z - prior.z) {
                    var dirX = point.x - previousX, dirZ = point.z - previousZ
                    let dl = (dirX * dirX + dirZ * dirZ).squareRoot()
                    if dl > 1e-6 { dirX /= dl; dirZ /= dl }
                    stampCorridor(cx: Int(point.x.rounded()), cy: Int(point.z.rounded()),
                                  rad: rad, dirX: dirX, dirZ: dirZ)
                    previousX = point.x; previousZ = point.z
                }
            }
        }
        // Nass-Saum der ALTARME (abgeschnürte Schleifen): ihr Wasser malt das
        // Band, aber nur im Flachwasser (`lakeHandoverFade`). Ein Altarm, der
        // tiefer als `lakeRawWetDepth` gefüllt ist, IST ein kleiner See und wird
        // auch so behandelt (Uferkontur + Komponenten-Fade, #32) — `rawWet`
        // bleibt deshalb unangetastet; eine Ausnahme dort würde genau die tiefen,
        // ISOLIERT liegenden Altarme unsichtbar machen. Dieses Feld steuert nur
        // denselben Saum bei wie unter den Fluss-Bändern, damit auch ein Altarm
        // ein Ufer hat statt einer Farbkante.
        // Filter und Trimmung (nur substanzielle Schleifen, offene Hals-Enden)
        // stehen in `oxbowNodeRange` GEMEINSAM mit der Geometrie
        // (`appendOxbowRibbons`) und dem Gürtel-Material: alle müssen dieselben
        // Schleifen meinen. Gestempelt wird nur auf echter Wassersäule über dem
        // Fuß der Uferkontur.
        for oxbowIndex in terrain.meander.oxbows.indices {
            let oxbow = terrain.meander.oxbows[oxbowIndex]
            guard let nodeRange = oxbowNodeRange(count: oxbow.count) else { continue }
            let age = oxbowIndex < terrain.meander.oxbowAge.count
                ? terrain.meander.oxbowAge[oxbowIndex]
                : 0
            if clamp01(1 - age / WaterRender.oxbowVisibleYears) <= 0 { continue }
            for node in oxbow[nodeRange] {
                guard node.x.isFinite, node.z.isFinite,
                      abs(node.x) < 1e9, abs(node.z) < 1e9 else { continue }
                let centerX = Int(node.x.rounded()), centerY = Int(node.z.rounded())
                for (offsetX, offsetY) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let i = centerX + offsetX, j = centerY + offsetY
                    guard i >= 0, i < n, j >= 0, j < n else { continue }
                    let k = j * n + i
                    guard hf[k] > sea, h[k] > sea,
                          hf[k] - h[k] > WaterRender.pondContourLo else { continue }
                    sd[k] = max(sd[k], haloIntensity)
                    mstamp[k] = true
                }
            }
        }

        // See-Feld (substanzielle Seen, Tiefe > 0.03 — seichte Flutungs-Pfützen
        // NICHT malen, User: „zu viele Seen").
        // KOHÄRENZ-FILTER über Fluss- UND See-Zellen GEMEINSAM: die rauen Braid-
        // Ebenen tragen tausende isolierte Wasser-Fetzen (Pfützen-Cluster +
        // Stream-Map-Patches, seit die Track-Maske Zufallspfade strenger schneidet),
        // die als blaue Punktfelder dithern („zu viele Flüsse/Seen"-Eindruck im
        // gealterten Terrain). Zusammenhängende Wasser-Komponenten (4er-Nachbar-
        // schaft) unter `componentFadeLoCells` bleiben unsichtbar, bis
        // `componentFadeHiCells` steigt die Deckkraft linear (Issue #32: FADE statt
        // hartem Cutoff bei 25 — beim Überschreiten PLOPPTEN wachsende Seen).
        // Echte Flüsse sind dank der Downstream-Propagation LANGE Ketten bis See/Meer,
        // echte Seen große Flächen — beide liegen weit über dem Fenster. Zubringer,
        // die in einen See münden, überleben über die gemeinsame Komponente.
        // Flood-Fill ist O(n²) und läuft eh nur je Frame.
        // Der Fade wirkt auf die beiden Kanäle VERSCHIEDEN: der See-Kanal blendet
        // weich ein (dort lag die Ploppe), der Fluss-Kanal wird nur GEGATET —
        // Herleitung und Fenster in `WaterRender`, headless abgesichert durch
        // `SimCoreTests/WaterRenderTests.swift`.
        rawWet.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        capped.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        // EIN Durchlauf für zwei Dinge, die beide vor der Kohärenz-Maske stehen
        // müssen (jede eigene Vollbild-Schleife kostete hier messbar Zeit):
        //  1. `rawWet` — Schwelle == `WaterRender.lakeRawWetDepth` (0.03,
        //     unverändert): sie ist seit #34 zugleich die Delta-FRONT der
        //     Bänder — der Fächer malt den Apron davor, der See-Kanal die
        //     Fläche dahinter.
        //  2. Korridor-Deckel: unter einem ECHTEN Band darf
        //     auch das D8-Abflussfeld nur Saum-Intensität tragen — die
        //     D8-Drainage folgt dem gecarvten Bett und würde sonst die
        //     „sprenklige" Raster-Version UNTER dem Band rendern. Der Deckel
        //     gilt nur für `mstamp`-Zellen (Band- und Altarm-Korridore):
        //     Kanäle OHNE Band (Strahler-/Kohärenz-Gate) stempeln keinen
        //     Korridor, und ihr D8-Raster-Wasser zu deckeln hieße Saum ohne
        //     Wasser darin.
        // Bank-Schranke (`WaterRender.rasterBarBandReachCells`): Abfluss der
        // sichtbaren Bänder an ihren Zentrumslinien-Zellen.
        let barAge = terrain.barAge
        let barCheck = bandCoverage.count == cnt && barAge.count == cnt
            && cellArea > 0 && cellArea.isFinite
        if barCheck {
            if waterBandQ.count != cnt { waterBandQ = [Double](repeating: 0, count: cnt) }
            waterBandQ.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
            for (chIndex, ch) in terrain.meander.channels.enumerated()
            where chIndex < bandChannelFlags.count && bandChannelFlags[chIndex] {
                for (i, node) in ch.nodes.enumerated() where i < ch.discharge.count {
                    guard node.x.isFinite, node.z.isFinite, ch.discharge[i].isFinite else { continue }
                    let ci = min(max(Int(node.x.rounded()), 0), n - 1)
                    let cj = min(max(Int(node.z.rounded()), 0), n - 1)
                    let k = cj * n + ci
                    if bandCoverage[k] >= WaterRender.rasterBarBandCoverage {
                        waterBandQ[k] = max(waterBandQ[k], ch.discharge[i])
                    }
                }
            }
        }
        let reach = WaterRender.rasterBarBandReachCells
        let bandQ = waterBandQ   // lokal: die Suche liest es je Kandidat bis zu 33² Mal
        for k in 0..<cnt {
            // Raster-Fluss auf einer Bank neben einem Band, das denselben oder
            // einen größeren Fluss trägt: das ist die D8-Abkürzung über den
            // Gleithang, das Band ist hier der Fluss → nur Saum. Gesucht wird
            // nur für die wenigen Bank-Zellen mit Raster-Fluss (Abbruch beim
            // ersten Treffer); ein Vollbild-Maximumfilter kostete gemessen
            // 2 ms je Aufruf.
            // Ein Abzweig kehrt nicht zum Band zurück, er ist keine Abkürzung.
            if barCheck && barAge[k] >= 0 && sd[k] > haloIntensity && waterDeparture[k] == 0 {
                let need = WaterRender.rasterBarBandDischargeRatio * area[k] / cellArea
                let i = k % n, j = k / n
                var found = false
                search: for jj in max(0, j - reach)...min(n - 1, j + reach) {
                    for ii in max(0, i - reach)...min(n - 1, i + reach) where bandQ[jj * n + ii] >= need
                        && bandQ[jj * n + ii] > 0 {
                        found = true; break search
                    }
                }
                if found { sd[k] = haloIntensity }
            }
            // Strandsee (Lagune): Boden unter dem Meer, Spiegel nur eine
            // flache Schwelle darüber. Sie liegt unter der Ozean-Ebene und ist
            // Meerwasser im Bild; als See gemalt stand sie dunkel neben dem
            // Türkis (Befund #174, Delta Seed 1337). `openWaterSurface` liest
            // solche Zellen ebenfalls als Meer.
            let lagoon = h[k] <= sea && hf[k] - sea < WaterRender.lagoonMaxRise
            rawWet[k] = hf[k] > sea && hf[k] - h[k] > WaterRender.lakeRawWetDepth && !lagoon
            // Deckung des Bands an DIESER Zelle (echtes Bau-Ergebnis,
            // s. RiverRibbonRenderer.bandCoverage). Fehlt das Feld (erster
            // Frame vor dem ersten Band-Bau), gilt „voll".
            let cover = k < bandCoverage.count ? bandCoverage[k] : 1.0
            if mstamp[k] && sd[k] > haloIntensity {
                // ANTEILIG statt binär: nur so weit zurücknehmen, wie das
                // Band an dieser Stelle wirklich deckt. Wo sein Alpha
                // ausläuft (Enden-Taper, Abfluss-Rampe, Kohärenz, und an
                // KASKADEN über `WaterRender.cascadeWeight`), behält das
                // Raster sein Wasser — sonst reißt der Lauf dort ab, wo
                // beide Pfade schweigen.
                // Bis #174 C2 stand hier zusätzlich eine eigene
                // Kaskaden-Ausnahme (Max-Gefälle zur 8er-Nachbarschaft,
                // Raster dann ungedeckelt). Die Deckung trägt die
                // Kaskaden-Blende des Bands aber schon; die Zell-Neigung
                // sah dagegen auch das Quergefälle an Talwänden und ließ
                // das Raster unter einem voll deckenden Band stehen:
                // doppeltes Wasser in Zellblöcken (Review #181, Messung:
                // docs/river-belt-render-measurements.md §C).
                sd[k] += (haloIntensity - sd[k]) * cover
                // Als Rest-Kandidat zählt nur, wo das Band wirklich trägt
                // (`remnantMinBandCoverage`). An einer Steilstufe läuft
                // seine Deckung über kleine Werte gegen 0 aus; dort ist
                // das Raster die Kaskade, und ein kleines Stück davon
                // fiele sonst als „Rest-Fleck" auf den Saum zurück.
                if cover >= WaterRender.remnantMinBandCoverage { capped[k] = true }
            }
            // Kohärenz-Maske über die Wasser-Schwelle des Flusskanals: was als
            // Fluss gemalt WÜRDE, zählt für die Komponente.
            mask[k] = rawWet[k] || sd[k] >= WaterRender.riverMaskLo
        }
        componentFade.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
        seen.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        wetMeadow.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        remnantStats.removeAll(keepingCapacity: true)
        waterComponent.removeAll(keepingCapacity: true)
        waterStack.removeAll(keepingCapacity: true)
        let departureOpen = waterDepartureOpen
        for start in 0..<cnt where mask[start] && !seen[start] {
            waterComponent.removeAll(keepingCapacity: true)
            waterStack.removeAll(keepingCapacity: true)
            waterStack.append(start); seen[start] = true
            var allCapped = true
            var departs = false
            while let k = waterStack.popLast() {
                waterComponent.append(k)
                if departureOpen[k] { departs = true }
                // Stehendes Wasser gehört nie zum Rest: ein Mündungs-Korridor
                // reicht in den See, und dessen Fläche malt das Raster.
                if !capped[k] || rawWet[k] { allCapped = false }
                let i = k % n, j = k / n
                if i > 0 && mask[k - 1] && !seen[k - 1] { seen[k - 1] = true; waterStack.append(k - 1) }
                if i < n - 1 && mask[k + 1] && !seen[k + 1] { seen[k + 1] = true; waterStack.append(k + 1) }
                if j > 0 && mask[k - n] && !seen[k - n] { seen[k - n] = true; waterStack.append(k - n) }
                if j < n - 1 && mask[k + n] && !seen[k + n] { seen[k + n] = true; waterStack.append(k + n) }
            }
            // REST-FLECKEN am Band (Issue #174 C): eine kleine Komponente, die
            // NUR aus anteilig gedeckelten Korridor-Zellen besteht (Band deckt
            // dort, aber nicht voll), ist kein eigener Lauf, sondern der
            // Raster-Rest unter einer Bandkante. Korridor-Zellen sind vom
            // Kohärenz-Gate ausgenommen; diese Reste standen deshalb als
            // blaue Flecken neben den Bändern (Messreihe §A: 95 % der
            // sichtbaren Fluss-Fragmente unter 50 Zellen liegen ≤ 2 Zellen
            // an einem Band). Sie fallen auf den Saum zurück und werden
            // nasse Wiese. `capped` heißt: das Band deckt dort mindestens
            // `remnantMinBandCoverage`. Kaskaden-Zellen, an denen das Band
            // ausblendet, erreichen die Schwelle nicht (eine eigene
            // Kaskaden-Ausnahme gibt es seit #174 C2 nicht mehr, s. o.): die
            // Raster-Übergabe an Steilstrecken bleibt unberührt.
            if allCapped && waterComponent.count < WaterRender.wetMeadowMaxCells {
                remnantStats.append(waterComponent.count)
                for k in waterComponent {
                    if sd[k] > haloIntensity { sd[k] = haloIntensity }
                    wetMeadow[k] = true
                }
                continue
            }
            // Ein Abzweig, der vom Band bis ins Meer läuft, ist kein Speckle,
            // auch wenn er kurz ist (das Meer zählt nicht zur Komponente, ein
            // See schon). Ein kurzer zwischen zwei Bändern bleibt unter dem
            // Gate: dort tragen die Bandkanten das Bild.
            let fade = departs ? 1 : WaterRender.componentFade(cells: waterComponent.count)
            if fade > 0 {
                for k in waterComponent { componentFade[k] = fade }
            }
        }
        // NASSE WIESE statt Tümpel-Teppich (Issue #174 C): stehendes Wasser
        // (`rawWet`) als EIGENE Komponenten, ohne die Zubringer — ein Tümpel,
        // den ein Bach mit dem Flussnetz verbindet, bleibt ein Tümpel. Kleine
        // Tümpel ohne Band-/Altarm-Korridor malt der See-Kanal nicht; sie
        // gehen als `wetMeadow` an Material und Schutzmaske. Der Korridor
        // liegt mit Saum-Intensität außerhalb von `rawWet` (Mündungs-
        // Korridore reichen dagegen IN den See), deshalb zählt auch der
        // 4er-Nachbar. Die Fluss-Intensität der Zellen bleibt unberührt.
        seen.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: false, count: cnt) }
        componentStats.removeAll(keepingCapacity: true)
        for start in 0..<cnt where rawWet[start] && !seen[start] {
            waterComponent.removeAll(keepingCapacity: true)
            waterStack.removeAll(keepingCapacity: true)
            waterStack.append(start); seen[start] = true
            var banded = false
            while let k = waterStack.popLast() {
                waterComponent.append(k)
                let i = k % n, j = k / n
                if mstamp[k] || (i > 0 && mstamp[k - 1]) || (i < n - 1 && mstamp[k + 1])
                    || (j > 0 && mstamp[k - n]) || (j < n - 1 && mstamp[k + n]) {
                    banded = true
                }
                if i > 0 && rawWet[k - 1] && !seen[k - 1] { seen[k - 1] = true; waterStack.append(k - 1) }
                if i < n - 1 && rawWet[k + 1] && !seen[k + 1] { seen[k + 1] = true; waterStack.append(k + 1) }
                if j > 0 && rawWet[k - n] && !seen[k - n] { seen[k - n] = true; waterStack.append(k - n) }
                if j < n - 1 && rawWet[k + n] && !seen[k + n] { seen[k + n] = true; waterStack.append(k + n) }
            }
            let visible = waterComponent.contains { componentFade[$0] > 0 }
            componentStats.append(ComponentStat(cells: waterComponent.count,
                                                banded: banded, visible: visible))
            if WaterRender.isWetMeadow(pondCells: waterComponent.count, banded: banded) {
                for k in waterComponent { wetMeadow[k] = true }
            }
        }
        // BACH DURCH NASSE WIESE: die Kontinuitäts-Kette oben endet an jedem
        // Tümpel-Rand, weil dort der See-Kanal übernimmt. Bei nasser Wiese
        // malt er nicht, und der Bach risse an ihr ab (Review #174 C): Fluss-
        // Pass und Kette lassen die Tümpel-Zellen aus, hinter dem Tümpel
        // beginnt der Bach neu. Die Kette läuft deshalb durch die Wiese weiter,
        // mit derselben Regel wie oben (Abfall je Zelle, geklemmt, Ende an
        // einer stärker gemalten Zelle, am Meer oder an einem Tümpel, der
        // Wasser BLEIBT). Der Tümpel selbst bleibt Wiese: es ist ein Faden
        // von einer Zelle, kein See-Gate.
        for entry in waterPondEntries where wetMeadow[entry.cell] {
            var val = entry.value
            var ri = entry.cell
            while sd[ri] < val {
                sd[ri] = val
                val = max(val - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
                let r = rec[ri]
                guard r >= 0 && r < cnt else { break }
                ri = Int(r)
                if h[ri] <= sea { break }
                if hf[ri] - h[ri] > WaterRender.lakeRawWetDepth && !wetMeadow[ri] { break }
            }
        }

        // G-Kanal = See-GATE statt Tiefen-Rampe (Issue #32): WO ein See sichtbar
        // ist (inkl. Komponenten-Fade), sagt dieses Feld — die FORM der Uferlinie
        // und die Tiefe rechnet der Renderer aus waterLevel − h (volle
        // Sim-Auflösung, bilinear). Ein zell-binär geschwelltes Tiefenfeld kann
        // nach Blur + Smoothstep nur Zell-Treppen liefern; das Gate darf grob
        // sein, die Kontur aus der Wassersäule schneidet es zu.
        sd.withUnsafeMutableBufferPointer { sdb in
        lk.withUnsafeMutableBufferPointer { lkb in
        mstamp.withUnsafeBufferPointer { msb in
        componentFade.withUnsafeBufferPointer { cfb in
        rawWet.withUnsafeBufferPointer { rwb in
        wetMeadow.withUnsafeBufferPointer { wmb in
            let pwm = wmb.baseAddress!
            let psd = sdb.baseAddress!, plk = lkb.baseAddress!
            let pms = msb.baseAddress!, pcf = cfb.baseAddress!
            let prw = rwb.baseAddress!
            plk.update(repeating: 0, count: cnt)
            parallelChunks(cnt) { lo, hi in
                for k in lo..<hi {
                    // Fluss-Kanal: GATE, kein weicher Fade. Er ist eine
                    // Intensität, und sein Unter-Wasser-Bereich IST das Saum-Fenster —
                    // ein skalierter voller Lauf (stream 0.15) malt sandbraunen Saum ohne
                    // Wasser darin. `WaterRender.streamGate` schaltet erst ab der Fade-
                    // Höhe, bei der ein voller Lauf schon deckt (28 Zellen).
                    // Der Ribbon-Saum (WaterRender.ribbonHaloIntensity) ist davon
                    // ausgenommen: Korridor-Zellen sind per Definition Teil eines echten
                    // Laufs (Zentrumslinie), nicht Speckle (Issue #31).
                    // Seit #174 gilt die Ausnahme nur für den Saum selbst: was ein
                    // Korridor darüber trägt (D8-Raster neben der Bandkante, wo
                    // das Band nicht deckt), unterliegt dem Gate wie überall —
                    // sonst standen Ein- bis Drei-Zell-Flecken als runde blaue
                    // Punkte mit Uferring neben den Bändern.
                    let gate = WaterRender.streamGate(componentFade: pcf[k])
                    if pms[k] {
                        if gate == 0 && psd[k] > haloIntensity { psd[k] = haloIntensity }
                    } else {
                        psd[k] *= gate
                    }
                    // See-Kanal: weicher Fade (Issue #32) — und NICHT vom Korridor
                    // ausgenommen, ein Ribbon-Korridor darf keine Kleinst-Pfütze als See
                    // malen.
                    if prw[k] && !pwm[k] { plk[k] = pcf[k] }
                }
            }
        }}}}}}
        // RÄUMLICH glätten: die Felder sind zell-binär geschwellt (creek/Tiefe) →
        // ohne Glättung wirken Flussränder und Seeufer als Pixel-Grieß. max(Kern,
        // 3×3-Blur) statt reinem Blur: die Kern-Intensität bleibt voll (sonst
        // verblassen dünne Läufe in der Übersicht), nur die Ränder bekommen einen
        // weichen Saum.
        func blur3(_ src: [Double], into dst: inout [Double]) {
            // Schreibt nur dst[k] → zeilenparallel, bit-identisch.
            src.withUnsafeBufferPointer { sb in
            dst.withUnsafeMutableBufferPointer { db in
                let ps = sb.baseAddress!, pd = db.baseAddress!
                parallelChunks(n) { jLo, jHi in
                for j in jLo..<jHi {
                    for i in 0..<n {
                        let k = j * n + i
                        var s = 0.0, c = 0.0
                        for dj in max(0, j-1)...min(n-1, j+1) {
                            for di in max(0, i-1)...min(n-1, i+1) {
                                s += ps[dj * n + di]; c += 1
                            }
                        }
                        pd[k] = s / c
                    }
                }
                }
            }}
        }
        func blurMax(_ field: inout [Double], passes: Int) {
            for _ in 0..<passes {
                blur3(field, into: &blur)
                field.withUnsafeMutableBufferPointer { fb in
                blur.withUnsafeBufferPointer { bb in
                    let pf = fb.baseAddress!, pb = bb.baseAddress!
                    parallelChunks(cnt) { lo, hi in
                        for k in lo..<hi { pf[k] = max(pf[k], pb[k]) }
                    }
                }}
            }
        }
        if blurred {
            blurMax(&sd, passes: Self.streamBlurPasses)
            blurMax(&lk, passes: Self.lakeBlurPasses)
        }

        // Per-Zelle unabhängig → parallel, bit-identisch.
        out.withUnsafeMutableBufferPointer { ob in
        rec.withUnsafeBufferPointer { rcb in
        sd.withUnsafeBufferPointer { sdb in
        lk.withUnsafeBufferPointer { lkb in
        mstamp.withUnsafeBufferPointer { msb in
        mdx.withUnsafeBufferPointer { mdxb in
        mdz.withUnsafeBufferPointer { mdzb in
            let pout = ob.baseAddress!, prec = rcb.baseAddress!
            let psd = sdb.baseAddress!, plk = lkb.baseAddress!
            let pms = msb.baseAddress!, pmdx = mdxb.baseAddress!, pmdz = mdzb.baseAddress!
            parallelChunks(cnt) { lo, hi in
            for k in lo..<hi {
                // Richtung: gestempelte Mäander-Tangente, sonst rohe D8-Nachbardifferenz
                // (∈ {-1,0,1}, nicht normiert).
                var dx = 0.0, dz = 0.0
                if pms[k] {
                    dx = pmdx[k]; dz = pmdz[k]
                } else {
                    let r = prec[k]
                    if r >= 0 && r < cnt { dx = Double(Int(r) % n - k % n); dz = Double(Int(r) / n - k / n) }
                }
                let o = k * 4
                pout[o] = byte01(psd[k])
                pout[o + 1] = byte01(plk[k])
                pout[o + 2] = byte01(min(1, max(-1, dx)) * 0.5 + 0.5)
                pout[o + 3] = byte01(min(1, max(-1, dz)) * 0.5 + 0.5)
            }
            }
        }}}}}}}
        // Der Byte-Puffer bleibt über den `defer`-Rücktausch im Renderer und
        // wird wiederverwendet; `[UInt8]` teilt ihn per CoW.
        return out
    }
}
