import XCTest

@testable import SimCore

/// Quereinschnitt der Flussbetten (Issue #108).
///
/// Der Nutzer meldete: auf gealterten Welten liegt das Wasser ohne sichtbaren
/// Taleinschnitt auf dem Hang — der Boden hat keine Rinne, wo der Fluss läuft.
/// Die Kennzahl dazu ist eine Sim-Aussage, keine Render-Aussage.
///
/// KENNZAHL: mittlerer Quereinschnitt = Mittel der Höhen ±2..3 Zellen SENKRECHT
/// zur D8-Fließrichtung minus der Zellhöhe, über alle Landzellen mit ≥ 1000
/// Zellen Einzugsgebiet. Positiv = das Bett liegt tiefer als seine Flanken (=
/// Rinne), 0 = das Bett liegt auf Umgebungsniveau (= der gemeldete Fehler).
/// In Welt-Y umgerechnet wird mit `RenderContract.heightScale`.
enum ChannelIncision {
    /// Ein Messpunkt der Kennzahl. `cells` ist die Stichprobengröße; sinkt sie
    /// stark, vergleicht man nicht mehr dasselbe Flussnetz.
    struct Sample {
        var cells: Int
        var incision: Double
        var channelH: Double
        var neighbourH: Double
    }

    /// Misst die Kennzahl auf dem aktuellen Zustand von `t`.
    /// Bewusst 1:1 die Formel aus dem Issue (gleiche Schwellen, gleiche Offsets),
    /// damit Vorher/Nachher gegen die dort dokumentierte Tabelle vergleichbar ist.
    static func measure(_ t: Terrain) -> Sample {
        let n = t.cfg.n
        let cs = t.cfg.cellSize
        let cellArea = cs * cs
        var sum = 0.0, chSum = 0.0, nbSum = 0.0, count = 0
        for k in 0..<t.cfg.count {
            if t.h[k] <= t.cfg.sea { continue }
            if t.area[k] / cellArea < 1000 { continue }
            let r = Int(t.receiver[k])
            if r < 0 || r == k { continue }
            // Senkrechte zur Fließrichtung: (qi, qj) ist die um 90° gedrehte
            // Verbindung Zelle → Empfänger.
            let qi = -((r / n) - (k / n))
            let qj = (r % n) - (k % n)
            let i = k % n, j = k / n
            var acc = 0.0, m = 0
            for s in [-3, -2, 2, 3] {
                let xi = i + qi * s, xj = j + qj * s
                if xi < 0 || xi >= n || xj < 0 || xj >= n { continue }
                acc += t.h[xj * n + xi]; m += 1
            }
            if m < 2 { continue }
            sum += acc / Double(m) - t.h[k]
            chSum += t.h[k]
            nbSum += acc / Double(m)
            count += 1
        }
        let d = Double(max(count, 1))
        return Sample(cells: count, incision: sum / d, channelH: chSum / d, neighbourH: nbSum / d)
    }
}

final class ChannelIncisionTests: XCTestCase {
    /// Prüft die Verdrahtung über step auf einem geneigten Tal ohne andere
    /// Höhenprozesse. Die D8-Schwellen bleiben auf Produktionswerten.
    func testChannelCarveWorksWithoutOutletIncisionAndCanBeDisabled() {
        func valley(targetDepth: Double) -> Terrain {
            var c = SimConfig()
            c.n = 128
            c.world = SimConfig().cellSize * Double(c.n - 1)
            c.channelTargetDepth = targetDepth
            c.outletIncision = false
            c.hydraulicPerYear = 0
            c.hillDiffusion = 0
            c.waveRelax = 0
            c.meanderEnabled = false
            c.braidingEnabled = false
            c.basinFill = false
            c.puddleFillYears = 0
            c.iceEnabled = false
            c.upliftPer100y = 0
            c.upliftDecayStartPer100y = 0
            c.upliftDecayFloorPer100y = 0
            c.reliefServoPer100y = 0
            let t = Terrain(allocating: c, seed: 1337)
            var heights = [Double](repeating: 0, count: c.count)
            for j in 0..<c.n {
                for i in 0..<c.n {
                    let k = j * c.n + i
                    let h = c.sea + 0.1 + Double(c.n - 1 - j) * 0.002
                        + Double(abs(i - c.n / 2)) * 0.001
                    heights[k] = h
                }
            }
            t.setBedForTests(h: heights, sed: [Double](repeating: 0, count: c.count),
                             rock: heights, underIce: [])
            return t
        }
        let on = valley(targetDepth: SimConfig().channelTargetDepth)
        let off = valley(targetDepth: 0)
        let initial = off.h
        on.step(dtYears: 1000)
        off.step(dtYears: 1000)
        XCTAssertEqual(off.h, initial, "Abgeschalteter Bett-Pass verändert die Höhen")
        XCTAssertTrue(zip(on.h, initial).contains { $0 < $1 },
                      "Bett-Pass hängt noch an outletIncision")
        let carved = ChannelIncision.measure(on)
        let unchanged = ChannelIncision.measure(off)
        XCTAssertGreaterThan(carved.cells, 0, "Testtal hat keinen messbaren Lauf")
        XCTAssertEqual(carved.cells, unchanged.cells)
        XCTAssertGreaterThan(carved.incision, unchanged.incision,
                             "Bett-Pass vertieft das Querprofil nicht")
    }

    /// WÄCHTER (Issue #108): die beiden Hebel halten die Rinne offen, in der der
    /// Fluss läuft — gegen denselben Seed ohne sie (= Stand vor #108).
    ///
    /// Gemessen wird über die Zeit gemittelt und nicht als Schnappschuss: die
    /// Läufe wandern, und ein Einzelbild rauscht (dieselbe Bauform wie
    /// `testChannelBedSurvivesDroplets`). Kleines Grid, damit der Wächter in die
    /// Pflichtsuite passt; die Produktions-Messreihe steht in
    /// `docs/channel-incision-measurements.md`.
    func testLeversKeepTheChannelIncised() {
        var sumOn = 0.0, sumOff = 0.0
        for seed in [UInt32(1337), 7, 99] {
            // ZELLGRÖSSE der Produktion, nicht `calibrationWorld`: die Schwelle
            // der Hebel zählt in ZELLEN Einzugsgebiet (`channelFlowMinCells`),
            // ihre physische Bedeutung hängt also an `cellSize`. Mit der
            // Suiten-Paarung (130/256 → 0.51 statt 0.156) deckt dieselbe
            // Zellzahl die vierfache Fläche ab, und der Effekt verschwindet im
            // Rauschen (gemessen ×1.38 / ×1.20 / ×1.00 über die drei Seeds).
            // Deshalb wandert hier `world` mit `n`, wie es AGENTS.md verlangt.
            var cOn = SimConfig(); cOn.n = 256
            cOn.world = SimConfig().cellSize * Double(cOn.n - 1)
            cOn.rangeLandform = calibrationRangeLandform  // Großform vor #174
            cOn.meanderBelt = calibrationMeanderBelt  // Mäander-Mechanik vor #174
            cOn.deltaTrapFraction = calibrationDeltaTrapFraction  // ohne Delta-Schüttung, s. dort
            var cOff = cOn
            cOff.channelDiffusionDamp = 1.0   // Kanal-Schutz der Diffusion aus
            cOff.flowDepositDamp = 1.0        // Abfluss-Dämpfer der Deposition aus
            let tOn = Terrain(config: cOn, seed: seed)
            let tOff = Terrain(config: cOff, seed: seed)
            var on = 0.0, off = 0.0, samples = 0.0
            while tOn.years < 20_000 - 1e-6 {
                tOn.step(dtYears: 1000); tOff.step(dtYears: 1000)
                if Int(tOn.years) % 4000 != 0 { continue }
                on += ChannelIncision.measure(tOn).incision
                off += ChannelIncision.measure(tOff).incision
                samples += 1
            }
            on /= samples; off /= samples
            print(String(format: "[INCISION] Wächter n=256 seed=%d: an=%.5f aus=%.5f (×%.2f)",
                         seed, on, off, on / max(off, 1e-12)))
            sumOn += on; sumOff += off
            // Terrain bleibt gesund (dieselben Schwellen wie LongRunCollapse).
            XCTAssertLessThan(tOn.maxHeight(), 1.0, "Terrain-Runaway unter den Kanal-Hebeln")
            // Relief RELATIV zum Arm ohne Hebel: die absolute Schwelle von
            // `LongRunCollapse` gilt für die Produktions-Weltgröße, hier läuft
            // ein Ausschnitt davon (s. `world` oben). Die Aussage, die dieser
            // Wächter braucht, ist ohnehin die relative: die Hebel dürfen das
            // Terrain nicht einebnen.
            XCTAssertGreaterThan(tOn.landRelief(), tOff.landRelief() * 0.9,
                                 "Terrain eingeebnet unter den Kanal-Hebeln")
        }
        // 1) Überhaupt eine Rinne: das Bett liegt unter seinen Flanken.
        XCTAssertGreaterThan(sumOn, 0, "Flussbetten liegen auf Umgebungsniveau (Issue #108)")
        // 2) …und deutlich tiefer als ohne die Hebel: über die drei Seeds
        //    zusammen gemessen ×1.33 (einzeln 1.57 / 1.27 / 1.00 — Seed 99 hat auf
        //    diesem Ausschnitt keine große Rinne, deshalb wird die SUMME geprüft
        //    und nicht jeder Seed). Auf dem Produktionsgrid über 100k Jahre steht
        //    der Faktor bei 1.5…3.0 (Messreihe §C). Die Schranke soll
        //    „Hebel wirkt nicht mehr" fangen, nicht den Arbeitspunkt festnageln.
        XCTAssertGreaterThan(sumOn, sumOff * 1.20, "die Kanal-Hebel wirken nicht")
    }
}
