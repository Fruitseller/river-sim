import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Waldanteil des Kronendachs über die Matrix-Welten (Issue #168).
///
/// Misst, wie viel Land Wald trägt (Waldmaske ≥ 0,5), wie viel davon
/// bewachsen ist (Vegetationsgewicht `vegW` ≥ `vegetatedFloor`, R-Kanal von
/// `surfaces`) und wie viel bewachsenes Land ohne Wald als Wiese bleibt — für
/// die Produktions-Schwellen und jede Kandidaten-Zeile in `candidates`.
/// Tabelle: `docs/graphics-quality.md` § Wald und Wiese (#168).
///
///     RS_MEASURE=1 swift test -c release --package-path SimCore \
///         --filter testCanopyCoverageDiagnostic
///
/// `RS_SEED` beschränkt auf einen Seed. Laufzeit ~15 min (3 × 100.000 Jahre
/// bei n = 720).
final class CanopyCoverageTests: XCTestCase {

    /// (Name, vegetationLo, vegetationHi, clumpGain); die erste Zeile ist die
    /// Produktion, die zweite der Stand vor #168.
    private let candidates: [(String, Double, Double, Double)] = [
        ("Produktion", CanopyRender.vegetationLo, CanopyRender.vegetationHi, CanopyRender.clumpGain),
        ("vor #168", 0.14, 0.32, 0.45),
        ("0,35/0,55 g0,60", 0.35, 0.55, 0.60),
        ("0,40/0,60 g0,45", 0.40, 0.60, 0.45),
        ("0,45/0,65 g0,45", 0.45, 0.65, 0.45),
        ("0,40/0,60 g0,60", 0.40, 0.60, 0.60),
        ("0,45/0,65 g0,60", 0.45, 0.65, 0.60),
    ]

    /// Ab hier zählt eine Zelle als bewachsen: die Wald-Schwelle vor #168,
    /// damit die Spalten mit der Ticket-Tabelle vergleichbar bleiben. Die
    /// Wiese begann im Godot-Bild schon bei `CanopyRender.meadowLo` (0,08).
    private let vegetatedFloor = 0.14

    func testCanopyCoverageDiagnostic() throws {
        try skipUnlessMeasuring()
        let filterSeed = ProcessInfo.processInfo.environment["RS_SEED"].flatMap { UInt32($0) }
        let stages: [Double] = [2_000, 20_000, 100_000]
        let vegFloor = UInt8(vegetatedFloor * 255 + 0.5)

        print("\n=== KRONENDACH: WALDANTEIL (Issue #168) ===")
        print("| Seed | Jahr | vegW ≥ 0,14 (% Land) | vegW p50 / p90 | Schwellen | Wald (% Land) | Wiese (% Land) |")
        print("| ---: | ---: | ---: | ---: | :--- | ---: | ---: |")
        for spec in GraphicsMatrixTests.matrixWorlds {
            if let fs = filterSeed, spec.seed != fs { continue }
            let t = Terrain(config: .production, seed: spec.seed,
                            settleYears: SimConfig.productionSettleYears)
            let clump = ForestCanopyMask.clumpField(n: t.cfg.n, world: t.cfg.world)
            for stage in stages {
                while t.years < stage - 1e-5 { t.step(dtYears: min(1000, stage - t.years)) }
                t.computeFlow()
                // Ein Frame (Issue #214): Wasser, Material und Maske
                // entstehen gemeinsam — derselbe Takt wie im Spiel.
                let overlays = frameOverlays(RenderState(geometryMode: true), t)
                let surfaces = overlays.surfaces
                let protect = overlays.protectMask

                var land: [Int] = []
                for k in 0..<t.cfg.count where t.h[k] > t.cfg.sea { land.append(k) }
                let vegs = land.map { surfaces[$0 * 4] }.sorted()
                guard !vegs.isEmpty else {
                    print("| \(spec.seed) | \(Int(stage)) | kein Land | | | | |")
                    continue
                }
                let vegged = vegs.filter { $0 >= vegFloor }.count
                let pct = { (c: Int) in 100 * Double(c) / Double(max(land.count, 1)) }
                let p50 = Double(vegs[vegs.count / 2]) / 255
                let p90 = Double(vegs[vegs.count * 9 / 10]) / 255

                for (name, lo, hi, gain) in candidates {
                    let forest = ForestCanopyMask.bytes(t, surfaces: surfaces, protect: protect, clump: clump,
                                                        vegetationLo: lo, vegetationHi: hi, clumpGain: gain)
                    var wooded = 0, meadow = 0
                    for k in land {
                        if forest[k] >= 128 { wooded += 1 } else if surfaces[k * 4] >= vegFloor { meadow += 1 }
                    }
                    print(String(format: "| %d | %d | %.1f | %.2f / %.2f | %@ | %.1f | %.1f |",
                                 spec.seed, Int(stage), pct(vegged), p50, p90, name,
                                 pct(wooded), pct(meadow)))
                }
            }
        }
        print("=== ENDE WALDANTEIL ===\n")
    }
}

extension CanopyCoverageTests {

    /// Messlauf (Issue #167): warum Waldflächen im Zeitraffer springen, und was
    /// das Gedächtnis der Waldmaske dagegen tut. Produktionswelt, Seed 1337,
    /// ab Jahr 100.000 20 Takte zu je 100 Jahren; alle 25 Jahre ein
    /// Frame mit dem geparkten Auslöser `.timelapse` und seinen Drosseln (die
    /// Uhr läuft je Frame 25/60 s weiter, also 60 J/s). Das Spiel fordert nur
    /// `.settled` an (`ROADMAP.md` § Toter/geparkter Code).
    /// „Umkippen" = die Waldmaske kreuzt zwischen zwei Takten die 0,5, in %
    /// der Landfläche je Takt. Je τ läuft ein eigenes Gedächtnis gegen das
    /// Ziel DESSELBEN Frames (`RenderState.forestTarget`). Für τ > 0 wird nur
    /// `CanopyRender.regrowYears` variiert; Auwald- und Rückzugs-Zeitkonstante
    /// bleiben die der Produktion. τ = 0 ist das heutige Produktions-Ziel
    /// (mit Galeriewald) ganz ohne Gedächtnis: `ForestCanopyMask.regrow` bricht
    /// bei τ ≤ 0 sofort ab, also auch ohne Auwald-Nachwachsen und Rückzug. Die
    /// letzte Zeile rechnet den Grundwald ohne Schutzmaske, ohne Galeriewald
    /// und ohne Gedächtnis, also nur das Umkippen, das die Sim-Vegetation
    /// selbst verursacht.
    func testCanopyChurnDiagnostic() throws {
        try skipUnlessMeasuring()
        let terrain = Terrain(config: SimConfig.production, seed: 1337,
                              settleYears: SimConfig.productionSettleYears)
        while terrain.years < 100_000 { terrain.step(dtYears: 1000) }
        let render = RenderState(geometryMode: true)
        let n = terrain.cfg.n
        let clump = ForestCanopyMask.clumpField(n: n, world: terrain.cfg.world)
        let taus: [Double] = [0, 100, 200, 300, 500, CanopyRender.regrowYears, 1200]
        let production = taus.firstIndex(of: CanopyRender.regrowYears)!
        var memories = [[Float]](repeating: [], count: taus.count)
        var lastYear = terrain.years
        var clock = 0.0
        func frame() -> [[UInt8]] {
            render.invalidate(terrain, .advanced)
            let overlays = frameOverlays(render, terrain, trigger: .timelapse, now: clock)
            clock += 25.0 / 60
            let target = render.forestTarget(terrain)
            let dt = terrain.years - lastYear
            lastYear = terrain.years
            let masks = taus.indices.map { target.regrow(&memories[$0], dtYears: dt, tau: taus[$0]) }
            XCTAssertEqual(masks[production], overlays.forestMask,
                           "das Produktions-τ muss die Waldmaske des Frames treffen")
            return masks + [ForestCanopyMask.bytes(terrain, surfaces: overlays.surfaces,
                                                   protect: [UInt8](repeating: 0, count: n * n), clump: clump)]
        }
        // Einlauf: Gedächtnis und Wasser-EWMA auf den Zeitraffer einschwingen.
        for _ in 0..<80 { terrain.step(dtYears: 25); _ = frame() }
        var prev = frame()
        let rows = taus.map { String(format: "%7.0f", $0) } + ["ohne Schutzmaske"]
        var flips = [Int](repeating: 0, count: rows.count)
        var forest = [Int](repeating: 0, count: rows.count)
        var land = 0
        for k in 0..<n * n where terrain.h[k] > terrain.cfg.sea { land += 1 }
        let ticks = 20
        for _ in 0..<ticks {
            var cur = prev
            for _ in 0..<4 { terrain.step(dtYears: 25); cur = frame() }
            for v in rows.indices {
                for k in 0..<n * n {
                    let b = cur[v][k] >= 128
                    if (prev[v][k] >= 128) != b { flips[v] += 1 }
                    if b { forest[v] += 1 }
                }
            }
            prev = cur
        }
        print("tau (J.)  Kipp/Takt (% Land)  Wald (% Land)")
        for v in rows.indices {
            print(String(format: "%@ %12.2f %17.1f", rows[v] as NSString,
                         100 * Double(flips[v]) / Double(ticks * land),
                         100 * Double(forest[v]) / Double(ticks * land)))
        }
    }
}
