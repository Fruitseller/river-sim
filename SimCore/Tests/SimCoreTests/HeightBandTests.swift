import XCTest
@testable import SimCore

/// Wächter für die perzentil-gekoppelten Höhenbänder (Issue #4): Schnee-,
/// Hochfels- und Vegetationsgrenze folgen der AKTUELLEN Landhöhenverteilung,
/// statt als absolute Werte aus dem erreichbaren Höhenband herauszualtern.
///
/// Gemessen wird auf Produktions-Defaults (nur `n` gesenkt, wo die Laufzeit es
/// verlangt); eine große Auflösung (n=832) läuft in
/// `testSnowZoneFollowsTheClimateNotAFixedLandFraction`. Rohdaten:
/// `docs/height-band-measurements.md`.
///
/// **Stand Issue #33:** der SCHNEE ist kein Perzentil mehr — seine Grenze wird
/// aus dem Schneefeld (Massenbilanz aus Temperatur und Niederschlag)
/// zurückgerechnet. Die Wächter hier sind entsprechend umgeschrieben: sie prüfen
/// jetzt, dass die Schneegrenze dem KLIMA folgt und NICHT der Höhenverteilung,
/// während Vegetation/Fels/Nadelband unverändert perzentil-gekoppelt bleiben.
/// Messreihen dazu: `docs/climate-snow-measurements.md`.
final class HeightBandTests: XCTestCase {

    /// Anteil der Landzellen mit Schnee-Anteil > 0 bzw. voll weiß.
    private func snowFractions(_ t: Terrain) -> (ramp: Double, full: Double) {
        let b = t.heightBands
        var land = 0, ramp = 0, full = 0
        for v in t.h where v > t.cfg.sea {
            land += 1
            let s = b.snowAmount(v)
            if s > 0 { ramp += 1 }
            if s >= 1 { full += 1 }
        }
        guard land > 0 else { return (0, 0) }
        return (Double(ramp) / Double(land), Double(full) / Double(land))
    }

    /// **Abnahmekriterium 3 von Issue #33 — bewusst umgeschriebener Wächter.**
    ///
    /// Bis #33 hieß die Zusicherung hier: „die Schneezone ist nie leer und bleibt
    /// in einem engen FLÄCHENBAND" (Rampe/voll gemessen 0.0151/0.0015 bei Jahr 0
    /// und 0.0149/0.0015 nach 30k — per Konstruktion konstant, weil
    /// `bandSnowPercentile` einen Flächenanteil festschreibt). Genau das ist
    /// jetzt FALSCH: die Schneegrenze kommt aus der Massenbilanz, also aus einer
    /// Temperatur — und eine Temperatur ist eine HÖHE, keine Fläche. Die
    /// umgekehrte Zusicherung ist die richtige:
    ///
    /// 1. `snowStart` bleibt über den Lauf praktisch KONSTANT (klima-gepinnt),
    /// 2. der Flächenanteil SCHRUMPFT dafür, während die Insel abgetragen wird.
    ///
    /// Gemessen (n=832, Seed 1337, Produktionspfad; Rampe = Landanteil mit
    /// Schnee-Anteil > 0, Rohdaten `docs/climate-snow-measurements.md` §3):
    ///   Jahr 0  Rampe 0.0139  snowStart 0.5721  maxH 0.7457  T(Gipfel) −4.49 °C
    ///   10k     0.0115        0.5716            0.6726       −2.59 °C
    ///   30k     0.0090        0.5716            0.6359       −1.63 °C
    /// Die 0-°C-Isotherme liegt rechnerisch bei `sea + T₀/Γ` = 0.5730 — genau
    /// dort, wo `snowStart` steht.
    func testSnowZoneFollowsTheClimateNotAFixedLandFraction() {
        var c = SimConfig(); c.n = 832; c.world = calibrationWorld
        // Ohne Lawinen-Abgang: mit ihm bleiben die Gipfel über der Firn-Grenze
        // stehen (Maximum nach 30k Jahren 0.726 statt unter 0.70), die
        // Vorbedingung „Insel trägt ab" und die Schranke unten sind an den
        // Stand davor gemessen (`TestCalibration`).
        c.pinIceBeforeAvalanche()
        let t = Terrain(config: c, seed: 1337)
        let atGen = snowFractions(t)
        let startGen = t.heightBands.snowStart
        XCTAssertGreaterThan(atGen.ramp, 0, "Schneezone bei der Generierung leer")
        while t.years < 30_000 { t.step(dtYears: 500) }
        let at30k = snowFractions(t)
        let start30k = t.heightBands.snowStart
        print(String(format: "[#33] n=832 Rampe %.4f → %.4f · snowStart %.4f → %.4f "
                     + "· maxH %.4f", atGen.ramp, at30k.ramp, startGen, start30k,
                     t.maxHeight()))

        // 1) Die Grenze ist eine Temperatur, also eine Höhe: sie darf über 30k
        //    Jahre praktisch nicht wandern (die Rest-Bewegung ist die
        //    Histogramm-Quantisierung von 0.000488 plus die Luv/Lee-Streuung der
        //    Akkumulation). Die Schranke ist bewusst eng — vor #33 fiel
        //    `snowStart` im selben Lauf um über 0.01.
        XCTAssertEqual(start30k, startGen, accuracy: 0.005,
            "Schneegrenze ist nicht klima-gepinnt (\(startGen) → \(start30k))")
        let isotherm = c.sea + c.climateSeaLevelTemp / c.climateLapseRate
        XCTAssertEqual(startGen, isotherm, accuracy: 0.02,
            "Schneegrenze liegt nicht auf der 0-°C-Isotherme (\(startGen) gegen \(isotherm))")

        // 2) Dafür schrumpft die FLÄCHE, während die Gipfel abgetragen werden —
        //    das ist die Ablösung des fixen Landanteils.
        XCTAssertLessThan(t.maxHeight(), 0.70, "Vorbedingung: Insel trägt nicht ab")
        // Schranke 0.90 (vorher 0.85): gemessen 0.864 (0.0610 → 0.0527). Seit der
        // Entkopplung der Eis-Firn-Grenze (#174, `iceFirnTemp`) schleift das Eis
        // den Gipfel nicht mehr so früh unter die Isotherme, die Fläche schrumpft
        // dadurch etwas weniger — kein fester Landanteil (der wäre 1.0).
        XCTAssertLessThan(at30k.ramp, atGen.ramp * 0.90,
            "Schneefläche folgt der abtragenden Insel nicht (\(atGen.ramp) → \(at30k.ramp))")
        // …und verschwindet dabei nicht: die Gipfel bleiben über der Isotherme.
        XCTAssertGreaterThan(at30k.ramp, 0.002,
            "Schneezone nach 30k Jahren praktisch leer: \(at30k.ramp)")
    }

    /// Die PERZENTIL-Bänder ziehen mit: sinkt das Terrain über einen langen Lauf,
    /// sinkt die Vegetationsgrenze mit — genau das, was absolute Schwellen nicht
    /// können. Nachgemessen (n=160, Seed 1337, 60k Jahre, Stand #33):
    /// vegFull 0.4945 → 0.4378, während maxH von 0.6864 auf 0.5762 fällt. (Die
    /// Trajektorie in docs/height-band-measurements.md stammt aus der #4-Zeit
    /// und liegt bei 0.4383 / 0.5807 — die Differenz ist die Physik-Entwicklung
    /// seit #11/#12/#13.)
    ///
    /// **Der Schnee macht das seit Issue #33 bewusst NICHT mit** und ist deshalb
    /// die Gegenprobe im selben Test: seine Grenze ist eine Temperatur und bleibt
    /// stehen, wo sie ist — die Zone dünnt stattdessen aus. Vor #33 wanderte
    /// `snowStart` hier von 0.5658 auf 0.5072 mit, weil sie ein Perzentil war;
    /// jetzt gemessen 0.5702 → 0.5687.
    func testBandsFollowFlatteningTerrain() {
        var c = SimConfig(); c.n = 160; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let b0 = t.heightBands
        let max0 = t.maxHeight()
        while t.years < 60_000 { t.step(dtYears: 500) }
        let b1 = t.heightBands
        print(String(format: "[#33] n=160 60k: vegFull %.4f → %.4f · snowStart %.4f → %.4f "
                     + "· maxH %.4f → %.4f", b0.vegFull, b1.vegFull,
                     b0.snowStart, b1.snowStart, max0, t.maxHeight()))
        XCTAssertLessThan(t.maxHeight(), max0, "Vorbedingung: Terrain flacht ab")
        XCTAssertLessThan(b1.vegFull, b0.vegFull,
            "Vegetationsgrenze folgt nicht (\(b0.vegFull) → \(b1.vegFull))")
        // Gegenprobe: die Klima-Grenze wandert nicht mit. Entweder sie steht
        // (Gipfel noch über der Isotherme) oder die Zone ist leer und das Band
        // liegt sauber ÜBER dem Land — beides ist „folgt dem Klima, nicht der
        // Verteilung", und beides schließt ein Mitwandern nach unten aus.
        XCTAssertGreaterThanOrEqual(b1.snowStart, b0.snowStart - 0.005,
            "Schneegrenze wandert mit dem Terrain statt mit dem Klima "
            + "(\(b0.snowStart) → \(b1.snowStart))")
    }

    /// Ordnung und Wohlgeformtheit der Bänder: monoton und mit echter Rampenbreite
    /// (sonst harte Farbkante statt Verlauf).
    func testBandsAreWellOrdered() {
        var c = SimConfig(); c.n = 160; c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let b = t.heightBands
        XCTAssertLessThan(b.coniferLow, b.coniferHigh)
        XCTAssertLessThan(b.vegFull, b.vegNone)
        XCTAssertLessThan(b.rockStart, b.rockFull)
        XCTAssertLessThan(b.snowStart, b.snowFull)
        XCTAssertGreaterThanOrEqual(b.vegNone - b.vegFull, c.bandMinRampWidth)
        XCTAssertGreaterThanOrEqual(b.snowFull - b.snowStart, c.bandMinRampWidth)
        // Schnee liegt über dem Beginn der Fels-Graurampe (Fels → Firn → Schnee).
        XCTAssertGreaterThan(b.snowStart, b.rockStart)
        // Ausgewertete Rampen: unten 0, oben 1.
        XCTAssertEqual(b.snowAmount(b.snowStart), 0)
        XCTAssertEqual(b.snowAmount(b.snowFull), 1, accuracy: 1e-12)
        XCTAssertEqual(b.vegetationAltitudeFactor(b.vegFull), 1)
        XCTAssertEqual(b.vegetationAltitudeFactor(b.vegNone), 0, accuracy: 1e-12)
    }

    /// Entartete Eingaben dürfen keine Sprungfunktion und keine NaN erzeugen:
    /// ohne auswertbares Land greift der Rückfall, ein spiegelglattes Plateau
    /// bekommt Mindest-Rampenbreiten.
    func testDegenerateFields() {
        var c = SimConfig(); c.n = 64; c.world = calibrationWorld
        let flooded = HeightBands.fromLandHeights([Double](repeating: c.sea - 0.1, count: 100), cfg: c)
        XCTAssertEqual(flooded, HeightBands.legacyAbsolute)
        let plateau = HeightBands.fromLandHeights([Double](repeating: c.sea + 0.3, count: 1000), cfg: c)
        XCTAssertGreaterThanOrEqual(plateau.snowFull - plateau.snowStart, c.bandMinRampWidth)
        XCTAssertGreaterThanOrEqual(plateau.vegNone - plateau.vegFull, c.bandMinRampWidth)
        XCTAssertTrue(plateau.snowAmount(c.sea + 0.3).isFinite)
        XCTAssertTrue(plateau.vegetationAltitudeFactor(c.sea + 0.3).isFinite)
    }

    /// **Schneefreies Klima** (Issue #33): ein Landanteil von 0 ist ein gültiger
    /// Zustand — warme Welt oder flach erodierte Insel. Das Band muss dann
    /// vollständig ÜBER dem Land liegen, sonst wären ausgerechnet die Gipfel
    /// weiß, obwohl das Klima keinen Schnee trägt.
    func testEmptySnowFieldPutsTheBandAboveTheLand() {
        var c = SimConfig(); c.n = 64; c.world = calibrationWorld
        var heights = [Double](repeating: c.sea - 0.1, count: 4000)
        for k in 0..<2000 { heights[k] = c.sea + 0.1 + Double(k) * 0.0002 } // bis 0.65
        let maxLand = heights.max()!
        let bands = HeightBands.fromLandHeights(heights, cfg: c, snowFractions: (0, 0))
        XCTAssertGreaterThan(bands.snowStart, maxLand,
            "leeres Schneefeld: Band liegt im Land (snowStart \(bands.snowStart) ≤ \(maxLand))")
        XCTAssertGreaterThanOrEqual(bands.snowFull - bands.snowStart, c.bandMinRampWidth)
        for v in heights where v > c.sea {
            XCTAssertEqual(bands.snowAmount(v), 0, "Land trägt Schnee ohne Schneefeld")
        }

        // Gegenprobe: mit Schnee schneidet das Band genau den gemessenen Anteil ab.
        let snowy = HeightBands.fromLandHeights(heights, cfg: c, snowFractions: (0.10, 0.02))
        let above = heights.filter { $0 > snowy.snowStart }.count
        let land = heights.filter { $0 > c.sea }.count
        XCTAssertEqual(Double(above) / Double(land), 0.10, accuracy: 0.01,
                       "Band schneidet nicht den gemessenen Landanteil ab")
    }

    /// Relief-Halbseiten eines Felds mit bekannter Verteilung: Landhöhen
    /// `sea + u²` mit gleichverteiltem `u` haben p05 = 0,0025, Median = 0,25 und
    /// p95 = 0,9025 über dem Meer. Hochseite also 0,6525, Talseite 0,2475, bis auf
    /// die Bin-Breite 0,0005. Meereszellen zählen nicht mit.
    func testReliefHalvesOfAKnownDistribution() {
        let sea = SimConfig().sea, land = 10_000
        var heights = (0..<land).map { i -> Double in
            let u = (Double(i) + 0.5) / Double(land)
            return sea + u * u
        }
        heights += [Double](repeating: sea - 0.1, count: 5000)
        let relief = Terrain.landHeightQuantiles(heights: heights, sea: sea)
        XCTAssertEqual(relief.high, 0.6525, accuracy: 0.001, "Hochseite p95 − Median")
        XCTAssertEqual(relief.low, 0.2475, accuracy: 0.001, "Talseite Median − p05")
        XCTAssertEqual(Terrain.landReliefRobust(heights: heights, sea: sea), 0.6525, accuracy: 0.001,
                       "das Servo-Signal ist die Hochseite")
    }

    /// Ungültige oder nicht-endliche Höhenwerte (NaN, ±inf) dürfen nicht zu
    /// fehlerhafter Voll-Bedeckung (1.0 für Schnee/Fels) oder unbeschränktem
    /// Vegetationsfaktor führen.
    func testHeightBandEvaluationWithNonFiniteHeights() {
        let b = HeightBands.legacyAbsolute

        // Endliche Grenzwerte: Identität an den Rampen-Enden
        XCTAssertEqual(b.rockAmount(b.rockStart), 0)
        XCTAssertEqual(b.rockAmount(b.rockFull), 1)
        XCTAssertEqual(b.snowAmount(b.snowStart), 0)
        XCTAssertEqual(b.snowAmount(b.snowFull), 1)
        XCTAssertEqual(b.vegetationAltitudeFactor(b.vegFull), 1)
        XCTAssertEqual(b.vegetationAltitudeFactor(b.vegNone), 0, accuracy: 1e-12)

        // NaN-Sicherheit: Konstante zuerst in min(1, max(0, ...)) faltet NaN auf 0
        XCTAssertEqual(b.rockAmount(Double.nan), 0, "NaN-Höhe darf keinen Fels ausweisen")
        XCTAssertEqual(b.snowAmount(Double.nan), 0, "NaN-Höhe darf keinen Schnee ausweisen")
        XCTAssertEqual(b.vegetationAltitudeFactor(Double.nan), 0, "NaN-Höhe darf keine Vegetation tragen")
        XCTAssertEqual(b.coniferShare(Double.nan), 0.1, "NaN-Höhe muss auf die Untergrenze fallen")

        // Unendlichkeiten
        XCTAssertEqual(b.rockAmount(Double.infinity), 1)
        XCTAssertEqual(b.rockAmount(-Double.infinity), 0)
        XCTAssertEqual(b.snowAmount(Double.infinity), 1)
        XCTAssertEqual(b.snowAmount(-Double.infinity), 0)
        XCTAssertEqual(b.vegetationAltitudeFactor(Double.infinity), 0)
        XCTAssertEqual(b.vegetationAltitudeFactor(-Double.infinity), 1)
        XCTAssertEqual(b.coniferShare(Double.infinity), 0.9)
        XCTAssertEqual(b.coniferShare(-Double.infinity), 0.1)
    }

    /// Der parallele Zählpass (16 Blöcke ab 65.536 Zellen) liefert exakt die
    /// Quantile der seriellen Zählung (Review #307). Zellzahl nicht durch 16
    /// teilbar; dicht: Meer, NaN, ±inf und Werte ≥ sea + span gemischt;
    /// dünn: Land nur an den Blockgrenzen, damit jede doppelt oder gar nicht
    /// gezählte Grenzzelle ein Quantil verschiebt.
    func testParallelLandHeightQuantilesMatchSerialCount() {
        let sea = 0.2, cnt = 100_003, blocks = 16
        let probs = [0.0, 0.05, 0.25, 0.5, 0.75, 0.95, 1.0]
        func serial(_ heights: [Double]) -> [Double]? {
            let bins = 4096, span = 2.0, top = sea + span
            var hist = [Int](repeating: 0, count: bins)
            var total = 0
            for v in heights where v > sea && v.isFinite {
                hist[v >= top ? bins - 1 : min(bins - 1, max(0, Int((v - sea) / span * Double(bins))))] += 1
                total += 1
            }
            guard total >= 20 else { return nil }
            var out = [Double](repeating: sea + span, count: probs.count)
            var cum = 0, next = 0
            for b in 0..<bins {
                cum += hist[b]
                while next < probs.count, cum > Int((Double(total - 1) * probs[next]).rounded()) {
                    out[next] = sea + (Double(b) + 0.5) * span / Double(bins)
                    next += 1
                }
                if next == probs.count { break }
            }
            return out
        }
        var rng: UInt64 = 0x9E37_79B9_7F4A_7C15
        func next() -> Double {
            rng = rng &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double(rng >> 11) / Double(1 << 53)
        }
        var dense = [Double](repeating: 0, count: cnt)
        for k in 0..<cnt {
            let r = next()
            switch k % 97 {
            case 0: dense[k] = .nan
            case 1: dense[k] = .infinity
            case 2: dense[k] = -.infinity
            case 3: dense[k] = sea + 2.0 + 10 * r
            default: dense[k] = sea - 0.5 + 3.0 * r
            }
        }
        XCTAssertNotNil(serial(dense))
        XCTAssertEqual(Terrain.landHeightQuantiles(heights: dense, sea: sea, probs: probs), serial(dense))

        var sparse = [Double](repeating: 0.0, count: cnt)
        var land = 0
        for c in 0...blocks {
            for k in [cnt * c / blocks - 1, cnt * c / blocks] where k >= 0 && k < cnt {
                sparse[k] = sea + 0.01 + 0.05 * Double(land)
                land += 1
            }
        }
        XCTAssertGreaterThanOrEqual(land, 20)
        XCTAssertNotNil(serial(sparse))
        XCTAssertEqual(Terrain.landHeightQuantiles(heights: sparse, sea: sea, probs: probs), serial(sparse))
    }

    /// Nicht-endliche (NaN, ±inf) oder extrem große Höhenwerte dürfen bei der
    /// Quantilberechnung weder zu Speicherzugriffsfehlern noch zu fatalen
    /// Int-Konvertierungsabbrüchen führen.
    func testLandHeightQuantilesHandlesNonFiniteAndExtremeHeights() {
        let sea = 0.2
        var heights = [Double](repeating: 0.1, count: 50) // Meer
        for i in 0..<30 {
            heights.append(sea + 0.05 + Double(i) * 0.02) // Land (30 Zellen > sea)
        }

        // Reguläre Quantile
        let baseline = Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: [0.5, 0.95])
        XCTAssertNotNil(baseline)

        // Nicht-endliche Werte hinzufügen
        var noisy = heights
        noisy.append(Double.nan)
        noisy.append(Double.infinity)
        noisy.append(-Double.infinity)

        let quantilesNoisy = Terrain.landHeightQuantiles(heights: noisy, sea: sea, probs: [0.5, 0.95])
        XCTAssertEqual(quantilesNoisy, baseline,
                       "Nicht-endliche Werte müssen ignoriert werden und dürfen das Quantil nicht verzerren")

        // Extrem große endliche Werte (>= sea + span und jenseits normaler Int-Bereiche)
        var extreme = heights
        extreme.append(100.0) // weit über sea + 2.0 (span)
        extreme.append(1e12)
        extreme.append(1e300)
        let quantilesExtreme = Terrain.landHeightQuantiles(heights: extreme, sea: sea, probs: [0.5, 0.95])
        XCTAssertNotNil(quantilesExtreme, "Extreme Werte dürfen nicht zum Int-Trap führen")

        // Ungültige Parameter (nicht-endlicher Meeresspiegel oder ungültige Wahrscheinlichkeiten)
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: Double.nan, probs: [0.5]))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: Double.infinity, probs: [0.5]))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: []))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: [Double.nan]))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: [-0.1]))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: [1.5]))
        XCTAssertNil(Terrain.landHeightQuantiles(heights: heights, sea: sea, probs: [0.8, 0.2]),
                     "Nicht-aufsteigende Wahrscheinlichkeiten müssen abgelehnt werden")
    }

    /// landRelief ignoriert nicht-endliche Werte und liefert auf leeren Terrains defensiv 0.
    func testLandReliefHandlesNonFiniteHeightsAndEmptyTerrain() {
        var c = SimConfig()
        c.n = 16
        c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let reliefBefore = t.landRelief()
        XCTAssertGreaterThan(reliefBefore, 0)

        // Nicht-endliche Werte einstreuen. setBedForTests erlaubt in h ausschließlich
        // NaN ($0.isNaN), da ±inf die Konsistenz-Precondition `abs(h - (rock + sed)) < 1e-12`
        // verletzen würde. landRelief ignoriert NaN (Guard h[k].isFinite) ebenso wie ±inf.
        var h = t.h
        h[0] = Double.nan
        h[1] = Double.nan
        h[2] = Double.nan
        t.setBedForTests(h: h, sed: t.sed, rock: t.rock, underIce: t.underIce)

        let reliefAfter = t.landRelief()
        XCTAssertTrue(reliefAfter.isFinite, "landRelief muss endlich bleiben")
        XCTAssertGreaterThan(reliefAfter, 0)

        var emptyConfig = renderConfig(n: 0)
        emptyConfig.world = 0 // Negative cellSize bei n = 0 (world / (n - 1)) vermeiden
        let empty = Terrain(allocating: emptyConfig, seed: 1337)
        XCTAssertEqual(empty.landRelief(), 0, "Leeres Terrain muss Relief 0 liefern")

        // Differenzüberlauf bei extremen, endlichen Werten (hi - lo > greatestFiniteMagnitude)
        var extremeConfig = SimConfig()
        extremeConfig.n = 16
        extremeConfig.world = calibrationWorld
        extremeConfig.sea = -1.5e308
        let tExtreme = Terrain(allocating: extremeConfig, seed: 1337)
        var hExt = [Double](repeating: 0, count: extremeConfig.count)
        var rockExt = [Double](repeating: 0, count: extremeConfig.count)
        let sedExt = [Double](repeating: 0, count: extremeConfig.count)
        hExt[0] = 1e308
        rockExt[0] = 1e308
        hExt[1] = -1e308
        rockExt[1] = -1e308
        tExtreme.setBedForTests(h: hExt, sed: sedExt, rock: rockExt, underIce: [])
        let reliefExtreme = tExtreme.landRelief()
        XCTAssertTrue(reliefExtreme.isFinite, "landRelief muss auch bei Differenzüberlauf endlich bleiben")
        XCTAssertEqual(reliefExtreme, Double.greatestFiniteMagnitude)
    }

    /// ridgeCurvature, totalOutletArea, landCellCount und receiverAgreement ignorieren nicht-endliche Werte
    /// und liefern auf leeren/kleinen Terrains oder bei ungültigen Parametern/Mismatches defensiv 0 bzw. 1.
    func testDiagnosticMetricsHandleNonFiniteValuesAndEmptyTerrain() {
        var c = SimConfig()
        c.n = 16
        c.world = calibrationWorld
        let t = Terrain(config: c, seed: 1337)
        let curvBefore = t.ridgeCurvature()
        XCTAssertTrue(curvBefore.isFinite)

        // Nicht-endliche Werte in h einstreuen (NaN und ±inf via restore).
        // NaN auf Index 20 (j=1, i=4): die Vorläuferzellen 17–19 (j=1) lesen
        // dabei h[1] (+inf) und h[2] (−inf) als obere Nachbarn, BEVOR der
        // Zentrums-Guard an Zelle 20 das NaN verwirft — Zentrums- UND
        // Nachbar-Guard sind je echt getroffen. NaN auf 17 würde die
        // ±inf-Nachbarn kurzzuschließen (Zelle verlässt die Schleife im
        // Zentrums-Guard, bevor Nachbarn gelesen werden); Randzellen (Index
        // 0–15 und letzte Reihe) besucht die Schleife nie.
        var state = t.state
        state.h[20] = Double.nan
        state.h[1] = Double.infinity
        state.h[2] = -Double.infinity
        t.restore(state)

        let curvAfter = t.ridgeCurvature()
        XCTAssertTrue(curvAfter.isFinite, "ridgeCurvature muss trotz nicht-endlicher Höhen endlich bleiben")

        // Ungültige Parameter für ridgeCurvature
        XCTAssertEqual(t.ridgeCurvature(maxAreaCells: 0), 0)
        XCTAssertEqual(t.ridgeCurvature(maxAreaCells: -1), 0)
        XCTAssertEqual(t.ridgeCurvature(maxAreaCells: Double.nan), 0)

        // Leeres Terrain (n = 0)
        var emptyConfig = renderConfig(n: 0)
        emptyConfig.world = 0
        let empty = Terrain(allocating: emptyConfig, seed: 1337)
        XCTAssertEqual(empty.ridgeCurvature(), 0, "Leeres Terrain muss ridgeCurvature 0 liefern")
        XCTAssertEqual(empty.totalOutletArea(), 0, "Leeres Terrain muss totalOutletArea 0 liefern")
        XCTAssertEqual(empty.landCellCount(), 0, "Leeres Terrain muss landCellCount 0 liefern")
        XCTAssertEqual(empty.receiverAgreement(with: []), 1, "Leeres Terrain muss receiverAgreement 1 liefern")

        // Kleine Terrains (n = 1 und n = 2) dürfen nicht mit Range-Traps abbrechen
        var c1 = renderConfig(n: 1)
        c1.world = 0
        let t1 = Terrain(allocating: c1, seed: 1337)
        XCTAssertEqual(t1.ridgeCurvature(), 0, "Terrain mit n = 1 darf nicht trappen")

        var c2 = renderConfig(n: 2)
        c2.world = 0
        let t2 = Terrain(allocating: c2, seed: 1337)
        XCTAssertEqual(t2.ridgeCurvature(), 0, "Terrain mit n = 2 darf nicht trappen")

        // Puffer-Mismatch in totalOutletArea, landCellCount und receiverAgreement
        var mismatchState = t.state
        mismatchState.receiver = [1, 2]
        mismatchState.hf = [1.0]
        let tMismatch = Terrain(allocating: c, seed: 1337)
        tMismatch.restore(mismatchState)
        XCTAssertEqual(tMismatch.totalOutletArea(), 0, "Mismatch in receiver/area muss 0 liefern")
        XCTAssertEqual(tMismatch.landCellCount(), 0, "Mismatch in hf muss 0 liefern")
        XCTAssertEqual(tMismatch.receiverAgreement(with: [1, 2, 3]), 1, "Mismatch in receiverAgreement muss 1 liefern")
    }
}

