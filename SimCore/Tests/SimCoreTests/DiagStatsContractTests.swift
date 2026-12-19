import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter für den DIAGNOSE-Vertrag zwischen GDExtension und Game-Layer.
///
/// Über die Brücke geht ein Dictionary Name → Wert (`SimNode.debugTerrainStats`
/// → `TerrainDiagnostics.stats`), `Main.gd` liest nach Namen. Vertrag bleibt
/// nur die Namensliste: was `Main.gd` als `stats["…"]` liest, liefert der
/// Renderer, und jede gelieferte Kennzahl wird angezeigt. Die Belegung der
/// Werte prüft `SimRenderTests` ausführbar.
final class DiagStatsContractTests: XCTestCase {
  func testMainReadsExactlyTheStatsTheRendererProvides() throws {
    var config = SimConfig()
    config.n = 96
    config.world = calibrationWorld
    let provided = Set(TerrainDiagnostics().stats(Terrain(config: config, seed: 1337)).keys)
    let main = try RepoSource.probe("game/scripts/Main.gd")
    let read = Set(try main.captures(pattern: #"(?<![A-Za-z0-9_])diag\["([a-z0-9_]+)"\]"#))

    XCTAssertFalse(read.isEmpty, "Main.gd liest keine Kennzahl nach Namen (diag[\"…\"] in _update_debug_ui)")
    XCTAssertEqual(
      read.subtracting(provided), [],
      "Main.gd liest Kennzahlen, die TerrainDiagnostics.stats nicht liefert")
    XCTAssertEqual(
      provided.subtracting(read), [],
      "TerrainDiagnostics.stats liefert Kennzahlen, die Main.gd nicht anzeigt")
    assertContains(
      try RepoSource.probe("Extension/Sources/RiverSimGD/SimNode.swift"),
      "@Callable func debugTerrainStats() -> VariantDictionary",
      hint: "SimNode reicht die Kennzahlen als Dictionary Name → Wert weiter")
  }
}
