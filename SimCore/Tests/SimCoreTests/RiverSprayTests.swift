import XCTest
@testable import SimCore
@testable import SimRender

/// Gischt-Quellen an Stufen der Fluss-Bänder (Issue #293): Auswahl aus dem
/// Band-Mesh (`RiverSpray.emitters`), headless.
final class RiverSprayTests: XCTestCase {

    private let cs = 0.156

    /// Ein Band als Mesh: Stützpunkte im Abstand `step` (Welt) entlang x,
    /// Wasserhöhe je Stützpunkt aus `heights`, Kantenpaar quer in z.
    private func strip(_ heights: [Double], step: Double = 0.156, width: Double = 0.6,
                       alpha: Float = 1, kind: Double = WaterRender.ribbonKindRiver,
                       z: Double = 0, x0: Double = 0, presence: [Double]? = nil) -> RibbonMesh {
        var mesh = RibbonMesh()
        appendStrip(&mesh, heights, step: step, width: width, alpha: alpha, kind: kind, z: z, x0: x0,
                    presence: presence)
        return mesh
    }

    private func appendStrip(_ mesh: inout RibbonMesh, _ heights: [Double], step: Double = 0.156,
                             width: Double = 0.6, alpha: Float = 1,
                             kind: Double = WaterRender.ribbonKindRiver, z: Double = 0, x0: Double = 0,
                             presence: [Double]? = nil) {
        mesh.stripStarts.append(Int32(mesh.vertices.count))
        for (a, y) in heights.enumerated() {
            let x = Float(x0 + Double(a) * step)
            for side in [-0.5, 0.5] {
                mesh.vertices.append(SIMD3(x, Float(y), Float(z + side * width)))
                mesh.colors.append(SIMD4(1, 0.5, 0.5, alpha))
                mesh.uv2s.append(SIMD2(Float(kind), 0))
                mesh.flows.append(SIMD4(0, 0, 0, Float(width)))
                mesh.uvs.append(.zero)
                mesh.profile.append(SIMD4(Float(presence?[a] ?? 1), Float(y), Float(width / 2), 0))
            }
        }
    }

    /// Flach, eine Stufe von 0,3 Welt-Y zwischen Stützpunkt 9 und 10, flach.
    private let step = [Double](repeating: 1.3, count: 10) + [Double](repeating: 1.0, count: 10)

    func testOneEmitterAtTheLipPointingDownstream() throws {
        let e = RiverSpray.emitters(strip(step), cellSize: cs)
        XCTAssertEqual(e.count, 1)
        let s = try XCTUnwrap(e.first)
        // Die Quelle sitzt oben auf dem Wasser, am letzten Stützpunkt vor
        // dem Fall.
        XCTAssertEqual(Double(s.position.y), 1.3, accuracy: 1e-5)
        XCTAssertEqual(Double(s.position.x), 9 * cs, accuracy: 1e-5)
        XCTAssertEqual(Double(s.drop), 0.3, accuracy: 1e-5)
        XCTAssertEqual(Double(s.direction.x), 1, accuracy: 1e-5)
        XCTAssertEqual(Double(s.direction.y), 0, accuracy: 1e-5)
        XCTAssertEqual(Double(s.width), 0.6, accuracy: 1e-6)
    }

    /// Die Quelle trägt den Deckel des Bands an der Kante (`profile.y`, der
    /// höhere der beiden Kanten), damit die Gischt ihre Tiefe wie das Wasser
    /// darunter auf ihn schreibt (spray.gdshader). Mit der wahren Tiefe
    /// verdeckte das Gelände, über dem das Band nur dank Deckel liegt, die
    /// fallende Gischt mit gezackter Unterkante (Eigner-Befund zu #302).
    /// Nie unter dem Wasser selbst.
    func testEmitterCarriesTheBandLidAtTheLip() throws {
        var mesh = strip(step)
        let lip = 9
        mesh.profile[2 * lip].y = 1.42
        mesh.profile[2 * lip + 1].y = 1.45
        let e = try XCTUnwrap(RiverSpray.emitters(mesh, cellSize: cs).first)
        XCTAssertEqual(Double(e.position.x), Double(lip) * cs, accuracy: 1e-5, "Testaufbau: Kante bei 9")
        XCTAssertEqual(Double(e.lid), 1.45, accuracy: 1e-6)
        // Deckel unter dem Wasser (kein Korridor): die Quelle nimmt das Wasser.
        mesh.profile[2 * lip].y = 1.0
        mesh.profile[2 * lip + 1].y = 1.0
        let low = try XCTUnwrap(RiverSpray.emitters(mesh, cellSize: cs).first)
        XCTAssertEqual(low.lid, low.position.y)
        XCTAssertEqual(SprayEmitter.flatten([e]), [e.position.x, e.position.y, e.position.z,
                                                   e.direction.x, e.direction.y, e.drop, e.width,
                                                   e.rate, e.lid])
    }

    /// Die Stützpunkte laufen von der Quelle zur Mündung: steigt die gemalte
    /// Fläche stromab an (Buckel unter der Seen-Schwelle), fällt dort kein
    /// Wasser, und Gischt gegen die Strömung gibt es nicht (Review #302).
    func testRisingWaterDownstreamStaysCalm() {
        XCTAssertTrue(RiverSpray.emitters(strip(step.reversed()), cellSize: cs).isEmpty)
    }

    /// Der Partikeldeckel je Quelle in `RiverSpray.gd` ist `rateMax ×
    /// cycleSeconds`; der Deckelfall (96 Quellen × 64 Partikel) ist so
    /// gemessen (docs/look/river-spray/README.md). Wer eine der beiden Zahlen
    /// hebt, misst das Hochladen neu.
    func testParticleCapMatchesTheMeasuredWorstCase() {
        XCTAssertEqual(SprayRender.rateMax * SprayRender.cycleSeconds, 64, accuracy: 1e-9)
        XCTAssertEqual(SprayRender.maxEmitters, 96)
    }

    /// Kein Gischt-Saum über ganze Läufe: eine gleichmäßige Rampe unter der
    /// Schwelle (über `dropReachCells`) und flaches Wasser werfen keine.
    func testGentleSlopesAndFlatWaterStayCalm() {
        let perStep = 0.9 * SprayRender.dropMin / SprayRender.dropReachCells
        let ramp = (0..<40).map { 2.0 - Double($0) * perStep }
        XCTAssertTrue(RiverSpray.emitters(strip(ramp), cellSize: cs).isEmpty)
        XCTAssertTrue(RiverSpray.emitters(strip([Double](repeating: 1, count: 30)), cellSize: cs).isEmpty)
    }

    /// Nur fließende Fluss-Bänder: Delta-Arme und Altarme nicht, ebenso
    /// wenig ausgeblendete Bänder (Verdeckung, Einwachsen, Versiegen).
    func testOnlyVisibleRiverBandsSpray() {
        XCTAssertTrue(RiverSpray.emitters(strip(step, kind: WaterRender.ribbonKindDelta), cellSize: cs).isEmpty)
        XCTAssertTrue(RiverSpray.emitters(strip(step, kind: WaterRender.ribbonKindOxbow), cellSize: cs).isEmpty)
        XCTAssertTrue(RiverSpray.emitters(strip(step, alpha: Float(SprayRender.minAlpha) * 0.5),
                                          cellSize: cs).isEmpty)
    }

    /// Eine kurze Mulde im Spiegel, nach der das Wasser wieder auf die alte
    /// Höhe steigt, ist keine Stufe (Review #302).
    func testBriefDipIsNoStep() {
        let dip = [Double](repeating: 1.3, count: 10) + [1.1] + [Double](repeating: 1.3, count: 10)
        XCTAssertTrue(RiverSpray.emitters(strip(dip), cellSize: cs).isEmpty)
    }

    /// Ein halb ausgeblendeter Stützpunkt mit etwas größerer Fallhöhe im
    /// Mindestabstand verdrängt keine voll sichtbare Stufe (Review #302).
    func testFadedSampleDoesNotSuppressAVisibleStep() throws {
        // Stufe 1 (0,4, fast ausgeblendet) vor Stufe 2 (0,3, voll sichtbar),
        // drei Stützpunkte auseinander, also im Mindestabstand.
        let h = [Double](repeating: 2.0, count: 8) + [1.6, 1.6, 1.6] + [Double](repeating: 1.3, count: 10)
        var mesh = strip(h)
        for v in 0..<(8 * 2) { mesh.colors[v].w = 0.35 }
        let e = RiverSpray.emitters(mesh, cellSize: cs)
        XCTAssertTrue(e.contains { abs(Double($0.position.y) - 1.6) < 1e-5 }, "sichtbare Stufe fehlt: \(e.map(\.position))")
    }

    /// Ein versiegender oder einwachsender Arm (Band-Deckkraft knapp über
    /// `minAlpha`) sprüht schwach, nicht mit voller Rate: die Gischt blendet
    /// mit dem Band (Review #302).
    func testFadingBandSpraysWeakly() throws {
        let full = try XCTUnwrap(RiverSpray.emitters(strip(step), cellSize: cs).first).rate
        let fading = try XCTUnwrap(RiverSpray.emitters(strip(step, alpha: 0.35), cellSize: cs).first).rate
        XCTAssertGreaterThan(fading, 0)
        XCTAssertLessThan(fading, full * 0.05)
    }

    /// Wechselt das Band auf einen See- oder Meeresspiegel, springt seine
    /// Höhe auf den Spiegel; dort läuft der Korridor aus. Das ist keine Stufe.
    func testNoSprayWhereTheBandDropsOntoStandingWater() {
        let presence = [Double](repeating: 1, count: 10) + (0..<10).map { max(0, 0.8 - 0.3 * Double($0)) }
        XCTAssertTrue(RiverSpray.emitters(strip(step, presence: presence), cellSize: cs).isEmpty)
    }

    /// Ein ausgeblendetes Teilstück (verdecktes Zubringer-Ende) mit großem
    /// Sprung unterdrückt keine sichtbare Stufe daneben (Review #302).
    func testHiddenSegmentDoesNotSuppressAVisibleStep() throws {
        // Sichtbare Stufe 0,2 bei Stützpunkt 9/10, vier Zellen weiter ein
        // Sprung von 0,6 im ausgeblendeten Ende.
        let hs = [Double](repeating: 2.0, count: 10) + [Double](repeating: 1.8, count: 4)
            + [Double](repeating: 1.2, count: 6)
        var mesh = strip(hs)
        for v in (2 * 13)..<mesh.colors.count { mesh.colors[v].w = 0 }
        let e = RiverSpray.emitters(mesh, cellSize: cs)
        XCTAssertEqual(e.count, 1)
        let s = try XCTUnwrap(e.first)
        XCTAssertEqual(Double(s.position.x), 9 * cs, accuracy: 1e-5)
        XCTAssertEqual(Double(s.drop), 0.2, accuracy: 1e-5)
    }

    /// Ein Stützpunkt, dessen Kante die Schwelle verfehlt, verdrängt keine
    /// gültige Stufe im Mindestabstand (Review #302). Ab 1,30 misst der
    /// Fall 0,13, ab der Kante 1,28 aber nur 0,11; die Stufe 1,17 → 1,045
    /// drei bis vier Zellen weiter hält die Schwelle und sprüht.
    func testRejectedLipDoesNotSuppressAValidStep() throws {
        let hs = [Double](repeating: 1.30, count: 7) + [1.28] + [Double](repeating: 1.17, count: 4)
            + [Double](repeating: 1.045, count: 8)
        let e = RiverSpray.emitters(strip(hs), cellSize: cs)
        XCTAssertEqual(e.count, 1, "\(e.map(\.position))")
        let s = try XCTUnwrap(e.first)
        XCTAssertEqual(Double(s.position.y), 1.17, accuracy: 1e-5)
        XCTAssertEqual(Double(s.position.x), 11 * cs, accuracy: 1e-5)
        XCTAssertEqual(Double(s.drop), 0.125, accuracy: 1e-5)
    }

    /// Liegt die Kante etwas unter dem Stützpunkt, ab dem die Fallhöhe
    /// gemessen wurde, zählt der Fall ab der Kante (Review #302).
    func testDropIsMeasuredFromTheLip() throws {
        // 1,30 … 1,28 (Kante, innerhalb der Kanten-Toleranz) … Fuß 1,00.
        let hs = [Double](repeating: 1.3, count: 8) + [1.29, 1.28] + [Double](repeating: 1.0, count: 10)
        let s = try XCTUnwrap(RiverSpray.emitters(strip(hs), cellSize: cs).first)
        XCTAssertEqual(Double(s.position.y), 1.28, accuracy: 1e-5)
        XCTAssertEqual(Double(s.drop), 0.28, accuracy: 1e-5,
                       "Fall von der Kante bis zum Fuß, nicht ab dem Messpunkt davor")
    }

    /// Knapp über der Schwelle ab dem Messpunkt, knapp darunter ab der
    /// Kante: keine Quelle (Review #302). 1,30 → 1,28 (Kante) → 1,17.
    func testStepBelowThresholdFromTheLipStaysCalm() {
        let hs = [Double](repeating: 1.3, count: 8) + [1.28] + [Double](repeating: 1.17, count: 10)
        XCTAssertTrue(RiverSpray.emitters(strip(hs), cellSize: cs).isEmpty)
    }

    /// Spawnrate ∝ Abfluss: breiter (w ∝ √Q) und höher heißt mehr Partikel,
    /// in den Grenzen `rateMin`…`rateMax`.
    func testRateFollowsDischargeAndDrop() throws {
        func rate(width: Double, drop: Double) throws -> Double {
            let hs = [Double](repeating: 1 + drop, count: 10) + [Double](repeating: 1, count: 10)
            return Double(try XCTUnwrap(RiverSpray.emitters(strip(hs, width: width), cellSize: cs).first).rate)
        }
        let narrow = try rate(width: 0.3, drop: 0.3), wide = try rate(width: 0.6, drop: 0.3)
        XCTAssertGreaterThan(wide, narrow)
        XCTAssertGreaterThan(try rate(width: 0.5, drop: 0.4), try rate(width: 0.5, drop: 0.15))
        XCTAssertGreaterThanOrEqual(try rate(width: 0.05, drop: 0.13), SprayRender.rateMin)
        XCTAssertLessThanOrEqual(try rate(width: 3, drop: 1), SprayRender.rateMax)
    }

    /// Mindestabstand: eine Kaskade aus dicht folgenden Stufen ergibt nicht
    /// je Stufe eine Quelle, weit getrennte Stufen je eine.
    func testCascadesKeepTheirSpacing() {
        var close: [Double] = []
        for k in 0..<4 { close += [Double](repeating: 3 - 0.3 * Double(k), count: 2) }
        close += [Double](repeating: 1.8, count: 4)
        let closeEmitters = RiverSpray.emitters(strip(close), cellSize: cs)
        XCTAssertEqual(closeEmitters.count, 1, "Stufen im Abstand 2 Zellen: eine Quelle")

        var apart: [Double] = []
        for k in 0..<3 { apart += [Double](repeating: 3 - 0.3 * Double(k), count: 10) }
        let apartEmitters = RiverSpray.emitters(strip(apart), cellSize: cs)
        XCTAssertEqual(apartEmitters.count, 2, "zwei Stufen im Abstand 10 Zellen")
        for (i, a) in apartEmitters.enumerated() {
            for b in apartEmitters[(i + 1)...] {
                let d = (a.position - b.position)
                XCTAssertGreaterThanOrEqual(Double((d.x * d.x + d.z * d.z).squareRoot()),
                                            SprayRender.spacingCells * cs - 1e-5)
            }
        }
    }

    /// Weltweiter Deckel: höchstens `maxEmitters`, die stärksten bleiben.
    func testEmitterCountIsCappedKeepingTheStrongest() {
        var mesh = RibbonMesh()
        let bands = SprayRender.maxEmitters + 10
        for b in 0..<bands {
            // Je Band eine Stufe; die Breite und damit die Rate wächst mit b
            // (alle Raten zwischen `rateMin` und `rateMax`, keine Gleichstände).
            appendStrip(&mesh, step, width: 0.40 + 0.003 * Double(b), z: Double(b) * 2)
        }
        let e = RiverSpray.emitters(mesh, cellSize: cs)
        XCTAssertEqual(e.count, SprayRender.maxEmitters)
        XCTAssertEqual(e.map(\.rate), e.map(\.rate).sorted(by: >), "nach Rate absteigend")
        XCTAssertLessThan(Double(e.first!.rate), SprayRender.rateMax, "Breiten so gewählt, dass kein Band den Deckel erreicht")
        XCTAssertGreaterThan(Double(e.last!.width), 0.40 + 0.003 * Double(bands - SprayRender.maxEmitters) - 1e-6,
                             "die schwächsten Quellen fallen weg")
    }

    /// Auf einer gealterten Welt: der Band-Bau liefert die Quellen im Mesh
    /// (Frame-Schlüssel `spray`), sie sitzen auf Fluss-Bändern, erfüllen die
    /// Schwellen, und die Sim bleibt unberührt (nur Darstellung).
    func testBuiltRibbonsCarryTheirSprayEmitters() {
        let t = agedWorld(renderConfig(n: 192), years: 4000)
        let before = t.fingerprint()
        let mesh = builtRibbons(t).mesh
        XCTAssertEqual(t.fingerprint(), before, "Gischt-Auswahl ändert die Sim nicht")
        XCTAssertEqual(mesh.spray, RiverSpray.emitters(mesh, cellSize: t.cfg.cellSize))
        XCTAssertLessThanOrEqual(mesh.spray.count, SprayRender.maxEmitters)
        print("Gischt-Quellen: \(mesh.spray.count)")
        XCTAssertGreaterThan(mesh.spray.count, 0, "Testwelt ohne jede Stufe")
        for e in mesh.spray {
            XCTAssertGreaterThanOrEqual(Double(e.drop), SprayRender.dropMin - 1e-6)
            XCTAssert((0...SprayRender.rateMax).contains(Double(e.rate)))
            XCTAssertEqual(Double((e.direction * e.direction).sum()), 1, accuracy: 1e-4)
            // Die Gischt fällt mit der Strömung (COLOR.rg des Bands).
            if let v = stride(from: 0, to: mesh.vertices.count, by: 2).first(where: {
                (mesh.vertices[$0] + mesh.vertices[$0 + 1]) * 0.5 == e.position }) {
                let flow = SIMD2(mesh.colors[v].x, mesh.colors[v].y) * 2 - 1
                XCTAssertGreaterThan((flow * e.direction).sum(), 0, "Quelle \(e.position) wirft gegen die Strömung")
            }
            // Die Quelle liegt in der Mitte eines Kantenpaars eines Fluss-Bands.
            let onRiver = stride(from: 0, to: mesh.vertices.count, by: 2).contains { v in
                Double(mesh.uv2s[v].x) == WaterRender.ribbonKindRiver
                    && (mesh.vertices[v] + mesh.vertices[v + 1]) * 0.5 == e.position
            }
            XCTAssertTrue(onRiver, "Quelle \(e.position) liegt auf keinem Fluss-Band")
            // Deckel des Bands an der Kante, auf der Welt mit Korridor über dem Wasser.
            if let v = stride(from: 0, to: mesh.vertices.count, by: 2).first(where: {
                (mesh.vertices[$0] + mesh.vertices[$0 + 1]) * 0.5 == e.position }) {
                XCTAssertEqual(e.lid, max(e.position.y, mesh.profile[v].y, mesh.profile[v + 1].y))
            }
            XCTAssertGreaterThan(e.lid, e.position.y, "Quelle \(e.position) ohne Deckel über dem Wasser")
        }
        XCTAssertEqual(SprayEmitter.flatten(mesh.spray).count, mesh.spray.count * SprayEmitter.stride)
    }

    /// Die Gischt schreibt ihre Tiefe über DIESELBE Deckel-Projektion wie
    /// Band und Korridor (`corridor_lid.gdshaderinc`, die eine Quelle), mit
    /// dem Deckel-Abstand ihrer Quelle über jedem Partikel; eine eigene
    /// Projektion oder die wahre Tiefe brächte die gezackte Unterkante zurück,
    /// der feste Deckel der Kante ließ den Nebel am Fuß das Ufer davor
    /// überdecken. Der Abstand reist im vierten Kanal von INSTANCE_CUSTOM, die
    /// Fallrichtung deshalb als Winkel.
    func testSprayWritesItsDepthOnTheBandLid() throws {
        let shader = try RepoSource.probe("game/shaders/spray.gdshader")
        assertContains(shader, "#include \"res://shaders/corridor_lid.gdshaderinc\"",
                       hint: "Gischt bindet die Deckel-Projektion ein")
        assertContains(shader, "float lid_above = max(INSTANCE_CUSTOM.w, 0.0);",
                       hint: "Deckel-Abstand der Quelle aus INSTANCE_CUSTOM.w")
        assertContains(shader, "POSITION = corridor_clip(world, p.y + lid_above, cam, VIEW_MATRIX, PROJECTION_MATRIX);",
                       hint: "Gischt-Tiefe auf dem Deckel, je Partikel über ihm")
        assertContains(shader, "vec2 dir = vec2(cos(INSTANCE_CUSTOM.x), sin(INSTANCE_CUSTOM.x));",
                       hint: "Fallrichtung als Winkel")
        let gd = try RepoSource.probe("game/scripts/RiverSpray.gd")
        assertContains(gd, "return Color(atan2(data[b + 4], data[b + 3]), data[b + 5], data[b + 6],",
                       hint: "RiverSpray.gd packt Winkel, Fallhöhe, Breite")
        assertContains(gd, "maxf(data[b + 8] - data[b + 1], 0.0))",
                       hint: "RiverSpray.gd packt den Deckel über dem Ursprung")
        assertContains(gd, "const STRIDE := \(SprayEmitter.stride)",
                       hint: "STRIDE in RiverSpray.gd == SprayEmitter.stride")
        let common = try RepoSource.probe("game/shaders/corridor_common.gdshaderinc")
        assertContains(common, "#include \"res://shaders/corridor_lid.gdshaderinc\"",
                       hint: "Band und Korridor nehmen dieselbe Deckel-Projektion")
        XCTAssertEqual(common.count(ofIdentifier: "corridor_lid_point_ref"), 0,
                       "Deckel-Projektion nur in corridor_lid.gdshaderinc")
    }
}
