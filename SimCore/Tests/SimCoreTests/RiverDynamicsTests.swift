import XCTest
@testable import SimCore

/// Wächter für die Fluss-Dynamik (Multi-Flow-Drainage → Braiding-Fundament).
/// Misst objektiv, dass `areaMFD` (a) deterministisch ist, (b) jede Zelle
/// mindestens sich selbst trägt, (c) die Kanalkarte STABILER macht als das
/// D8-Netz (= weniger „Springen") und (d) strukturell Aufspaltungen zulässt,
/// die D8 prinzipiell nicht darstellen kann. Kalibriert bei n≤200 für Tempo.
final class RiverDynamicsTests: XCTestCase {

    private func cfg(n: Int) -> SimConfig {
        var c = SimConfig(); c.n = n; c.world = calibrationWorld
        c.rangeLandform = calibrationRangeLandform  // Großform vor #174
        c.meanderBelt = calibrationMeanderBelt      // Mäander-Mechanik vor #174
        return c
    }

    /// Kanalzellen: Land mit Einzugsgebiet ≥ `creek` Zellen. (Der Renderer nutzt
    /// braidMinCells=120; das Default 30 hier hält die älteren MFD-Metriken stabil.)
    private func channelSet(_ t: Terrain, area: [Double], creek: Double = 30) -> Set<Int> {
        let cellArea = t.cfg.cellSize * t.cfg.cellSize
        var s = Set<Int>()
        for k in 0..<t.cfg.count where t.hf[k] > t.cfg.sea && t.h[k] > t.cfg.sea {
            if area[k] / cellArea >= creek { s.insert(k) }
        }
        return s
    }

    private func jaccard(_ a: Set<Int>, _ b: Set<Int>) -> Double {
        if a.isEmpty && b.isEmpty { return 1 }
        let u = a.union(b).count
        return u == 0 ? 1 : Double(a.intersection(b).count) / Double(u)
    }

    /// Gleicher Seed → bit-identisches MFD-Feld, auch nach Simulation.
    func testMFDDeterminism() {
        let a = Terrain(config: cfg(n: 96), seed: 4242)
        let b = Terrain(config: cfg(n: 96), seed: 4242)
        for _ in 0..<5 { a.step(dtYears: 1000); b.step(dtYears: 1000) }
        XCTAssertEqual(a.areaMFD, b.areaMFD, "areaMFD muss deterministisch sein")
    }

    /// Jede Landzelle trägt mindestens ihren eigenen Startwert (untere Schranke).
    /// Mit gewichtetem Abfluss (Issue #9/#10) ist das `cellArea · rainWeight[k]`
    /// statt `cellArea` — eine Zelle im Regenschatten trägt weniger als ihre
    /// Fläche bei. Die Schranke selbst ist unverändert: was eine Zelle einspeist,
    /// muss sie auch führen.
    func testMFDCarriesSelf() {
        let t = Terrain(config: cfg(n: 96), seed: 777)
        for k in 0..<t.cfg.count where t.hf[k] > t.cfg.sea {
            XCTAssertGreaterThanOrEqual(t.areaMFD[k], ownContribution(t, k) - 1e-9,
                                        "areaMFD darf nie unter den eigenen Startwert fallen")
        }
    }

    /// Startwert der Akkumulation für Zelle `k` (s. `Terrain.seedFlowAccumulator`).
    /// Liest `flowWeight` und nicht `rainWeight`: seit Issue #36 trägt das Gewicht
    /// zusätzlich das Schmelzwasser, und die Regel ist für beide Netze dieselbe.
    private func ownContribution(_ t: Terrain, _ k: Int) -> Double {
        let cellArea = t.cfg.cellSize * t.cfg.cellSize
        let w = t.flowWeight
        return w.isEmpty ? cellArea : cellArea * w[k]
    }

    func testMFDMayUseASlowerRenderCadence() {
        var c = cfg(n: 64)
        c.mfdUpdateInterval = 2
        c.braidingEnabled = false
        let t = Terrain(config: c, seed: 777)
        let before = t.areaMFD

        // Der erste Schritt lässt das reine Render-/Braiding-Feld stehen;
        // D8/Seen werden trotzdem in jedem `step` neu berechnet.
        t.step(dtYears: 1)
        XCTAssertEqual(t.areaMFD, before)

        t.step(dtYears: 1)
        for k in 0..<t.cfg.count where t.hf[k] > t.cfg.sea {
            XCTAssertGreaterThanOrEqual(t.areaMFD[k], ownContribution(t, k) - 1e-9)
        }
    }

    func testSpatialCutoffIndexMatchesReferenceOrder() {
        var reference = cfg(n: 32)
        reference.meanderSmooth = 0
        reference.meanderNodeSpacing = 1
        reference.meanderNeckDist = 2
        var indexed = reference
        indexed.meanderSpatialCutoffIndex = true
        let nodes = [
            MeanderNode(x: 0, z: 0), MeanderNode(x: 1, z: 0),
            MeanderNode(x: 2, z: 0), MeanderNode(x: 3, z: 0),
            MeanderNode(x: 4, z: 0), MeanderNode(x: 4, z: 1),
            MeanderNode(x: 3, z: 1), MeanderNode(x: 1, z: 1),
            MeanderNode(x: 0, z: 1),
        ]
        let channel = RiverChannel(nodes: nodes, discharge: [Double](repeating: 100, count: nodes.count))
        let a = MeanderState(); a.channels = [channel]
        let b = MeanderState(); b.channels = [channel]

        a.migrate(dt: 0, config: reference)
        b.migrate(dt: 0, config: indexed)

        XCTAssertEqual(b.channels[0].nodes, a.channels[0].nodes)
        XCTAssertEqual(b.channels[0].discharge, a.channels[0].discharge)
        XCTAssertEqual(b.oxbows, a.oxbows)
    }

    /// KERN-METRIK gegen das „Springen": Über einen kleinen Zeitschritt bewegt sich
    /// die MFD-Kanalkarte WENIGER als die D8-Kanalkarte (stetige Gewichte statt
    /// argmax-Kippen). Baseline gemessen: D8 würfelt ~27% der Empfänger je Update.
    func testMFDReducesChannelJitter() {
        let t = Terrain(config: cfg(n: 200), seed: 1337)
        while t.years < 10_000 - 1e-6 { t.step(dtYears: 1000) }

        let d8Before = channelSet(t, area: t.area)
        let mfdBefore = channelSet(t, area: t.areaMFD)
        let recBefore = t.snapshotReceivers()
        t.step(dtYears: 100)
        let d8After = channelSet(t, area: t.area)
        let mfdAfter = channelSet(t, area: t.areaMFD)

        let d8J = jaccard(d8Before, d8After)      // 1 = unverändert, klein = springt
        let mfdJ = jaccard(mfdBefore, mfdAfter)
        let recChurn = 1 - t.receiverAgreement(with: recBefore)
        print(String(format: "[MFD] Kanal-Jaccard über +100 J.: D8=%.4f  MFD=%.4f  (D8-Empfänger-Churn=%.4f)",
                     d8J, mfdJ, recChurn))
        // MFD darf nicht instabiler sein als D8 (i. d. R. deutlich stabiler).
        XCTAssertGreaterThanOrEqual(mfdJ, d8J - 0.02,
                                    "MFD-Kanalkarte darf nicht stärker springen als D8")
    }

    /// WÄCHTER: Mäander im Produktions-Pfad bleibt über die Zeit STABIL (Sinuosität
    /// gedeckelt statt weglaufend — der frühere Fehlermodus war Sinu → 26) und bildet
    /// dynamisch Altarme. Ersetzt die geparkten Skips, jetzt auf dem sanften Terrain.
    func testMeanderProductionStable() {
        var c = SimConfig(); c.n = 256; c.world = calibrationWorld // Produktions-Defaults (meanderEnabled/Migration/Deckel)
        // Wächter des GLOBALEN Sinuositäts-Deckels der Mechanik vor #174; der
        // Gürtel ersetzt ihn durch örtliche Sättigung und hat eigene Wächter
        // (`MeanderBeltTests.testLongRunStaysBoundedWithBothCutoffs`).
        c.rangeLandform = calibrationRangeLandform
        c.meanderBelt = calibrationMeanderBelt
        let t = Terrain(config: c, seed: 1337)
        var everOxbow = false
        var maxSinuEver = 0.0
        var yr = 0
        while yr < 80_000 {
            t.step(dtYears: 1000); yr += 1000
            for ch in t.meander.channels { maxSinuEver = max(maxSinuEver, ch.sinuosity) }
            if !t.meander.oxbows.isEmpty { everOxbow = true }
            // Deckel wirkt in JEDEM Schritt: kein Lauf tangelt zum Knäuel.
            XCTAssertLessThan(maxSinuEver, 5.0, "Sinuosität läuft weg (Deckel wirkt nicht): \(maxSinuEver)")
        }
        XCTAssertTrue(everOxbow, "über 80k Jahre entstanden keine Altarme")
        XCTAssertLessThan(t.maxHeight(), 1.0, "Terrain-Runaway unter Mäander")
        XCTAssertGreaterThan(t.landRelief(), 0.30, "Terrain eingeebnet unter Mäander")
    }

    // MARK: - Mäander ↔ Droplet-Reconciliation

    /// Bett-Statistik der Mäander-Kanalzellen gegen die umgebende Aue:
    /// Referenzhöhe = Mittel der Nicht-Kanal-Landzellen im Ring (Chebyshev-Abstand 3,
    /// also außerhalb der Bank-Zone meanderBankWidth=1.6). `depth` = Ref − h → positiv
    /// heißt EINGETIEFT. `filled` = Anteil der Kanalzellen, die über ihrer Aue liegen
    /// (= zugeschüttetes/aufgeschüttetes Bett — der Reconciliation-Fehlermodus).
    private func bedStats(_ t: Terrain) -> (count: Int, depth: Double, filled: Double) {
        let n = t.cfg.n
        var sum = 0.0, cnt = 0, filled = 0
        for k in 0..<t.cfg.count where t.isChannel[k] && t.h[k] > t.cfg.sea {
            let i = k % n, j = k / n
            if i < 3 || i >= n - 3 || j < 3 || j >= n - 3 { continue }
            var refSum = 0.0, refN = 0
            for dj in -3...3 {
                for di in -3...3 {
                    if max(abs(di), abs(dj)) != 3 { continue }
                    let nb = (j + dj) * n + (i + di)
                    if t.isChannel[nb] || t.h[nb] <= t.cfg.sea { continue }
                    refSum += t.h[nb]; refN += 1
                }
            }
            if refN < 6 { continue }
            let d = refSum / Double(refN) - t.h[k]
            sum += d; cnt += 1
            if d < 0 { filled += 1 }
        }
        return (cnt, cnt == 0 ? 0 : sum / Double(cnt), cnt == 0 ? 0 : Double(filled) / Double(cnt))
    }

    /// WÄCHTER Reconciliation (Mäander ↔ Droplet): Die `isChannel`-Maske wirkt im
    /// PRODUKTIONS-Pfad (hydraulicEnabled) — vorher kannte sie nur der Grid-Pfad
    /// (`transportLimited`), sodass die Tropfen das gecarvte Mäanderbett wieder
    /// zuschütteten. Vergleich gegen die ungedämpfte Referenz (channelDepositDamp
    /// = 1.0 = Zustand vor der Kopplung), gleicher Seed.
    /// Gemessen (n=256, seed 1337, 20k J.): Bett-Tiefe +0.0156 → +0.0222 (+43%),
    /// verlandete Betten 7.3% → 3.5%. Über 3 Seeds × 150k J. konsistent
    /// (Tiefe +25…+57%, Verlandung 13–15% → 7–10%), Relief/maxH unverändert.
    func testChannelBedSurvivesDroplets() {
        var cOn = SimConfig(); cOn.n = 256; cOn.world = calibrationWorld
        cOn.rangeLandform = calibrationRangeLandform  // Großform vor #174
        cOn.meanderBelt = calibrationMeanderBelt      // Mäander-Mechanik vor #174
        var cOff = cOn
        cOff.hydraulic.channelDepositDamp = 1.0 // = Zustand vor der Reconciliation
        let tOn = Terrain(config: cOn, seed: 1337)
        let tOff = Terrain(config: cOff, seed: 1337)
        // Über die Zeit gemittelt (Betten wandern, Einzel-Schnappschüsse rauschen).
        var dOn = 0.0, dOff = 0.0, fOn = 0.0, fOff = 0.0, samples = 0.0
        while tOn.years < 20_000 - 1e-6 {
            tOn.step(dtYears: 1000); tOff.step(dtYears: 1000)
            if Int(tOn.years) % 4000 != 0 { continue }
            let a = bedStats(tOn), b = bedStats(tOff)
            dOn += a.depth; fOn += a.filled
            dOff += b.depth; fOff += b.filled
            samples += 1
        }
        dOn /= samples; dOff /= samples; fOn /= samples; fOff /= samples
        print(String(format: "[RECON] Bett-Tiefe an=%+.5f aus=%+.5f | verlandete Betten an=%.1f%% aus=%.1f%%",
                     dOn, dOff, fOn * 100, fOff * 100))
        // 1) Das Bett ist überhaupt eingetieft (Referenzhöhe der Aue über dem Bett).
        XCTAssertGreaterThan(dOn, 0.015, "Mäanderbett ist nicht eingetieft — Tropfen füllen es zu")
        // 2) …und zwar deutlich tiefer als ohne die Kopplung (Marge zur Kalibrierung:
        //    gemessen ×1.43 hier, ×1.25…1.57 über 3 Seeds/150k).
        XCTAssertGreaterThan(dOn, dOff * 1.20, "Kanalmaske wirkt im Droplet-Pfad nicht")
        // 3) Deutlich weniger verlandete Betten als ohne Kopplung (gemessen ×0.48).
        XCTAssertLessThan(fOn, fOff * 0.75, "Kopplung verhindert das Zuschütten der Betten nicht")
        // Terrain bleibt gesund (dieselben Schwellen wie LongRunCollapse).
        XCTAssertLessThan(tOn.maxHeight(), 1.0, "Terrain-Runaway unter der Kanal-Dämpfung")
        XCTAssertGreaterThan(tOn.landRelief(), 0.30, "Terrain eingeebnet unter der Kanal-Dämpfung")
    }

    /// Rückwärtskompatibilität: OHNE Maske (leeres Array) rechnet `Hydraulic.erode`
    /// bit-identisch wie vor der Reconciliation — die Kopplung ist opt-in.
    func testDropletUnchangedWithoutMask() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 99)
        var h = t.h, rock = t.rock, sed = t.sed
        var h2 = h, rock2 = rock, sed2 = sed
        var trk = [Double](repeating: 0, count: c.count)
        var trk2 = trk
        Hydraulic.erode(h: &h, rock: &rock, sed: &sed, n: c.n, count: 2000, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        Hydraulic.erode(h: &h2, rock: &rock2, sed: &sed2, n: c.n, count: 2000, seed: 7,
                        floor: c.floor, p: c.hydraulic,
                        channel: [Bool](repeating: false, count: c.count), track: &trk2)
        XCTAssertEqual(h, h2, "leere Maske und all-false-Maske müssen identisch rechnen")
    }

    /// Randfälle und Puffer-Mismatches: `Hydraulic.erode` bricht bei ungültigen
    /// Zellzahlen oder fehlerhaften Hauptpuffern sicher ab (keine Veränderung, kein Crash),
    /// schützt vor nicht-positiven Erosionsradien (`erodeRadius <= 0`) ohne NaN/Trap
    /// und ignoriert ungültige Empfänger-Indizes. Optionale Puffer falscher
    /// Länge sind seit Issue #267 KEIN stiller No-op mehr, sondern ein
    /// `precondition`-Abbruch — s. `testOptionalBufferLengthCheckNamesOffenders`.
    func testDropletHandlesEdgeCasesAndBufferMismatches() {
        var c = SimConfig(); c.n = 32; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 99)
        var h = t.h, rock = t.rock, sed = t.sed
        let hOrig = h, rockOrig = rock, sedOrig = sed
        var trk = [Double](repeating: 0, count: c.count)

        // 1. Ungültige Tropfenzahl oder zu kleines Gitter: No-op
        Hydraulic.erode(h: &h, rock: &rock, sed: &sed, n: c.n, count: 0, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        XCTAssertEqual(h, hOrig)
        Hydraulic.erode(h: &h, rock: &rock, sed: &sed, n: 2, count: 10, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        XCTAssertEqual(h, hOrig)

        // 2. Mismatch der Hauptpuffer (h, rock, sed): No-op statt Out-of-Bounds-Crash
        var hShort = Array(h.prefix(10))
        Hydraulic.erode(h: &hShort, rock: &rock, sed: &sed, n: c.n, count: 10, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        XCTAssertEqual(hShort, Array(hOrig.prefix(10)))
        XCTAssertEqual(rock, rockOrig)
        XCTAssertEqual(sed, sedOrig)

        // 3. Nicht-positive Erosionsradien (0 und -1) dürfen weder trappen noch NaNs erzeugen
        for badRadius in [0, -1] {
            var hBadR = hOrig, rockBadR = rockOrig, sedBadR = sedOrig
            var trkBadR = trk
            var pBadR = c.hydraulic
            pBadR.erodeRadius = badRadius
            Hydraulic.erode(h: &hBadR, rock: &rockBadR, sed: &sedBadR, n: c.n, count: 50, seed: 7,
                            floor: c.floor, p: pBadR, track: &trkBadR)
            XCTAssertTrue(hBadR.allSatisfy(\.isFinite), "Erosion mit erodeRadius \(badRadius) muss endlich bleiben")
            XCTAssertTrue(rockBadR.allSatisfy(\.isFinite))
            XCTAssertTrue(sedBadR.allSatisfy(\.isFinite))
        }

        // 4. LEERE optionale Puffer (auch `track`) heißen „aus": kein Zugriff, kein Crash.
        var hNoTrack = hOrig, rockNoTrack = rockOrig, sedNoTrack = sedOrig
        var noTrack: [Double] = []
        Hydraulic.erode(h: &hNoTrack, rock: &rockNoTrack, sed: &sedNoTrack, n: c.n, count: 50, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &noTrack)
        XCTAssertTrue(hNoTrack.allSatisfy(\.isFinite))
        XCTAssertTrue(noTrack.isEmpty, "leerer track-Puffer darf nicht wachsen")

        // 5. Ungültige Empfänger-Indizes (r >= n * n) führen bei See-Traversierung nicht zum OOB-Crash
        var hLake = hOrig, rockLake = rockOrig, sedLake = sedOrig
        var trkLake = trk
        let badReceiver = [Int32](repeating: Int32(c.count + 100), count: c.count)
        let deepHf = hLake.map { $0 + 1.0 }
        Hydraulic.erode(h: &hLake, rock: &rockLake, sed: &sedLake, n: c.n, count: 50, seed: 7,
                        floor: c.floor, p: c.hydraulic,
                        hf: deepHf, receiver: badReceiver, track: &trkLake)
        XCTAssertTrue(hLake.allSatisfy(\.isFinite))

        // 6. See-Interaktion mit gültigem hf aber leerem receiver (Kette fehlt): Tropfen endet sicher
        var hLakeNoRec = hOrig, rockLakeNoRec = rockOrig, sedLakeNoRec = sedOrig
        var trkLakeNoRec = trk
        Hydraulic.erode(h: &hLakeNoRec, rock: &rockLakeNoRec, sed: &sedLakeNoRec, n: c.n, count: 50, seed: 7,
                        floor: c.floor, p: c.hydraulic,
                        hf: deepHf, receiver: [], track: &trkLakeNoRec)
        XCTAssertTrue(hLakeNoRec.allSatisfy(\.isFinite))
    }

    /// Die Längenregel der optionalen Tropfen-Puffer (Issue #267): leer = aus,
    /// volle Länge = an, alles andere ist ein Aufruferfehler. `Hydraulic.erode`
    /// bricht dann per `precondition` ab; den Abbruch kann XCTest nicht fangen,
    /// deshalb prüft der Test die Regel an der reinen Funktion dahinter.
    func testOptionalBufferLengthCheckNamesOffenders() {
        let cells = 1024
        XCTAssertEqual(Hydraulic.mismatchedOptionalBuffers([:], cells: cells), [])
        XCTAssertEqual(Hydraulic.mismatchedOptionalBuffers(
            ["track": cells, "hf": 0, "channel": cells, "bedLocked": 0], cells: cells), [],
                       "leer und volle Länge sind beide gültig")
        XCTAssertEqual(Hydraulic.mismatchedOptionalBuffers(
            ["track": 5, "hf": 0, "stream": cells - 1, "channel": cells, "bedLocked": cells + 1],
            cells: cells), ["track", "stream", "bedLocked"],
                       "falsche Längen werden in Übergabe-Reihenfolge benannt")
    }

    /// Leere optionale Puffer bedeuten weiter „aus" (Issue #267): die Charge
    /// rechnet bit-gleich zu voll langen Puffern mit NEUTRALEM Inhalt — keine
    /// Kanalzelle, Dämpfer 1, nichts gesperrt, Referenzgestein, konstantes
    /// Abfluss-Gewicht, kein See (`hf` weit unter dem Gelände), keine
    /// etablierten Läufe.
    func testEmptyOptionalBuffersStillMeanOff() {
        var c = SimConfig(); c.n = 96; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 99)
        var h = t.h, rock = t.rock, sed = t.sed
        var h2 = h, rock2 = rock, sed2 = sed
        var trk: [Double] = []
        var trk2 = [Double](repeating: 0, count: c.count)
        Hydraulic.erode(h: &h, rock: &rock, sed: &sed, n: c.n, count: 2000, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        Hydraulic.erode(h: &h2, rock: &rock2, sed: &sed2, n: c.n, count: 2000, seed: 7,
                        floor: c.floor, p: c.hydraulic,
                        hf: [Double](repeating: -1e9, count: c.count),
                        receiver: [Int32](repeating: -1, count: c.count),
                        stream: [Double](repeating: 0, count: c.count),
                        channel: [Bool](repeating: false, count: c.count),
                        depositDamp: [Double](repeating: 1, count: c.count),
                        bedLocked: [Bool](repeating: false, count: c.count),
                        flowWeight: [Double](repeating: 1, count: c.count),
                        erodibility: [Double](repeating: 1, count: c.count),
                        track: &trk2)
        // Bool statt Feldvergleich: die Fehlermeldung druckte sonst 9216 Werte.
        func bitEqual(_ a: [Double], _ b: [Double]) -> Bool {
            a.elementsEqual(b) { $0.bitPattern == $1.bitPattern }
        }
        XCTAssertFalse(bitEqual(h, t.h), "Testaufbau: die Charge hat nichts bewegt")
        XCTAssertTrue(bitEqual(h, h2), "Höhe weicht ab")
        XCTAssertTrue(bitEqual(rock, rock2), "Fels weicht ab")
        XCTAssertTrue(bitEqual(sed, sed2), "Sediment weicht ab")
        XCTAssertTrue(trk.isEmpty, "leerer track-Puffer darf nicht wachsen")
        XCTAssertGreaterThan(trk2.reduce(0, +), 0, "voll langer track-Puffer blieb leer")
    }

    /// Der Aufruf aus `Terrain` übergibt nur leere oder voll lange Puffer
    /// (Issue #267) — sonst bräche `Hydraulic.erode` hier per `precondition`
    /// ab und risse den Testprozess mit. Zwei Arme: die Produktion (Masken
    /// und Dämpfer an) und alles Abschaltbare aus (Puffer leer).
    func testTerrainHandsDropletsOnlyEmptyOrFullBuffers() {
        var on = SimConfig.production
        on.world = on.world * 96 / Double(on.n); on.n = 96   // Produktions-Zellgröße
        var off = on
        off.meanderEnabled = false
        off.iceEnabled = false
        off.flowDepositDamp = 1
        for (name, c) in [("Produktion", on), ("alles aus", off)] {
            let t = Terrain(config: c, seed: 1337)
            let h0 = t.h
            for _ in 0..<5 { t.step(dtYears: 200) }
            XCTAssertFalse(t.h.elementsEqual(h0), "\(name): der Schritt hat nichts bewegt")
        }
    }

    /// DIAGNOSE (print-only): Wie flach sind die Reaches, in denen Flüsse laufen?
    /// Mäander/Braiding brauchen Kanalzellen mit Längsslope < meanderFlatSlope
    /// (0.02). Misst die Slope-Verteilung der Kanalzellen + größte zusammenhängende
    /// Flachfläche (Auen-Proxy). Kein Assert außer „Kanäle existieren".
    func testTerrainFlatnessDiagnostic() throws {
        try skipUnlessMeasuring()
        let t = Terrain(config: cfg(n: 256), seed: 1337)
        while t.years < 15_000 - 1e-6 { t.step(dtYears: 1000) }
        let n = t.cfg.n, cs = t.cfg.cellSize
        let flat = 0.02 // meanderFlatSlope
        @inline(__always) func slope(_ k: Int) -> Double {
            let i = k % n, j = k / n
            if i == 0 || i == n - 1 || j == 0 || j == n - 1 { return .infinity }
            let gx = (t.h[k + 1] - t.h[k - 1]) / (2 * cs)
            let gz = (t.h[k + n] - t.h[k - n]) / (2 * cs)
            return (gx * gx + gz * gz).squareRoot()
        }
        let chan = channelSet(t, area: t.areaMFD)
        XCTAssertGreaterThan(chan.count, 0)
        var lt005 = 0, lt01 = 0, lt02 = 0, lt05 = 0
        for k in chan {
            let s = slope(k)
            if s < 0.005 { lt005 += 1 }
            if s < 0.01 { lt01 += 1 }
            if s < flat { lt02 += 1 }
            if s < 0.05 { lt05 += 1 }
        }
        let c = Double(chan.count)
        print(String(format: "[FLAT] Kanalzellen n=%d | slope<0.005: %.1f%%  <0.01: %.1f%%  <0.02: %.1f%%  <0.05: %.1f%%",
                     chan.count, 100*Double(lt005)/c, 100*Double(lt01)/c, 100*Double(lt02)/c, 100*Double(lt05)/c))
        // Größte zusammenhängende Flachfläche über LAND (Auen-Proxy, 4er-Nachbarschaft).
        var flatLand = [Bool](repeating: false, count: n * n)
        var flatCount = 0
        for k in 0..<(n * n) where t.hf[k] > t.cfg.sea && slope(k) < flat {
            flatLand[k] = true; flatCount += 1
        }
        var seen = [Bool](repeating: false, count: n * n)
        var largest = 0
        var stack = [Int]()
        for start in 0..<(n * n) where flatLand[start] && !seen[start] {
            stack.removeAll(keepingCapacity: true); stack.append(start); seen[start] = true
            var size = 0
            while let k = stack.popLast() {
                size += 1
                let i = k % n, j = k / n
                if i > 0 && flatLand[k-1] && !seen[k-1] { seen[k-1] = true; stack.append(k-1) }
                if i < n-1 && flatLand[k+1] && !seen[k+1] { seen[k+1] = true; stack.append(k+1) }
                if j > 0 && flatLand[k-n] && !seen[k-n] { seen[k-n] = true; stack.append(k-n) }
                if j < n-1 && flatLand[k+n] && !seen[k+n] { seen[k+n] = true; stack.append(k+n) }
            }
            largest = max(largest, size)
        }
        let land = t.landCellCount()
        print(String(format: "[FLAT] Flach-Land (slope<0.02): %d von %d Landzellen (%.1f%%), größte zusammenhängende Aue: %d Zellen",
                     flatCount, land, 100*Double(flatCount)/Double(max(1,land)), largest))
    }

    /// Braiding-Metriken auf dem aktuellen Zustand:
    /// - `islands`: kleine trockene Land-Komponenten, die KOMPLETT von Kanalzellen
    ///   umschlossen sind (4er-Flood-Fill, 8er-Rand) = Mittelbänke, um die sich der
    ///   Lauf teilt und wiedervereint — der sichtbare Braiding-Payoff.
    /// - `barCells`: deren FLÄCHE in Zellen. Das ist die belastbare Größe (s.
    ///   testBraidingBuildsBars): eine echte Mittelbank ist mehrzellig, ein
    ///   stehen gebliebener Ufer-Knubbel im MFD-Lauf ein bis zwei Zellen.
    ///   Gemessen Aug 2026 über 12 Seeds: mittlere Komponentengröße mit
    ///   Braiding 3.05 Zellen, ohne 2.06.
    /// - `splits`: Kanalzellen, deren Abfluss sich auf ≥2 KANAL-Empfänger mit je
    ///   ≥20% Gewicht aufteilt (aktive Verzweigungen).
    private func braidMetrics(_ t: Terrain, creek: Double = 120)
        -> (islands: Int, barCells: Int, splits: Int) {
        let n = t.cfg.n
        let chan = channelSet(t, area: t.areaMFD, creek: creek)
        // --- aktive Splits (p-Wahl kommt aus Terrain.mfdLocalExponent — dieselbe
        // Stelle wie Wasser- und Sediment-Routing, keine driftende Kopie) ---
        var splits = 0
        for k in chan {
            let i = k % n, j = k / n
            var raw = [Double](), tgt = [Int]()
            var sMax = 0.0
            for dj in -1...1 {
                for di in -1...1 {
                    if di == 0 && dj == 0 { continue }
                    let ni = i + di, nj = j + dj
                    if ni < 0 || ni >= n || nj < 0 || nj >= n { continue }
                    let nb = nj * n + ni
                    let dist = (di != 0 && dj != 0) ? 2.0.squareRoot() : 1.0
                    let s = (t.hf[k] - t.hf[nb]) / dist
                    if s > 0 { raw.append(s); tgt.append(nb); sMax = max(sMax, s) }
                }
            }
            let p = t.mfdLocalExponent(k, sMax: sMax)
            var wsum = 0.0
            var w = [Double]()
            for s in raw { w.append(pow(s, p)); wsum += w.last! }
            guard wsum > 0 else { continue }
            var strong = 0
            for x in w.indices where w[x] / wsum >= 0.2 && chan.contains(tgt[x]) { strong += 1 }
            if strong >= 2 { splits += 1 }
        }
        // --- Inseln: trockene Komponenten, rundum Kanal ---
        var isChan = [Bool](repeating: false, count: n * n)
        for k in chan { isChan[k] = true }
        var seen = [Bool](repeating: false, count: n * n)
        var islands = 0, barCells = 0
        var stack = [Int]()
        for start in 0..<(n * n) {
            if seen[start] || isChan[start] { continue }
            if t.hf[start] <= t.cfg.sea || t.h[start] <= t.cfg.sea { continue }
            // Trocken-Komponente per 8er-Flood-Fill wachsen lassen. Umschlossen =
            // jeder Nicht-Komponenten-Nachbar ist Kanal (Weltrand/Meer bricht das).
            stack.removeAll(keepingCapacity: true); stack.append(start); seen[start] = true
            var size = 0, enclosed = true
            while let k = stack.popLast() {
                size += 1
                if size > 60 { enclosed = false } // Bänke sind klein; große Flächen sind Ufer
                let i = k % n, j = k / n
                for dj in -1...1 {
                    for di in -1...1 {
                        if di == 0 && dj == 0 { continue }
                        let ni = i + di, nj = j + dj
                        if ni < 0 || ni >= n || nj < 0 || nj >= n { enclosed = false; continue }
                        let nb = nj * n + ni
                        if isChan[nb] { continue }
                        if t.hf[nb] <= t.cfg.sea || t.h[nb] <= t.cfg.sea { enclosed = false; continue }
                        if !seen[nb] { seen[nb] = true; stack.append(nb) }
                    }
                }
            }
            if enclosed { islands += 1; barCells += size }
        }
        return (islands, barCells, splits)
    }

    /// Seed-Satz des Braiding-Wächters. 16 statt 3: die Insel-Statistik ist
    /// schwerschwänzig (Messung s. testBraidingBuildsBars) — mit 3 Seeds trägt
    /// ein einzelner Ausreißer das Vorzeichen der Summe, und mit 12 lag der
    /// Arbeitspunkt der Seed-Mehrheit noch auf der Kante (ein Flip von 6:3 auf
    /// 4:4 hätte gereicht). 16 Seeds + geforderter Mindestabstand (s. u.).
    private static let braidSeeds: [UInt32] = [1337, 90210, 7, 42, 2024, 4242,
                                               8675309, 31337, 1, 512, 77, 20250809,
                                               2718, 31415, 65537, 999]

    /// 24 weitere Seeds NUR für die Messreihe
    /// (`testBraidingForkSpreadDiagnostic`): die Gegenprobe, dass die Schranken
    /// des Wächters nicht an seinen 16 Seeds hängen.
    private static let braidSpreadSeeds: [UInt32] = [3, 11, 123, 5555, 8086, 6502, 1984, 2001,
                                                     13, 21, 34, 55, 89, 144, 233, 377,
                                                     610, 987, 1597, 2584, 4181, 6765, 10946, 17711]

    /// Welt des Braiding-Wächters: Produktionsphysik auf dem 256er-Grid, MIT
    /// Becken-Verdunstung (#11) und Gesteinsfeld (#12) — beide waren hier bis
    /// Issue #279 abgeschaltet. Gepinnt bleibt, was die Testwelt selbst trägt:
    private func braidGuardConfig() -> SimConfig {
        var c = SimConfig(); c.n = 256; c.world = calibrationWorld
        c.rangeLandform = calibrationRangeLandform  // Großform vor #174
        c.meanderBelt = calibrationMeanderBelt      // Mäander-Mechanik vor #174
        c.iceFirnTemp = calibrationIceFirnTemp      // Eis vor #174: die Testwelt trägt sonst keins
        c.pinIceBeforeAvalanche()
        // Kanal-Hebel (Issue #108): ihr Schwellenwert zählt in Zellen, sodass
        // dieselbe Zellzahl auf diesem Grid (Zellgröße 0.51) eine unnatürlich
        // große Fläche dämpft.
        c.channelDiffusionDamp = 1.0
        c.flowDepositDamp = 1.0
        return c
    }

    /// Summen der Braiding-Kennzahlen über die Schritte einer Gabel.
    private struct BraidTally {
        var islands = 0, barCells = 0, splits = 0
        mutating func add(_ m: (islands: Int, barCells: Int, splits: Int)) {
            islands += m.islands; barCells += m.barCells; splits += m.splits
        }
        mutating func add(_ other: BraidTally) {
            islands += other.islands; barCells += other.barCells; splits += other.splits
        }
    }

    /// Alle 10.000 Jahre gabelt der Wächter die Welt ohne Pass (10k, 20k, 30k).
    private static let braidForkEveryYears = 10_000
    /// Zahl der Gabeln; die letzte liegt bei `braidForkCount × braidForkEveryYears`,
    /// bis dorthin läuft auch der Langlauf-Vergleich.
    private static let braidForkCount = 3
    private static var braidLastForkYears: Double { Double(braidForkCount * braidForkEveryYears) }
    /// Länge eines Gabel-Arms in Schritten à 500 J. (8000 J.). Die Wirkung des
    /// Passes baut sich über die Arm-Länge auf: gemessen (16 Seeds, Produktion)
    /// Insel-Summe an/aus 1.41× nach 4 Schritten, 1.63× nach 8, 1.87× nach 16.
    private static let braidForkSteps = 16

    /// Ergebnis der Gabel-Messung eines Seeds: die Summen beider Arme, dazu der
    /// Langlauf der Welt ohne Pass für die Log-Zeile (Stichprobe alle 2000 J.
    /// bis 30.000 J., wie im Arm mit Pass).
    private struct BraidForkResult {
        var on = BraidTally(), off = BraidTally()
        var longBarCells = 0, longIslands = 0, longMaxSplits = 0
    }

    /// Gabel-Messung eines Seeds. Die Welt läuft OHNE Pass (`config` mit
    /// `braidingEnabled = false`). Alle `braidForkEveryYears` wird ihr Zustand
    /// festgehalten und MIT Pass neu geladen; beide Arme rechnen
    /// `braidForkSteps` Schritte, die Kennzahlen werden nach jedem Schritt
    /// aufsummiert. Der Arm ohne Pass ist die Welt selbst: Laden und
    /// Weiterrechnen ist bit-gleich zum Weiterrechnen
    /// (`WorldSnapshotTests.testRoundTripContinuesBitIdentically`), ein zweites
    /// Laden wäre dieselbe Rechnung noch einmal. Der erste Schritt zählt in
    /// beiden Armen gleich (die Kennzahlen lesen das Abflussfeld vom
    /// Schrittanfang), der Pass zeigt sich ab dem zweiten.
    private func braidForks(seed: UInt32, config: SimConfig) -> BraidForkResult {
        var cOn = config; cOn.braidingEnabled = true
        var cOff = config; cOff.braidingEnabled = false
        let world = Terrain(config: cOff, seed: seed)
        var result = BraidForkResult()
        // Beide Arme zählen nur dann gleich viele Schritte, wenn ein Arm fertig
        // ist, bevor die nächste Gabel `controlStepsLeft` neu setzt; sonst
        // zählte der Arm ohne Pass weniger und die Summen kippten still zum Pass.
        precondition(Self.braidForkSteps * 500 <= Self.braidForkEveryYears,
                     "Gabel-Arm länger als der Gabel-Abstand")
        var controlStepsLeft = 0
        let lastFork = Self.braidLastForkYears
        let end = lastFork + Double(Self.braidForkSteps) * 500
        while world.years < end - 1e-6 {
            world.step(dtYears: 500)
            let year = Int(world.years)
            let sampled = world.years < lastFork + 1e-6 && year % 2000 == 0
            if controlStepsLeft > 0 || sampled {
                let m = braidMetrics(world)
                if controlStepsLeft > 0 { result.off.add(m); controlStepsLeft -= 1 }
                if sampled {
                    result.longBarCells += m.barCells; result.longIslands += m.islands
                    result.longMaxSplits = max(result.longMaxSplits, m.splits)
                }
            }
            if world.years < lastFork + 1e-6 && year % Self.braidForkEveryYears == 0 {
                let arm = Terrain(allocating: cOn, seed: seed)
                arm.restore(world.state)
                for _ in 0..<Self.braidForkSteps {
                    arm.step(dtYears: 500)
                    result.on.add(braidMetrics(arm))
                }
                controlStepsLeft = Self.braidForkSteps
            }
        }
        return result
    }

    /// WÄCHTER Braiding (Task 4): der Murray&Paola-Pass erzeugt auf dem
    /// Produktions-Pfad Verzweigungen und Mittelbänke — messbar MEHR als ohne ihn —
    /// und hält dabei das Terrain gesund (kein Runaway, kein Einebnen).
    ///
    /// GEMESSEN WIRD EINE GABEL (Issue #279), kein Vergleich zweier Langläufe.
    /// Die Welt läuft OHNE den Pass. Bei 10k, 20k und 30k Jahren wird ihr Zustand
    /// festgehalten und MIT Pass neu geladen; dieser Arm und die Welt selbst
    /// rechnen 16 Schritte à 500 J., und nach jedem Schritt werden Inseln,
    /// Bank-Fläche und Splits gezählt (`braidForks`). Beide Arme teilen Gelände,
    /// Flussnetz, Seen, Klima und Gestein. Was sie trennt, ist der Pass.
    ///
    /// Davor verglich der Wächter je Seed zwei getrennte 30k-Läufe (mit und ohne
    /// Pass). Die beiden Welten laufen dabei auseinander, und die Insel-Zahl je
    /// Seed (0..29) ist dann vor allem Trajektorien-Glück: sie flippte unter
    /// jeder kleinen Physik-Störung, die geforderte Seed-Mehrheit stand mehrfach
    /// auf ihrer Schranke (Vegetations-Merge, #11, #12, Eis-Fix von #174), und
    /// der Wächter lief zuletzt ohne Becken-Verdunstung und ohne Gesteinsfeld,
    /// also in einer Welt, die die Produktion nicht fährt. Stand dieses
    /// Langlauf-Vergleichs beim Umbau (16 Seeds, Mac, an / aus):
    ///   ohne #11/#12 (alter Wächter)  Bank 272 / 204, Inseln 94 / 64 (Seeds 7:3),
    ///                                 Splits 3796 / 3178
    ///   mit #11 und #12               Bank 317 / 189, Inseln 112 / 66 (Seeds 8:4),
    ///                                 Splits 3711 / 3196
    /// (Linux-CI, alter Wächter: 334 / 178, 119 / 66, Seeds 10:3.) In beiden
    /// Welten ist es EIN Seed-Flip bis zur alten Schranke „Abstand 3". Die früher
    /// hier notierten 160 / 81 bei 9:3 und 132 / 119 bei 8:2 gelten nicht mehr.
    /// Der Langlauf-Vergleich steht weiter als `[BRAID] Langlauf`-Zeile im Log,
    /// ohne Zusicherung.
    ///
    /// ARBEITSPUNKT der Gabel (16 Seeds, mit #11 und #12, Mac, an / aus):
    ///   Inseln       443 / 237 (1.87×), je Seed dafür 12 / dagegen 1
    ///   Bank-Fläche 1172 / 656 (1.79×), je Seed dafür 12 / dagegen 2
    ///   Splits       1.175×,            je Seed dafür 16 / dagegen 0
    /// Die 24 Seeds, die der Wächter nie sieht, in zwei 16er-Blöcken, die sich
    /// in 8 Seeds überlappen (17–32 und 25–40, also nur zum Teil unabhängig;
    /// `testBraidingForkSpreadDiagnostic`): Inseln 1.64× (13:3) und 1.70×
    /// (14:1), Bank-Fläche 1.44× und 1.36×, Splits 16:0 und 16:0. Dieselbe Gabel
    /// ohne #11/#12: Inseln 384 / 182 (11:2), Bank 1147 / 557, Splits 13:3 —
    /// Verdunstung und Gestein schwächen den Pass nicht, sie verschoben nur die
    /// Lotterie des alten Vergleichs.
    ///
    /// SCHRANKEN (unten) und wie oft sie reißen, wenn man die 16 Seeds mit
    /// Zurücklegen neu zieht (20.000 Züge, Ersatz für eine fremde Realisierung
    /// wie die der Linux-libm): Splits auf ≥ 12 Seeds 0.00 %, Insel-Summe
    /// > 1.25× 0.1–0.2 %, Insel-Mehrheit mit Abstand 3 0.1 %, Bank-Summe
    /// an > aus 0.01 %. Die Insel-Mehrheit des alten Langlauf-Vergleichs reißt
    /// im selben Verfahren in 32 %. Ohne Pass sind beide Arme bit-gleich, alle
    /// vier Zusicherungen reißen (Mutationsproben und Tabellen:
    /// docs/endorheic-evaporation-measurements.md §F).
    ///
    /// Was Inseln, Bank-Fläche und Splits zählen: `braidMetrics`. Die Fläche
    /// steht neben der Zahl, weil die Zahl eine echte Mittelbank nicht von einem
    /// stehen gebliebenen Ufer-Knubbel trennt, den der breite MFD-Lauf zufällig
    /// umschließt (Aug 2026: der Pass baut BREITERE Bänke, mittlere Bank 3.05
    /// gegen 2.06 Zellen).
    func testBraidingBuildsBars() {
        var forkOn = BraidTally(), forkOff = BraidTally()
        var islandSeedsFor = 0, islandSeedsAgainst = 0, splitSeedsFor = 0, splitSeedsAgainst = 0
        var longBarOn = 0, longBarOff = 0, longIslOn = 0, longIslOff = 0
        var longSplitsOn = 0, longSplitsOff = 0, longSeedsFor = 0, longSeedsAgainst = 0
        var everFormed = false, everClosed = false
        for seed in Self.braidSeeds {
            let cOn = braidGuardConfig()
            let fork = braidForks(seed: seed, config: cOn)
            let seedOn = fork.on, seedOff = fork.off
            let barOff = fork.longBarCells, islOff = fork.longIslands
            let maxSplitsOff = fork.longMaxSplits
            // Langlauf MIT Pass: Terrain-Gesundheit und transiente Dynamik (unten),
            // dazu die Log-Zeile des früheren Langlauf-Vergleichs.
            //
            // Bänke sind TRANSIENT (Arme bilden und schließen sich) — deshalb über
            // die Zeit gesammelt messen, nicht als Schnappschuss.
            //
            // SCHRITTWEITE 500 statt 1000 (Issue #2), hier wie in der Gabel: bei
            // dt = 1000 verlandet der Arm ohne Pass deutlich mehr Pfützen zu
            // trockenen, umschlossenen Flächen, und genau die zählt
            // `braidMetrics` als „Bank" (gemessen Bank-Fläche aus 94 → 212, der
            // Arm mit Pass blieb bei ~180; docs/dt-invariance-measurements.md §7).
            let tOn = Terrain(config: cOn, seed: seed)
            var barOn = 0, islOn = 0, maxSplitsOn = 0, prevIslOn = 0
            while tOn.years < Self.braidLastForkYears - 1e-6 {
                tOn.step(dtYears: 500)
                if Int(tOn.years) % 2000 == 0 {
                    let mOn = braidMetrics(tOn)
                    barOn += mOn.barCells; islOn += mOn.islands
                    maxSplitsOn = max(maxSplitsOn, mOn.splits)
                    if mOn.islands > prevIslOn { everFormed = true }
                    if mOn.islands < prevIslOn { everClosed = true }
                    prevIslOn = mOn.islands
                }
            }
            forkOn.add(seedOn); forkOff.add(seedOff)
            if seedOn.islands > seedOff.islands { islandSeedsFor += 1 }
            else if seedOn.islands < seedOff.islands { islandSeedsAgainst += 1 }
            if seedOn.splits > seedOff.splits { splitSeedsFor += 1 }
            else if seedOn.splits < seedOff.splits { splitSeedsAgainst += 1 }
            longBarOn += barOn; longBarOff += barOff
            longIslOn += islOn; longIslOff += islOff
            longSplitsOn += maxSplitsOn; longSplitsOff += maxSplitsOff
            if islOn > islOff { longSeedsFor += 1 } else if islOn < islOff { longSeedsAgainst += 1 }
            print("[BRAID] seed \(seed): Gabel an/aus Inseln \(seedOn.islands) / \(seedOff.islands), "
                  + "Bank-Fläche \(seedOn.barCells) / \(seedOff.barCells), "
                  + "Splits \(seedOn.splits) / \(seedOff.splits) · Langlauf Bank-Fläche \(barOn) / \(barOff), "
                  + "Inseln \(islOn) / \(islOff), Splits-Max \(maxSplitsOn) / \(maxSplitsOff)")
            // Terrain bleibt je Seed gesund (dieselben Schwellen wie LongRunCollapse).
            XCTAssertLessThan(tOn.maxHeight(), 1.0, "Terrain-Runaway unter Braiding (seed \(seed))")
            // „Eingeebnet" wird über das ROBUSTE Relief geprüft (p95 − Median der
            // Landhöhen), nicht über max − min: über 16 Seeds variiert vor allem
            // die Höhe des jeweils höchsten Gipfels, und genau die IST max − min
            // (das Minimum liegt per Definition knapp über `sea`). Gemessen bei
            // 30k: Seed 20250809 hat mit 0.296 das kleinste max − min, aber ein
            // völlig gesundes robustes Relief (0.151) — nur eben keinen hohen
            // Gipfel; umgekehrt hat Seed 31415 max − min 0.439 bei robust 0.098.
            // Der alte 0.30-Wächter hing an dieser Einzelzelle (Seed 20250809 lag
            // bei 0.3004 — vier Tausendstel Marge). Die Schwelle war 0.07 = ~28 %
            // unter dem schwächsten der 16 Seeds (0.098, Spanne 0.098…0.163).
            // NACHGEZOGEN mit Issue #13 (abklingende Hebung): ohne den
            // dauer-nachhebenden Relief-Servo altert das Terrain in den ersten 30k
            // Jahren schneller, das schwächste Seed (8675309) liegt jetzt bei
            // 0.0674 statt über 0.07 — alle übrigen 15 Seeds bleiben darüber.
            // Neue Schwelle 0.05 = ~26 % unter diesem gemessenen Minimum, also
            // dieselbe Marge wie zuvor, und deckungsgleich mit `reliefTarget`
            // (0.05): darunter würde ohnehin die Relief-Untergrenze eingreifen.
            XCTAssertGreaterThan(tOn.landReliefRobust(), 0.05,
                                 "Terrain eingeebnet unter Braiding (seed \(seed))")
        }
        let seedCount = Self.braidSeeds.count
        print(String(format: "[BRAID] Gabel Summe an/aus: Inseln %d / %d (%.2f×, je Seed dafür %d / dagegen %d), "
                     + "Bank-Fläche %d / %d (%.2f×), Splits %.3f× (je Seed dafür %d / dagegen %d)",
                     forkOn.islands, forkOff.islands,
                     Double(forkOn.islands) / Double(max(1, forkOff.islands)),
                     islandSeedsFor, islandSeedsAgainst,
                     forkOn.barCells, forkOff.barCells,
                     Double(forkOn.barCells) / Double(max(1, forkOff.barCells)),
                     Double(forkOn.splits) / Double(max(1, forkOff.splits)),
                     splitSeedsFor, splitSeedsAgainst))
        print("[BRAID] Langlauf Summe (ohne Zusicherung): Bank-Fläche an=\(longBarOn) aus=\(longBarOff), "
              + "Inseln an=\(longIslOn) aus=\(longIslOff), Splits an=\(longSplitsOn) aus=\(longSplitsOff), "
              + "Inseln je Seed dafür \(longSeedsFor) / dagegen \(longSeedsAgainst)")
        // Verzweigungen: der Pass teilt den Lauf auf (fast) jedem Seed öfter als
        // ohne ihn. Splits zählen in die Hunderte je Seed und Schritt, die
        // Abstimmung ist deshalb die schärfste der drei Größen (gemessen 16:0).
        XCTAssertGreaterThanOrEqual(splitSeedsFor * 4, seedCount * 3,
            "Braiding-Pass muss aktive Verzweigungen erzeugen "
            + "(Splits je Seed dafür \(splitSeedsFor) / dagegen \(splitSeedsAgainst))")
        // Mittelbänke: mindestens ein Viertel mehr Inseln als ohne Pass
        // (gemessen 1.87×, Linux 1.97×) … Bewusst locker: die Schranke soll
        // den fehlenden Pass fangen, nicht seine Stärke messen. Bootstrap über
        // die 16 Seeds (20.000 Züge mit Zurücklegen, Ersatz für eine fremde
        // Realisierung): 1.25× reißt in 0,16 % (Mac) bzw. 0,03 % (Linux),
        // 1.4× in 1,35 % / 0,51 %, 1.5× in 4,2 % / 2,1 %. Eine Schranke, die in
        // jeder 25. Realisierung reißt, brächte die Pins zurück, die #279
        // abschafft; die halbierte Wirkung (`braidBarHeight` 0 → 1.35×) fängt
        // der Wächter deshalb nicht (docs/endorheic-evaporation-measurements.md §F).
        XCTAssertGreaterThan(Double(forkOn.islands), 1.25 * Double(forkOff.islands),
            "Braiding-Pass muss Mittelbänke bauen (Inseln an \(forkOn.islands) / aus \(forkOff.islands))")
        // … und zwar systematisch, nicht über einen Ausreißer-Seed: der Pass muss
        // auf DEUTLICH mehr Seeds gewinnen als verlieren (Abstand 3, gemessen 11).
        XCTAssertGreaterThanOrEqual(islandSeedsFor, islandSeedsAgainst + 3,
            "Braiding darf nicht nur auf einzelnen Glücks-Seeds Inseln bauen "
            + "(dafür \(islandSeedsFor) / dagegen \(islandSeedsAgainst))")
        XCTAssertGreaterThan(forkOn.barCells, forkOff.barCells,
                             "Braiding-Pass muss Mittelbank-FLÄCHE bauen")
        // Der eigentliche User-Wunsch: Arme bilden sich UND schließen sich wieder.
        XCTAssertTrue(everFormed && everClosed,
                      "Bänke müssen entstehen UND wieder verschwinden (transiente Dynamik)")
    }

    /// MESSREIHE zur Gabel des Braiding-Wächters (Issue #279): dieselbe Messung
    /// über 40 Seeds (die 16 des Wächters plus `braidSpreadSeeds`) und über die
    /// vier Kombinationen aus Becken-Verdunstung (#11) und Gesteinsfeld (#12).
    /// Druckt je Kombination die Summen für die Wächter-Seeds und für die 24
    /// Seeds daneben (zwei 16er-Blöcke, die sich in 8 Seeds überlappen); die
    /// Tabelle steht in docs/endorheic-evaporation-measurements.md §F.
    /// Laufzeit gemessen 144 s (release, M4-Max-Referenz-Mac, unter Fremdlast).
    func testBraidingForkSpreadDiagnostic() throws {
        try skipUnlessMeasuring()
        let seeds = Self.braidSeeds + Self.braidSpreadSeeds
        for (evaporation, lithology) in [(true, true), (false, false), (true, false), (false, true)] {
            var cOn = braidGuardConfig()
            cOn.endorheicEvaporation = evaporation
            cOn.lithologyEnabled = lithology
            var perSeed: [(on: BraidTally, off: BraidTally)] = []
            for seed in seeds {
                let fork = braidForks(seed: seed, config: cOn)
                let on = fork.on, off = fork.off
                perSeed.append((on, off))
                print("[BRAIDFORK] #11 \(evaporation ? "an" : "aus") #12 \(lithology ? "an" : "aus") "
                      + "seed \(seed): Inseln \(on.islands) / \(off.islands), "
                      + "Bank-Fläche \(on.barCells) / \(off.barCells), Splits \(on.splits) / \(off.splits)")
                flushStdout()
            }
            // Blöcke aus den Längen abgeleitet: die Wächter-Seeds, dann zwei
            // 16er-Blöcke über die übrigen (bei 24 überlappen sie sich in 8).
            let g = Self.braidSeeds.count, total = seeds.count, block = min(16, total - g)
            let blocks: [(String, Range<Int>)] = [
                ("Wächter-Seeds", 0..<g),
                ("Seeds \(g + 1)–\(g + block)", g..<(g + block)),
                ("Seeds \(total - block + 1)–\(total)", (total - block)..<total),
                ("alle \(total)", 0..<total)]
            for (name, range) in blocks {
                var on = BraidTally(), off = BraidTally()
                var islFor = 0, islAgainst = 0, barFor = 0, barAgainst = 0, splitFor = 0, splitAgainst = 0
                for s in perSeed[range] {
                    on.add(s.on); off.add(s.off)
                    if s.on.islands > s.off.islands { islFor += 1 } else if s.on.islands < s.off.islands { islAgainst += 1 }
                    if s.on.barCells > s.off.barCells { barFor += 1 } else if s.on.barCells < s.off.barCells { barAgainst += 1 }
                    if s.on.splits > s.off.splits { splitFor += 1 } else if s.on.splits < s.off.splits { splitAgainst += 1 }
                }
                print(String(format: "[BRAIDFORK] #11 %@ #12 %@ %@: Inseln %d / %d = %.2f× (%d:%d), "
                             + "Bank-Fläche %d / %d = %.2f× (%d:%d), Splits %.3f× (%d:%d)",
                             evaporation ? "an" : "aus", lithology ? "an" : "aus", name,
                             on.islands, off.islands, Double(on.islands) / Double(max(1, off.islands)),
                             islFor, islAgainst,
                             on.barCells, off.barCells, Double(on.barCells) / Double(max(1, off.barCells)),
                             barFor, barAgainst,
                             Double(on.splits) / Double(max(1, off.splits)), splitFor, splitAgainst))
            }
            flushStdout()
        }
    }

    /// WÄCHTER Becken-Entwässerung (nickmcd-Verhalten): die Generierung liefert
    /// Terrain, dessen Becken zum Meer entwässert sind — kleiner See-Anteil,
    /// kein Zentralbecken-Mega-See — und das unter Simulation entwässert BLEIBT.
    func testBasinsDrainToSea() {
        for seed: UInt32 in [1337, 42, 2024] {
            var c = SimConfig(); c.n = 256; c.world = calibrationWorld
            let t = Terrain(config: c, seed: seed)
            let s0 = t.lakeStats()
            var cOff = c; cOff.breachEnabled = false
            let tOff = Terrain(config: cOff, seed: seed)
            let sOff = tOff.lakeStats()
            var minDeepLargest = Int.max
            while t.years < 10_000 - 1e-6 {
                t.step(dtYears: 1000)
                minDeepLargest = min(minDeepLargest, t.lakeStats(depth: 0.03).largest)
                if ProcessInfo.processInfo.environment["RS_BREACH_DEBUG"] != nil {
                    let s = t.lakeStats()
                    let sd = t.lakeStats(depth: 0.03)
                    print(String(format: "[sim] seed %u J%.0f: frac=%.3f largest=%d | tief(>0.03): frac=%.3f largest=%d",
                                 seed, t.years, s.fraction, s.largest, sd.fraction, sd.largest))
                }
            }
            let s1 = t.lakeStats()
            let land = t.landCellCount()
            print(String(format: "[BREACH] seed %u: ohne %.1f%%/%d → t0 %.1f%%/%d → 10k %.1f%%/%d (Land %d)",
                         seed, sOff.fraction*100, sOff.largest,
                         s0.fraction*100, s0.largest, s1.fraction*100, s1.largest, land))
            // Frisch generiert: entwässert (gemessen 4–5%, ohne Breach 15–30%).
            XCTAssertLessThan(s0.fraction, 0.08, "Becken nicht entwässert (seed \(seed))")
            XCTAssertLessThan(Double(s0.largest), 0.03 * Double(land),
                              "Zentralbecken-See überlebt die Generierung (seed \(seed))")
            // …und BLEIBT unter Simulation im Griff: Seen dürfen sich füllen UND
            // leeren (gewolltes nickmcd-Verhalten — der tiefe See oszilliert) —
            // aber es darf kein PERMANENTER tiefer Mega-See entstehen. Deshalb
            // wird das MINIMUM über den Lauf geprüft: es beweist, dass jeder
            // große See zwischendurch wieder entwässert.
            // Schranke 0.16 statt 0.14 (Issue #2): `s1.fraction` ist der
            // Seeanteil in EINEM Augenblick (Jahr 10.000), und der schwankt —
            // genau das sagt der Kommentar oben ja selbst („Seen dürfen sich
            // füllen UND leeren"), weshalb das zweite Kriterium darunter das
            // MINIMUM über den Lauf prüft. Gemessen (Seed 1337, alle 1000 J.):
            //   `main`        …0.101 · 0.101 · **0.129 (10k)** · 0.118 · 0.119
            //                 …0.120 · 0.120 · 0.129 · 0.130 (16k)
            //   dieser Branch …0.101 · 0.123 · **0.142 (10k)** · 0.117 · 0.123
            //                 …0.112 · 0.119 · 0.108 · 0.114 (16k)
            // Auf BEIDEN Ständen ist Jahr 10k das lokale MAXIMUM der Reihe (ein
            // Becken läuft gerade voll), der Rest des Laufs liegt bei 0.10…0.12.
            // Die alte Schranke ließ `main` also nur 0.011 Luft auf einer Größe,
            // die zwischen zwei Realisierungen um ±0.02 wandert. 0.16 hält den
            // Abstand zum eigentlichen Fehlerbild (permanenter Mega-See, ohne
            // Breach 13–25 %) und lässt die Oszillation zu; die harte Aussage
            // trägt ohnehin das Minimum-Kriterium darunter.
            XCTAssertLessThan(s1.fraction, 0.16, "Becken laufen wieder voll (seed \(seed))")
            XCTAssertLessThan(Double(minDeepLargest), 0.025 * Double(land),
                              "Tiefer See entwässert nie mehr (seed \(seed), min=\(minDeepLargest))")
        }
    }

    /// WÄCHTER Stream-Map (nickmcd): das GERENDERTE Flussnetz (Track-Maske ∩
    /// Abfluss ≥ creek — genau die Schnittmenge, die waterFieldBytes malt)
    /// (a) deckt nach der Generierung die großen Läufe ab (Recall: die Flüsse
    /// SIND getrackt, keine Lücken) und (b) PERSISTIERT über die Zeit
    /// (etablierte Läufe bleiben — Sharpening), statt jeden Schritt zu springen.
    func testStreamMapMarksAndPersists() {
        var c = SimConfig(); c.n = 256; c.world = calibrationWorld
        c.rangeLandform = calibrationRangeLandform  // Großform vor #174
        c.meanderBelt = calibrationMeanderBelt      // Mäander-Mechanik vor #174
        let t = Terrain(config: c, seed: 1337)
        func renderedSet() -> (set: Set<Int>, recall: Double) {
            let chan = channelSet(t, area: t.areaMFD, creek: 120)
            var s = Set<Int>()
            for k in chan where t.streamMap[k] > 0.2 { s.insert(k) }
            return (s, chan.isEmpty ? 0 : Double(s.count) / Double(chan.count))
        }
        func strongSmap() -> Set<Int> {
            var s = Set<Int>()
            for k in 0..<t.cfg.count where t.streamMap[k] > 0.2 && t.hf[k] > t.cfg.sea { s.insert(k) }
            return s
        }
        let r0 = renderedSet()
        let sm0 = strongSmap()
        XCTAssertGreaterThan(r0.set.count, 200, "gerendertes Flussnetz nach Spin-up leer")
        // KURZE Frist (+200 J.): die STREAM-MAP springt nicht (EWMA-Gedächtnis).
        // (Der areaMFD-Anteil des Renders flackert roh weiter — das glättet die
        // Render-EWMA in `WaterFieldRenderer`; hier wird die SimCore-Seite gesichert.)
        t.step(dtYears: 100); t.step(dtYears: 100)
        let jacShort = jaccard(sm0, strongSmap())
        // LANGE Frist (+2000 J.): Flüsse WANDERN (gewollte Dynamik), aber das
        // Netz bleibt verwandt statt komplett neu gewürfelt.
        t.step(dtYears: 1000); t.step(dtYears: 1000)
        let r1 = renderedSet()
        let jacLong = jaccard(r0.set, r1.set)
        print(String(format: "[SMAP] gerendert=%d Recall=%.2f→%.2f Jaccard +200J=%.2f +2kJ=%.2f",
                     r0.set.count, r0.recall, r1.recall, jacShort, jacLong))
        XCTAssertGreaterThan(r0.recall, 0.4,
                             "große Läufe sind nicht getrackt (Flüsse hätten Render-Lücken)")
        XCTAssertGreaterThan(r1.recall, 0.4,
                             "Tracking der großen Läufe zerfällt unter Simulation")
        XCTAssertGreaterThan(jacShort, 0.7,
                             "gerendertes Flussnetz SPRINGT auf kurzer Frist")
        XCTAssertGreaterThan(jacLong, 0.25,
                             "Flussnetz nach 2k Jahren ohne jede Verwandtschaft (reines Würfeln)")
    }

    /// STRUKTURELL: MFD lässt Zellen mit mehreren tieferen Nachbarn zu (Abfluss
    /// spaltet sich) — die Voraussetzung für Aufspalten+Wiedervereinen, die D8
    /// (genau ein Empfänger) prinzipiell fehlt. Muss > 0 sein.
    func testMFDAllowsSplits() {
        let t = Terrain(config: cfg(n: 200), seed: 1337)
        while t.years < 10_000 - 1e-6 { t.step(dtYears: 1000) }
        let cellArea = t.cfg.cellSize * t.cfg.cellSize
        let n = t.cfg.n
        var splitCapable = 0 // Kanalzellen mit ≥2 tieferen Nachbarn (können sich teilen)
        let chan = channelSet(t, area: t.areaMFD)
        for k in chan {
            let i = k % n, j = k / n
            var lower = 0
            for dj in -1...1 {
                for di in -1...1 {
                    if di == 0 && dj == 0 { continue }
                    let ni = i + di, nj = j + dj
                    if ni < 0 || ni >= n || nj < 0 || nj >= n { continue }
                    if t.hf[nj * n + ni] < t.hf[k] { lower += 1 }
                }
            }
            if lower >= 2 { splitCapable += 1 }
        }
        print(String(format: "[MFD] aufspalt-fähige Kanalzellen (≥2 tiefere Nachbarn): %d von %d Kanalzellen (cellArea=%.4f)",
                     splitCapable, chan.count, cellArea))
        XCTAssertGreaterThan(splitCapable, 0,
                             "MFD muss strukturell Aufspaltungen zulassen (D8 kann das nie)")
    }

    // MARK: - Meander-Randfälle und defensive Absicherungen

    func testMeanderClampToWorldHandlesNonFiniteAndBounds() {
        var channel = RiverChannel(
            nodes: [
                MeanderNode(x: Double.nan, z: -10),
                MeanderNode(x: 5, z: 25),
                MeanderNode(x: Double.infinity, z: -Double.infinity),
            ],
            discharge: [10, 20, 30]
        )
        // NaN wird sicher auf 0 gefaltet; negative Werte auf 0; Werte über maxCoord auf maxCoord
        channel.clampToWorld(maxCoord: 20)
        XCTAssertEqual(channel.nodes[0].x, 0)
        XCTAssertEqual(channel.nodes[0].z, 0)
        XCTAssertEqual(channel.nodes[1].x, 5)
        XCTAssertEqual(channel.nodes[1].z, 20)
        XCTAssertEqual(channel.nodes[2].x, 20)
        XCTAssertEqual(channel.nodes[2].z, 0)

        // Nicht-finite oder negative maxCoord führt zum No-op statt Korruption
        let before = channel.nodes
        channel.clampToWorld(maxCoord: -5)
        XCTAssertEqual(channel.nodes, before)
        channel.clampToWorld(maxCoord: Double.nan)
        XCTAssertEqual(channel.nodes, before)
    }

    func testMeanderPruneOxbowsHandlesMismatchedLengths() {
        let state = MeanderState()
        state.oxbows = [
            [MeanderNode(x: 1, z: 1), MeanderNode(x: 2, z: 2)],
            [MeanderNode(x: 3, z: 3), MeanderNode(x: 4, z: 4)],
            [MeanderNode(x: 5, z: 5), MeanderNode(x: 6, z: 6)],
        ]
        // oxbowAge kürzer als oxbows: darf nicht trappen
        state.oxbowAge = [50.0]
        state.pruneOxbows(maxAge: 100.0)
        XCTAssertEqual(state.oxbows.count, 1)
        XCTAssertEqual(state.oxbowAge.count, 1)
        XCTAssertEqual(state.oxbowAge[0], 50.0)
    }

    func testMeanderTraceChannelsHandlesOutOfBoundsAndInvalidInputs() {
        let c = cfg(n: 4)
        let count = 4 * 4
        let h = [Double](repeating: 0.5, count: count)
        let hf = [Double](repeating: 0.5, count: count)
        // area muss cellArea * meanderMinCells überschreiten (bei n=4 ist cellArea ≈ 1878,
        // meanderMinCells=85 → Schwelle ≈ 160.000), damit isBig/isSource anspringen
        // und die Empfängerkette tatsächlich gelaufen wird.
        let area = [Double](repeating: 200_000.0, count: count)

        // 1. Empfänger außerhalb des Gitters (r >= count oder r < 0) darf nicht trappen.
        // Gültige Kette 0 → 1 → 2 → 999_999: nur Zelle 0 ist Quelle mit einer Spur von
        // drei Zellen, die der Bounds-Guard beendet; alle übrigen Quellen enden nach
        // einer Zelle (999_999 bzw. -1) und fallen als zu kurz heraus. Genau ein Lauf
        // pinnt damit Flächen-Schwelle, Empfänger-Guard und das Verwerfen kurzer Spuren.
        var badReceiver = [Int32](repeating: 999_999, count: count)
        badReceiver[0] = 1
        badReceiver[1] = 2
        badReceiver[count - 1] = -1
        let chOutOfBounds = MeanderState.traceChannels(
            config: c, h: h, hf: hf, area: area, receiver: badReceiver
        )
        XCTAssertEqual(chOutOfBounds.count, 1)

        // 2. Mismatch der Pufferlängen liefert defensiv leeres Ergebnis
        let chMismatched = MeanderState.traceChannels(
            config: c, h: [0.1], hf: hf, area: area, receiver: badReceiver
        )
        XCTAssertTrue(chMismatched.isEmpty)

        // 3. Nicht-positive oder nicht-finite Schwellen / Zellgrößen
        var zeroConfig = c
        zeroConfig.world = 0
        XCTAssertTrue(MeanderState.traceChannels(
            config: zeroConfig, h: h, hf: hf, area: area, receiver: badReceiver
        ).isEmpty)

        var nanConfig = c
        nanConfig.meanderMinCells = Double.nan
        XCTAssertTrue(MeanderState.traceChannels(
            config: nanConfig, h: h, hf: hf, area: area, receiver: badReceiver
        ).isEmpty)

        // 4. Überlauf bei extrem großem n vor der Validierung abfangen
        var overflowConfig = c
        overflowConfig.n = Int.max
        XCTAssertTrue(MeanderState.traceChannels(
            config: overflowConfig, h: h, hf: hf, area: area, receiver: badReceiver
        ).isEmpty)
    }

    func testMeanderSpatialCutoffAndResampleHandleNonFiniteCoordinates() {
        let c = cfg(n: 16)
        let badNodes = [
            MeanderNode(x: Double.nan, z: 0),
            MeanderNode(x: 1, z: 1),
            MeanderNode(x: 2, z: 2),
            MeanderNode(x: Double.infinity, z: 3),
        ]
        let channel = RiverChannel(nodes: badNodes, discharge: [10, 20, 30, 40])
        let state = MeanderState()
        state.channels = [channel]

        // Migration mit räumlichem Cutoff-Index darf bei nicht-endlichen Koordinaten nicht trappen
        var indexedConfig = c
        indexedConfig.meanderSpatialCutoffIndex = true
        state.migrate(dt: 10, config: indexedConfig)
        XCTAssertFalse(state.channels.isEmpty)

        // Extreme oder nicht-finite spacing-/neck-Werte dürfen in applyCutoffs/resample nicht trappen
        var extremeConfig = indexedConfig
        extremeConfig.meanderNeckDist = 1e-300
        extremeConfig.meanderNodeSpacing = 1e-320
        state.migrate(dt: 10, config: extremeConfig)

        var nanSpacingConfig = indexedConfig
        nanSpacingConfig.meanderNodeSpacing = Double.nan
        state.migrate(dt: 10, config: nanSpacingConfig)
    }
}
