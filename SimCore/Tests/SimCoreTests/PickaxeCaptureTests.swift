import XCTest

@testable import SimCore

/// Wozu die Spitzhacke da ist: eine Kerbe vom Fluss zur Küste leitet ihn um. Produktions-Config, ohne
/// Gesteinsschichten und Tektonik, auf einem gebauten Tal, dessen Einzugsgebiete feststehen; auf einer erzeugten
/// Welt wechselt mit jeder Kalibrierung der stärkste Fluss und mit ihm die Aussage (#234).
final class PickaxeCaptureTests: XCTestCase {

    /// Kerbtal nach Westen ins Meer, im Norden hinter seinem Hang eine zweite Küste. Der Hang entwässert ins Tal,
    /// ohne Kerbe führt dort kein Lauf. Jede Kerbenzelle trägt danach, was oberhalb des Anstichs fließt.
    func testTrenchToTheCoastTakesTheRiverAndKeepsIt() {
        var cfg = SimConfig.production
        cfg.n = 128
        cfg.world = Double(cfg.n - 1) * SimConfig.production.cellSize
        let n = cfg.n, coast = 24, axis = 64, cut = 72
        let bed = (0..<cfg.count).map { k -> Double in
            let i = k % n, j = k / n
            guard i >= coast, j >= coast else { return cfg.sea - 0.05 }
            return cfg.sea + 0.05 + 0.002 * Double(i - coast) + 0.003 * Double(abs(j - axis))
        }
        let t = Terrain(allocating: cfg, seed: 1)
        t.setBedForTests(h: bed, sed: bed.map { _ in 0 }, rock: bed, underIce: [])
        t.recomputeFlowAfterEdit()
        // Der Fluss bekommt sein Bett vor dem Hieb, wie im Spiel: Die Kerbe muss ihn daraus lösen.
        for _ in 0..<10 { t.step(dtYears: 100) }
        XCTAssertTrue(t.meander.channels.contains { $0.nodes.contains { abs($0.x - Double(cut)) < 2 } },
                      "Testaufbau: kein Lauf im Tal")

        // Größter Abfluss quer zur Kerbe auf halbem Weg und quer zum alten Bett kurz unterhalb des Anstichs.
        func trench() -> Double { (cut - 3...cut + 3).map { t.area[(coast + axis) / 2 * n + $0] }.max()! }
        func oldBed() -> Double { (axis - 6...axis + 6).map { t.area[$0 * n + cut - 8] }.max()! }
        let row = (axis - 6...axis + 6).max { t.area[$0 * n + cut] < t.area[$1 * n + cut] }!
        let river = t.area[row * n + cut], sill = t.h[row * n + cut]
        XCTAssertGreaterThan(river, 2000 * cfg.cellSize * cfg.cellSize, "Testaufbau: kein Fluss im Tal")
        XCTAssertLessThan(trench(), 0.05 * river, "Testaufbau: am Hang fließt schon ein Lauf")

        for _ in 0..<20 {
            for j in (coast..<row).reversed() where t.h[j * n + cut] > sill - 0.03 - 0.001 * Double(row - j) {
                BrushTool.pickaxe.apply(to: t, gx: Double(cut), gz: Double(j), radiusWorld: 1, strength: 1, target: 0)
            }
        }
        t.recomputeFlowAfterEdit()
        XCTAssertGreaterThan(trench(), 0.9 * river, "Die Kerbe übernimmt den Fluss nicht")
        XCTAssertLessThan(oldBed(), 0.5 * river, "Der Fluss läuft im alten Bett weiter")

        for _ in 0..<15 { t.step(dtYears: 100) }
        XCTAssertGreaterThan(trench(), 0.9 * river, "Der Fluss hat die Kerbe nach 1500 Jahren verlassen")
        XCTAssertLessThan(oldBed(), 0.5 * river, "Der Fluss ist nach 1500 Jahren zurück im alten Bett")
    }
}
