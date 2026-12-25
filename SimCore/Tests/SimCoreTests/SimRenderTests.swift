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
    let distance = CoastMaterial.seaDistance(terrain)
    XCTAssertTrue(
      (0..<terrain.cfg.count).allSatisfy { k in
        CoastMaterial.inSurf(distance[k]) && terrain.h[k] > terrain.cfg.sea
          || terrain.barAge[k] >= 0
          || first.colors[k * 4 + 3] == 0
      },
      "Sand nur an der Küste und auf Bänken")
  }

  /// Wächter für geparkten Code, wie die beiden folgenden `testDiagnostic…`:
  /// Kennzahlen und Δ-Karte aus `TerrainDiagnostics` zeigt das Spiel nicht
  /// (`ROADMAP.md` § Toter/geparkter Code).
  func testDiagnosticStatsCarryTheirValuesByName() {
    let terrain = Terrain(config: renderConfig(), seed: 1337)
    let renderer = TerrainDiagnostics()
    renderer.capture(terrain)

    let stats = renderer.stats(terrain)
    let values = terrain.h.filter(\.isFinite)
    let sum = values.reduce(0, +)
    let halves = Terrain.landHeightQuantiles(heights: terrain.h, sea: terrain.cfg.sea)

    XCTAssertEqual(stats.count, 19)
    XCTAssertEqual(stats["min"], Float(values.min()!))
    XCTAssertEqual(stats["mean"], Float(sum / Double(values.count)))
    XCTAssertEqual(stats["max"], Float(values.max()!))
    XCTAssertEqual(stats["relief"], Float(terrain.landRelief()))
    for name in ["delta_mean", "delta_max", "below_reference_volume", "above_reference_volume",
                 "net_volume", "max_removed", "max_added"] {
      XCTAssertEqual(stats[name], 0, "Referenz-Differenz \(name)")
    }
    XCTAssertEqual(stats["servo"], Float(terrain.reliefServoRate(reliefSignal: halves.high)))
    XCTAssertEqual(stats["uplift"], Float(terrain.upliftDecayRatePer100y()))
    XCTAssertEqual(stats["relief_target"], Float(terrain.cfg.reliefTarget))
    XCTAssertEqual(stats["reference_year"], Float(terrain.years))
    XCTAssertEqual(stats["invalid"], 0)
    XCTAssertEqual(stats["relief_signal"], Float(halves.high))
    XCTAssertEqual(stats["ridge_curvature"], Float(terrain.ridgeCurvature()))
    XCTAssertEqual(stats["relief_low"], Float(halves.low))

    let difference = renderer.differenceBytes(terrain, scale: 0.01)
    XCTAssertEqual(difference.count, terrain.cfg.count * 4)
    XCTAssertTrue(
      stride(from: 0, to: difference.count, by: 4).allSatisfy {
        Array(difference[$0...($0 + 3)]) == [198, 198, 198, 255]
      })
  }

  func testDiagnosticStatsHandleInvalidHeightsAndNanScale() {
    let terrain = Terrain(config: renderConfig(), seed: 1337)
    let renderer = TerrainDiagnostics()
    renderer.capture(terrain)

    // Ungültige Werte setzen: stats muss sie als `invalid` zählen.
    // setBedForTests erlaubt in h ausschließlich NaN ($0.isNaN), keine Unendlichkeiten.
    var h = terrain.h
    h[10] = Double.nan
    h[11] = Double.nan
    terrain.setBedForTests(h: h, sed: terrain.sed, rock: terrain.rock, underIce: terrain.underIce)
    let stats = renderer.stats(terrain)
    XCTAssertEqual(stats["invalid"], 2.0, "Zwei ungültige Zellen (NaN)")
    XCTAssertTrue(stats["relief"]?.isFinite == true, "Landrelief muss trotz ungültiger Zellen endlich bleiben")

    // NaN-Skala darf in differenceBytes nicht zu NaN/Absturz führen (wird per max(1e-9, scale) geklemmt).
    let diff = renderer.differenceBytes(terrain, scale: Double.nan)
    XCTAssertEqual(diff.count, terrain.cfg.count * 4)
    // Zellen 10 und 11 müssen Magenta (ungültig) sein: [255, 0, 255, 255]
    let o = 10 * 4
    XCTAssertEqual(Array(diff[o..<(o + 4)]), [255, 0, 255, 255])
    let o11 = 11 * 4
    XCTAssertEqual(Array(diff[o11..<(o11 + 4)]), [255, 0, 255, 255])

    // Gegenprobe für eine finite Zelle: Zelle 0 ist unverändert (hellgrau) und nicht Magenta;
    // stats["invalid"] bleibt bei 2.0 (wurde oben bereits auf genau 2 Zellen geprüft).
    let o0 = 0 * 4
    XCTAssertEqual(Array(diff[o0..<(o0 + 4)]), [198, 198, 198, 255])
    XCTAssertNotEqual(Array(diff[o0..<(o0 + 4)]), [255, 0, 255, 255])
  }

  func testDiagnosticDifferenceBytesHandlesEmptyTerrain() {
    let empty = Terrain(allocating: renderConfig(n: 0), seed: 1337)
    let uninitializedRenderer = TerrainDiagnostics()

    XCTAssertEqual(uninitializedRenderer.differenceBytes(empty, scale: 0.01), [],
                   "Leeres Terrain muss leeren Differenzpuffer liefern")
    XCTAssertEqual(uninitializedRenderer.stats(empty), [:],
                   "Leeres Terrain muss leeren Statistikpuffer liefern")

    let populated = Terrain(config: renderConfig(), seed: 1337)
    let renderer = TerrainDiagnostics()
    renderer.capture(populated)
    let refStats = renderer.stats(populated)
    XCTAssertFalse(refStats.isEmpty)

    // Leeres Terrain liefert leere Puffer und überschreibt bestehenden Vergleichspunkt nicht
    XCTAssertEqual(renderer.differenceBytes(empty, scale: 0.01), [],
                   "Leeres Terrain muss leeren Differenzpuffer liefern")
    XCTAssertEqual(renderer.stats(empty), [:],
                   "Leeres Terrain muss leeren Statistikpuffer liefern")

    // Nach Rückkehr zur gefüllten Welt bleibt der Referenzpunkt intakt
    let diffAfter = renderer.differenceBytes(populated, scale: 0.01)
    XCTAssertEqual(diffAfter.count, populated.cfg.count * 4)
  }

  func testTerrainMaterialsHandleEmptyTerrain() {
    let empty = Terrain(allocating: renderConfig(n: 0), seed: 1337)
    let buffers = TerrainColorRenderer.buffers(empty)

    XCTAssertEqual(buffers.colors, [], "Leeres Terrain muss leeren Farbpuffer liefern")
    XCTAssertEqual(buffers.surfaces, [], "Leeres Terrain muss leeren Oberflächenpuffer liefern")

    let renderState = RenderState(geometryMode: true)
    let emptyOverlays = frameOverlays(renderState, empty)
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
        terrain, blend: 1.0, geometryMode: false,
        bandChannelFlags: [], bandCoverage: [])
    }

    // Basis ohne Kanäle als Referenz: terrain.meander.channels explizit leeren,
    // da Terrain(config:...) per seedMeander() bereits Kanäle anlegt.
    // Übersprungene Kanäle dürfen das Wasserfeld nicht verändern
    // (bei geometryMode: false stempeln gültige Kanäle in das Feld).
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
