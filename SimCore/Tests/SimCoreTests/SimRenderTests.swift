import XCTest

@testable import SimCore
@testable import SimRender

final class SimRenderTests: XCTestCase {
  func testTerrainMaterialsAreDeterministicPODBuffers() {
    let terrain = Terrain(config: renderConfig(), seed: 1337)

    let first = TerrainColorRenderer.buffers(terrain)
    let second = TerrainColorRenderer.buffers(terrain)

    XCTAssertEqual(first.colors.count, terrain.cfg.count * 4)
    XCTAssertEqual(first.surfaces.count, terrain.cfg.count * 4)
    XCTAssertEqual(first.colors, second.colors)
    XCTAssertEqual(first.surfaces, second.surfaces)
    // A-Kanal = Sandgewicht als max(Strand, Bank) (Issue #174 C/C2): bis vor
    // #174 stand dort konstant 255 („opak"), gelesen hat ihn niemand. Sand
    // liegt nur an der Küste in Brandungs-Reichweite über dem Meer
    // (`CoastMaterial`) oder auf einer Gleithang-Bank (`barAge` ≥ 0,
    // `BarMaterial`); sonst bleibt der Kanal 0.
    let distance = CoastMaterial.shoreSeeds(terrain).distance
    XCTAssertTrue(
      (0..<terrain.cfg.count).allSatisfy { k in
        (1...WaterRender.coastReachCells).contains(Int(distance[k])) && terrain.h[k] > terrain.cfg.sea
          || terrain.barAge[k] >= 0
          || first.colors[k * 4 + 3] == 0
      },
      "Sand nur an der Küste und auf Bänken")
  }

  func testTerrainMaterialsHandleEmptyTerrain() {
    let empty = Terrain(allocating: renderConfig(n: 0), seed: 1337)
    let buffers = TerrainColorRenderer.buffers(empty)

    XCTAssertEqual(buffers.colors, [], "Leeres Terrain muss leeren Farbpuffer liefern")
    XCTAssertEqual(buffers.surfaces, [], "Leeres Terrain muss leeren Oberflächenpuffer liefern")

    let renderState = RenderState()
    let emptyOverlays = renderState.frame(empty)
    XCTAssertEqual(emptyOverlays.colors, [UInt8](), "Der Frame muss leeren Farbpuffer liefern")
    XCTAssertEqual(emptyOverlays.surfaces, [UInt8](), "Der Frame muss leeren Oberflächenpuffer liefern")

    let populated = Terrain(config: renderConfig(), seed: 1337)
    let populatedBuffers = TerrainColorRenderer.buffers(populated)
    XCTAssertEqual(populatedBuffers.colors.count, populated.cfg.count * 4)
    XCTAssertEqual(populatedBuffers.surfaces.count, populated.cfg.count * 4)
  }

  func testRenderersHandleChannelsWithMismatchedOrCorruptedDischarge() {
    // Nur das Raster-Wasserfeld: den Band-Bau schützt seit Issue #270 die
    // Lade-Grenze (`WorldSnapshotTests.testBrokenWorldIsRejectedOnLoad`).
    let terrain = Terrain(config: renderConfig(n: 64), seed: 1337)
    func renderWater() -> [UInt8] {
      WaterFieldRenderer().bytes(
        terrain, bandChannelFlags: [], bandCoverage: [])
    }

    // Basis ohne Kanäle als Referenz: terrain.meander.channels explizit leeren,
    // da Terrain(config:...) per seedMeander() bereits Kanäle anlegt.
    // Übersprungene Kanäle dürfen das Wasserfeld nicht verändern
    // (gültige Kanäle stempeln ihren Saum in das Feld).
    terrain.meander.channels = []
    let bytesOhneKanal = renderWater()
    XCTAssertEqual(bytesOhneKanal.count, terrain.cfg.count * 4)

    let nodes = [
      MeanderNode(x: 10, z: 10),
      MeanderNode(x: 15, z: 15),
      MeanderNode(x: 20, z: 20)
    ]

    // 1. Kanal mit unvollständigem Abflusspuffer (discharge.count < nodes.count).
    // Gültig konstruieren (RiverChannel.init erzwingt nodes.count == discharge.count),
    // danach discharge verkürzen, um den Guard des Wasserfelds zu testen.
    var truncatedChannel = RiverChannel(nodes: nodes, discharge: [500.0, 500.0, 500.0])
    truncatedChannel.discharge = [500.0]
    terrain.meander.channels = [truncatedChannel]

    let bytesTruncated = renderWater()
    XCTAssertEqual(bytesTruncated.count, terrain.cfg.count * 4)
    XCTAssertEqual(bytesTruncated, bytesOhneKanal, "Kanal mit zu kurzem Abflusspuffer darf nicht gestempelt werden")

    // 2. Kanal mit nicht-endlichem Abfluss (NaN / Unendlich)
    let nanChannel = RiverChannel(nodes: nodes, discharge: [500.0, Double.nan, 500.0])
    terrain.meander.channels = [nanChannel]

    let bytesNan = renderWater()
    XCTAssertEqual(bytesNan.count, terrain.cfg.count * 4)
    XCTAssertEqual(bytesNan, bytesOhneKanal, "Kanal mit NaN-Abfluss darf nicht gestempelt werden")

    let infChannel = RiverChannel(nodes: nodes, discharge: [500.0, Double.infinity, 500.0])
    terrain.meander.channels = [infChannel]

    let bytesInf = renderWater()
    XCTAssertEqual(bytesInf.count, terrain.cfg.count * 4)
    XCTAssertEqual(bytesInf, bytesOhneKanal, "Kanal mit inf-Abfluss darf nicht gestempelt werden")
  }
}
