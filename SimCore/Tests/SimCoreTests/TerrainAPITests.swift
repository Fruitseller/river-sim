import XCTest
@testable import SimCore

/// Wächter für öffentliche `Terrain`-API, die bisher nur INDIREKT (über die
/// Godot-Extension bzw. als Nebenwirkung anderer Tests) abgedeckt war:
/// die Generierung `generate(seed:)`, die Pinsel `smooth`/`roughen` und die
/// Abkling-Rate der Hebung `upliftDecayRatePer100y()`.
///
/// Alle Läufe headless und in kleiner Auflösung — geprüft werden die
/// ZUSICHERUNGEN dieser Funktionen (Determinismus, Wirkrichtung, Reichweite,
/// geschlossene Form), nicht die Kalibrierung der Landschaft.
final class TerrainAPITests: XCTestCase {

    /// Produktionsphysik, nur `n` gesenkt. `world` bleibt, damit Pinselradien
    /// in Welteinheiten dieselbe Bedeutung haben wie im Spiel — genau der
    /// Zuschnitt von `renderConfig` (`TestCalibration.swift`), hier nur unter
    /// dem klasseninternen Kurznamen.
    private func cfg(n: Int = 96) -> SimConfig { renderConfig(n: n) }

    // MARK: - generate(seed:)

    /// Gleicher Seed → BIT-gleiche Welt (AGENTS.md: „Determinismus ist eine
    /// getestete Invariante"), anderer Seed → andere Welt. Geprüft auf dem
    /// Höhenfeld und den Feldern, die `generate` selbst einschwingen lässt
    /// (Entwässerung, Klima, Vegetation, Stream-Map).
    func testGenerateIsDeterministicPerSeed() {
        let c = cfg()
        let a = Terrain(config: c, seed: 1337)
        let b = Terrain(config: c, seed: 1337)
        let other = Terrain(config: c, seed: 7)

        for (name, x, y) in [("h", a.h, b.h), ("hf", a.hf, b.hf), ("area", a.area, b.area),
                             ("veg", a.veg, b.veg), ("snow", a.snow, b.snow),
                             ("streamMap", a.streamMap, b.streamMap)] {
            XCTAssertEqual(x.count, y.count, "\(name): Feldlänge")
            for k in x.indices where x[k].bitPattern != y[k].bitPattern {
                XCTFail("\(name)[\(k)]: gleicher Seed, \(y[k]) statt \(x[k])")
                break
            }
        }
        XCTAssertNotEqual(a.h, other.h, "verschiedene Seeds → gleiche Insel")
    }

    /// `generate` auf einem BESTEHENDEN, gealterten Terrain (im Spiel: neuer
    /// Seed auf demselben `SimNode`) liefert dieselbe Welt wie ein frisches
    /// Terrain mit diesem Seed. Das ist die Zusicherung, an der
    /// `resetToAllocated` hängt — bliebe ein Feld stehen, entschiede nicht mehr
    /// der Seed allein über Relief, Entwässerung und Bewuchs.
    ///
    /// Bis Issue #280 nahm dieser Test `veg`/`vegClass`/`riparian` aus: der
    /// Sukzessions-Pass liest über den Samen-Druck (`vegDispersalRadius`) das
    /// vorhandene Feld, und `generate` leerte es nicht (gemessen n=96, Seed
    /// 1337 → 7: 1049 von 9216 Zellen unterschiedlich). Seit `resetToAllocated`
    /// (Issue #174) startet auch die Vegetation leer; die drei Felder stehen
    /// deshalb hier einzeln, der volle Zustand über `fingerprint()` dahinter.
    ///
    /// Den vollen Fingerprint-Vergleich auf `SimConfig.production` mit Einlauf
    /// hält schon `FingerprintTests.testGenerateOnUsedTerrainYieldsFreshWorld`.
    /// Dieser Test ist die zweite Variante: kleines Gitter (`cfg()`, n = 96)
    /// ohne Einlauf, damit die Vegetationsfelder einzeln mit Zellzahl
    /// scheitern und der Lauf in der Pflichtsuite billig bleibt.
    func testGenerateResetsAnAgedTerrain() {
        let c = cfg()
        let reused = Terrain(config: c, seed: 1337)
        for _ in 0..<4 { reused.step(dtYears: 500) }
        XCTAssertTrue(reused.veg.contains { $0 > 0 }, "Testaufbau: die alte Welt trägt keinen Bewuchs")
        reused.generate(seed: 7)

        let fresh = Terrain(config: c, seed: 7)
        XCTAssertEqual(reused.years, 0, "Jahreszähler nicht zurückgesetzt")
        XCTAssertEqual(reused.h, fresh.h, "Höhenfeld hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.rock, fresh.rock, "Fels hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.sed, fresh.sed, "Sediment hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.hf, fresh.hf, "Füllstand hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.rain, fresh.rain, "Regen hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.upliftBase, fresh.upliftBase, "Tektonik hängt am Vorleben")
        XCTAssertEqual(reused.streamMap, fresh.streamMap, "Stream-Map hängt am Vorleben")
        func differing<T: Equatable>(_ a: [T], _ b: [T]) -> Int {
            a.count == b.count ? zip(a, b).filter { $0 != $1 }.count : max(a.count, b.count)
        }
        XCTAssertEqual(differing(reused.veg.map(\.bitPattern), fresh.veg.map(\.bitPattern)), 0,
                       "Vegetation hängt am Vorleben des Terrains (Zellen mit Abweichung)")
        XCTAssertEqual(differing(reused.vegClass, fresh.vegClass), 0,
                       "Vegetationsklasse hängt am Vorleben des Terrains")
        XCTAssertEqual(differing(reused.state.riparian.map(\.bitPattern), fresh.state.riparian.map(\.bitPattern)), 0,
                       "Auwald-Nähe hängt am Vorleben des Terrains")
        XCTAssertEqual(reused.fingerprint(), fresh.fingerprint(),
                       "Zustand hängt am Vorleben des Terrains (voller Fingerprint)")

        // Der Unterschied lebte über `vegDamp` in der Erosion weiter — also
        // auch die Folgeschritte vergleichen.
        for _ in 0..<2 { reused.step(dtYears: 500); fresh.step(dtYears: 500) }
        XCTAssertEqual(reused.fingerprint(), fresh.fingerprint(),
                       "Folgeschritte nach generate laufen auseinander")
    }

    /// Was eine frische Welt IST: endliche Höhen im erlaubten Band, eine Insel
    /// (Land UND Meer), gefüllte Felder in Gitterlänge und ein Wasserstand, der
    /// nirgends unter dem Gelände liegt.
    func testGenerateProducesAFiniteIsland() {
        let c = cfg()
        for seed: UInt32 in [1, 1337, 4242] {
            let t = Terrain(config: c, seed: seed)
            XCTAssertEqual(t.h.count, c.count, "Seed \(seed): Feldlänge")
            XCTAssertEqual(t.hf.count, c.count, "Seed \(seed): Feldlänge hf")
            var land = 0
            for k in 0..<c.count {
                XCTAssertTrue(t.h[k].isFinite, "Seed \(seed): h[\(k)] nicht endlich")
                XCTAssertGreaterThanOrEqual(t.h[k], c.floor, "Seed \(seed): h[\(k)] unter dem Boden")
                XCTAssertLessThanOrEqual(t.h[k], SimConfig.toolCeiling, "Seed \(seed): h[\(k)] über der Decke")
                XCTAssertGreaterThanOrEqual(t.hf[k], t.h[k] - 1e-12,
                                            "Seed \(seed): Füllstand unter Gelände bei \(k)")
                if t.h[k] > c.sea { land += 1 }
            }
            let landFraction = Double(land) / Double(c.count)
            XCTAssertGreaterThan(landFraction, 0.05, "Seed \(seed): kein Land (\(landFraction))")
            XCTAssertLessThan(landFraction, 0.95, "Seed \(seed): kein Meer (\(landFraction))")
            // Und die Insel hat Relief — eine flache Platte über dem Meer wäre
            // formal „Land", aber keine generierte Landschaft.
            XCTAssertGreaterThan(t.landRelief(), 0.1, "Seed \(seed): Insel ohne Relief")
        }
    }

    // MARK: - smooth (Pinsel)

    /// Der Glättungs-Pinsel senkt die lokale Zerklüftung im Pinselkreis und
    /// lässt alles außerhalb UNANGETASTET (bit-genau) — die Reichweite ist der
    /// Radius, nicht die Karte.
    func testSmoothFlattensInsideTheBrushOnly() {
        let c = cfg()
        let t = Terrain(config: c, seed: 1337)
        let before = t.h
        let gx = Double(c.n / 2), gz = Double(c.n / 2), radius = 12.0

        let roughBefore = roughness(t.h, center: (gx, gz), radiusWorld: radius, cfg: c)
        t.smooth(gx: gx, gz: gz, radiusWorld: radius, strength: 1.0)
        let roughAfter = roughness(t.h, center: (gx, gz), radiusWorld: radius, cfg: c)

        XCTAssertLessThan(roughAfter, roughBefore,
                          "Glätten hat die Zerklüftung nicht gesenkt (\(roughBefore) → \(roughAfter))")
        assertUntouchedOutside(t.h, before: before, center: (gx, gz), radiusWorld: radius, cfg: c)

        // Kein Überschießen: der Pinsel zieht Richtung 3×3-Mittel, er darf im
        // Kreis weder ein neues Maximum noch ein neues Minimum erzeugen.
        let cells = brushCells(center: (gx, gz), radiusWorld: radius, cfg: c)
        let loBefore = cells.map { before[$0] }.min()!, hiBefore = cells.map { before[$0] }.max()!
        for k in cells {
            XCTAssertGreaterThanOrEqual(t.h[k], loBefore - 1e-12, "neues Minimum bei \(k)")
            XCTAssertLessThanOrEqual(t.h[k], hiBefore + 1e-12, "neues Maximum bei \(k)")
        }
    }

    /// Stärke 0 ist ein No-Op (`pull = 0.30 · 0`): ein Strich ohne Druck darf
    /// das Gelände nicht anfassen — sonst driftet die Welt bei jedem
    /// UI-Mausrutscher.
    func testSmoothWithZeroStrengthChangesNothing() {
        let c = cfg()
        let t = Terrain(config: c, seed: 1337)
        let before = t.h
        t.smooth(gx: 40, gz: 40, radiusWorld: 12, strength: 0)
        XCTAssertEqual(t.h, before, "Glätten mit Stärke 0 hat das Gelände verändert")
    }

    // MARK: - roughen (Pinsel)

    /// Der Aufrau-Pinsel prägt ein VORZEICHENBEHAFTETES Rauschmuster ein: jede
    /// Zelle im Kreis bewegt sich, nach oben wie nach unten (kein Anheben durch
    /// die Hintertür), und zwar höchstens um die dokumentierte Amplitude
    /// `0.005 · strength`. Außerhalb bleibt alles stehen.
    ///
    /// Bewusst KEINE „Zerklüftung steigt"-Zusicherung: gemessen (n=96, Seed
    /// 1337, Radius 12 Welteinheiten ≈ 8,8 Zellen) verschiebt ein Strich die
    /// mittlere 3×3-Abweichung nur in der vierten Stelle und je nach
    /// Pinselgröße in beide Richtungen — das Rauschen hat auf Zellskala zu
    /// wenig Amplitude gegen das erodierte Relief. Der Pinsel wirkt über
    /// WIEDERHOLTE Striche (s. `testRoughenRepeatsTheSamePattern`).
    func testRoughenImprintsSignedNoiseInsideTheBrushOnly() {
        let c = cfg()
        let t = Terrain(config: c, seed: 1337)
        let before = t.h
        let gx = Double(c.n / 2), gz = Double(c.n / 2), radius = 12.0, strength = 1.0

        t.roughen(gx: gx, gz: gz, radiusWorld: radius, strength: strength)

        var up = 0, down = 0
        for k in brushCells(center: (gx, gz), radiusWorld: radius, cfg: c) {
            let d = t.h[k] - before[k]
            XCTAssertNotEqual(d, 0, "Zelle \(k) im Pinsel unberührt")
            XCTAssertLessThanOrEqual(abs(d), 0.005 * strength + 1e-12,
                                     "Zelle \(k) über die Amplitude hinaus bewegt (\(d))")
            if d > 0 { up += 1 } else { down += 1 }
        }
        XCTAssertGreaterThan(up, 0, "nur abgesenkt statt aufgeraut")
        XCTAssertGreaterThan(down, 0, "nur angehoben statt aufgeraut")
        assertUntouchedOutside(t.h, before: before, center: (gx, gz), radiusWorld: radius, cfg: c)
    }

    /// Aufrauen ist deterministisch UND vertieft dasselbe Muster: der Pinsel
    /// zieht sein Rauschen aus dem terrain-eigenen Feld, also trägt der zweite
    /// Strich je Zelle exakt dieselbe Änderung ein wie der erste (im Inneren,
    /// wo der Deckel `applyDelta` nicht greift).
    func testRoughenRepeatsTheSamePattern() {
        let c = cfg()
        let t = Terrain(config: c, seed: 1337)
        let gx = Double(c.n / 2), gz = Double(c.n / 2), radius = 12.0

        let h0 = t.h
        t.roughen(gx: gx, gz: gz, radiusWorld: radius, strength: 1.0)
        let h1 = t.h
        t.roughen(gx: gx, gz: gz, radiusWorld: radius, strength: 1.0)

        var touched = 0
        for k in brushCells(center: (gx, gz), radiusWorld: radius, cfg: c) {
            let d1 = h1[k] - h0[k], d2 = t.h[k] - h1[k]
            if d1 != 0 { touched += 1 }
            XCTAssertEqual(d2, d1, accuracy: 1e-15,
                           "zweiter Strich trägt bei \(k) etwas anderes ein (\(d1) vs \(d2))")
        }
        XCTAssertGreaterThan(touched, 0, "der Pinsel hat gar nichts verändert")

        // …und ein zweites Terrain mit demselben Seed bekommt dasselbe Muster.
        let twin = Terrain(config: c, seed: 1337)
        twin.roughen(gx: gx, gz: gz, radiusWorld: radius, strength: 1.0)
        XCTAssertEqual(twin.h, h1, "Aufrauen ist nicht reproduzierbar")
    }

    // MARK: - Abkling-Rate der Hebung

    /// `U(t) = U_floor + (U₀ − U_floor)·e^(−t/τ)` (docs/research-terrain-aging.md
    /// §3): die Anzeige-Rate folgt der geschlossenen Form über die ganze
    /// Alterung, startet bei U₀ und fällt monoton gegen U_floor.
    func testUpliftDecayRateFollowsTheClosedForm() {
        var c = cfg(n: 48)
        c.hydraulicEnabled = false          // reine Zeitachse, kein teurer Tropfenpfad
        let t = Terrain(config: c, seed: 4242)
        let u0 = c.upliftDecayStartPer100y, uFloor = c.upliftDecayFloorPer100y
        let tau = c.upliftDecayYears

        XCTAssertEqual(t.upliftDecayRatePer100y(), u0, accuracy: 1e-15,
                       "die frische Welt startet nicht bei U₀")
        var prev = t.upliftDecayRatePer100y()
        while t.years < 4 * tau {
            t.step(dtYears: 10_000)
            let expected = uFloor + (u0 - uFloor) * exp(-t.years / tau)
            let rate = t.upliftDecayRatePer100y()
            XCTAssertEqual(rate, expected, accuracy: u0 * 1e-12,
                           "Jahr \(t.years): \(rate) statt \(expected)")
            XCTAssertLessThan(rate, prev, "Jahr \(t.years): Rate steigt")
            XCTAssertGreaterThan(rate, uFloor, "Jahr \(t.years): unter die Untergrenze gefallen")
            prev = rate
        }
        // Nach 4 τ ist der Überschuss auf e⁻⁴ ≈ 1,8 % abgeklungen — die Tektonik
        // liegt praktisch auf ihrer Untergrenze.
        XCTAssertLessThan(prev - uFloor, (u0 - uFloor) * 0.02,
                          "nach 4 τ noch \(prev) statt ~\(uFloor)")
    }

    /// τ = 0 heißt „kein Abklingen": die Rate bleibt bei U₀. Der Zweig ist der
    /// Ausschalter des Passes und wird sonst nirgends gelesen.
    func testUpliftDecayRateWithoutTimeConstantStaysAtStart() {
        var c = cfg(n: 48)
        c.hydraulicEnabled = false
        c.upliftDecayYears = 0
        let t = Terrain(config: c, seed: 4242)
        XCTAssertEqual(t.upliftDecayRatePer100y(), c.upliftDecayStartPer100y)
        t.step(dtYears: 10_000)
        XCTAssertEqual(t.upliftDecayRatePer100y(), c.upliftDecayStartPer100y,
                       "ohne τ klingt die Hebung trotzdem ab")
    }

    /// Anzeige-Rate und die im Schritt EXAKT integrierte Hebung
    /// (`upliftDecayAmount`) beschreiben dieselbe Kurve: die mittlere Rate über
    /// einen Sprung liegt zwischen Anfangs- und Endrate. Ohne diese Kopplung
    /// könnte die Diagnose etwas anderes anzeigen, als die Sim einträgt.
    func testUpliftDecayRateBracketsTheIntegratedAmount() {
        var c = cfg(n: 48)
        c.hydraulicEnabled = false
        let t = Terrain(config: c, seed: 4242)
        let tau = c.upliftDecayYears
        for span in [100.0, 10_000.0, 40_000.0] {
            let rateStart = t.upliftDecayRatePer100y()
            let mean = t.upliftDecayAmount(dt: span) / span * 100
            let rateEnd = c.upliftDecayFloorPer100y
                + (c.upliftDecayStartPer100y - c.upliftDecayFloorPer100y)
                * exp(-(t.years + span) / tau)
            XCTAssertLessThan(mean, rateStart, "Mittel über \(span) J. über der Startrate")
            XCTAssertGreaterThan(mean, rateEnd, "Mittel über \(span) J. unter der Endrate")
            t.step(dtYears: span)
        }
    }

    // MARK: - step(dtYears:)

    /// Regression: Nicht-positive oder nicht-endliche Zeitschritte (`dtYears <= 0`,
    /// `NaN`, `±infinity`) müssen defensiv abgefangen werden (No-op), statt
    /// die Simulationszeit zu verstellen, Berechnungen mit NaN zu vergiften
    /// oder in Integer-Konvertierungen (waveSchedule/hillslopeDiffusion) zu trappen.
    func testStepWithNonPositiveOrNonFiniteDtIsNoOp() {
        let t = Terrain(config: cfg(n: 16), seed: 1337)
        let stateBefore = t.fingerprint()
        let yearsBefore = t.years

        for badDt in [0.0, -0.0, -1.0, -500.0, Double.nan, Double.infinity, -Double.infinity] {
            t.step(dtYears: badDt)
            XCTAssertEqual(t.years, yearsBefore, "dt = \(badDt) darf die Simulationszeit nicht verändern")
            XCTAssertEqual(t.fingerprint(), stateBefore, "dt = \(badDt) muss strikter No-op sein")
        }
    }

    // MARK: - Hydraulic.erode

    /// Regression: Nicht-endliche Werte (`NaN`, `±infinity`) bei Skalaren (`floor`,
    /// `seaLevel`) oder Parametern (`HydraulicParams`) verwerfen die Charge als No-op.
    /// Nicht-endliche Werte im Höhenfeld/Gradienten brechen einzelne Tropfenschritte
    /// defensiv ab, statt in der Schrittprüfung oder Double-zu-Int-Konvertierungen
    /// (`Int(npx)`) zu trappen oder auf benachbarte Zellen zu streuen.
    func testDropletErodeHandlesNonFiniteValuesSafely() {
        let c = cfg(n: 16)
        let t = Terrain(config: c, seed: 1337)
        let h = t.h, rock = t.rock, sed = t.sed
        var trk = [Double](repeating: 0, count: c.count)

        // 1. Nicht-endliches floor bricht sofort ab (No-op).
        for badFloor in [Double.nan, .infinity, -.infinity] {
            var hCopy = h, rockCopy = rock, sedCopy = sed
            Hydraulic.erode(h: &hCopy, rock: &rockCopy, sed: &sedCopy, n: c.n, count: 50, seed: 7,
                            floor: badFloor, p: c.hydraulic, track: &trk)
            XCTAssertEqual(hCopy, h, "Nicht-endlicher floor darf das Terrain nicht verändern")
        }

        // 2. Nicht-endliches seaLevel bricht sofort ab (No-op).
        for badSea in [Double.nan, .infinity, -.infinity] {
            var hCopy = h, rockCopy = rock, sedCopy = sed
            Hydraulic.erode(h: &hCopy, rock: &rockCopy, sed: &sedCopy, n: c.n, count: 50, seed: 7,
                            floor: c.floor, p: c.hydraulic, seaLevel: badSea, track: &trk)
            XCTAssertEqual(hCopy, h, "Nicht-endliches seaLevel darf das Terrain nicht verändern")
        }

        // 3. NaN im Höhenfeld führt nicht zum Absturz bei Richtungsnormierung oder Int-Casts und streut nicht.
        let nanIdx = c.n / 2 * c.n + c.n / 2
        var hWithNaN = h
        hWithNaN[nanIdx] = .nan
        var rockNaN = rock, sedNaN = sed
        Hydraulic.erode(h: &hWithNaN, rock: &rockNaN, sed: &sedNaN, n: c.n, count: 100, seed: 7,
                        floor: c.floor, p: c.hydraulic, track: &trk)
        XCTAssertFalse(hWithNaN.enumerated().contains { $0.offset != nanIdx && !$0.element.isFinite },
                       "NaN im Höhenfeld darf nicht auf benachbarte Zellen streuen")
        XCTAssertTrue(rockNaN.allSatisfy(\.isFinite), "Rock-Feld muss endlich bleiben")
        XCTAssertTrue(sedNaN.allSatisfy(\.isFinite), "Sediment-Feld muss endlich bleiben")

        // 4. Nicht-endliche Parameter (z. B. inertia = NaN, depositRate = NaN) verwerfen die Charge als No-op.
        var pBad = c.hydraulic
        pBad.inertia = .nan
        var hInertia = h, rockInertia = rock, sedInertia = sed
        Hydraulic.erode(h: &hInertia, rock: &rockInertia, sed: &sedInertia, n: c.n, count: 50, seed: 7,
                        floor: c.floor, p: pBad, track: &trk)
        XCTAssertEqual(hInertia, h, "Nicht-endliche Parameter dürfen das Höhenfeld nicht verändern")
        XCTAssertEqual(rockInertia, rock, "Nicht-endliche Parameter dürfen das Gesteinsfeld nicht verändern")
        XCTAssertEqual(sedInertia, sed, "Nicht-endliche Parameter dürfen das Sedimentfeld nicht verändern")

        var pDeposit = c.hydraulic
        pDeposit.depositRate = .nan
        var hDeposit = h, rockDeposit = rock, sedDeposit = sed
        Hydraulic.erode(h: &hDeposit, rock: &rockDeposit, sed: &sedDeposit, n: c.n, count: 50, seed: 7,
                        floor: c.floor, p: pDeposit, track: &trk)
        XCTAssertEqual(hDeposit, h, "Nicht-endlicher depositRate darf das Höhenfeld nicht verändern")
        XCTAssertEqual(rockDeposit, rock, "Nicht-endlicher depositRate darf das Gesteinsfeld nicht verändern")
        XCTAssertEqual(sedDeposit, sed, "Nicht-endlicher depositRate darf das Sedimentfeld nicht verändern")
    }

    // MARK: - recomputeFlowAfterEdit()

    /// Der Nach-Strich-Auffrischer ist die feste Aufruf-Reihenfolge, die bis
    /// Issue #93 in der GDExtension stand. Sie gehört hierher, weil sie
    /// ausschließlich `Terrain`-Pässe taktet — und weil nur hier prüfbar ist,
    /// dass sie GENAU diese Reihenfolge fährt: das Ergebnis muss bit-gleich zu
    /// den vier Aufrufen von Hand sein (Fingerabdruck über das ganze
    /// Zustands-Inventar, s. `Terrain.fingerprint`).
    func testRecomputeFlowAfterEditMatchesTheHandWrittenSequence() {
        let c = cfg()
        let auto = Terrain(config: c, seed: 1337)
        let byHand = Terrain(config: c, seed: 1337)
        for t in [auto, byHand] {
            t.step(dtYears: 500)
            t.sculpt(gx: 48, gz: 48, radiusWorld: 12, dir: 1, strength: 20)
        }
        XCTAssertEqual(auto.fingerprint(), byHand.fingerprint(),
                       "Vorbedingung: beide Welten stehen gleich")

        auto.recomputeFlowAfterEdit()
        byHand.computeFlow()
        byHand.snapWaterLevel()
        byHand.updateClimate(dt: 0)
        byHand.updateHeightBands()

        XCTAssertEqual(auto.fingerprint(), byHand.fingerprint(),
                       "recomputeFlowAfterEdit fährt eine andere Reihenfolge als "
                       + "die vier Pässe, die es bündelt")
    }

    /// Und die Zusicherungen einzeln, damit ein Fehlschlag sagt, WELCHER Pass
    /// fehlt: Entwässerung neu, Seespiegel gesnappt, Höhenbänder nachgezogen —
    /// aber Sim-Zeit und Schneebilanz unangetastet (der Strich ist kein
    /// Zeitschritt, `dt = 0` lässt die Bilanz exakt stehen).
    func testRecomputeFlowAfterEditLeavesTimeAndSnowBalanceAlone() {
        let t = Terrain(config: cfg(), seed: 1337)
        t.step(dtYears: 500)
        let snowBefore = t.snow
        let yearsBefore = t.years
        // Ein Strich, der Entwässerung und Höhenverteilung sichtbar verstellt.
        t.sculpt(gx: 48, gz: 48, radiusWorld: 14, dir: 1, strength: 30)
        let areaBefore = t.area
        let bandsBefore = t.heightBands

        t.recomputeFlowAfterEdit()

        XCTAssertNotEqual(t.area, areaBefore, "Entwässerung nicht neu berechnet")
        XCTAssertEqual(t.waterLevel, t.hf, "Seespiegel nicht auf den Strich gesnappt")
        XCTAssertNotEqual(t.heightBands.rockStart, bandsBefore.rockStart,
                          "Höhenbänder nicht nachgezogen")
        XCTAssertEqual(t.years, yearsBefore, "Ein Strich ist kein Zeitschritt")
        XCTAssertEqual(t.snow, snowBefore, "Schneebilanz hängt am Pinsel")
    }

    // MARK: - generate(seed:settleYears:)

    /// Einlauf der Generierung (PR #106): `settleYears` > 0 lässt echte
    /// Sim-Physik laufen und stellt die Uhr auf Jahr 0 zurück — die Welt ist
    /// eingelaufen (Kerben/Nadeln des rohen Reliefs entschärft), aber „neu".
    /// Default 0 bleibt bit-identisch zum Stand ohne den Parameter.
    func testGenerateSettleRunsRealPhysicsAndResetsTheClock() {
        let c = cfg()
        let raw = Terrain(config: c, seed: 1337)
        let settled = Terrain(config: c, seed: 1337, settleYears: 200)
        let settledAgain = Terrain(config: c, seed: 1337, settleYears: 200)

        XCTAssertEqual(settled.years, 0, "Der Einlauf ist älter als das Spieljahr 0")
        XCTAssertNotEqual(settled.h, raw.h, "200 Jahre Einlauf verändern die Welt")
        XCTAssertEqual(settled.h, settledAgain.h, "Einlauf ist deterministisch je Seed")
        XCTAssertEqual(settled.waterLevel, settled.hf,
                       "Startzustands-Doktrin gilt auch nach dem Einlauf")

        let explicitZero = Terrain(config: c, seed: 1337, settleYears: 0)
        XCTAssertEqual(explicitZero.h, raw.h, "settleYears 0 == bisheriges Verhalten")
    }

    // Die Pinsel-Helfer (`brushCells`, `roughness`, `assertUntouchedOutside`)
    // liegen seit #79 geteilt in `BrushTestSupport.swift` — `ToolContractTests`
    // braucht dieselbe Kreisgeometrie.
}
