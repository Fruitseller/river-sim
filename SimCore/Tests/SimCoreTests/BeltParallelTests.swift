import XCTest
@testable import SimCore

extension MeanderState {
    /// Ebenen des Abhängigkeitsgraphen, nur für die Überlappungs-Diagnose.
    static func beltLevels(_ footprints: [BeltFootprint]) -> [[Int]] {
        guard !footprints.isEmpty else { return [] }
        var levels = [Int](repeating: 0, count: footprints.count)
        for j in footprints.indices {
            for i in 0..<j where footprints[i].overlaps(footprints[j]) {
                levels[j] = max(levels[j], levels[i] + 1)
            }
        }
        return (0...levels.max()!).map { level in footprints.indices.filter { levels[$0] == level } }
    }
}

final class BeltParallelTests: XCTestCase {
    func testBeltScheduleReleasesOnlyIndependentReadyRuns() {
        let boxes: [MeanderState.BeltFootprint] = (0..<40).map { i in
            let x = Double(i % 8) * 4, z = Double(i / 8) * 4
            return .init(minX: x, maxX: x + 5, minZ: z, maxZ: z + 5, maxSubsteps: 1)
        }
        // Derselbe Initialisierer wie `parallelBeltRuns`: Konflikt aus dem
        // Überlappungs-Prädikat, Gewicht wie dort Teilschritte × Knotenzahl
        // (hier je Box ungleich, damit die Priorität die Reihenfolge mischt).
        let schedule = Terrain.BeltSchedule(count: boxes.count,
                                            weights: boxes.indices.map { boxes[$0].maxSubsteps * (1 + ($0 * 7) % 5) },
                                            conflicts: { boxes[$0].overlaps(boxes[$1]) })
        let lock = NSLock()
        // Swift 6 (Issue #201): beide Mengen werden ausschließlich unter dem
        // obigen `lock` gelesen und geschrieben — der Wächter PRÜFT hier ja
        // gerade die Disziplin, die der Compiler nicht sehen kann.
        nonisolated(unsafe) var active: Set<Int> = [], completed: Set<Int> = []
        DispatchQueue.concurrentPerform(iterations: 4) { _ in
            while let index = schedule.take() {
                lock.lock()
                XCTAssertTrue(active.allSatisfy { !boxes[$0].overlaps(boxes[index]) })
                XCTAssertTrue((0..<index).allSatisfy { !boxes[$0].overlaps(boxes[index]) || completed.contains($0) })
                XCTAssertFalse(completed.contains(index))
                active.insert(index)
                lock.unlock()
                lock.lock()
                active.remove(index)
                completed.insert(index)
                lock.unlock()
                schedule.finish(index)
            }
        }
        XCTAssertEqual(completed, Set(boxes.indices))
        XCTAssertTrue(active.isEmpty)
        XCTAssertNil(Terrain.BeltSchedule(count: 0, weights: [], conflicts: { _, _ in true }).take())
    }

    private func line(_ count: Int = 120) -> RiverChannel {
        let nodes = (0..<count).map { i in
            MeanderNode(x: 80 + Double(i) * 1.5, z: 260 + 14 * sin(Double(i) * 0.12))
        }
        return RiverChannel(nodes: nodes, discharge: nodes.indices.map { 1800 + Double($0) * 200 })
    }

    func testBeltCachedGeometryRefreshesTheChangedBed() {
        let cfg = SimConfig.production, ch = line()
        let old: (MeanderNode) -> Double = { 0.3 - $0.x * 1e-6 }
        let fresh: (MeanderNode) -> Double = { 0.3 - $0.x * 0.0001 + sin($0.z) * 0.001 }
        var cache = MeanderState.beltGeometry(ch, config: cfg, heightAt: old)
        MeanderState.updateBeltMobility(&cache, ch, config: cfg, minDischarge: cfg.meanderBeltMinCells, heightAt: fresh)
        let reference = MeanderState.beltGeometry(ch, config: cfg, minDischarge: cfg.meanderBeltMinCells, heightAt: fresh)
        for (a, b) in [(cache.width, reference.width), (cache.curv, reference.curv),
                       (cache.nx, reference.nx), (cache.nz, reference.nz),
                       (cache.mob, reference.mob), (cache.cum, reference.cum)] {
            XCTAssertEqual(a.map(\.bitPattern), b.map(\.bitPattern))
        }
        XCTAssertNotEqual(cache.mob, MeanderState.beltGeometry(ch, config: cfg, heightAt: old).mob)
    }

    func testBeltLocalWorkerRetainsTheOriginalNoiseKey() {
        let cfg = SimConfig.production
        let reference = MeanderState(), local = MeanderState()
        let ch = line()
        reference.channels = [ch, ch, ch]
        local.channels = [ch]
        let height: (MeanderNode) -> Double = { 0.3 - $0.x * 1e-6 }
        for step in 0..<12 {
            reference.migrateBeltChannel(2, dt: 10, time: Double(step) * 10, config: cfg, heightAt: height)
            local.migrateBeltChannel(0, dt: 10, time: Double(step) * 10, config: cfg, heightAt: height, noiseChannel: 2)
            XCTAssertEqual(reference.channels[2].nodes, local.channels[0].nodes)
            XCTAssertEqual(reference.channels[2].discharge, local.channels[0].discharge)
            XCTAssertEqual(reference.oxbows, local.oxbows)
            XCTAssertEqual(reference.oxbowAge, local.oxbowAge)
        }
    }

    func testBeltFootprintBoundsSubstepsAndEveryMigrationRead() throws {
        let cfg = SimConfig.production
        for dt in [15.0, 100, 1000] {
            let state = MeanderState()
            state.channels = [line()]
            let box = try XCTUnwrap(state.beltFootprint(state.channels[0], dt: dt, config: cfg))
            let height: (MeanderNode) -> Double = { p in
                XCTAssertTrue(p.x >= box.minX && p.x <= box.maxX && p.z >= box.minZ && p.z <= box.maxZ)
                return 0.3 - p.x * 0.00001 + sin(p.z * 0.1) * 0.001
            }
            let plan = state.beltMigrationPlan(channel: 0, config: cfg, heightAt: height)
            let substeps = max(1, min(4096, Int((plan.rate * dt / (0.5 * cfg.meanderNodeSpacing)).rounded(.up))))
            XCTAssertLessThanOrEqual(substeps, box.maxSubsteps)
            for si in 0..<substeps {
                let sub = dt / Double(substeps)
                state.migrateBeltChannel(0, dt: sub, time: Double(si) * sub, config: cfg, heightAt: height)
                for p in state.channels[0].nodes {
                    XCTAssertTrue(p.x >= box.minX && p.x <= box.maxX && p.z >= box.minZ && p.z <= box.maxZ)
                }
            }
        }
    }

    private func hullBox(_ minX: Double, _ maxX: Double, _ minZ: Double, _ maxZ: Double) -> Terrain.BeltHull {
        Terrain.BeltHull(minX: minX, maxX: maxX, minZ: minZ, maxZ: maxZ,
                         minU: minX + minZ, maxU: maxX + maxZ,
                         minV: minX - maxZ, maxV: maxX - minZ)
    }

    /// Prüft die Konflikt-Regeln von `BeltRWFootprint` (einschließlich reiner
    /// Schreib/Schreib-Überlappung ohne Lese-Überlappung, reiner Lese/Lese-Freigabe
    /// und diagonaler 8-DOP-Trennung) sowie `BeltSchedule` mit R/W-Konflikten und
    /// Kritischer-Pfad-Priorität.
    func testBeltRWFootprintConflictsAndSchedule() {
        let wideFp = MeanderState.BeltFootprint(minX: 0, maxX: 100, minZ: 0, maxZ: 100, maxSubsteps: 1)

        // 1. Reine Schreib/Schreib-Überlappung (disjunkte/leere Lese-Hüllen) muss konfliktieren.
        let writeOnlyA = Terrain.BeltRWFootprint(fp: wideFp,
                                                 writeHulls: [hullBox(10, 20, 10, 20)],
                                                 readHulls: [hullBox(0, 5, 0, 5)])
        let writeOnlyB = Terrain.BeltRWFootprint(fp: wideFp,
                                                 writeHulls: [hullBox(18, 28, 18, 28)],
                                                 readHulls: [])
        XCTAssertTrue(writeOnlyA.conflicts(with: writeOnlyB))
        XCTAssertTrue(writeOnlyB.conflicts(with: writeOnlyA))

        // 2. Schreib/Lese in beiden Richtungen konfliktiert.
        let rwA = Terrain.BeltRWFootprint(fp: wideFp,
                                          writeHulls: [hullBox(10, 15, 10, 15)],
                                          readHulls: [hullBox(5, 25, 5, 25)])
        let rwB = Terrain.BeltRWFootprint(fp: wideFp,
                                          writeHulls: [hullBox(22, 30, 22, 30)],
                                          readHulls: [hullBox(20, 35, 20, 35)])
        XCTAssertTrue(rwA.conflicts(with: rwB))
        XCTAssertTrue(rwB.conflicts(with: rwA))

        // 3. Reine Lese/Lese-Überlappung (disjunkte Schreib-Hüllen) läuft parallel.
        let readOverlapA = Terrain.BeltRWFootprint(fp: wideFp,
                                                   writeHulls: [hullBox(10, 15, 10, 15)],
                                                   readHulls: [hullBox(5, 25, 5, 25)])
        let readOverlapB = Terrain.BeltRWFootprint(fp: wideFp,
                                                   writeHulls: [hullBox(30, 35, 30, 35)],
                                                   readHulls: [hullBox(20, 40, 20, 40)])
        XCTAssertFalse(readOverlapA.conflicts(with: readOverlapB))
        XCTAssertFalse(readOverlapB.conflicts(with: readOverlapA))

        // 4. Diagonale 8-DOP-Trennung: AABBs überlappen, aber u/v trennen die Läufe.
        let diagA = Terrain.BeltHull(minX: 0, maxX: 40, minZ: 0, maxZ: 40,
                                     minU: 0, maxU: 80, minV: -2, maxV: 2)
        let diagB = Terrain.BeltHull(minX: 0, maxX: 40, minZ: 0, maxZ: 40,
                                     minU: 0, maxU: 80, minV: 10, maxV: 14)
        let diagRWA = Terrain.BeltRWFootprint(fp: wideFp, writeHulls: [diagA], readHulls: [diagA])
        let diagRWB = Terrain.BeltRWFootprint(fp: wideFp, writeHulls: [diagB], readHulls: [diagB])
        XCTAssertFalse(diagRWA.conflicts(with: diagRWB))

        // 5. Grobes Rechteck disjunkt -> kein Konflikt trotz gleicher Hülle.
        let farFp = MeanderState.BeltFootprint(minX: 200, maxX: 250, minZ: 200, maxZ: 250, maxSubsteps: 1)
        let farRW = Terrain.BeltRWFootprint(fp: farFp, writeHulls: [hullBox(10, 20, 10, 20)], readHulls: [])
        XCTAssertFalse(writeOnlyA.conflicts(with: farRW))

        // 6. BeltSchedule mit BeltRWFootprint: Exklusivität + Reihenfolge + Kritischer Pfad.
        let rws: [Terrain.BeltRWFootprint] = (0..<24).map { i in
            let x = Double(i % 6) * 12, z = Double(i / 6) * 12
            let fp = MeanderState.BeltFootprint(minX: x - 6, maxX: x + 10, minZ: z - 6, maxZ: z + 10, maxSubsteps: 1)
            return Terrain.BeltRWFootprint(fp: fp,
                                           writeHulls: [hullBox(x, x + 5, z, z + 5)],
                                           readHulls: [hullBox(x - 5, x + 10, z - 5, z + 10)])
        }
        let schedule = Terrain.BeltSchedule(count: rws.count,
                                            weights: (0..<rws.count).map { 1 + ($0 % 5) * 3 },
                                            conflicts: { rws[$0].conflicts(with: rws[$1]) })
        let lock = NSLock()
        // Swift 6 (Issue #201): Zugriff ausschließlich unter `lock` (wie `testBeltScheduleReleasesOnlyIndependentReadyRuns`).
        nonisolated(unsafe) var active: Set<Int> = [], completed: Set<Int> = []
        DispatchQueue.concurrentPerform(iterations: 4) { _ in
            while let index = schedule.take() {
                lock.lock()
                XCTAssertTrue(active.allSatisfy { !rws[$0].conflicts(with: rws[index]) })
                XCTAssertTrue((0..<index).allSatisfy { !rws[$0].conflicts(with: rws[index]) || completed.contains($0) })
                active.insert(index)
                lock.unlock()
                lock.lock()
                active.remove(index)
                completed.insert(index)
                lock.unlock()
                schedule.finish(index)
            }
        }
        XCTAssertEqual(completed, Set(rws.indices))

        // Kritischer-Pfad-Priorität: Kette 0 -> 1 (10 + 20 = 30) startet vor unabhängigem Lauf 2 (15).
        let priSched = Terrain.BeltSchedule(count: 3, weights: [10, 20, 15],
                                            conflicts: { ($0 == 0 && $1 == 1) })
        XCTAssertEqual(priSched.take(), 0)
        XCTAssertEqual(priSched.take(), 2)
        priSched.finish(0)
        XCTAssertEqual(priSched.take(), 1)
        priSched.finish(2); priSched.finish(1)
        XCTAssertNil(priSched.take())
    }

    /// Prüft den 16×16-Bin-Gitter-Konfliktbau von `BeltSchedule(hulls:weights:gridN:)`:
    /// exakte Gleichheit zum naiven Paarvergleich (keine fehlenden und keine doppelten
    /// Kanten über mehrere Bins), parallele Exklusivität/Reihenfolge sowie
    /// Kritischer-Pfad-Priorität auch für erst in `finish` frei werdende Läufe.
    func testBeltScheduleBinGridMatchesPairwiseAndPreservesPriorityAfterFinish() {
        let hulls: [Terrain.BeltHull] = {
            var list: [Terrain.BeltHull] = []
            // 1. Gitter-Boxen, teils über mehrere 16×16-Bins hinweg (bei gridN = 720 ist 1 Bin = 45 Zellen).
            for i in 0..<32 {
                let x = Double(i % 8) * 85.0 - 5.0
                let z = Double(i / 8) * 160.0 - 5.0
                let w = 65.0 + Double((i * 19) % 55)
                let h = 95.0 + Double((i * 23) % 85)
                list.append(hullBox(x, x + w, z, z + h))
            }
            // 2. Diagonale 8-DOP-Trennung im selben AABB/Bin-Satz (kein Konflikt trotz gemeinsamer Bins).
            list.append(Terrain.BeltHull(minX: 100, maxX: 260, minZ: 100, maxZ: 260,
                                         minU: 200, maxU: 520, minV: -4, maxV: 4))
            list.append(Terrain.BeltHull(minX: 100, maxX: 260, minZ: 100, maxZ: 260,
                                         minU: 200, maxU: 520, minV: 20, maxV: 28))
            // 3. Rand- und Überlauf-Hüllen (klemmen an Bin 0 bzw. Bin 15).
            list.append(hullBox(-40, 12, -40, 12))
            list.append(hullBox(705, 760, 705, 760))
            list.append(hullBox(710, 740, 710, 740))
            return list
        }()

        let weights = hulls.indices.map { 1 + (($0 * 11) % 17) }
        let binSched = Terrain.BeltSchedule(hulls: hulls, weights: weights, gridN: 720)
        let pairSched = Terrain.BeltSchedule(count: hulls.count, weights: weights,
                                             conflicts: { hulls[$0].overlaps(hulls[$1]) })
        let binGraph = binSched.dependencyGraphForTests()
        let pairGraph = pairSched.dependencyGraphForTests()
        XCTAssertEqual(binGraph.waiting, pairGraph.waiting)
        XCTAssertEqual(binGraph.successors.count, pairGraph.successors.count)
        for i in hulls.indices {
            // Gleichheit von Anzahl UND Menge schließt doppelte Kanten über mehrere Bins aus.
            XCTAssertEqual(binGraph.successors[i].count, pairGraph.successors[i].count,
                           "Doppelte oder fehlende Nachfolger-Kante für Lauf \(i)")
            XCTAssertEqual(Set(binGraph.successors[i]), Set(pairGraph.successors[i]),
                           "Abweichende Nachfolger-Menge für Lauf \(i)")
        }

        let lock = NSLock()
        // Swift 6 (Issue #201): beide Mengen stehen ausschließlich unter `lock`.
        nonisolated(unsafe) var active: Set<Int> = [], completed: Set<Int> = []
        DispatchQueue.concurrentPerform(iterations: 4) { _ in
            while let index = binSched.take() {
                lock.lock()
                XCTAssertTrue(active.allSatisfy { !hulls[$0].overlaps(hulls[index]) })
                XCTAssertTrue((0..<index).allSatisfy { !hulls[$0].overlaps(hulls[index]) || completed.contains($0) })
                XCTAssertFalse(completed.contains(index))
                active.insert(index)
                lock.unlock()
                lock.lock()
                active.remove(index)
                completed.insert(index)
                lock.unlock()
                binSched.finish(index)
            }
        }
        XCTAssertEqual(completed, Set(hulls.indices))
        XCTAssertTrue(active.isEmpty)
        XCTAssertNil(Terrain.BeltSchedule(hulls: [], weights: [], gridN: 720).take())

        // Kritischer-Pfad-Priorität nach `finish`: ein hoher Nachfolger überholt
        // wartende kleinere Läufe, und ein kleiner Nachfolger verdrängt KEINE
        // bereits bereiten größeren Läufe (Gegenprobe gegen LIFO).
        let highAfterFinish = Terrain.BeltSchedule(
            hulls: [hullBox(0, 10, 0, 10), hullBox(5, 15, 5, 15),
                    hullBox(100, 110, 0, 10), hullBox(200, 210, 0, 10), hullBox(300, 310, 0, 10)],
            weights: [10, 50, 30, 5, 20], gridN: 720)
        XCTAssertEqual(highAfterFinish.take(), 0) // pri 60
        highAfterFinish.finish(0)                 // schaltet 1 (pri 50) frei
        XCTAssertEqual(highAfterFinish.take(), 1) // pri 50 vor 2 (30), 4 (20), 3 (5)
        XCTAssertEqual(highAfterFinish.take(), 2)
        XCTAssertEqual(highAfterFinish.take(), 4)
        XCTAssertEqual(highAfterFinish.take(), 3)
        highAfterFinish.finish(1); highAfterFinish.finish(2); highAfterFinish.finish(4); highAfterFinish.finish(3)
        XCTAssertNil(highAfterFinish.take())

        let lowAfterFinish = Terrain.BeltSchedule(
            hulls: [hullBox(0, 10, 0, 10), hullBox(5, 15, 5, 15),
                    hullBox(100, 110, 0, 10), hullBox(200, 210, 0, 10)],
            weights: [50, 10, 40, 20], gridN: 720)
        XCTAssertEqual(lowAfterFinish.take(), 0) // pri 60
        lowAfterFinish.finish(0)                 // schaltet 1 (pri 10) frei
        XCTAssertEqual(lowAfterFinish.take(), 2) // pri 40 muss vor 1 (10) kommen
        XCTAssertEqual(lowAfterFinish.take(), 3) // pri 20 vor 1 (10)
        XCTAssertEqual(lowAfterFinish.take(), 1) // pri 10 zuletzt
        lowAfterFinish.finish(2); lowAfterFinish.finish(3); lowAfterFinish.finish(1)
        XCTAssertNil(lowAfterFinish.take())
    }

    /// Gemischter diagonaler Lauf: unbewegter Oberlauf (`discharge < meanderBeltMinCells`),
    /// Übergang an der ±1-Interpolationsgrenze und beweglicher Mäander-Unterlauf.
    private func mixedDiagonalLine() -> RiverChannel {
        let count = 130
        var nodes: [MeanderNode] = []
        var discharge: [Double] = []
        nodes.reserveCapacity(count)
        discharge.reserveCapacity(count)
        for i in 0..<count {
            let t = Double(i)
            let base = 100.0 + t * 1.15
            let wiggle = i >= 45 ? 16.0 * sin((t - 45.0) * 0.14) : 2.0 * sin(t * 0.1)
            nodes.append(MeanderNode(x: base + wiggle * 0.7, z: base - wiggle * 0.7))
            if i < 48 {
                discharge.append(400.0 + t * 32.0)           // < 2000 (unbewegt)
            } else {
                discharge.append(2000.0 + (t - 48.0) * 240.0) // >= 2000 (beweglich)
            }
        }
        return RiverChannel(nodes: nodes, discharge: discharge)
    }

    /// Lauf mit enger Hufeisenschleife knapp über Hals-Cutoff-Distanz, damit im
    /// Teilschritt-Lauf tatsächlich Altarme abgeschnürt und `plugOxbow` ausgeführt wird.
    /// `staticEntrance`: die erste Hälfte der Schleife (mit dem Hals-Eingang)
    /// bleibt unter `meanderBeltMinCells`, der Hals-Cutoff verbindet dann einen
    /// unbewegten Knoten mit einem wandernden (Review #246).
    private func oxbowProneLine(originX: Double = 45, originZ: Double = 80, scale: Double = 1.0,
                                staticEntrance: Bool = false) -> RiverChannel {
        var nodes: [MeanderNode] = []
        var discharge: [Double] = []
        // Unbewegter Oberlauf (20 Knoten, Abfluss < 2000)
        for i in 0..<20 {
            nodes.append(MeanderNode(x: originX + Double(i) * 1.5 * scale, z: originZ))
            discharge.append(500.0 + Double(i) * 70.0)
        }
        // Enger Hals und Schleife im beweglichen Abschnitt (Abfluss >= 2000)
        let neckX = nodes.last!.x + 1.5 * scale
        let loopRadius = 11.0 * scale
        let steps = 38
        for k in 0...steps {
            // Fast voller Kreis nach +Z, der am Ausgang nahe am Eingang vorbeiläuft (Hals ~2,8 Zellen)
            let ang = -Double.pi * 0.44 + Double(k) / Double(steps) * (Double.pi * 1.88)
            let cx = neckX + 1.4 * scale
            let cz = originZ + loopRadius
            let x = cx + loopRadius * cos(ang)
            let z = cz + loopRadius * sin(ang)
            nodes.append(MeanderNode(x: x, z: z))
            discharge.append(staticEntrance && k < steps / 2 ? 1500.0 + Double(k) * 10.0
                                                            : 2600.0 + Double(k) * 80.0)
        }
        let exitX = nodes.last!.x
        for i in 1...25 {
            let t = Double(i)
            nodes.append(MeanderNode(x: exitX + t * 1.5 * scale, z: originZ + 4.0 * sin(t * 0.25)))
            discharge.append(5600.0 + t * 150.0)
        }
        return RiverChannel(nodes: nodes, discharge: discharge)
    }

    /// Prüft die einzige Quelle der Störungs-Schranke (`perturbMaxStep` /
    /// `perturbMaxTotalDisplacement`) gegen echte `MeanderState.perturb`-Aufrufe.
    func testPerturbStepAndTotalDisplacementBound() {
        let cfg = SimConfig.production
        let ch = mixedDiagonalLine()
        let g = MeanderState.beltGeometry(ch, config: cfg, heightAt: { _ in cfg.sea + 0.3 })
        let erod = ch.discharge.map { $0 >= cfg.meanderBeltMinCells ? 1.0 : 0.0 }
        let maxW = g.width.max() ?? 0
        let maxStep = MeanderState.beltMaxStep(spacing: cfg.meanderNodeSpacing)

        for dt in [15.0, 100.0, 1000.0] {
            for maxSub in [1, 4, 25] {
                let totalBound = MeanderState.perturbMaxTotalDisplacement(
                    maxWidth: maxW, dt: dt, maxSubsteps: maxSub, config: cfg)
                for nsub in 1...maxSub {
                    let subDt = dt / Double(nsub)
                    let stepBound = MeanderState.perturbMaxStep(
                        maxWidth: maxW, dt: subDt, config: cfg, maxStep: maxStep)
                    XCTAssertLessThanOrEqual(Double(nsub) * stepBound, totalBound * (1 + 1e-12),
                                             "Teilschritt-Summe muss durch Gesamtschranke begrenzt sein")
                }
            }
            var nodes = ch.nodes
            MeanderState.perturb(&nodes, g, erod, dt: dt, time: 123.0, channel: 0, config: cfg, maxStep: maxStep)
            let stepBound = MeanderState.perturbMaxStep(maxWidth: maxW, dt: dt, config: cfg, maxStep: maxStep)
            var moved = false
            for i in nodes.indices {
                let d = hypot(nodes[i].x - ch.nodes[i].x, nodes[i].z - ch.nodes[i].z)
                XCTAssertLessThanOrEqual(d, stepBound * (1 + 1e-12))
                if d > 0 { moved = true }
            }
            XCTAssertTrue(moved)
        }
        // Negative Rate (Config reist im Spielstand mit): `perturb` läuft
        // weiter (seriell, `beltFootprint` lehnt ab) und klemmt die nicht
        // endliche Auslenkung auf `maxStep`; die Schranke sagt dasselbe.
        var bad = cfg
        bad.meanderBeltRate = -1
        var nodes = ch.nodes
        MeanderState.perturb(&nodes, g, erod, dt: 100, time: 7, channel: 0, config: bad, maxStep: maxStep)
        let badBound = MeanderState.perturbMaxStep(maxWidth: maxW, dt: 100, config: bad, maxStep: maxStep)
        XCTAssertEqual(badBound, maxStep)
        for i in nodes.indices {
            XCTAssertLessThanOrEqual(hypot(nodes[i].x - ch.nodes[i].x, nodes[i].z - ch.nodes[i].z), badBound * (1 + 1e-12))
        }
    }

    /// Regressionstest für den Vertrag von `BeltRWFootprint`: führt den echten
    /// parallelen Arbeiter-Pfad (`runBeltParallelWorkForTests` → `executeBeltRun`
    /// → `beltMigrationPlan`/`migrateBeltChannel`/`beltStampChannel`/`plugOxbow`)
    /// auf einem realen `Terrain` aus und prüft alle tatsächlich gelesenen,
    /// geschriebenen und veränderten Zellen (inkl. `inBelt` und Tropfen-Sperre)
    /// gegen `rw.readHulls` und `rw.writeHulls`.
    func testBeltRWFootprintBoundsSubstepsReadsStampsAndOxbows() throws {
        let cfg = SimConfig.production
        let nn = cfg.n
        let t = Terrain(config: cfg, seed: 1337)
        // Sanfte Ebene oberhalb des Meeresspiegels, damit der mobile Abschnitt
        // voll wandert, Talwand-Abfragen bei 3,5·b auslöst und seitlich stempelt.
        var baseSnap = t.state
        for j in 0..<nn {
            let ripple = sin(Double(j) * 0.08) * 0.0005
            for i in 0..<nn {
                let k = j * nn + i
                let elev = cfg.sea + 0.35 - Double(i) * 1e-5 + ripple
                baseSnap.rock[k] = elev - 0.05
                baseSnap.sed[k] = 0.05
                baseSnap.h[k] = elev
                baseSnap.hf[k] = elev
                baseSnap.veg[k] = 0.8
                baseSnap.isChannel[k] = false
                baseSnap.barAge[k] = -1
            }
        }
        baseSnap.oxbows = []
        baseSnap.oxbowAge = []

        func verifyChannel(_ initial: RiverChannel, dt: Double, expectOxbow: Bool,
                           expectStaticCutoff: Bool = false) throws {
            var snap = baseSnap
            snap.meanderChannels = [initial]
            t.restore(snap)

            let report = try XCTUnwrap(t.runBeltParallelWorkForTests(channel: 0, dt: dt))
            let fp = report.footprint
            let rw = report.rw
            XCTAssertLessThanOrEqual(report.substeps, fp.maxSubsteps)

            for p in report.visitedNodes {
                XCTAssertTrue(rw.containsWrite(x: p.x, z: p.z), "Knoten außerhalb rw.writeHulls (dt=\(dt))")
                XCTAssertTrue(rw.containsRead(x: p.x, z: p.z), "Knoten außerhalb rw.readHulls (dt=\(dt))")
            }

            for k in report.readCells {
                let ci = k % nn, cj = k / nn
                let x = Double(ci), z = Double(cj)
                XCTAssertTrue(x >= fp.minX && x <= fp.maxX && z >= fp.minZ && z <= fp.maxZ,
                              "Reale Lesezelle (\(ci),\(cj)) außerhalb BeltFootprint (dt=\(dt))")
                XCTAssertTrue(rw.containsRead(x: x, z: z),
                              "Reale Lesezelle (\(ci),\(cj)) außerhalb rw.readHulls (dt=\(dt))")
            }

            for k in report.writeCells {
                let ci = k % nn, cj = k / nn
                let x = Double(ci), z = Double(cj)
                XCTAssertTrue(x >= fp.minX && x <= fp.maxX && z >= fp.minZ && z <= fp.maxZ,
                              "Reale Schreibzelle (\(ci),\(cj)) außerhalb BeltFootprint (dt=\(dt))")
                XCTAssertTrue(rw.containsWrite(x: x, z: z),
                              "Reale Schreibzelle (\(ci),\(cj)) außerhalb rw.writeHulls (dt=\(dt))")
            }

            for k in report.mutatedCells {
                let ci = k % nn, cj = k / nn
                XCTAssertTrue(report.writeCells.contains(k),
                              "Veränderte Zelle (\(ci),\(cj)) nicht vom Schreib-Observer erfasst (dt=\(dt))")
                XCTAssertTrue(rw.containsWrite(x: Double(ci), z: Double(cj)),
                              "Reale mutierte Zelle (\(ci),\(cj)) liegt außerhalb rw.writeHulls (dt=\(dt))")
            }

            XCTAssertGreaterThan(report.farWallReads, 0,
                                 "Talwand-Abfragen bei 3,5·b müssen tatsächlich ausgeführt werden")
            XCTAssertGreaterThan(report.stampReadCells.count, 0,
                                 "Reale Stempel-/Pfropfen-Lesezellen müssen tatsächlich geprüft werden")
            XCTAssertGreaterThan(report.mutatedCells.count, 0)
            XCTAssertGreaterThan(report.mutatedInBeltCells.count, 0,
                                 "`inBelt`-Mutationen müssen tatsächlich abgedeckt sein")
            XCTAssertGreaterThan(report.mutatedDropletLockCells.count, 0,
                                 "Tropfen-Sperren-Mutationen müssen tatsächlich abgedeckt sein")
            if expectOxbow {
                XCTAssertGreaterThan(report.oxbowsPlugged, 0,
                                     "Hufeisenschleife muss mindestens einen Altarm für plugOxbow erzeugen")
            }
            if expectStaticCutoff {
                // Der Altarm beginnt am Hals-Eingang, also auf einem Knoten
                // unter `meanderBeltMinCells`: der Cutoff ging über die Grenze.
                let staticIdx = initial.discharge.indices.filter { initial.discharge[$0] < cfg.meanderBeltMinCells }
                let crossed = report.oxbows.contains { ox in
                    guard let first = ox.first else { return false }
                    return staticIdx.contains { hypot(initial.nodes[$0].x - first.x, initial.nodes[$0].z - first.z) < 1.0 }
                        && !initial.discharge.indices.filter({ initial.discharge[$0] >= cfg.meanderBeltMinCells })
                            .contains { hypot(initial.nodes[$0].x - first.x, initial.nodes[$0].z - first.z) < 1.0 }
                }
                XCTAssertTrue(crossed, "Hals-Cutoff muss von einem unbewegten auf einen wandernden Knoten gehen")
            }
        }

        for dt in [15.0, 100.0, 1000.0] {
            try verifyChannel(mixedDiagonalLine(), dt: dt, expectOxbow: false)
        }
        try verifyChannel(oxbowProneLine(originX: 120, originZ: 200, scale: 1.0), dt: 100.0, expectOxbow: true)
        try verifyChannel(oxbowProneLine(originX: 120, originZ: 200, scale: 1.0, staticEntrance: true),
                          dt: 100.0, expectOxbow: true, expectStaticCutoff: true)
    }

    /// Regressionstest für `staticStampHull`: prüft wie
    /// `testBeltRWFootprintBoundsSubstepsReadsStampsAndOxbows` alle realen
    /// Lese-, Schreib- und mutierten Zellen von `beltStampChannel` (part 0/1/2)
    /// gegen die konservative 8-DOP-Hülle, die `beltStampBatch` für die
    /// Disjunktheit im `BeltSchedule` nutzt.
    func testStaticStampHullBoundsReadsWritesAndMutationsForAllParts() throws {
        let cfg = SimConfig.production
        let nn = cfg.n
        let t = Terrain(config: cfg, seed: 1337)
        // Steiler Oberhang (i + j < 320 → mob == 0 → Linien-Carve in part 0/2)
        // geht stetig in eine flache Aue über (i + j >= 320 → mob > 0 →
        // Querprofil + Gleithang + inBelt + Tropfen-Sperre in part 0/1).
        var baseSnap = t.state
        for j in 0..<nn {
            let ripple = sin(Double(j) * 0.08) * 0.0005
            for i in 0..<nn {
                let k = j * nn + i
                let diag = i + j
                let steepDrop = Double(max(0, 320 - diag)) * 0.02
                let flatDrop = Double(max(0, diag - 320)) * 1e-5
                let elev = cfg.sea + 0.35 + steepDrop - flatDrop + ripple
                baseSnap.rock[k] = elev - 0.05
                baseSnap.sed[k] = 0.05
                baseSnap.h[k] = elev
                baseSnap.hf[k] = elev
                baseSnap.veg[k] = 0.8
                baseSnap.isChannel[k] = false
                baseSnap.barAge[k] = -1
            }
        }
        baseSnap.oxbows = []
        baseSnap.oxbowAge = []

        let channel = mixedDiagonalLine()
        let cases: [(part: Int, lockHere: Bool, expectInBelt: Bool, expectLock: Bool)] = [
            (0, false, true, false),  // Vollstempel (steile + flache Knoten)
            (1, true,  true, true),   // belt.finishProfile (flache Knoten + Tropfen-Sperre)
            (2, false, false, false), // belt.fixedStamp wandernder Läufe (nur steiler Linien-Carve)
        ]
        for c in cases {
            var snap = baseSnap
            snap.meanderChannels = [channel]
            t.restore(snap)

            let report = try XCTUnwrap(t.runStaticStampForTests(channel: 0, part: c.part, dt: 100.0,
                                                                lockHere: c.lockHere, ageAtEnd: 0))
            let hull = report.hull
            for k in report.readCells {
                let ci = k % nn, cj = k / nn
                XCTAssertTrue(hull.contains(x: Double(ci), z: Double(cj)),
                              "Reale Lesezelle (\(ci),\(cj)) außerhalb staticStampHull (part=\(c.part))")
            }
            for k in report.writeCells {
                let ci = k % nn, cj = k / nn
                XCTAssertTrue(hull.contains(x: Double(ci), z: Double(cj)),
                              "Reale Schreibzelle (\(ci),\(cj)) außerhalb staticStampHull (part=\(c.part))")
            }
            for k in report.mutatedCells {
                let ci = k % nn, cj = k / nn
                XCTAssertTrue(report.writeCells.contains(k),
                              "Veränderte Zelle (\(ci),\(cj)) nicht vom Schreib-Observer erfasst (part=\(c.part))")
                XCTAssertTrue(hull.contains(x: Double(ci), z: Double(cj)),
                              "Reale mutierte Zelle (\(ci),\(cj)) außerhalb staticStampHull (part=\(c.part))")
            }
            XCTAssertGreaterThan(report.bilinearReads, 0, "Bilineare Höhenabfragen müssen laufen (part=\(c.part))")
            XCTAssertGreaterThan(report.stampReadCells.count, 0, "Stempel-Lesezellen müssen laufen (part=\(c.part))")
            XCTAssertGreaterThan(report.mutatedCells.count, 0, "Stempel muss Zellen verändern (part=\(c.part))")
            if c.expectInBelt {
                XCTAssertGreaterThan(report.mutatedInBeltCells.count, 0,
                                     "`inBelt`-Mutationen müssen abgedeckt sein (part=\(c.part))")
            }
            if c.expectLock {
                XCTAssertGreaterThan(report.mutatedDropletLockCells.count, 0,
                                     "Tropfen-Sperren-Mutationen müssen abgedeckt sein (part=\(c.part))")
            }
        }

        // Defensive Rückfälle (`nil` → serieller Pfad): zu kurz, Abfluss-Länge
        // ungleich, Knoten außerhalb des Gitters, nicht-endlicher Abfluss.
        let short = RiverChannel(nodes: [MeanderNode(x: 10, z: 10), MeanderNode(x: 12, z: 10)],
                                 discharge: [100, 100])
        XCTAssertNil(t.staticStampHull(channel: short, part: 0))
        var mismatch = RiverChannel(nodes: [MeanderNode(x: 10, z: 10), MeanderNode(x: 12, z: 10), MeanderNode(x: 14, z: 10)],
                                    discharge: [100, 100, 100])
        mismatch.discharge.removeLast()
        XCTAssertNil(t.staticStampHull(channel: mismatch, part: 0))
        let outOfBounds = RiverChannel(nodes: [MeanderNode(x: -1, z: 10), MeanderNode(x: 12, z: 10), MeanderNode(x: 14, z: 10)],
                                       discharge: [100, 100, 100])
        XCTAssertNil(t.staticStampHull(channel: outOfBounds, part: 2))
        let nanQ = RiverChannel(nodes: [MeanderNode(x: 10, z: 10), MeanderNode(x: 12, z: 10), MeanderNode(x: 14, z: 10)],
                                discharge: [100, .nan, 100])
        XCTAssertNil(t.staticStampHull(channel: nanQ, part: 0))
    }

    /// Konservative Lauf-Fenster: jede der beiden geklemmten Verschiebungen
    /// trägt höchstens einen halben Knotenabstand bei; Diffusion und Resample
    /// bleiben in der konvexen Hülle. Der Radius enthält auch Talwand-Abfragen,
    /// Stempel und Nachbarn der Altarm-Pfropfen.
    func testBeltOverlapDiagnostic() throws {
        try skipUnlessMeasuring()
        let cfg = SimConfig.production
        let t = Terrain(config: cfg, seed: 1337)
        for _ in 0..<100 { t.step(dtYears: 100) }
        var samples = 0, runs = 0, isolated = 0, pairs = 0, overlaps = 0, levels = 0, slots = 0
        var bounds: [String] = []
        SimProfile.onPassEnd = { pass in
            guard pass == "belt.couple.build" else { return }
            let mobile = t.meander.channels.filter { MeanderState.migrates($0, cfg) }
            let boxes = mobile.map { t.meander.beltFootprint($0, dt: 100, config: cfg)! }
            var conflicts = [Int](repeating: 0, count: boxes.count)
            for j in boxes.indices {
                for i in 0..<j {
                    pairs += 1
                    let a = boxes[i], b = boxes[j]
                    if a.overlaps(b) {
                        overlaps += 1; conflicts[i] += 1; conflicts[j] += 1
                    }
                }
            }
            let groups = MeanderState.beltLevels(boxes)
            let depth = groups.count
            samples += 1; runs += boxes.count; isolated += conflicts.filter { $0 == 0 }.count
            levels += depth
            slots += groups.reduce(0) { $0 + ($1.count > 1 ? $1.count : 0) }
            bounds.append("\(boxes.count)/\(depth)")
        }
        SimProfile.enabled = true
        defer { SimProfile.enabled = false; SimProfile.onPassEnd = nil; SimProfile.reset() }
        for _ in 0..<30 { t.step(dtYears: 100) }
        print("[BELT-OVERLAP] samples=\(samples) runs=\(runs) isolated=\(isolated) overlappingPairs=\(overlaps)/\(pairs) levels=\(levels) parallelSlots=\(slots) runs/levels=\(bounds.joined(separator: ","))")
    }

    /// Bit-Identität des parallelen Pfads auf einer ECHTEN Welt (Review #287):
    /// `belt.fixedStamp` und `belt.finishProfile` mit allen Läufen, so wie
    /// `step()` die Chargen bildet, einmal seriell, einmal über `BeltSchedule`.
    /// Der Hüllen-Wächter prüft je Einzellauf ohne Nebenläufigkeit; erst dieser
    /// Vergleich deckt Reihenfolge- und Überlappungsfehler zwischen vielen
    /// gleichzeitig laufenden Stempeln ab. Mehrere Runden, weil ein Rennen nur
    /// bei passendem Timing sichtbar wird.
    func testStaticStampPassesParallelMatchSerialOnARealWorld() throws {
        try XCTSkipIf(ProcessInfo.processInfo.activeProcessorCount <= 1,
                      "ohne zweiten Kern läuft beltStampBatch immer seriell")
        // Produktionsgröße: erst dort gibt es viele wandernde Läufe (n = 240
        // hatte nach 600 Jahren nur einen, finishProfile lief dann seriell).
        let cfg = SimConfig.production
        let world = Terrain(config: cfg, seed: 1337)
        world.step(dtYears: 600)
        let base = world.state
        let channels = world.meander.channels
        let mobile = channels.filter { MeanderState.migrates($0, cfg) }.count
        XCTAssertGreaterThan(channels.count, 8, "Welt braucht viele Läufe, sonst prüft der Test nichts")
        XCTAssertGreaterThan(mobile, 1, "finishProfile braucht mehrere wandernde Läufe")

        let serial = Terrain(allocating: cfg, seed: 1337)
        serial.restore(base)
        let ranSerial = serial.staticStampPassesForTests(dt: 100, serial: true)
        XCTAssertFalse(ranSerial.fixed || ranSerial.finish)
        let expected = serial.fingerprint()
        XCTAssertNotEqual(expected, world.fingerprint(), "die Stempel müssen etwas verändern")

        for round in 0..<6 {
            let parallel = Terrain(allocating: cfg, seed: 1337)
            parallel.restore(base)
            let ran = parallel.staticStampPassesForTests(dt: 100, serial: false)
            XCTAssertTrue(ran.fixed, "belt.fixedStamp muss den parallelen Pfad nehmen")
            XCTAssertTrue(ran.finish, "belt.finishProfile muss den parallelen Pfad nehmen")
            XCTAssertEqual(parallel.fingerprint(), expected, "Runde \(round): parallel != seriell")
        }
    }
}
