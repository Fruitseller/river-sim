import XCTest
@testable import SimCore

/// Wächter des Welt-Speicherformats (Issue #8). Die stärkste Abnahme-Invariante
/// ist **Determinismus**: ein geladener Zustand muss bit-identisch weiterlaufen
/// wie eine durchgehend simulierte Welt. Fehlt ein Feld im Inventar
/// (`TerrainState` in Terrain.swift), divergieren die beiden Läufe — genau das
/// prüft `testRoundTripContinuesBitIdentically`.
///
/// Verglichen wird über die Feldtabellen aus `WorldSnapshot` selbst, nicht über
/// eine zweite Liste hier: ein neu aufgenommenes Feld ist damit automatisch Teil
/// des Wächters.
final class WorldSnapshotTests: XCTestCase {
    /// Zwischen zwei Topologie-Prüfungen speichern, danach über mehrere
    /// 1000-Jahr-Marken hinweg bit-gleich weiterlaufen.
    func testSnapshotKeepsThePartialBeltCouplingClock() throws {
        var c = renderConfig(n: 128)
        c.meanderBeltMinCells = 100
        let original = Terrain(config: c, seed: 1337)
        original.step(dtYears: 375)
        XCTAssertEqual(original.state.beltCouplingCarry, 375)
        let loaded = try WorldSnapshot.decode(WorldSnapshot.encode(original))
        for dt in [15.0, 100, 1000, 15, 100, 1000] {
            original.step(dtYears: dt)
            loaded.step(dtYears: dt)
            XCTAssertEqual(original.fingerprint(), loaded.fingerprint())
        }
    }


    /// Produktionsphysik in Testauflösung. Bewusst ALLE Zustands-tragenden
    /// Systeme an (Mäander, Braiding, Lithologie, Regen-Gewichtung, Becken-
    /// Wasserhaushalt) — jedes davon führt eigenen Zustand, und nur wenn er
    /// mitreist, bleibt der Weiterlauf identisch.
    private func cfg(n: Int = 256) -> SimConfig {
        var c = SimConfig()
        c.n = n; c.world = calibrationWorld
        // Mäandergürtel (#174) auch auf dem groben Testgitter aktiv: sonst
        // erreicht kein Lauf den Mindestabfluss, und `barAge` reiste nur als
        // Feld voller −1 mit.
        c.meanderBeltMinCells = 100
        return c
    }

    private func tempPath(_ name: String) -> String {
        FileManager.default.temporaryDirectory
            .appendingPathComponent("\(name)-\(UUID().uuidString).\(WorldSnapshot.fileExtension)")
            .path
    }

    // MARK: - Vergleichs-Helfer

    private func assertBitEqual(_ a: [Double], _ b: [Double], _ name: String,
                                _ ctx: String, file: StaticString = #filePath,
                                line: UInt = #line) {
        guard a.count == b.count else {
            XCTFail("\(ctx): \(name) hat \(b.count) statt \(a.count) Elemente",
                    file: file, line: line)
            return
        }
        for k in a.indices where a[k].bitPattern != b[k].bitPattern {
            XCTFail("\(ctx): \(name)[\(k)] = \(b[k]) statt \(a[k]) "
                    + "(Bitmuster \(b[k].bitPattern) statt \(a[k].bitPattern))",
                    file: file, line: line)
            return
        }
    }

    /// Vergleicht ZWEI Zustände vollständig — alle Felder des Inventars plus
    /// Zähler, Höhenbänder und Mäander-Zustand.
    private func assertSameState(_ a: TerrainState, _ b: TerrainState, _ ctx: String,
                                 file: StaticString = #filePath, line: UInt = #line) {
        for f in WorldSnapshot.doubleFields {
            assertBitEqual(a[keyPath: f.path], b[keyPath: f.path], f.name, ctx,
                           file: file, line: line)
        }
        for f in WorldSnapshot.int32Fields {
            XCTAssertEqual(a[keyPath: f.path], b[keyPath: f.path], "\(ctx): \(f.name)",
                           file: file, line: line)
        }
        for f in WorldSnapshot.uint8Fields {
            XCTAssertEqual(a[keyPath: f.path], b[keyPath: f.path], "\(ctx): \(f.name)",
                           file: file, line: line)
        }
        for f in WorldSnapshot.boolFields {
            XCTAssertEqual(a[keyPath: f.path], b[keyPath: f.path], "\(ctx): \(f.name)",
                           file: file, line: line)
        }
        XCTAssertEqual(a.years.bitPattern, b.years.bitPattern, "\(ctx): years",
                       file: file, line: line)
        XCTAssertEqual(a.seed, b.seed, "\(ctx): seed", file: file, line: line)
        XCTAssertEqual(a.dropsEmitted, b.dropsEmitted, "\(ctx): dropsEmitted",
                       file: file, line: line)
        XCTAssertEqual(a.dropCarry.bitPattern, b.dropCarry.bitPattern,
                       "\(ctx): dropCarry", file: file, line: line)
        XCTAssertEqual(a.beltCouplingCarry.bitPattern, b.beltCouplingCarry.bitPattern,
                       "\(ctx): beltCouplingCarry", file: file, line: line)
        XCTAssertEqual(a.flowStepCount, b.flowStepCount, "\(ctx): flowStepCount",
                       file: file, line: line)
        XCTAssertEqual(a.disturbActive, b.disturbActive, "\(ctx): disturbActive",
                       file: file, line: line)
        XCTAssertEqual(a.heightBands, b.heightBands, "\(ctx): heightBands",
                       file: file, line: line)

        XCTAssertEqual(a.meanderChannels.count, b.meanderChannels.count,
                       "\(ctx): Kanalzahl", file: file, line: line)
        for (i, ch) in a.meanderChannels.enumerated() where i < b.meanderChannels.count {
            let other = b.meanderChannels[i]
            XCTAssertEqual(ch.nodes, other.nodes, "\(ctx): Kanal \(i) Knoten",
                           file: file, line: line)
            assertBitEqual(ch.discharge, other.discharge, "Kanal \(i) Abfluss", ctx,
                           file: file, line: line)
        }
        XCTAssertEqual(a.oxbows.count, b.oxbows.count, "\(ctx): Altarmzahl",
                       file: file, line: line)
        for (i, ox) in a.oxbows.enumerated() where i < b.oxbows.count {
            XCTAssertEqual(ox, b.oxbows[i], "\(ctx): Altarm \(i)", file: file, line: line)
        }
        assertBitEqual(a.oxbowAge, b.oxbowAge, "oxbowAge", ctx, file: file, line: line)
    }

    /// Bringt eine Welt in einen „gebrauchten" Zustand: gealtert, mit
    /// Spieler-Eingriff (Störungs-/Regenerations-Zustand aus #26) und noch
    /// offener Regeneration.
    private func usedWorld(_ config: SimConfig, seed: UInt32) -> Terrain {
        let t = Terrain(config: config, seed: seed)
        t.step(dtYears: 300)
        t.step(dtYears: 300)
        // Eingriff mitten in die Insel: setzt disturb/regenPending und wirft den
        // Mäander-Zustand der alten Landschaft dort weg.
        let mid = Double(config.n / 2)
        t.pickaxe(gx: mid, gz: mid, radiusWorld: 8, strength: 2)
        t.flatten(gx: mid * 0.6, gz: mid * 1.2, radiusWorld: 10,
                  targetHeight: config.sea + 0.25, strength: 2)
        t.computeFlow()
        t.snapWaterLevel()
        t.step(dtYears: 200) // Regeneration angebrochen, aber nicht abgeschlossen
        return t
    }

    // MARK: - Abnahmepunkt 3: Round-Trip läuft bit-identisch weiter

    func testRoundTripContinuesBitIdentically() throws {
        let config = cfg()
        let t = usedWorld(config, seed: 4711)

        // Der Test wäre wertlos, wenn die interessanten Zustände leer wären.
        XCTAssertTrue(t.disturb.contains { $0 > 0 }, "Störungszustand (#26) ist leer")
        XCTAssertFalse(t.meander.channels.isEmpty, "keine Mäander-Zentrumslinien")
        XCTAssertTrue(t.streamMap.contains { $0 > 0.01 }, "Stream-Map ist leer")
        XCTAssertTrue(t.sed.contains { $0 > 0 }, "kein Sediment")
        // Klima-Vertikale (Issue #33): die Schneedecke ist ein RATENBEGRENZTER
        // Zustand wie `waterLevel` — sie muss beladen mitreisen, sonst schwingt
        // sie nach dem Laden über Jahrhunderte ein. Ohne diese Vorbedingung wäre
        // der Feldvergleich unten für `snow` stumm (leeres oder konstantes Feld).
        XCTAssertTrue(t.snow.contains { $0 > 0.01 }, "Schneefeld ist leer")
        XCTAssertNotEqual(t.snow.min(), t.snow.max(), "Schneefeld ist konstant")
        XCTAssertNotEqual(t.temperature.min(), t.temperature.max(),
                          "Temperaturfeld ist konstant")

        print("[SNAPSHOT] Kanäle=\(t.meander.channels.count) "
              + "Altarme=\(t.meander.oxbows.count)")

        let before = t.state
        let path = tempPath("roundtrip")
        defer { try? FileManager.default.removeItem(atPath: path) }
        let size = try WorldSnapshot.write(t, to: path)
        XCTAssertGreaterThan(size, 0)

        let loaded = try WorldSnapshot.read(from: path)
        // 1) Der geladene Zustand IST der gespeicherte (feldweise, bit-genau).
        assertSameState(before, loaded.state, "direkt nach dem Laden")
        XCTAssertEqual(loaded.cfg, config, "Config muss mitreisen")

        // 2) Und er läuft identisch weiter — mit ungleichen Schrittweiten, damit
        //    auch die dt-abhängigen Gedächtnis-Pfade (EWMA, Regeneration,
        //    Bilanz-Spiegel) durchlaufen.
        for dt in [150.0, 40.0, 700.0] {
            t.step(dtYears: dt)
            loaded.step(dtYears: dt)
        }
        assertSameState(t.state, loaded.state, "nach 3 weiteren Schritten")
        XCTAssertEqual(t.years, loaded.years)
    }

    /// Der Pinsel DIREKT nach dem Laden, vor dem ersten Schritt: Eiszellen
    /// bleiben gesperrt wie ohne Laden. `underIce` reist nicht mit, `restore`
    /// muss sie also selbst aus `ice` bauen.
    func testBrushRightAfterLoadStillStopsAtTheIce() throws {
        let t = Terrain(config: cfg(), seed: 1337)
        for _ in 0..<5 { t.step(dtYears: 1000) }
        let k = try XCTUnwrap(t.underIce.firstIndex(of: true), "Testaufbau: kein Eis")
        let loaded = try WorldSnapshot.decode(WorldSnapshot.encode(t))
        XCTAssertEqual(loaded.underIce, t.underIce)
        for w in [t, loaded] {
            XCTAssertEqual(w.underIce, w.ice.map { $0 > w.cfg.iceMinThickness })
            w.sculpt(gx: Double(k % w.cfg.n), gz: Double(k / w.cfg.n),
                     radiusWorld: 6 * w.cfg.cellSize, dir: 1)
        }
        assertSameState(t.state, loaded.state, "Pinselhieb nach dem Laden")
    }

    /// Eigener Round-Trip für die **Mäander-Historie** (Abnahmepunkt 3 nennt sie
    /// ausdrücklich): der Produktionspfad braucht bei Testauflösung sehr lange
    /// bis zum ersten Cutoff (gemessen: 60 Läufe, 0 Altarme nach 800 Jahren bei
    /// n=256). Deshalb dieselbe gepinnte Kopplungs-Config wie die
    /// Mäander-Kernwächter (`meanderCfg()` in SimCoreTests: schnellere Migration,
    /// engerer Hals, Grid-Erosion statt Tropfen) — hier zählt nicht die
    /// Kalibrierung, sondern dass Altarme MIT ALTER mitreisen und weiter altern.
    func testMeanderHistorySurvivesRoundTrip() throws {
        var config = cfg(n: 96)
        config.meanderBelt = calibrationMeanderBelt  // Altarm-Geschichte der Mechanik vor #174
        config.hydraulicEnabled = false
        config.meanderMigration = 5.0e-5
        config.meanderNeckDist = 1.2
        config.meanderCohesion = 0
        config.upliftPer100y = 0.0015
        config.upliftDecayStartPer100y = 0
        config.upliftDecayFloorPer100y = 0
        config.lithologyEnabled = false
        config.heightBandsOverride = .legacyAbsolute

        let t = Terrain(config: config, seed: 111)
        var guardN = 0
        while t.meander.oxbows.count < 2 && guardN < 260 { t.step(dtYears: 500); guardN += 1 }
        XCTAssertGreaterThanOrEqual(t.meander.oxbows.count, 2,
                                    "Testaufbau: zu wenige Altarme entstanden")
        // Zwei Schritte weiter: das Altarm-ALTER wird erst im nächsten
        // Migrationsschritt hochgezählt, und es soll mit in die Datei.
        t.step(dtYears: 500)
        t.step(dtYears: 500)
        XCTAssertTrue(t.meander.oxbowAge.contains { $0 > 0 }, "Testaufbau: Altarme ohne Alter")

        let before = t.state
        let path = tempPath("meander")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try WorldSnapshot.write(t, to: path)
        let loaded = try WorldSnapshot.read(from: path)
        assertSameState(before, loaded.state, "Mäander-Historie nach dem Laden")

        for _ in 0..<4 {
            t.step(dtYears: 500)
            loaded.step(dtYears: 500)
        }
        assertSameState(t.state, loaded.state, "Mäander-Historie nach 4 Schritten")
    }

    /// Zweiter Round-Trip aus dem geladenen Zustand: eine Welt darf beliebig oft
    /// gespeichert und geladen werden, ohne zu driften (Datei → Datei ist
    /// byte-identisch).
    func testSaveLoadSaveIsByteIdentical() throws {
        let t = usedWorld(cfg(n: 128), seed: 99)
        let first = try WorldSnapshot.encode(t)
        let reloaded = try WorldSnapshot.decode(first)
        let second = try WorldSnapshot.encode(reloaded)
        XCTAssertEqual(first, second, "Speichern → Laden → Speichern muss byte-identisch sein")
    }

    // MARK: - Abnahmepunkt 5: Seespiegel ist sofort korrekt

    /// Der Darstellungs-Seespiegel `waterLevel` folgt `hf` nur ratenbegrenzt und
    /// ist damit ECHTER Zustand. Würde er beim Laden fehlen (0) oder auf `hf`
    /// geschnappt, sprängen die Seeflächen im ersten Frame bzw. schwängen über
    /// hunderte Jahre ein. Geprüft wird beides: der Pegel selbst UND dass sein
    /// Abstand zu `hf` (das Gedächtnis) erhalten bleibt.
    func testWaterLevelIsImmediatelyCorrectAfterLoad() throws {
        let config = cfg()
        let t = Terrain(config: config, seed: 1337)
        // Frisch nach der Generierung ist waterLevel == hf; ein Schritt mit
        // Auslass-Inzision zieht sie auseinander (genau das ist der Zustand).
        t.step(dtYears: 500)
        let gapBefore = zip(t.waterLevel, t.hf).map { abs($0 - $1) }.max() ?? 0
        XCTAssertGreaterThan(gapBefore, 0, "Testaufbau: waterLevel liegt nicht hinter hf")

        let path = tempPath("waterlevel")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try WorldSnapshot.write(t, to: path)
        let loaded = try WorldSnapshot.read(from: path)

        assertBitEqual(t.waterLevel, loaded.waterLevel, "waterLevel", "nach dem Laden")
        assertBitEqual(t.hf, loaded.hf, "hf", "nach dem Laden")
        let gapAfter = zip(loaded.waterLevel, loaded.hf).map { abs($0 - $1) }.max() ?? 0
        XCTAssertEqual(gapBefore, gapAfter, "Seespiegel-Gedächtnis verändert")
        // Auch der Bilanz-Spiegel abflussloser Becken (Issue #11) ist ein
        // ratenbegrenzter Zustand — er darf beim Laden nicht neu einschwingen.
        assertBitEqual(t.state.lakeBalance, loaded.state.lakeBalance, "lakeBalance",
                       "nach dem Laden")
    }

    // MARK: - Abnahmepunkt 2: Version und Integrität

    func testOlderFormatVersionIsRejected() throws {
        let t = Terrain(config: cfg(n: 96), seed: 7)
        var data = try WorldSnapshot.encode(t)
        // Version im Kopf auf 0 (= „ältere Version") setzen. Die Prüfsumme im Kopf
        // bleibt gültig, damit der Test wirklich die VERSION prüft.
        data.replaceSubrange(8..<12, with: [0, 0, 0, 0])
        let path = tempPath("oldversion")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try data.write(to: URL(fileURLWithPath: path))

        XCTAssertThrowsError(try WorldSnapshot.read(from: path)) { error in
            guard case let SnapshotError.unsupportedVersion(found, expected) = error else {
                XCTFail("erwartet unsupportedVersion, bekam \(error)")
                return
            }
            XCTAssertEqual(found, 0)
            XCTAssertEqual(expected, WorldSnapshot.version)
            XCTAssertTrue("\(error)".contains("Version"), "Meldung nennt die Version nicht")
        }
        // Die Vorprüfung meldet dasselbe, ohne die Nutzdaten zu lesen.
        XCTAssertThrowsError(try WorldSnapshot.peekVersion(at: path))
    }

    /// Lade-Grenze der Welt-Invariante (Issue #270): eine Datei mit
    /// ungültigem Gitter, einem Mäander-Knoten außerhalb des Gitters oder
    /// einem nicht-endlichen Abfluss wird beim Laden abgelehnt
    /// (`SnapshotError.invalidState`), statt dass der Band-Bau später still
    /// Flüsse verliert. Die Dateien sind sonst intakt (gültige Prüfsumme),
    /// geprüft wird also wirklich die Invariante.
    func testBrokenWorldIsRejectedOnLoad() throws {
        let good = Terrain(config: cfg(n: 96), seed: 7)
        good.step(dtYears: 2000)
        XCTAssertFalse(good.meander.channels.isEmpty, "Testaufbau: kein Mäander-Lauf")
        XCTAssertNoThrow(try WorldSnapshot.decode(WorldSnapshot.encode(good)))
        // Ein ulp hinter dem Rand (Endknoten aus `meander.resampled`, ohne
        // `clampToWorld`) ist ein Stand, den die Sim selbst schreibt: lädt.
        let edge = try WorldSnapshot.decode(WorldSnapshot.encode(good))
        edge.meander.channels[0].nodes[0].x = Double(95).nextUp
        edge.meander.channels[0].nodes[1].z = Double(0).nextDown
        XCTAssertNoThrow(try WorldSnapshot.decode(WorldSnapshot.encode(edge)),
                         "Knoten ein ulp hinter dem Gitterrand wird abgelehnt")

        func broken(_ edit: (inout RiverChannel) -> Void) throws -> Data {
            let t = try WorldSnapshot.decode(WorldSnapshot.encode(good))
            edit(&t.meander.channels[0])
            return try WorldSnapshot.encode(t)
        }
        var gridless = cfg(n: 96)
        gridless.world = 0
        var subnormal = cfg(n: 96)
        subnormal.world = .leastNonzeroMagnitude   // positiv, Zellgröße unterläuft auf 0
        let cases: [(name: String, data: Data, mentions: String)] = [
            ("NaN-Knoten", try broken { $0.nodes[1].x = .nan }, "Knoten 1"),
            ("Knoten außerhalb", try broken { $0.nodes[0].z = 96 }, "außerhalb des Gitters"),
            ("Knoten weit draußen", try broken { $0.nodes[2].x = -1e300 }, "außerhalb des Gitters"),
            ("unendlicher Abfluss", try broken { $0.discharge[3] = .infinity }, "Abfluss"),
            ("Welt ohne Schrittweite",
             try WorldSnapshot.encode(Terrain(allocating: gridless, seed: 7)), "Weltgröße"),
            ("subnormale Weltgröße",
             try WorldSnapshot.encode(Terrain(allocating: subnormal, seed: 7)), "Zellgröße"),
        ]
        for c in cases {
            XCTAssertThrowsError(try WorldSnapshot.decode(c.data), c.name) { error in
                guard case SnapshotError.invalidState = error else {
                    XCTFail("\(c.name): erwartet invalidState, bekam \(error)")
                    return
                }
                XCTAssertTrue("\(error)".contains(c.mentions),
                              "\(c.name): Meldung nennt die Ursache nicht: \(error)")
            }
        }
    }

    /// Dieselbe Lade-Grenze für die Zahlenfelder: unmögliche Werte mit gültiger
    /// Prüfsumme beendeten den Prozess (Trap in `Int(…)`) oder läsen mit einem
    /// falschen Zellindex fremden Speicher.
    func testImpossibleValuesAreRejectedOnLoad() throws {
        let good = Terrain(config: cfg(n: 96), seed: 7)
        good.step(dtYears: 2000)
        XCTAssertFalse(good.state.ice.isEmpty, "Testaufbau: kein Eisfeld")
        func file(_ edit: (inout TerrainState) -> Void) throws -> Data {
            var s = good.state
            edit(&s)
            let t = Terrain(allocating: good.cfg, seed: 7)
            t.restore(s)
            return try WorldSnapshot.encode(t)
        }
        XCTAssertNoThrow(try WorldSnapshot.decode(file { _ in }))
        // Die Grenze folgt den Klassen, die `Terrain` kennt: die letzte lädt noch.
        let classes = UInt8(Terrain.vegClassCount)
        XCTAssertNoThrow(try WorldSnapshot.decode(file { $0.vegClass[9] = classes - 1 }))
        var cases: [(mentions: String, data: Data)] = [
            ("„h“, Eintrag 9", try file { $0.h[9] = 1e300 }),
            ("„ice“", try file { $0.ice[9] = .infinity }),
            ("Zelle 9216", try file { $0.receiver[9] = 9216 }),
            ("Zelle -2", try file { $0.floodParent[9] = -2 }),
            ("Zelle -1", try file { $0.order[9] = -1 }),
            ("„vegClass“", try file { $0.vegClass[9] = classes }),
            ("Jahr", try file { $0.years = -1 }),
            ("Tropfen-Übertrag", try file { $0.dropCarry = 1e15 }),
            ("Kopplungstakt", try file { $0.beltCouplingCarry = .nan }),
            ("Höhenbänder", try file { $0.heightBands.snowStart = .nan }),
            ("Alter der Altarme", try file { $0.oxbows = [[]]; $0.oxbowAge = [.infinity] }),
            ("Altarm 0", try file {
                $0.oxbows = [[MeanderNode(x: 1e300, z: 1)]]; $0.oxbowAge = [1]
            }),
        ]
        // Ein neues Feld ist über die Tabelle automatisch dabei.
        for f in WorldSnapshot.doubleFields where !good.state[keyPath: f.path].isEmpty {
            cases.append(("„\(f.name)“", try file { $0[keyPath: f.path][3] = .nan }))
        }
        for c in cases {
            XCTAssertThrowsError(try WorldSnapshot.decode(c.data), c.mentions) { error in
                guard case SnapshotError.invalidState = error else {
                    return XCTFail("\(c.mentions): erwartet invalidState, bekam \(error)")
                }
                XCTAssertTrue("\(error)".contains(c.mentions), "\(c.mentions): \(error)")
            }
        }
    }

    /// Vorprüfung ohne Vollladen: Version und Config stehen am Dateianfang, damit
    /// ein Frontend entscheiden kann, ob es die Welt darstellen kann (das Spiel
    /// prüft so die Gitterauflösung, bevor es die laufende Welt ersetzt).
    func testPeekReadsHeaderWithoutLoadingFields() throws {
        var config = cfg(n: 96)
        config.outletErode = 4.25e-5
        let t = Terrain(config: config, seed: 21)
        let path = tempPath("peek")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try WorldSnapshot.write(t, to: path)

        XCTAssertEqual(try WorldSnapshot.peekVersion(at: path), WorldSnapshot.version)
        XCTAssertEqual(try WorldSnapshot.peekConfig(at: path), config)
    }

    /// `peekConfig` darf bei gefälschten oder korrupten Config-Längen (größer als die
    /// im Kopf deklarierte Nutzdatenlänge) keine Riesenpuffer anfordern, sondern wirft `truncated`.
    func testPeekConfigGuardsCorruptedOrOversizedConfigLength() throws {
        let t = Terrain(config: cfg(n: 96), seed: 7)
        var data = try WorldSnapshot.encode(t)
        // Config-Länge (Offset 28..32) auf einen Wert setzen, der payloadLength überschreitet.
        let badLengthBytes: [UInt8] = [0xFF, 0xFF, 0xFF, 0x7F] // 0x7FFF_FFFF
        data.replaceSubrange(28..<32, with: badLengthBytes)

        let path = tempPath("badconfiglen")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try data.write(to: URL(fileURLWithPath: path))

        XCTAssertThrowsError(try WorldSnapshot.peekConfig(at: path)) { error in
            guard case SnapshotError.truncated = error else {
                XCTFail("erwartet truncated bei übergroßer Config-Länge, bekam \(error)")
                return
            }
        }
    }

    func testPeekRejectsNonExistentFile() {
        let path = tempPath("nonexistent")
        XCTAssertThrowsError(try WorldSnapshot.peekVersion(at: path)) { error in
            guard case SnapshotError.readFailed = error else {
                XCTFail("erwartet readFailed, bekam \(error)")
                return
            }
        }
        XCTAssertThrowsError(try WorldSnapshot.peekConfig(at: path)) { error in
            guard case SnapshotError.readFailed = error else {
                XCTFail("erwartet readFailed, bekam \(error)")
                return
            }
        }
    }

    func testForeignFileIsRejected() throws {
        let path = tempPath("foreign")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try Data("kein Spielstand, nur Text".utf8).write(to: URL(fileURLWithPath: path))
        XCTAssertThrowsError(try WorldSnapshot.read(from: path)) { error in
            guard case SnapshotError.badMagic = error else {
                XCTFail("erwartet badMagic, bekam \(error)")
                return
            }
        }
    }

    func testTruncatedAndCorruptedFilesAreRejected() throws {
        let t = Terrain(config: cfg(n: 96), seed: 7)
        let data = try WorldSnapshot.encode(t)

        // Abgebrochen geschrieben (halbe Datei).
        XCTAssertThrowsError(try WorldSnapshot.decode(data[0..<(data.count / 2)])) { error in
            guard case SnapshotError.truncated = error else {
                XCTFail("erwartet truncated, bekam \(error)")
                return
            }
        }

        // Korrupte Nutzdatenlänge (UInt64.max): darf nicht trappen, sondern wirft truncated.
        var corruptLength = data
        let maxLenBytes: [UInt8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]
        corruptLength.replaceSubrange(12..<20, with: maxLenBytes)
        XCTAssertThrowsError(try WorldSnapshot.decode(corruptLength)) { error in
            guard case SnapshotError.truncated = error else {
                XCTFail("erwartet truncated bei UInt64.max Nutzdatenlänge, bekam \(error)")
                return
            }
        }

        // Ein gekipptes Bit mitten in den Feldern.
        var flipped = data
        let mid = flipped.startIndex + flipped.count / 2
        flipped[mid] ^= 0x01
        XCTAssertThrowsError(try WorldSnapshot.decode(flipped)) { error in
            guard case SnapshotError.checksumMismatch = error else {
                XCTFail("erwartet checksumMismatch, bekam \(error)")
                return
            }
        }
    }

    // MARK: - Abnahmepunkt 4: Config und Seed reisen mit

    /// Eine Welt mit ABWEICHENDER Config lädt reproduzierbar: die Datei-Config
    /// ist autoritativ (s. `WorldSnapshot`-Doku), auch wenn sie von
    /// `SimConfig()` abweicht — inklusive der Feld-Inventar-Kanten, die
    /// abgeschaltete Physik erzeugt (leere Lithologie-/Regen-Gewichts-Felder).
    func testDeviatingConfigAndSeedTravelWithTheWorld() throws {
        var config = cfg(n: 128)
        config.world = 40                  // cellSize weicht bewusst vom Default ab
        config.lithologyEnabled = false    // → lithHardness/lithErodeK/… bleiben leer
        config.rainWeightedFlow = false    // → rainWeight bleibt leer
        config.climateEnabled = false      // → temperature/snow/ice bleiben leer (#33)
        config.meanderEnabled = false
        config.braidingEnabled = false
        config.outletErode = 7.5e-5
        config.heightBandsOverride = .legacyAbsolute
        let seed: UInt32 = 0xC0FF_EE01

        let t = Terrain(config: config, seed: seed)
        t.step(dtYears: 250)
        XCTAssertTrue(t.state.lithHardness.isEmpty, "Testaufbau: Lithologie ist nicht aus")
        XCTAssertTrue(t.state.rainWeight.isEmpty, "Testaufbau: Regen-Gewichtung ist nicht aus")
        XCTAssertTrue(t.state.temperature.isEmpty && t.state.snow.isEmpty
                      && t.state.ice.isEmpty, "Testaufbau: Klima ist nicht aus")

        let path = tempPath("config")
        defer { try? FileManager.default.removeItem(atPath: path) }
        try WorldSnapshot.write(t, to: path)

        let a = try WorldSnapshot.read(from: path)
        let b = try WorldSnapshot.read(from: path)
        XCTAssertEqual(a.cfg, config, "die Datei-Config muss vollständig zurückkommen")
        XCTAssertNotEqual(a.cfg, SimConfig(), "Testaufbau: Config weicht nicht ab")
        XCTAssertEqual(a.state.seed, seed, "Seed muss mitreisen")
        XCTAssertEqual(a.cfg.heightBandsOverride, .legacyAbsolute,
                       "optionale Config-Felder müssen mitreisen")
        XCTAssertTrue(a.state.lithHardness.isEmpty, "leeres Feld kam nicht leer zurück")
        XCTAssertTrue(a.state.rainWeight.isEmpty, "leeres Feld kam nicht leer zurück")
        XCTAssertTrue(a.state.temperature.isEmpty && a.state.snow.isEmpty
                      && a.state.ice.isEmpty, "leeres Kryo-Feld kam nicht leer zurück")

        // Reproduzierbar: zwei Ladungen derselben Datei laufen identisch weiter.
        a.step(dtYears: 400)
        b.step(dtYears: 400)
        assertSameState(a.state, b.state, "zwei Ladungen derselben Welt")
        // …und identisch zur durchgehend simulierten Welt.
        t.step(dtYears: 400)
        assertSameState(t.state, a.state, "geladen gegen durchgehend simuliert")
    }

    /// Die Config-Serialisierung ist Codable-synthetisiert; dieser Wächter zeigt,
    /// dass dabei kein Feld verloren geht und `Double` bit-genau überlebt
    /// (binäres Plist speichert IEEE-754, nicht Dezimaltext).
    func testConfigSurvivesEncodingExactly() throws {
        var config = SimConfig()
        config.kRock = 1.0 / 3.0            // nicht binär darstellbare Dezimalzahl
        config.hydraulic.evaporate = .pi / 100
        config.preErodeParams.rounding = .init(ridge: 0.1, crease: 1e-17,
                                               inputMultiplier: -0.25, octaveMultiplier: 2.0)
        config.preErodeParams.assumedSlope = .init(slope: 0.7, amount: 1.0 / 7.0)
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let back = try PropertyListDecoder().decode(SimConfig.self,
                                                    from: try encoder.encode(config))
        XCTAssertEqual(back, config)
        XCTAssertEqual(back.kRock.bitPattern, config.kRock.bitPattern)
        XCTAssertEqual(back.preErodeParams.rounding.crease.bitPattern,
                       config.preErodeParams.rounding.crease.bitPattern)
    }

    /// Der Schwellen-Schnitt (`meanderBeltSillCutDepths`, #187) reist als
    /// NICHT-OPTIONALES Feld in der synthetisierten Config-Kodierung: eine
    /// Datei ohne den Schlüssel ist nicht dekodierbar. Der Versions-Sprung auf
    /// 12 lehnt Dateien vor diesem Feld vorher ab (klare Meldung statt
    /// Plist-Fehler); dieser Wächter beweist die andere Richtung — die
    /// Dekodierung selbst liefert keinen stillen Default, sollte das Feld
    /// je zu `decodeIfPresent` verweichlicht werden (Review-Befund zu #222:
    /// derselbe Fall gilt für jedes frühere Config-Feld ab Version 4).
    func testConfigWithoutTheSillCutKeyDoesNotDecode() throws {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let config = SimConfig()
        var blob = try PropertyListSerialization.propertyList(
            from: try encoder.encode(config), options: [], format: nil) as! [String: Any]
        XCTAssertNotNil(blob.removeValue(forKey: "meanderBeltSillCutDepths"),
                      "Schlüssel fehlt im Plist — Feldname geändert?")
        let stripped = try PropertyListSerialization.data(
            fromPropertyList: blob, format: .binary, options: 0)
        XCTAssertThrowsError(try PropertyListDecoder().decode(SimConfig.self, from: stripped)) { error in
            XCTAssertTrue("\(error)".contains("meanderBeltSillCutDepths"),
                          "Dekodierungs-Fehler nennt den fehlenden Schlüssel nicht: \(error)")
        }
    }

    /// Die Gegenrichtung (Issue #251): ein ENTFERNTES Config-Feld macht alte
    /// Dateien nicht unlesbar. `floodplainEnabled` und die sechs
    /// `floodplain*`-Parameter des geparkten Auen-Passes sind aus `SimConfig`
    /// gestrichen, ohne Versions-Sprung; ein Spielstand von davor trägt die
    /// sieben Schlüssel noch. Die synthetisierte Dekodierung ignoriert sie,
    /// und die übrige Config kommt unverändert an.
    func testConfigWithRemovedFloodplainKeysStillDecodes() throws {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        var config = SimConfig()
        config.kRock = 1.0 / 3.0            // nicht der Default, muss überleben
        var blob = try PropertyListSerialization.propertyList(
            from: try encoder.encode(config), options: [], format: nil) as! [String: Any]
        // Schlüssel und Werte so, wie sie bis #251 in jeder Datei standen.
        let removed: [String: Any] = [
            "floodplainEnabled": false, "floodplainMinArea": 500.0,
            "floodplainMaxElev": 0.50, "floodplainDepth": 0.016,
            "floodplainDepthK": 0.020, "floodplainWidthK": 1.8,
            "floodplainFillYears": 2500.0,
        ]
        for (key, value) in removed {
            XCTAssertNil(blob[key], "\(key) steht wieder in der Config — Wächter anpassen")
            blob[key] = value
        }
        let old = try PropertyListSerialization.data(
            fromPropertyList: blob, format: .binary, options: 0)
        XCTAssertEqual(try PropertyListDecoder().decode(SimConfig.self, from: old), config,
                       "Config mit den entfernten Auen-Schlüsseln lädt nicht unverändert")
    }

    /// Die Pre-Erosions-Parameter behalten ihr Dateiformat (Issue #266): die
    /// Fixture ist ein binäres Plist von `ErosionFilter.Params`, erzeugt vom
    /// Stand VOR dem Umbau, als `rounding`, `onset` und `assumedSlope` noch
    /// Tupel waren und als Arrays fester Länge geschrieben wurden. Jedes der
    /// zwölf Felder trägt einen eigenen, vom Default verschiedenen Wert, die
    /// Komponenten innerhalb einer Gruppe sind paarweise verschieden — eine
    /// vertauschte Komponente fällt also auf. Geprüft wird beides:
    ///
    /// 1. die alte Datei dekodiert in genau diese Werte (Spielstände der
    ///    Version 12 laden weiter, ohne Versionssprung), und
    /// 2. der neue Code schreibt dieselbe Plist-Struktur (Arrays, keine
    ///    Objekte), alte Programmstände lesen neue Dateien also auch.
    func testPreErosionParamsKeepTheirFileFormat() throws {
        let tupleEraFixture = """
            YnBsaXN0MDDcAQIDBAUGBwgJCgsMDQ4PEBUaHR4PHyAhWHN0cmVuZ3RoW2d1bGx5V2VpZ2h0\
            VmRldGFpbFhyb3VuZGluZ1VvbnNldFxhc3N1bWVkU2xvcGVVc2NhbGVXb2N0YXZlc1psYWN1\
            bmFyaXR5VGdhaW5ZY2VsbFNjYWxlXW5vcm1hbGl6YXRpb24jP9euFHrhR64jP9o9cKPXCj0j\
            QAYAAAAAAACkERITFCM/09cKPXCj1yM/24UeuFHrhSM/4j1wo9cKPSNACgAAAAAAAKQWFxgZ\
            I0ACAAAAAAAAI0AMAAAAAAAAI0ATAAAAAAAAI0AWAAAAAAAAohscIz/WZmZmZmZmIz/kzMzM\
            zMzNIz/BR64UeuFIEAcjP9gAAAAAAAAjP9zMzMzMzM0jP+wAAAAAAAAACAAhACoANgA9AEYA\
            TABZAF8AZwByAHcAgQCPAJgAoQCqAK8AuADBAMoA0wDYAOEA6gDzAPwA/wEIAREBGgEcASUB\
            LgAAAAAAAAIBAAAAAAAAACIAAAAAAAAAAAAAAAAAAAE3
            """
        let blob = try XCTUnwrap(Data(base64Encoded: tupleEraFixture))

        var expected = ErosionFilter.Params()
        expected.strength = 0.37
        expected.gullyWeight = 0.41
        expected.detail = 2.75
        expected.rounding = .init(ridge: 0.31, crease: 0.43,
                                  inputMultiplier: 0.57, octaveMultiplier: 3.25)
        expected.onset = .init(input: 2.25, octave: 3.5, ridgeMapInput: 4.75, ridgeMapOctave: 5.5)
        expected.assumedSlope = .init(slope: 0.35, amount: 0.65)
        expected.scale = 0.135
        expected.octaves = 7
        expected.lacunarity = 2.75
        expected.gain = 0.375
        expected.cellScale = 0.45
        expected.normalization = 0.875
        for field in Mirror(reflecting: ErosionFilter.Params()).children.compactMap({ $0.label }) {
            let defaultValue = Mirror(reflecting: ErosionFilter.Params()).descendant(field)
            let fixtureValue = Mirror(reflecting: expected).descendant(field)
            XCTAssertNotEqual("\(defaultValue!)", "\(fixtureValue!)",
                              "\(field): Fixture-Wert gleich dem Default, prüft nichts")
        }

        let decoded = try PropertyListDecoder().decode(ErosionFilter.Params.self, from: blob)
        XCTAssertEqual(decoded, expected, "Datei aus dem Tupel-Stand lädt nicht in dieselben Werte")

        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let old = try PropertyListSerialization.propertyList(from: blob, options: [], format: nil)
        let new = try PropertyListSerialization.propertyList(
            from: try encoder.encode(expected), options: [], format: nil)
        // Erst auspacken: zwei fehlgeschlagene Casts (nil == nil) prüften
        // sonst nichts (Review zu #319).
        let oldDict = try XCTUnwrap(old as? NSDictionary, "Tupel-Stand ist kein Dictionary")
        let newDict = try XCTUnwrap(new as? NSDictionary, "neue Plist ist kein Dictionary")
        XCTAssertEqual(oldDict, newDict, "neue Plist-Struktur weicht vom Tupel-Stand ab")
        XCTAssertTrue((new as? [String: Any])?["rounding"] is [Double],
                      "rounding muss als Array fester Länge reisen")

        var tooLong = old as! [String: Any]
        tooLong["assumedSlope"] = [0.35, 0.65, 1.0]
        XCTAssertThrowsError(try PropertyListDecoder().decode(
            ErosionFilter.Params.self,
            from: try PropertyListSerialization.data(fromPropertyList: tooLong,
                                                     format: .binary, options: 0)))
        var tooShort = old as! [String: Any]
        tooShort["onset"] = [2.25, 3.5, 4.75]
        XCTAssertThrowsError(try PropertyListDecoder().decode(
            ErosionFilter.Params.self,
            from: try PropertyListSerialization.data(fromPropertyList: tooShort,
                                                     format: .binary, options: 0)))
    }

    /// Die Datei bleibt auch für eine Welt ohne jeden Eingriff kompakt: Felder,
    /// die überall denselben Wert tragen (`disturb`, `regenPending` …), werden
    /// als EIN Wert gespeichert. Kein Rundungs-Kompromiss — nur weniger Bytes.
    func testConstantFieldsAreStoredCompactly() throws {
        let config = cfg(n: 128)
        let t = Terrain(config: config, seed: 3)
        let size = try WorldSnapshot.encode(t).count
        let cells = config.count
        // Messwert für docs/world-save-format.md (Hochrechnung auf n=832).
        print(String(format: "[SNAPSHOT] n=%d: %d Byte = %.1f Byte/Zelle "
                     + "→ n=832 ≈ %.0f MB",
                     config.n, size, Double(size) / Double(cells),
                     Double(size) / Double(cells) * 832 * 832 / (1024 * 1024)))
        // 26 Double-Felder + 3 Int32 + 2 UInt8 + 2 Bool wären roh 224 Byte/Zelle;
        // die konstanten Felder (mind. disturb, regenPending, ice) müssen fehlen.
        // Gemessen 181,8 Byte/Zelle (Version 3, mit den Kryo-Feldern aus #33;
        // Version 2 lag bei 165,8 — `temperature` und `snow` kommen roh dazu,
        // `ice` ist konstant 0 und kostet 5 Byte). Die 210 fangen den Totalausfall
        // der Verdichtung; für den Verlust EINZELNER Felder ist der Korridor zu
        // grob, dafür ist der Messwert im Log da.
        XCTAssertLessThan(size, cells * 210, "konstante Felder wurden nicht verdichtet")
        XCTAssertGreaterThan(size, cells * 120, "verdächtig klein — fehlen Felder?")
    }
}
