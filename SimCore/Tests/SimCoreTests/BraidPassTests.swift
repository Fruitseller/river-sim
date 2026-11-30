import Foundation
import XCTest
@testable import SimCore

/// Bit-Identitäts-Wächter für den parallel vorberechneten `Terrain.braidPass`
/// gegen die ursprüngliche rein serielle Schleife über `order` rückwärts.
/// Prüft insbesondere Welten mit verdunstungs-gedeckelten endorheischen Becken
/// (`capEndorheicBasins` sortiert `order` lokal um, `floodParent` bleibt der
/// Vollstand-Elternzeiger), ungerade Gittergrößen (Randzellen + ungleiche
/// Parallelscheiben) und den Sonderfall `nbCnt == 0` mit bereits besuchtem
/// `floodParent` (`orderPos[fp] >= orderPos[k]`).
final class BraidPassTests: XCTestCase {

    /// Exakte Nachbildung der ursprünglichen seriellen Schleife über `order`
    /// rückwärts (Stand vor dem Parallel-Precompute-Umbau). Zählt zusätzlich
    /// die für gedeckelte Becken kritischen Ordnungs-Inversionen, damit der
    /// Wächter nachweislich nicht im Leeren prüft.
    private struct SerialStats {
        var activeCells = 0
        var flatHits = 0
        var invertedFloodParentToSt1 = 0
        var invertedFloodParentWithCarry = 0
        /// Scour-Zweig (`qin <= qcTot`) mit einem schon besuchten MFD-Nachbarn
        /// im gedeckelten Becken: genau der `maxScour < 0`-Sentinel-Zweig des
        /// Parallel-Pfads (Live-Lesen von `bed.h`).
        var sillScour = 0
        /// Davon mit einem schon besuchten, belieferten `st == 1`-Nachbarn
        /// (`qs[nb] > 0`): der Zweig mit vorgezogener Ablagerung (`pqs[nb] = 0`).
        var sillScourCarry = 0
    }

    @discardableResult
    private func runSerialReferenceBraidPass(_ t: Terrain, dt: Double) -> SerialStats {
        let cfg = t.cfg
        let cellArea = cfg.cellSize * cfg.cellSize
        guard cellArea > 0, cellArea.isFinite, cfg.count > 0 else { return SerialStats() }
        let minA = cfg.braidMinCells * cellArea
        let mB = cfg.braidExponent
        let kb = cfg.braidCapacity * dt
        let sqrt2 = 2.0.squareRoot()
        let sea = cfg.sea, nn = cfg.n, cnt = cfg.count
        let barHeight = cfg.braidBarHeight, deltaCeiling = cfg.braidDeltaCeiling

        let state = t.state
        let order = state.order
        let hf = state.hf
        let areaMFD = state.areaMFD
        let floodParent = state.floodParent
        let basin = t.endorheicBasin

        var orderPos = [Int](repeating: 0, count: cnt)
        for pos in 0..<cnt { orderPos[Int(order[pos])] = pos }

        var status = [UInt8](repeating: 0, count: cnt)
        for k in 0..<cnt {
            if hf[k] <= sea {
                status[k] = 0
                continue
            }
            let active = areaMFD[k] >= minA && t.h[k] > sea && hf[k] - t.h[k] < 0.015
            status[k] = active ? 2 : 1
        }

        var qs = [Double](repeating: 0, count: cnt)
        var stats = SerialStats()
        var oi = cnt - 1
        while oi >= 0 {
            let k = Int(order[oi]); oi -= 1
            let st = status[k]
            if st == 0 { continue }
            let qin = qs[k]
            if st == 1 {
                if qin > 0 {
                    let ceil = max(0, hf[k] + deltaCeiling - t.h[k])
                    _ = t.depositCellViaPropertyForTests(k, min(qin, ceil))
                }
                continue
            }
            stats.activeCells += 1
            let j = k / nn, i = k - j * nn
            var nbK: [Int] = []
            var nbS: [Double] = []
            var sMax = 0.0
            for dj in -1...1 {
                for di in -1...1 {
                    if di == 0 && dj == 0 { continue }
                    let ni = i + di, nj = j + dj
                    if ni < 0 || ni >= nn || nj < 0 || nj >= nn { continue }
                    let nb = nj * nn + ni
                    let d = hf[k] - hf[nb]
                    if d <= 0 { continue }
                    let s = d / ((di != 0 && dj != 0) ? sqrt2 : 1.0)
                    if s > 0 {
                        nbK.append(nb)
                        nbS.append(s)
                        sMax = max(sMax, s)
                    }
                }
            }
            let p = t.mfdLocalExponent(a: areaMFD[k], sMax: sMax, pond: hf[k] - t.h[k])
            var nbW = [Double](repeating: 0, count: nbK.count)
            var wsum = 0.0
            for u in 0..<nbK.count {
                let w: Double
                if p == 4.0 { let s2 = nbS[u] * nbS[u]; w = s2 * s2 }
                else if p == 2.0 { w = nbS[u] * nbS[u] }
                else { w = pow(nbS[u], p) }
                nbW[u] = w
                wsum += w
            }
            if nbK.isEmpty || wsum <= 0 {
                stats.flatHits += 1
                let dep = min(qin, max(0, hf[k] - t.h[k]))
                _ = t.depositCellViaPropertyForTests(k, dep)
                let fp = Int(floodParent[k])
                if fp >= 0 {
                    if orderPos[fp] >= orderPos[k] && status[fp] == 1 {
                        stats.invertedFloodParentToSt1 += 1
                        if qin - dep > 0 { stats.invertedFloodParentWithCarry += 1 }
                    }
                    qs[fp] += qin - dep
                }
                continue
            }
            let q = areaMFD[k] / cellArea
            var nbQc = [Double](repeating: 0, count: nbK.count)
            var qcTot = 0.0
            for u in 0..<nbK.count {
                nbQc[u] = kb * q * nbS[u] * pow(nbW[u] / wsum, mB)
                qcTot += nbQc[u]
            }
            var qout = qin
            if qin > qcTot {
                let dep = min(qin - qcTot, max(0, hf[k] + barHeight - t.h[k]))
                _ = t.depositCellViaPropertyForTests(k, dep)
                qout -= dep
            } else {
                var sill = false, sillCarry = false
                for nb in nbK where basin[nb] != .none && orderPos[nb] > orderPos[k] {
                    sill = true
                    if status[nb] == 1 && qs[nb] > 0 { sillCarry = true }
                }
                if sill { stats.sillScour += 1 }
                if sillCarry { stats.sillScourCarry += 1 }
                var lowest = t.h[k]
                for nb in nbK { lowest = min(lowest, t.h[nb]) }
                let want = (qcTot - qin) * t.vegDamp(k)
                let er = t.erodeCellViaPropertyForTests(k, min(want, max(0, t.h[k] - lowest) * 0.5))
                qout += er
            }
            if qout > 0 && qcTot > 1e-30 {
                for u in 0..<nbK.count { qs[nbK[u]] += qout * (nbQc[u] / qcTot) }
            }
        }
        return stats
    }

    /// Ein Welt-Paar schreitet `steps` Schritte voran; nach jedem Schritt laufen
    /// `computeFlow`, dann `braidPass` (Paar A) bzw. die serielle Referenz (Paar B),
    /// und beide Welten werden bitgenau verglichen. Weil sie danach identisch
    /// sind, geht dasselbe Paar weiter, statt je Schritt neu zu generieren.
    /// Rückgabe: Zähler je Schritt.
    ///
    /// `recomputeFlow: false` lässt das zusätzliche `computeFlow` weg: dann läuft
    /// der Pass auf dem Flow-Stand vom Anfang des Schritts, während `h` schon den
    /// ganzen Schritt hinter sich hat — wie in `step()`, wo zwischen `computeFlow`
    /// und `braidPass` Gletscher, Gürtel, `outletIncision`, `channelCarve` und
    /// `fillShallowPonds` das Bett verändern (etwa `h > hf` nach Ablagerung).
    private func assertBitIdenticalBraidPassSeries(
        cfg: SimConfig, seed: UInt32, steps: Int, dt: Double, label: String,
        recomputeFlow: Bool = true
    ) -> [SerialStats] {
        let tFast = Terrain(config: cfg, seed: seed)
        let tRef = Terrain(config: cfg, seed: seed)
        var perStep: [SerialStats] = []
        for stepIdx in 1...steps {
            tFast.step(dtYears: dt)
            tRef.step(dtYears: dt)
            if recomputeFlow {
                tFast.computeFlow(includeMFD: true, dtYears: dt)
                tRef.computeFlow(includeMFD: true, dtYears: dt)
            }
            tFast.braidPass(dt: dt)
            perStep.append(runSerialReferenceBraidPass(tRef, dt: dt))
            let l = "\(label) step \(stepIdx)"
            assertBitIdenticalArray(tFast.h, tRef.h, label: "\(l): h")
            assertBitIdenticalArray(tFast.sed, tRef.sed, label: "\(l): sed")
            assertBitIdenticalArray(tFast.rock, tRef.rock, label: "\(l): rock")
            XCTAssertEqual(tFast.fingerprint(), tRef.fingerprint(), "\(l): fingerprint")
        }
        return perStep
    }

    private func assertBitIdenticalArray(
        _ actual: [Double], _ expected: [Double], label: String,
        file: StaticString = #filePath, line: UInt = #line
    ) {
        XCTAssertEqual(actual.count, expected.count, label, file: file, line: line)
        var diffs = 0
        var firstIdx = -1
        for k in 0..<min(actual.count, expected.count) where actual[k].bitPattern != expected[k].bitPattern {
            if firstIdx < 0 { firstIdx = k }
            diffs += 1
        }
        if diffs > 0 {
            XCTFail("\(label): \(diffs) abweichende Zellen (erste bei k=\(firstIdx): "
                    + "\(actual[firstIdx]) != \(expected[firstIdx]))", file: file, line: line)
        }
    }

    /// Ungerades Gitter (Randzellen + ungleiche Parallelscheiben) mit
    /// Produktionsphysik sowie gedeckeltem endorheischem Becken (`κ = 6`).
    func testBraidPassMatchesSerialReferenceOnOddGridAndCappedBasin() {
        var prodOdd = SimConfig.production
        prodOdd.n = 193
        prodOdd.world = Double(prodOdd.n) * SimConfig.production.cellSize
        let oddStats = assertBitIdenticalBraidPassSeries(
            cfg: prodOdd, seed: 42, steps: 5, dt: 100, label: "odd-production-193")
        XCTAssertGreaterThan(oddStats.reduce(0) { $0 + $1.activeCells }, 0)
        // Flow-Stand vom Schrittanfang, `h` vom Schrittende (s. Helfer).
        let staleStats = assertBitIdenticalBraidPassSeries(
            cfg: prodOdd, seed: 42, steps: 3, dt: 100, label: "odd-production-193-stale-flow",
            recomputeFlow: false)
        XCTAssertGreaterThan(staleStats.reduce(0) { $0 + $1.activeCells }, 0)

        // Trockenes Becken-Regime aus #11 (`EndorheicEvaporation`, κ = 6):
        // erzwingt verdunstungs-gedeckelte Becken mit umgeordneter `order`
        // und trockenem Beckenboden neben dem Restsee.
        var dry = SimConfig()
        dry.n = 256
        dry.world = calibrationWorld
        dry.rangeLandform = calibrationRangeLandform
        dry.meanderBelt = calibrationMeanderBelt
        dry.endorheicEvaporation = true
        dry.endorheicEvapRatio = 6
        dry.endorheicResponseYears = 0
        dry.braidMinCells = 5 // mehr flache Seezellen aktiv, damit die Kanten sicher feuern
        var total = SerialStats()
        for seed in braidSillSeeds {
            for s in assertBitIdenticalBraidPassSeries(
                cfg: dry, seed: seed, steps: braidSillSteps, dt: 200, label: "capped-basin-seed-\(seed)") {
                total.invertedFloodParentToSt1 += s.invertedFloodParentToSt1
                total.invertedFloodParentWithCarry += s.invertedFloodParentWithCarry
                total.sillScour += s.sillScour
                total.sillScourCarry += s.sillScourCarry
            }
        }
        // Dasselbe Regime auf dem Flow-Stand vom Schrittanfang (gedeckelte Becken,
        // `orderPos` dieses Flow-Laufs, `h` schon weiter).
        let staleBasin = assertBitIdenticalBraidPassSeries(
            cfg: dry, seed: braidSillSeeds[1], steps: braidSillSteps, dt: 200,
            label: "capped-basin-stale-flow", recomputeFlow: false)
        XCTAssertGreaterThan(staleBasin.reduce(0) { $0 + $1.invertedFloodParentToSt1 }, 0)
        XCTAssertGreaterThan(total.invertedFloodParentToSt1, 0,
                             "Wächter muss den umgeordneten floodParent→st==1-Fall auslösen")
        XCTAssertGreaterThan(total.invertedFloodParentWithCarry, 0,
                             "Wächter muss den Fall mit echter Fracht (qin - dep > 0) auslösen")
        XCTAssertGreaterThan(total.sillScour, 0,
                             "Wächter muss den Sill-Scour-Zweig (Live-Lesen von bed.h) auslösen")
        XCTAssertGreaterThan(total.sillScourCarry, 0,
                             "Wächter muss den Sill-Zweig mit vorgezogener st==1-Ablagerung auslösen")
    }
}
