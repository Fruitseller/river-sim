import XCTest

@testable import SimCore
@testable import SimRender

final class WaterRendererTests: XCTestCase {
  private func agedTerrain(years: Double, productionGrid: Bool = false) -> Terrain {
    var config = SimConfig()
    if !productionGrid {
      config.n = 192
      config.world = calibrationWorld
      config.rangeLandform = calibrationRangeLandform  // Großform vor #174
      config.meanderBelt = calibrationMeanderBelt      // Mäander-Mechanik vor #174
    }
    return agedWorld(config, years: years)
  }

  func testRibbonMeshIsPODDeterministicAndPhysicsNeutral() {
    let terrain = agedTerrain(years: 4000)
    let renderer = RiverRibbonRenderer()
    let heights = terrain.h

    XCTAssertGreaterThan(renderer.maxDelta(terrain), 1)
    let first: RibbonMesh = renderer.build(terrain, hscale: 24, lift: 0.35)
    XCTAssertEqual(terrain.h, heights)
    XCTAssertFalse(first.vertices.isEmpty, "Testwelt emittiert keine Flussbänder")
    XCTAssertEqual(first.colors.count, first.vertices.count)
    XCTAssertEqual(first.uvs.count, first.vertices.count)
    XCTAssertEqual(first.uv2s.count, first.vertices.count)
    XCTAssertEqual(first.indices.count % 3, 0)
    XCTAssertLessThan(first.indices.max()!, Int32(first.vertices.count))
    let _: SIMD3<Float> = first.vertices[0]
    let _: SIMD4<Float> = first.colors[0]
    let _: SIMD2<Float> = first.uvs[0]

    assertRibbonGeometry(ribbonGeometry(terrain, first, hscale: 24, lift: 0.35))

    let second = renderer.build(terrain, hscale: 24, lift: 0.35)
    XCTAssertEqual(first, second)
    renderer.markBuilt(terrain)
    XCTAssertEqual(renderer.maxDelta(terrain), 0)
    terrain.step(dtYears: 1000)
    XCTAssertGreaterThan(
      renderer.maxDelta(terrain), 0,
      "Mäander-Migration löst keinen Rebuild aus")
  }

  func testBuiltBandsAndRasterHandOverWithoutGapOrDoubleWater() {
    // Der Übergabe-Vertrag braucht junge Altarme im Bild. Die Seed-1337-Welt
    // mit der Großform aus #174 hat in Jahr 30.000 keinen offenen (auf dem
    // Linux-Runner, System-libm), mit dem Gürtel ebenso wenig (wenige Cutoffs,
    // Abnahmepunkt 13 offen) — geprüft wird hier die Übergabe Band ↔ Raster,
    // nicht die Mäander-Physik.
    var config = SimConfig()
    config.rangeLandform = calibrationRangeLandform
    config.meanderBelt = calibrationMeanderBelt
    // Ohne Lawinen-Abgang des Firns (#174): er verschiebt die Realisierung, und der
    // Wächter braucht in Jahr 30.000 junge Altarme (`TestCalibration`).
    config.pinIceBeforeAvalanche()
    // Delta-Schüttung (#174, Punkt 26) aus, aus demselben Grund: mit ihr
    // trug diese Realisierung in Jahr 30.000 keinen jungen Altarm (erste
    // Fassung des Passes).
    config.deltaTrapFraction = calibrationDeltaTrapFraction
    let terrain = agedWorld(config, years: 30_000)
    let ribbons = RiverRibbonRenderer()
    let mesh = ribbons.build(terrain, hscale: 24, lift: 0.35)
    XCTAssertFalse(mesh.stripStarts.isEmpty, "Testwelt emittiert keine Bänder")
    XCTAssertTrue(
      mesh.bandChannelFlags.contains(true),
      "Kein Kanal hat das Band-Gate passiert")
    XCTAssertEqual(mesh.bandCoverage.count, terrain.cfg.count)
    XCTAssertTrue(mesh.bandCoverage.allSatisfy { $0 >= 0 && $0 <= 1 })
    XCTAssertTrue(
      mesh.bandCoverage.contains { $0 > 0 },
      "Gebautes RibbonMesh meldet keine gemalte Deckung")

    let handover = bandRasterHandover(terrain, mesh)
    XCTAssertGreaterThan(handover.deltaCount, 0, "Testwelt emittiert keine Delta-Arme")
    XCTAssertGreaterThan(handover.oxbowCount, 0, "Testwelt emittiert keine Altarme")
    // Schranke 0.045 (Issue #108): die beiden Regeln der Übergabe lesen die
    // Wassersäule unterschiedlich — der Raster-Pfad ZELLWEISE (`rawWet[k]`,
    // Schwelle `lakeRawWetDepth`), der Band-Fade BILINEAR am Stützpunkt
    // (`lakeHandoverFade`, bewusst so: nearest-cell sprang an den Zellkanten um
    // bis zu 0.5 Deckkraft, s. Kommentar dort). An der Uferkante weichen sie
    // deshalb um einen Rest voneinander ab, und genau den deckelt diese Zahl.
    // Mit den tieferen Betten aus #108 ist der Pond-Gradient über eine Zelle
    // steiler und der Rest wuchs von ≤ 0.02 auf gemessen 0.024..0.032 — ein einzelner
    // Stützpunkt mit ~3 % Deckkraft, kein doppeltes Wasser. Die Obergrenze 0.045
    // deckelt diesen Übergangs-Rest mit Sicherheitsabstand (wie ein ECHTER Bruch
    // aussieht, ist in derselben Runde gemessen: der nicht ausgelieferte
    // Pfützen-Ausschluss in Flussbetten ließ stehendes Wasser im Bett stehen und
    // trieb diesen Wert auf 0.243). Weniger Rest-Deckkraft ist zulässig.
    // Die Bett-Inzision prüft ChannelIncision getrennt über die Terrain-Höhen.
    assertBandRasterHandover(handover, doubleWaterBound: 0.045)

    let field = WaterFieldRenderer()
    let coupled = field.bytes(
      terrain, blend: 1, geometryMode: true,
      bandChannelFlags: mesh.bandChannelFlags,
      bandCoverage: mesh.bandCoverage)
    XCTAssertEqual(coupled.count, terrain.cfg.count * 4)
    let uncoupled = WaterFieldRenderer().bytes(
      terrain, blend: 1, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertNotEqual(
      coupled, uncoupled,
      "Wasserfeld ignoriert das echte Band-Bauergebnis")
  }

  /// Produktionsnaher Pflicht-Wächter der Band-Geometrie und der Übergabe
  /// Band ↔ Raster (Issue #258). Bis #258 prüften `game/tests/river_ribbons.gd`
  /// und `water_geometry.gd` diese Aussagen in GDScript auf der Welt der
  /// Brücke; die Kalibrierwelten der beiden Tests oben (n = 192 bzw. gepinnte
  /// Großform, `SimConfig()`) sind eine andere Realisierung. Hier läuft die
  /// Welt GENAU wie in `SimNode`: `SimConfig.production`,
  /// `RenderContract.defaultSeed`, `SimConfig.productionSettleYears`, Frame
  /// über `RenderState` (also `RenderContract.heightScale`/`riverLift`) und
  /// das volle Render-Gitter (die Godot-Wächter riefen `setRenderGrid` nie).
  /// Jede Weltänderung meldet ihre Art an `RenderState.invalidate` wie
  /// `WorldSession.step` (`.advanced`) und `recomputeFlow` (`.edited`):
  /// `.edited` erzwingt den Band-Neubau im nächsten Frame, beendet laufende
  /// Übergänge und verwirft die Caches, genau wie auf dem Weg der Brücke.
  /// Die Kantenhöhen und den Glattheits-Vertrag nennen die Kommentare in
  /// `RiverRibbonRenderer` „gekippt auf eingelaufenen Welten" — genau die
  /// deckt dieser Lauf.
  ///
  /// Zwei Zustände, je mit den Jahren des gelöschten GDScript-Laufs:
  /// - A wie `river_ribbons.gd`: EIN `step(4000)` nach dem Einlauf, dann der
  ///   erste Frame; geprüft Kante je Kantenpaar ALLER Bandtypen (Fluss,
  ///   Delta, Altarm, wie die Schleife des alten Skripts), versunkene Mitte,
  ///   dazu nur auf Fluss-Bändern Rang, Breite, Alpha-Sprung im Land-Abschnitt.
  /// - B wie `water_geometry.gd`: 1000er-Schritte, ab Jahr 20.000 je Schritt
  ///   `recomputeFlow` + Frame, bis der erste Zustand Altarm- UND Delta-Bänder
  ///   trägt (höchstens 80.000); geprüft Mündungsspalt (wie dort nur mit
  ///   `insideOtherRiver` als Ausnahme), doppeltes Wasser und
  ///   Altarm-Kodierung.
  ///
  /// Gemessen auf dem M4 Max (macOS, 2026-12-19): A 106 Fluss-Bänder, größter
  /// Kanten-Rest 6,7e-6 (Vertrag 0,002), 0,5 % versunkene Mitten (Vertrag
  /// 10 %), Alpha-Sprung 0,35 (Vertrag 0,40); B ist Jahr 20.000 (Bänder
  /// {Fluss 119, Delta 35, Altarm 1}), Mündungsspalte 0, doppeltes Wasser 0,0.
  /// Laufzeit 12,8 s (M4 Max, release), auf dem CI-Runner 23,7 s; EINE
  /// Generierung, B fährt einen Klon über `WorldSnapshot`
  /// (`docs/ci-measurements.md`).
  func testProductionWorldRibbonsHoldGeometryAndHandover() throws {
    // EINE Generierung: B startet von einem Klon über den Speicherstand.
    // Dass der Rundlauf bit-gleich ist, prüfen `FingerprintTests` und
    // `WorldSnapshotTests`; A und B starten damit vom selben Zustand wie
    // zwei getrennte Generierungen, die Generierung ist deterministisch.
    let ribbonWorld = Terrain(
      config: SimConfig.production, seed: RenderContract.defaultSeed,
      settleYears: SimConfig.productionSettleYears)
    let settled = try WorldSnapshot.encode(ribbonWorld)

    // A — `river_ribbons.gd`.
    let ribbonRender = RenderState(geometryMode: true)
    ribbonWorld.step(dtYears: 4000)
    ribbonRender.invalidate(ribbonWorld, .advanced)
    let water = frameOverlays(ribbonRender, ribbonWorld, now: 1).water
    let ribbonMesh = ribbonRender.riverRibbonMesh
    let geometry = ribbonGeometry(
      ribbonWorld, ribbonMesh,
      hscale: RenderContract.heightScale, lift: RenderContract.riverLift)
    print("Produktion A (4000 J.):", geometry)
    assertRibbonGeometry(geometry)
    // Versunkene Mitte gegen die gerenderte Fläche samt See-Gate, wie
    // `RibbonFloatTests.testRibbonWaterlineDoesNotFloat`; die Schranke ist
    // die des gelöschten GDScript-Laufs (≤ 10 % der Mitten).
    let float = RibbonFloat.measure(ribbonWorld, mesh: ribbonMesh, water: water)
    print(RibbonFloat.report(float, label: "Produktion A (4000 J.)"))
    // Stichprobe wie im gelöschten `river_ribbons.gd` (≥ 1000 Land-Paare);
    // gemessen 14.310 Mitten.
    XCTAssertGreaterThanOrEqual(float.centerPoints, 1000)
    XCTAssertLessThanOrEqual(
      Double(float.sunk), 0.10 * Double(float.centerPoints),
      "Bandmitte verschwindet unter dem Gelände")

    // B — `water_geometry.gd`.
    let handoverWorld = try WorldSnapshot.decode(settled)
    let handoverRender = RenderState(geometryMode: true)
    var now = 1.0
    var years = 0.0
    var handover: BandRasterHandover?
    while years < 80_000 {
      handoverWorld.step(dtYears: 1000)
      handoverRender.invalidate(handoverWorld, .advanced)
      years += 1000
      guard years >= 20_000 else { continue }
      handoverWorld.recomputeFlowAfterEdit()
      handoverRender.invalidate(handoverWorld, .edited)
      now += 1
      _ = handoverRender.frame(handoverWorld, .settled, now: now)
      let candidate = bandRasterHandover(
        handoverWorld, handoverRender.riverRibbonMesh, joinOverlap: false)
      if candidate.oxbowCount > 0 && candidate.deltaCount > 0 {
        handover = candidate
        break
      }
    }
    guard let handover else {
      return XCTFail("Kein Zustand bis Jahr 80.000 trägt Altarm- UND Delta-Bänder")
    }
    print("Produktion B (\(Int(years)) J.):", handover)
    // Schranke 0,02 wie im gelöschten `water_geometry.gd` (gemessen 0,0 im
    // Zustand B); die Kalibrierwelt braucht 0,045 (s. Test oben, #108). Im
    // Zustand A stand der Rest bei 0,026 — der Godot-Wächter prüfte dort nie,
    // die Schranke gilt für B.
    assertBandRasterHandover(handover, doubleWaterBound: 0.02)
  }

  // MARK: - Band-Verträge als Helfer (Issue #258)
  //
  // Die Kalibrierwelten oben und der Produktionswächter
  // (`testProductionWorldRibbonsHoldGeometryAndHandover`) prüfen mit DENSELBEN Helfern; Überhöhung
  // und Anhebung sind Parameter, damit die Produktionswelt mit
  // `RenderContract.heightScale`/`riverLift` rechnet statt mit Literalen.

  /// Messwerte des Kanten-, Rang-, Breiten- und Glattheits-Vertrags eines
  /// gebauten Meshes. Die Kante prüft jeden Bandtyp (Fluss, Delta, Altarm
  /// laufen durch dasselbe `emitRibbon`), Rang, Breite und Alpha-Sprung nur
  /// die Fluss-Bänder, wie im gelöschten `river_ribbons.gd`.
  struct RibbonGeometry {
    var riverStrips = 0
    /// Delta- und Altarm-Bänder, nur auf der Kante geprüft.
    var otherStrips = 0
    var edgePairs = 0
    /// Größter Rest je Kante: min(Überstand übers Gelände, Abstand zum
    /// Wasserspiegel) — Vertrag ≤ 0,002.
    var maximumEdgeError = 0.0
    var edgeFailures = 0
    var firstEdgeFailure: String?
    var stripsWithoutRank = 0
    var minimumWidth = Float.greatestFiniteMagnitude
    var maximumWidth: Float = 0
    var maximumLandAlphaJump: Float = 0
  }

  func ribbonGeometry(
    _ terrain: Terrain, _ mesh: RibbonMesh, hscale: Double, lift: Double
  ) -> RibbonGeometry {
    var out = RibbonGeometry()
    let n = terrain.cfg.n
    let half = terrain.cfg.world * 0.5
    let cellSize = terrain.cfg.cellSize
    for strip in mesh.stripStarts.indices {
      let start = Int(mesh.stripStarts[strip])
      let end =
        strip + 1 < mesh.stripStarts.count
        ? Int(mesh.stripStarts[strip + 1]) : mesh.vertices.count
      let kind = mesh.uv2s[start].x
      let isRiver = kind < Float(WaterRender.ribbonDeltaLo)
      if isRiver { out.riverStrips += 1 } else { out.otherStrips += 1 }
      var maximumRank: Float = 0
      var previousLandAlpha: Float?
      for vertex in stride(from: start, to: end, by: 2) {
        let left = mesh.vertices[vertex]
        let right = mesh.vertices[vertex + 1]
        let dx = left.x - right.x
        let dz = left.z - right.z
        let width = (dx * dx + dz * dz).squareRoot()
        if isRiver {
          out.minimumWidth = min(out.minimumWidth, width)
          out.maximumWidth = max(out.maximumWidth, width)
          maximumRank = max(maximumRank, mesh.colors[vertex].z)
        }
        let middle = (left + right) * 0.5
        let centerX = (Double(middle.x) + half) / cellSize
        let centerZ = (Double(middle.z) + half) / cellSize
        let leftX = (Double(left.x) + half) / cellSize
        let leftZ = (Double(left.z) + half) / cellSize
        let rightX = (Double(right.x) + half) / cellSize
        let rightZ = (Double(right.z) + half) / cellSize
        let centerHeight = bilinear(terrain.h, centerX, centerZ, n: n) * hscale
        let crossTolerance = Double(width) * 0.5 * WaterRender.ribbonMaxCrossSlope
        // Land-Kante (Look-Iteration 13, Issue #233): nie über der
        // Wand-Grenze (Zentrum + Querneigung + `lift`) und nie zugleich über
        // dem eigenen Gelände + `ribbonWaterlineLift` UND dem Wasserlinien-
        // Ziel: tiefstes Gelände über der Spanne der verrauschten Wasserlinie
        // + `ribbonWaterlineLift` + höchstens `ribbonCenterRaiseMax`, aber
        // nie über dem Wasserspiegel der Mitte (Zentrum + `lift`). Bis zum
        // Review Neon Nr. 6 stand hier statt des Ziels der Spiegel der Mitte
        // allein — auf ebenem Talboden durfte die Kante damit wieder die
        // alte Platte (Gelände + 0,35) tragen. Senken darf sie sich, heben
        // nicht; ob die Wasserlinie dazwischen schwebt und ob die Bandmitte
        // versinkt, misst `RibbonFloatTests`.
        let alpha = Double(mesh.colors[vertex].w)
        let reach = max(WaterRender.ribbonWaterlineReachMin,
                        WaterRender.ribbonWaterlineReach * WaterRender.ribbonVisibleWidth(alpha))
        func waterlineGround(_ ex: Double, _ ez: Double) -> Double {
          var g = Double.infinity
          for f in [WaterRender.ribbonWaterlineInner, 0.5 * (1 + WaterRender.ribbonWaterlineInner), 1.0] {
            let r = reach * f
            g = min(g, bilinear(terrain.h, centerX + (ex - centerX) * r,
                                centerZ + (ez - centerZ) * r, n: n) * hscale)
          }
          return g
        }
        func landEdgeExcess(_ x: Double, _ z: Double, _ y: Double) -> Double {
          let ground = bilinear(terrain.h, x, z, n: n) * hscale
          // Über seichtem See hebt das Band nur anteilig zum Spiegel (wie der
          // Terrain-Shader, `geometryLift*`): höchstens bis Spiegel + Hauch.
          let ci = min(max(Int(centerX.rounded()), 0), n - 1)
          let cj = min(max(Int(centerZ.rounded()), 0), n - 1)
          let lake = terrain.waterLevel[cj * n + ci] * hscale + WaterRender.ribbonLakeSurfaceLift
          let wall = y - max(centerHeight + crossTolerance + lift, lake)
          // Look-Iteration 14: die Gerade zwischen den Wasserlinien hebt sich
          // um bis zu `ribbonCenterRaiseMax`, wenn Gelände in der Bandmitte
          // sonst durchs Wasser stäche.
          let target = min(centerHeight + lift,
                           waterlineGround(x, z) + WaterRender.ribbonWaterlineLift
                             + WaterRender.ribbonCenterRaiseMax)
          let float = y - max(target, ground + WaterRender.ribbonWaterlineLift, lake)
          return max(wall, float, 0)
        }
        // JE KANTE Gelände oder Spiegel (Befund #174): ein Stützpunkt auf
        // Wasser liegt nie unter seiner Land-Höhe (Maximum aus beiden, s.
        // `emitRibbon`), im flachen Ufersaum trägt deshalb eine Kante das
        // Gelände und die andere den Spiegel.
        let leftWaterError = waterSurfaceError(
          terrain, gridX: centerX, gridZ: centerZ, renderedY: Double(left.y), hscale: hscale)
        let rightWaterError = waterSurfaceError(
          terrain, gridX: centerX, gridZ: centerZ, renderedY: Double(right.y), hscale: hscale)
        out.edgePairs += 1
        for (side, x, z, y, waterError) in [
          ("links", leftX, leftZ, Double(left.y), leftWaterError),
          ("rechts", rightX, rightZ, Double(right.y), rightWaterError),
        ] {
          let error = min(landEdgeExcess(x, z, y), waterError)
          out.maximumEdgeError = max(out.maximumEdgeError, error)
          if error > 0.002 {
            out.edgeFailures += 1
            if out.firstEdgeFailure == nil {
              out.firstEdgeFailure = String(
                format: "Band %d (Typ %.2f), Stützpunkt %d, Kante %@ bei Zelle (%.2f, %.2f): Rest %.4f",
                strip, kind, vertex, side, x, z, error)
            }
          }
        }
        guard isRiver else { continue }
        let waterError = min(leftWaterError, rightWaterError)
        if waterError <= 0.05 {
          previousLandAlpha = nil
        } else {
          if let previousLandAlpha {
            out.maximumLandAlphaJump = max(
              out.maximumLandAlphaJump,
              abs(mesh.colors[vertex].w - previousLandAlpha))
          }
          previousLandAlpha = mesh.colors[vertex].w
        }
      }
      if isRiver && maximumRank < Float(WaterRender.ribbonMinimumRank) {
        out.stripsWithoutRank += 1
      }
    }
    return out
  }

  func assertRibbonGeometry(
    _ g: RibbonGeometry, file: StaticString = #filePath, line: UInt = #line
  ) {
    XCTAssertGreaterThan(g.riverStrips, 0, file: file, line: line)
    XCTAssertEqual(
      g.edgeFailures, 0,
      "Bandkante liegt weder im Gelände noch auf dem Wasserspiegel (\(g.edgeFailures) "
        + "von \(2 * g.edgePairs) Kanten, max. \(g.maximumEdgeError)); zuerst: "
        + (g.firstEdgeFailure ?? "–"), file: file, line: line)
    XCTAssertEqual(g.stripsWithoutRank, 0, "Band ohne Strahler-3-Anschluss", file: file, line: line)
    XCTAssertGreaterThan(
      g.maximumWidth / max(g.minimumWidth, 1e-6), 1.5,
      "Bandbreite folgt dem Abfluss nicht", file: file, line: line)
    XCTAssertLessThanOrEqual(
      g.maximumLandAlphaJump, 0.40,
      "Segmentierte Alpha-Spitze im Land-Abschnitt eines Bands", file: file, line: line)
  }

  /// Messwerte der Übergabe Band ↔ Raster (Issue #34): Mündungsspalt,
  /// doppeltes Wasser, Typ-Kanal und Altarm-Kodierung.
  struct BandRasterHandover {
    var riverCount = 0
    var deltaCount = 0
    var oxbowCount = 0
    var unknownKinds: [Float] = []
    /// Größte Abweichung der Altarm-Strömungsrichtung von 0,5 (Stillwasser).
    var oxbowDirectionError: Float = 0
    var oxbowMaximumAlpha: Float = 0
    /// Größte Fluss-Deckkraft über Raster-Seewasser (`lakeRawWetDepth`).
    var deepestRiverAlpha: Float = 0
    var mouthGaps = 0
  }

  /// `joinOverlap`: die Zubringer-Ausnahme (Fall 2 unten) zulassen. Die
  /// Produktionswelt prüft ohne sie, wie der gelöschte `water_geometry.gd`
  /// (dort war `_inside_other_river` die einzige Ausnahme).
  func bandRasterHandover(
    _ terrain: Terrain, _ mesh: RibbonMesh, joinOverlap: Bool = true
  ) -> BandRasterHandover {
    var out = BandRasterHandover()
    for strip in mesh.stripStarts.indices {
      let start = Int(mesh.stripStarts[strip])
      let end =
        strip + 1 < mesh.stripStarts.count
        ? Int(mesh.stripStarts[strip + 1]) : mesh.vertices.count
      let kind = mesh.uv2s[start].x
      switch kind {
      case Float(WaterRender.ribbonKindRiver):
        out.riverCount += 1
      case Float(WaterRender.ribbonKindDelta):
        out.deltaCount += 1
      case Float(WaterRender.ribbonKindOxbow):
        out.oxbowCount += 1
        for vertex in stride(from: start, to: end, by: 2) {
          out.oxbowDirectionError = max(
            out.oxbowDirectionError,
            abs(mesh.colors[vertex].x - 0.5), abs(mesh.colors[vertex].y - 0.5))
          out.oxbowMaximumAlpha = max(out.oxbowMaximumAlpha, mesh.colors[vertex].w)
        }
      default:
        out.unknownKinds.append(kind)
      }
      guard kind == Float(WaterRender.ribbonKindRiver) else { continue }

      for vertex in stride(from: start, to: end, by: 2) {
        let cell = cellIndex(mesh.vertices[vertex], mesh.vertices[vertex + 1], terrain)
        if pondDepth(terrain, cell) >= WaterRender.lakeRawWetDepth {
          out.deepestRiverAlpha = max(out.deepestRiverAlpha, mesh.colors[vertex].w)
        }
      }

      let last = end - 2
      let cell = cellIndex(mesh.vertices[last], mesh.vertices[last + 1], terrain)
      if isMouthWater(terrain, cell) { continue }
      // Kein Spalt, wenn ein ANDERES Band das Ende aufnimmt; das eigene zählt
      // nie, sonst hielte ein Band ohne Enden-Taper sich selbst für den
      // Zusammenfluss. Das Max-Feld `bandCoverage` taugt dafür allein nicht:
      // an seinen eigenen Zellen überdeckt der Zubringer den Hauptlauf. Zwei
      // Fälle, je mit eigener Prüfung:
      // 1. Der Lauf blendet auf Deckkraft 0 aus und geht als nächster Strip
      //    weiter (derselbe Kanal), oder sein Ende liegt in einem fremden
      //    Band: `insideOtherRiver`, geometrisch, nur der eigene STRIP
      //    ausgenommen (Port von `_inside_other_river` aus water_geometry.gd).
      // 2. Ein Zubringer mündet in einen größeren Lauf
      //    (`WaterRender.ribbonJoin*`) und läuft `ribbonJoinOverlapCells`
      //    über den Eintritt hinaus, bei schmalem Hauptlauf bis neben dessen
      //    Band (Kalibrierwelt: fremd 0,77 … 1,0 in 1–2 Zellen). Gesucht wird
      //    deshalb in diesem Umkreis eine Zelle, die ein FREMDER Kanal
      //    (`bandOwner`, eigener Kanal = häufigster Besitzer entlang der
      //    Mittellinie) zu `ribbonJoinCoverage` deckt. Nur auf der
      //    Kalibrierwelt (`joinOverlap`); die Produktionswelt braucht ihn
      //    nicht und prüft damit so streng wie der frühere Godot-Wächter.
      let endPoint = (mesh.vertices[last] + mesh.vertices[last + 1]) * 0.5
      if insideOtherRiver(mesh, ownStrip: strip, point: endPoint, cellSize: terrain.cfg.cellSize) {
        continue
      }
      if !joinOverlap {
        if mouthGapDownstream(terrain, from: cell) { out.mouthGaps += 1 }
        continue
      }
      var votes: [Int32: Int] = [:]
      for vertex in stride(from: start, to: end, by: 2) {
        let owner = mesh.bandOwner[cellIndex(mesh.vertices[vertex], mesh.vertices[vertex + 1], terrain)]
        if owner >= 0 { votes[owner, default: 0] += 1 }
      }
      let own = votes.max { $0.value < $1.value || ($0.value == $1.value && $0.key > $1.key) }?.key
      let n = terrain.cfg.n, reach = WaterRender.ribbonJoinOverlapCells
      var joinsOther = false
      for j in max(0, cell / n - reach)...min(n - 1, cell / n + reach) where !joinsOther {
        for i in max(0, cell % n - reach)...min(n - 1, cell % n + reach) {
          let k = j * n + i
          if mesh.bandOwner[k] >= 0, mesh.bandOwner[k] != own,
             mesh.bandCoverage[k] >= WaterRender.ribbonJoinCoverage {
            joinsOther = true
            break
          }
        }
      }
      if joinsOther { continue }
      if mouthGapDownstream(terrain, from: cell) { out.mouthGaps += 1 }
    }
    return out
  }

  /// Erreicht der D8-Lauf ab `cell` binnen `mouthSearchCells` Wasser, endet
  /// das Band davor: ein Mündungsspalt.
  func mouthGapDownstream(_ terrain: Terrain, from start: Int) -> Bool {
    var cell = start
    for _ in 0..<WaterRender.mouthSearchCells {
      let receiver = terrain.receiver[cell]
      if receiver < 0 { return false }
      cell = Int(receiver)
      if isMouthWater(terrain, cell) { return true }
    }
    return false
  }

  /// Selbsttest für `insideOtherRiver` (Port von
  /// `_check_inside_other_river_guard` aus water_geometry.gd): das eigene
  /// Band, schwach deckende Segmente (< `ribbonJoinCoverage`), unsichtbare
  /// Quellenanfänge, degenerierte Nullbreiten und Punkte hinter dem offenen
  /// Bandende dürfen die Spaltprüfung nicht überspringen; ein deckendes
  /// Fremdsegment schon.
  func testInsideOtherRiverIgnoresOwnWeakAndDegenerateBands() {
    let cs = 2.0
    func v(_ x: Float, _ z: Float) -> SIMD3<Float> { SIMD3(x, 0, z) }
    let low = Float(WaterRender.ribbonJoinCoverage) * 0.5
    let vertices: [SIMD3<Float>] = [
      // Strip 0 (eigen): voll deckend am Ursprung.
      v(0, -2), v(0, 2), v(4, -2), v(4, 2),
      // Strip 1: fremd, aber schwach deckend.
      v(0, -2), v(0, 2), v(4, -2), v(4, 2),
      // Strip 2: fremd, Quellenanfang (Breite 0, Deckkraft 0) bei x = 6,
      // deckendes Segment ab x = 14 … 18 (der Quellenpunkt liegt außerhalb
      // dessen Überhangs hw + cs).
      v(6, 0), v(6, 0), v(14, -2), v(14, 2), v(18, -2), v(18, 2),
      // Strip 3: fremd, Deckkraft 1, aber Halbbreite 0 bei x = 30 … 34.
      v(30, 0), v(30, 0), v(34, 0), v(34, 0),
    ]
    let alphas: [Float] = [1, 1, 1, 1, low, low, low, low, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1]
    let mesh = RibbonMesh(
      vertices: vertices, colors: alphas.map { SIMD4(0.5, 0.5, 1, $0) },
      uv2s: Array(repeating: SIMD2(Float(WaterRender.ribbonKindRiver), 0), count: vertices.count),
      stripStarts: [0, 4, 8, 14])
    XCTAssertFalse(insideOtherRiver(mesh, ownStrip: 0, point: v(2, 0), cellSize: cs),
                   "eigenes oder zu schwach deckendes Band")
    XCTAssertFalse(insideOtherRiver(mesh, ownStrip: 0, point: v(6, 0), cellSize: cs),
                   "unsichtbarer Quellenanfang (Deckkraft 0, Breite 0)")
    XCTAssertFalse(insideOtherRiver(mesh, ownStrip: 0, point: v(19.5, 0), cellSize: cs),
                   "Punkt hinter offenem Bandende")
    XCTAssertFalse(insideOtherRiver(mesh, ownStrip: 0, point: v(32, 0), cellSize: cs),
                   "degeneriertes Band mit Halbbreite 0")
    XCTAssertTrue(insideOtherRiver(mesh, ownStrip: 0, point: v(16, 1), cellSize: cs),
                  "gedeckter Zusammenfluss im Hauptlauf")
  }

  /// Liegt `point` in einem ANDEREN Fluss-Strip als `ownStrip`, der dort zu
  /// mindestens `ribbonJoinCoverage` deckt? Port von `_inside_other_river`
  /// (water_geometry.gd, bis #258): Spiegelbild von
  /// `RiverRibbonRenderer.stampCoverage` und `joinPath`, Segment zwischen zwei
  /// Kantenpaaren mit linear interpolierter Halbbreite und Deckkraft, halbe
  /// Zelle Längsüberhang an offenen Enden. QUER gilt `hw + cellSize` statt
  /// `hw + halbe Zelle`: gefragt ist der exakte Endpunkt, `stampCoverage`
  /// urteilt über Zellmitten. Unsichtbare Quellenanfänge (Halbbreite 0) und
  /// schwach deckende Ausläufer zählen nicht.
  func insideOtherRiver(_ mesh: RibbonMesh, ownStrip: Int, point: SIMD3<Float>,
                        cellSize: Double) -> Bool {
    let px = Double(point.x), pz = Double(point.z)
    let join = Float(WaterRender.ribbonJoinCoverage)
    for strip in mesh.stripStarts.indices where strip != ownStrip {
      let from = Int(mesh.stripStarts[strip])
      guard mesh.uv2s[from].x == Float(WaterRender.ribbonKindRiver) else { continue }
      let to = strip + 1 < mesh.stripStarts.count ? Int(mesh.stripStarts[strip + 1]) : mesh.vertices.count
      for q in stride(from: from, to: to - 3, by: 2) {
        let a0 = mesh.colors[q].w, a1 = mesh.colors[q + 2].w
        if max(a0, a1) < join { continue }
        func halfWidth(_ v: Int) -> Double {
          let dx = Double(mesh.vertices[v].x - mesh.vertices[v + 1].x)
          let dz = Double(mesh.vertices[v].z - mesh.vertices[v + 1].z)
          return (dx * dx + dz * dz).squareRoot() * 0.5
        }
        let hw0 = halfWidth(q), hw1 = halfWidth(q + 2)
        if max(hw0, hw1) <= 0 { continue }
        let m0x = Double(mesh.vertices[q].x + mesh.vertices[q + 1].x) * 0.5
        let m0z = Double(mesh.vertices[q].z + mesh.vertices[q + 1].z) * 0.5
        let dx = Double(mesh.vertices[q + 2].x + mesh.vertices[q + 3].x) * 0.5 - m0x
        let dz = Double(mesh.vertices[q + 2].z + mesh.vertices[q + 3].z) * 0.5 - m0z
        let len2 = dx * dx + dz * dz
        let tRaw = len2 > 1e-12 ? ((px - m0x) * dx + (pz - m0z) * dz) / len2 : 0
        let overhang = len2 > 1e-12 ? 0.5 * cellSize / len2.squareRoot() : 0
        if q == from && tRaw < -overhang { continue }
        if q + 2 == to - 2 && tRaw > 1 + overhang { continue }
        let t = min(max(tRaw, 0), 1)
        let alpha = Double(a0) + (Double(a1) - Double(a0)) * t
        let hw = hw0 + (hw1 - hw0) * t
        let ex = px - (m0x + dx * t), ez = pz - (m0z + dz * t)
        if alpha >= Double(join), hw > 0, (ex * ex + ez * ez).squareRoot() <= hw + cellSize {
          return true
        }
      }
    }
    return false
  }

  func assertBandRasterHandover(
    _ h: BandRasterHandover, doubleWaterBound: Float,
    file: StaticString = #filePath, line: UInt = #line
  ) {
    XCTAssertGreaterThan(h.riverCount, 0, file: file, line: line)
    XCTAssertEqual(h.unknownKinds, [], "Unbekannter Bandtyp", file: file, line: line)
    XCTAssertLessThanOrEqual(
      h.oxbowDirectionError, 0.002, "Altarm ohne Stillwasser-Kodierung", file: file, line: line)
    XCTAssertLessThanOrEqual(
      h.oxbowMaximumAlpha, Float(WaterRender.oxbowMaximumOpacity + 0.001),
      file: file, line: line)
    XCTAssertLessThanOrEqual(
      h.deepestRiverAlpha, doubleWaterBound,
      "Band und Raster malen tiefes Wasser doppelt", file: file, line: line)
    XCTAssertEqual(h.mouthGaps, 0, "Flussband endet vor erreichbarem Wasser", file: file, line: line)
  }

  private func cellIndex(
    _ left: SIMD3<Float>, _ right: SIMD3<Float>,
    _ terrain: Terrain
  ) -> Int {
    let middle = (left + right) * 0.5
    let cellSize = terrain.cfg.cellSize
    let half = terrain.cfg.world * 0.5
    let i = min(
      max(Int(((Double(middle.x) + half) / cellSize).rounded()), 0),
      terrain.cfg.n - 1)
    let j = min(
      max(Int(((Double(middle.z) + half) / cellSize).rounded()), 0),
      terrain.cfg.n - 1)
    return j * terrain.cfg.n + i
  }

  private func waterSurfaceError(
    _ terrain: Terrain, gridX: Double, gridZ: Double, renderedY: Double, hscale: Double
  ) -> Double {
    var best = abs(
      renderedY
        - (terrain.cfg.sea * hscale + WaterRender.ribbonSeaSurfaceSink))
    for i in cellCandidates(gridX, n: terrain.cfg.n) {
      for j in cellCandidates(gridZ, n: terrain.cfg.n) {
        let expected =
          terrain.waterLevel[j * terrain.cfg.n + i] * hscale
          + WaterRender.ribbonLakeSurfaceLift
        best = min(best, abs(renderedY - expected))
      }
    }
    return best
  }

  private func cellCandidates(_ coordinate: Double, n: Int) -> [Int] {
    let base = min(max(Int(coordinate.rounded()), 0), n - 1)
    var candidates = [base]
    let fraction = coordinate - floor(coordinate)
    if abs(fraction - 0.5) < 0.001 {
      candidates.append(min(max(base + (fraction >= 0.5 ? -1 : 1), 0), n - 1))
    }
    return candidates
  }

  private func bilinear(_ field: [Double], _ x: Double, _ z: Double, n: Int) -> Double {
    let clampedX = min(max(x, 0), Double(n - 1))
    let clampedZ = min(max(z, 0), Double(n - 1))
    let i0 = min(Int(clampedX), n - 2)
    let j0 = min(Int(clampedZ), n - 2)
    let fx = clampedX - Double(i0)
    let fz = clampedZ - Double(j0)
    let index = j0 * n + i0
    return field[index] * (1 - fx) * (1 - fz)
      + field[index + 1] * fx * (1 - fz)
      + field[index + n] * (1 - fx) * fz
      + field[index + n + 1] * fx * fz
  }

  /// Wasser für die Mündungsprüfung, wie im früheren `water_geometry.gd`
  /// (`_is_water`): jede Zelle unter dem Meeresspiegel, sonst Wassersäule
  /// über `pondContourLo`. Seit #174 endet ein Band auf den ersten, kaum
  /// überfluteten Meereszellen; auf dem Linux-Runner lag das Ende bei Seed
  /// 1337, Jahr 20.000, auf `sea − 0,0002`, und erst drei Zellen weiter griff
  /// die Kontur-Schwelle. Nur über die Wassersäule gezählt, galt dieses Ende
  /// als offen und die Suche stromab meldete einen Spalt.
  private func isMouthWater(_ terrain: Terrain, _ index: Int) -> Bool {
    terrain.h[index] < terrain.cfg.sea || pondDepth(terrain, index) > WaterRender.pondContourLo
  }

  private func pondDepth(_ terrain: Terrain, _ index: Int) -> Double {
    if terrain.h[index] <= terrain.cfg.sea {
      return terrain.cfg.sea - terrain.h[index]
    }
    if terrain.waterLevel[index] > terrain.cfg.sea {
      return terrain.waterLevel[index] - terrain.h[index]
    }
    return 0
  }

  /// Abfluss-Feld fürs Shader-Detail (PR #106): die kosmetischen Rinnen des
  /// Terrain-Shaders bündeln sich in ECHTEN Abflussbahnen; ohne die Bindung
  /// degenerierte der Layer auf der gealterten Welt zu einem uniformen
  /// Tapeten-Muster. Hier das Kalibrier-Verhalten plus die Feld-Eigenschaften.
  func testFlowDetailFieldFollowsRealDischarge() {
    let creek = SimConfig().renderMinCells
    let floor = WaterRender.flowDetailFloorCells
    // 0 unter dem Floor (Einzelzellen-Abfluss ist Rauschen) …
    XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: 0, creekCells: creek), 0)
    XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: floor, creekCells: creek), 0)
    // … monoton dazwischen …
    let mid = WaterRender.flowDetailIntensity(dischargeCells: 30, creekCells: creek)
    XCTAssertGreaterThan(mid, 0)
    XCTAssertLessThan(mid, WaterRender.flowDetailIntensity(dischargeCells: 100, creekCells: creek))
    // … und gesättigt ab der Render-Schwelle (dort malt das sichtbare Wasser).
    XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: creek, creekCells: creek), 1)
    XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: creek * 50, creekCells: creek), 1)

    let terrain = agedTerrain(years: 4000)
    let renderer = WaterFieldRenderer()
    let heights = terrain.h
    let field = renderer.flowDetailField(terrain)
    XCTAssertEqual(terrain.h, heights, "Render-Ableitung ändert die Physik nicht")
    XCTAssertEqual(field.count, terrain.cfg.count)
    var seaNonZero = 0
    var levels = Set<UInt8>()
    for k in 0..<field.count {
      if terrain.h[k] <= terrain.cfg.sea, field[k] != 0 { seaNonZero += 1 }
      levels.insert(field[k])
    }
    XCTAssertEqual(seaNonZero, 0, "Meer-Zellen tragen kein Detail-Gewicht")
    XCTAssertGreaterThan(levels.count, 8,
                         "Feld trägt eine Abfluss-HIERARCHIE, keine Binär-Maske")
    XCTAssertEqual(field, renderer.flowDetailField(terrain), "deterministisch pro Zustand")
  }

  /// Prüft, dass `WaterFieldRenderer.bytes` deterministisch auswertet — sowohl
  /// für den normalen EWMA-Pfad, den ungefilterten Pfad (`deferTail: true`) als
  /// auch den Legacy-Stempelmodus (`geometryMode: false`), und pinnt den Inhalt
  /// über eine Gegenprobe (Normal vs. deferTail sowie sequenzielle Referenz).
  func testWaterFieldBytesIsDeterministicAndSupportsDeferTail() {
    let terrain = agedTerrain(years: 4000)
    let renderer = WaterFieldRenderer()
    let heights = terrain.h

    let normalFirst = renderer.bytes(
      terrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(normalFirst.count, terrain.cfg.count * 4)
    XCTAssertEqual(terrain.h, heights, "Render-Aufbereitung darf Terrain nicht verändern")

    let normalSecond = renderer.bytes(
      terrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(normalFirst, normalSecond, "Normaler Pfad muss bit-deterministisch sein")

    let deferred = renderer.bytes(
      terrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [], deferTail: true)
    XCTAssertEqual(deferred.count, terrain.cfg.count * 4)
    XCTAssertEqual(
      deferred,
      renderer.bytes(
        terrain, blend: 1.0, geometryMode: true,
        bandChannelFlags: [], bandCoverage: [], deferTail: true),
      "deferTail-Pfad muss deterministisch sein")

    // Finding 1: Abdeckungslücke für den Legacy-Pfad (geometryMode == false) schließen.
    // Genau diese Schleife (u. a. Altarm-Overlay) wurde parallelisiert und muss
    // bit-deterministisch sein.
    let legacyFirst = renderer.bytes(
      terrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(legacyFirst.count, terrain.cfg.count * 4)

    let legacySecond = renderer.bytes(
      terrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(legacyFirst, legacySecond, "Legacy-Pfad (geometryMode: false) muss bit-deterministisch sein")

    // Finding 2: Gegenprobe auf Inhalt — Regressionen der Parallelisierung
    // (z. B. fehlerhafte Chunk-Grenzen, doppelt oder gar nicht geschriebene Zellen)
    // pinnen, anstatt nur Doppel-Läufe gegen sich selbst zu vergleichen.
    //
    // 1. Normal- vs deferTail-Pfad:
    //    - Die Richtungsvektoren (Kanäle 2 & 3) werden bei blend == 1.0 weder durch EWMA
    //      noch durch Blur verändert und müssen an jeder Zelle bit-identisch sein.
    //    - Der Normal-Pfad wendet blurMax auf Fluss (Kanal 0) und See (Kanal 1) an;
    //      dadurch muss an jeder Zelle normal >= deferred gelten.
    //    - Durch die Weichzeichnung müssen an den Gewässerrändern Zellen existieren,
    //      an denen der Normal-Pfad echt größer als der ungefilterte Pfad ist.
    XCTAssertNotEqual(
      normalFirst, deferred,
      "deferTail-Pfad (ungefiltert) muss sich vom normalen Pfad (geblurrt) unterscheiden")

    var firstMismatch: String?
    var blurExpandedRiver = false
    var blurExpandedLake = false
    var nonZeroRiver = false
    var nonZeroLake = false
    var hasNonTrivialFlow = false
    var verifiedDryCells = 0
    var verifiedNonTrivialDrainage = 0

    let n = terrain.cfg.n
    for k in 0..<terrain.cfg.count {
      let o = k * 4
      let normRiver = normalFirst[o]
      let defRiver = deferred[o]
      let normLake = normalFirst[o + 1]
      let defLake = deferred[o + 1]
      let normDx = normalFirst[o + 2]
      let defDx = deferred[o + 2]
      let normDz = normalFirst[o + 3]
      let defDz = deferred[o + 3]

      if normRiver > 0 { nonZeroRiver = true }
      if normLake > 0 { nonZeroLake = true }
      if defDx != 127 || defDz != 127 { hasNonTrivialFlow = true }

      if normDx != defDx || normDz != defDz {
        firstMismatch = "Strömungsvektoren ungleich an Zelle \(k): norm=(\(normDx),\(normDz)) def=(\(defDx),\(defDz))"
        break
      }
      if normRiver < defRiver {
        firstMismatch = "Fluss-Intensität verringert an Zelle \(k): norm=\(normRiver) def=\(defRiver)"
        break
      }
      if normLake < defLake {
        firstMismatch = "See-Intensität verringert an Zelle \(k): norm=\(normLake) def=\(defLake)"
        break
      }

      if normRiver > defRiver { blurExpandedRiver = true }
      if normLake > defLake { blurExpandedLake = true }

      // 2. Sequenzielle Referenzschleife: Wo kein Wasser vorliegt (Fluss == 0 und See == 0),
      //    ist kein Stempel aktiv (mstamp == false). Hier muss die gepackte Richtung exakt
      //    der D8-Nachbardifferenz zu terrain.receiver entsprechen.
      if defRiver == 0 && defLake == 0 {
        let r = terrain.receiver[k]
        let expectedDx = r >= 0 ? Double(Int(r) % n - k % n) : 0.0
        let expectedDz = r >= 0 ? Double(Int(r) / n - k / n) : 0.0
        let expectedByteX = byte01(min(1, max(-1, expectedDx)) * 0.5 + 0.5)
        let expectedByteZ = byte01(min(1, max(-1, expectedDz)) * 0.5 + 0.5)
        if defDx != expectedByteX || defDz != expectedByteZ {
          firstMismatch = "Strömungsrichtung an Zelle \(k) weicht von Referenz ab: def=(\(defDx),\(defDz)) exp=(\(expectedByteX),\(expectedByteZ))"
          break
        }
        verifiedDryCells += 1
        if expectedByteX != 127 || expectedByteZ != 127 {
          verifiedNonTrivialDrainage += 1
        }
      }
    }

    XCTAssertNil(firstMismatch, firstMismatch ?? "")
    XCTAssertTrue(nonZeroRiver, "Feld muss Flusszellen mit Intensität > 0 enthalten")
    XCTAssertTrue(hasNonTrivialFlow, "Strömungsvektoren müssen echte Flussrichtungen enthalten")
    XCTAssertTrue(blurExpandedRiver, "Normal-Pfad muss Flussränder durch Blur aufgeweitet haben")
    if nonZeroLake {
      XCTAssertTrue(blurExpandedLake, "Normal-Pfad muss Seeränder durch Blur aufgeweitet haben")
    }
    XCTAssertGreaterThan(verifiedDryCells, 1000, "Zu wenige trockene Zellen für Referenzvergleich gefunden")
    XCTAssertGreaterThan(verifiedNonTrivialDrainage, 100, "Referenzvergleich muss echte Gefällerichtungen im Trockenen prüfen")
  }

  /// Der Band-Bau selbst setzt ein gültiges Gitter voraus (Issue #270:
  /// `SimConfig.gridViolation`, geprüft bei `Terrain(config:)` und beim
  /// Laden); die freien Helfer darum fangen ein leeres Terrain weiter ab.
  func testRibbonHelpersHandleEmptyTerrain() {
    let empty = Terrain(allocating: renderConfig(n: 0), seed: 1337)
    XCTAssertEqual(RiverRibbonRenderer().maxDelta(empty), 1e9)
    XCTAssertTrue(mouthPath(empty, fromX: 0, fromZ: 0).isEmpty)
  }

  func testBilinearGridAndRenderSurfaceHeightHandleEmptyAndNonFiniteInputs() {
    let emptyField: [Double] = []
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 0), 0)
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 1), 0)
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 2), 0)
    XCTAssertEqual(renderSurfaceHeight(emptyField, 0, 0, n: 0, renderGrid: 0), 0)
    XCTAssertEqual(renderSurfaceHeight(emptyField, 0, 0, n: 2, renderGrid: 2), 0)

    let singleField = [42.0]
    XCTAssertEqual(bilinearGrid(singleField, 0, 0, n: 1), 42.0)

    // 2x2-Gitter: [10, 20, 30, 40]
    let field = [10.0, 20.0, 30.0, 40.0]
    // Mitte (0.5, 0.5) -> Bilinear-Mittelwert 25.0
    XCTAssertEqual(bilinearGrid(field, 0.5, 0.5, n: 2), 25.0)
    XCTAssertEqual(renderSurfaceHeight(field, 0.5, 0.5, n: 2, renderGrid: 2), 25.0)

    let badInputs = [Double.nan, Double.infinity, -Double.infinity, 1e300, -1e300]
    for bad in badInputs {
      XCTAssertEqual(bilinearGrid(field, bad, 0.5, n: 2), 0)
      XCTAssertEqual(bilinearGrid(field, 0.5, bad, n: 2), 0)
      XCTAssertEqual(renderSurfaceHeight(field, bad, 0.5, n: 2, renderGrid: 2), 0)
      XCTAssertEqual(renderSurfaceHeight(field, 0.5, bad, n: 2, renderGrid: 2), 0)
    }
  }

  // MARK: Mündung ins Meer (Befund #174, „Flüsse erreichen das Meer nicht")

  /// Meereszellen haben keinen D8-Empfänger: die Kette endete an der ersten
  /// Meereszelle, und Übergabe und Enden-Taper lagen auf dem Strand davor.
  /// Mit Laufrichtung läuft die Mündung geradeaus `mouthSeaCells` Zellen ins
  /// Meer.
  func testSeaMouthRunsStraightUnderTheSeaPlane() {
    let config = renderConfig(n: 48)
    let n = config.n, sea = config.sea
    let terrain = Terrain(allocating: config, seed: 1337)
    var state = terrain.state
    for j in 0..<n {
      for i in 0..<n {
        let k = j * n + i
        // Meer westlich von Spalte 20, Land steigt nach Osten.
        state.h[k] = i < 20 ? sea - 0.004 : sea + 0.0005 * Double(i - 19)
        state.receiver[k] = i < 20 ? -1 : Int32(k - 1)
      }
    }
    state.waterLevel = state.h
    terrain.restore(state)
    let path = mouthPath(terrain, fromX: 24, fromZ: 24, dirX: -1, dirZ: 0)
    let wet = path.filter { $0.surface != nil }
    XCTAssertEqual(Double(wet.count), WaterRender.mouthSeaCells, "Mündung endet vor der Ozean-Ebene")
    XCTAssertTrue(path.allSatisfy { abs($0.z - 24) < 1e-9 }, "Mündung läuft nicht geradeaus")
    XCTAssertLessThanOrEqual(path.last!.x, 20 - WaterRender.mouthSeaCells + 1e-9)
    // Ohne Richtung (Wasserfeld-Altpfad): D8-Kette bis zur ersten
    // Meereszelle, dann geradeaus weiter.
    let d8 = mouthPath(terrain, fromX: 24, fromZ: 24)
    XCTAssertEqual(Double(d8.filter { $0.surface != nil }.count), WaterRender.mouthSeaCells)
  }

  /// End-to-End auf der Produktionswelt: jedes Fluss-Band, das ins Meer
  /// läuft, ist an seiner letzten Landstelle (Wasserlinie) noch voll deckend
  /// und voll breit. Vorher lag dort die Übergabe (Deckkraft 0,3–0,6) und der
  /// Krümmungs-Deckel verengte das Band auf eine Spitze (Halbbreite 3,2 →
  /// 0,2–1,9; Seed 1337, Jahr 20.000, `docs/zielbild-measurements.md` § Delta,
  /// Mündung).
  ///
  /// Gezählt wird über DREI Seeds zusammen (1337, 42, 20): die Zählung je Welt
  /// hängt an der Realisierung — ein Band, das an der Wasserlinie in eine echte
  /// Biegung läuft, folgt dort dem Krümmungs-Deckel und ist schmaler; bei einer
  /// einzelnen Welt reichte schon eine solche Mündung, um die Schranke „keine
  /// Spitze“ zu reißen (Seed 1337 mit dem Lawinen-Abgang des Firns, #174:
  /// Band 5 mit Halbbreite 0,57 von 3,20). Der Wächter soll den RENDER-Fehler
  /// fangen (Übergabe-Deckkraft, Spitze an JEDER Mündung), nicht die
  /// Mündungsgeometrie einer Realisierung: die nicht vollen Mündungen gepoolt,
  /// eine Spitze darf an keiner auftreten.
  func testRiverBandsReachTheSeaAtFullWidthAndOpacity() {
    var checked = 0
    var failures: [String] = [], spikes: [String] = []
    for seed: UInt32 in [RenderContract.defaultSeed, 42, 20] {
      let r = mouthBands(seed: seed)
      print("[MÜNDUNG] Seed \(seed): \(r.checked) Mündungen, \(r.failures.count) nicht voll, \(r.spikes.count) spitz")
      checked += r.checked
      failures += r.failures.map { "Seed \(seed) \($0)" }
      spikes += r.spikes.map { "Seed \(seed) \($0)" }
    }
    XCTAssertGreaterThanOrEqual(checked, 15, "Aufbau: zu wenige Mündungen ins Meer")
    // Einzelne Mündungen dürfen an der Wasserlinie biegen (Krümmungs-Deckel)
    // oder unter einem früher gebauten Band ausblenden (Überdeckung); die große
    // Mehrheit taucht voll ins Meer, zur Spitze wird keine. Gemessen über die
    // drei Seeds (Mündungen / nicht voll / spitz) auf 694d31e: Mac 30 / 1 / 0,
    // Linux 32 / 2 / 0; vor den Mündungs-Korrekturen (Deckkraft-Halt, rechter
    // Winkel an der Kette) lag jede dritte bis zweite Mündung darunter.
    XCTAssertLessThanOrEqual(Double(failures.count), 0.2 * Double(checked),
                             "Band endet vor der Wasserlinie: \(failures)")
    XCTAssertTrue(spikes.isEmpty, "Band läuft an der Wasserlinie spitz aus: \(spikes)")
  }

  /// Mündungen der Produktionswelt eines Seeds (Jahr 4000): geprüfte Mündungen
  /// ins Meer, solche mit Deckkraft < 90 % oder Halbbreite < 50 % von stromauf,
  /// und davon die spitzen (< 25 %).
  private func mouthBands(seed: UInt32) -> (checked: Int, failures: [String], spikes: [String]) {
    var config = SimConfig.production
    // Schwellen-Kappung des Gürtelbetts gepinnt
    // (`calibrationMeanderBeltSillCutDepths`): dieser Wächter zielt auf die
    // RENDER-Übergabe an der Wasserlinie (Deckkraft-Halt, Breite, See-
    // Übergabe), nicht auf die Mündungsgeometrie einer Realisierung. Die
    // Kappung (#187) verschiebt, welche Mündung am Übergang zur Mündungs-
    // Kette biegt (Seed 42, Linux: eine Mündung auf 24 % Halbbreite bei
    // voller Deckkraft von 1,00; am Mac biegt dieselbe Mündung nicht, 100 %).
    // Die Render-Paarung bleibt die ausgelieferte; gepinnt ist nur die
    // Physik-Realisierung, wie bei den übrigen Gürtel-Stellschrauben.
    config.meanderBeltSillCutDepths = calibrationMeanderBeltSillCutDepths
    let terrain = Terrain(config: config, seed: seed,
                          settleYears: SimConfig.productionSettleYears)
    terrain.step(dtYears: 1000)
    terrain.computeFlow()
    let mesh = RiverRibbonRenderer().build(terrain, hscale: RenderContract.heightScale, lift: 0)
    let n = terrain.cfg.n, sea = terrain.cfg.sea
    let cs = terrain.cfg.cellSize, half = terrain.cfg.world / 2
    func cell(_ v: Int) -> Int {
      let l = mesh.vertices[v], r = mesh.vertices[v + 1]
      let x = (Double(l.x + r.x) / 2 + half) / cs, z = (Double(l.z + r.z) / 2 + half) / cs
      return min(max(Int(z.rounded()), 0), n - 1) * n + min(max(Int(x.rounded()), 0), n - 1)
    }
    func halfWidth(_ v: Int) -> Double {
      let l = mesh.vertices[v], r = mesh.vertices[v + 1]
      return (Double(l.x - r.x) * Double(l.x - r.x) + Double(l.z - r.z) * Double(l.z - r.z)).squareRoot() / 2 / cs
    }
    let starts = mesh.stripStarts.map(Int.init) + [mesh.vertices.count]
    var checked = 0
    var failures: [String] = [], spikes: [String] = []
    for s in 0..<(starts.count - 1) {
      let lo = starts[s], hi = starts[s + 1]
      guard hi - lo >= 24, mesh.uv2s[lo].x == Float(WaterRender.ribbonKindRiver) else { continue }
      guard terrain.h[cell(hi - 2)] <= sea else { continue }        // endet nicht im Meer
      // Letzte Landstelle vor dem Meer: wie im Renderer (Schnitt an der
      // Wasserlinie) der Übergang ins Meer von der QUELLE her. Rückwärts vom
      // Bandende fand die Suche bei einer Linie, die ein Stück über den Schelf
      // läuft, eine einzelne Inselzelle im Meer statt der Wasserlinie (Linux,
      // Seed 1337: Halbbreite 0,31 an einem Knick über einer Inselzelle).
      guard let firstSea = stride(from: lo, to: hi, by: 2).first(where: { terrain.h[cell($0)] <= sea })
      else { continue }
      let v = firstSea - 2
      guard v - 20 >= lo else { continue }
      let upstream = stride(from: v - 20, to: v, by: 2).map { halfWidth($0) }.max() ?? 0
      let upstreamAlpha = stride(from: v - 20, to: v, by: 2).map { Double(mesh.colors[$0].w) }.max() ?? 0
      guard upstream > 1, upstreamAlpha > 0.5 else { continue }      // kein sichtbarer Hauptlauf
      // Mündung über einen Seespiegel (Lagune, nachlaufender `waterLevel`):
      // dort gilt die See-Übergabe nach der Wassersäule, nicht diese.
      let apron = stride(from: max(lo, v - 6), through: v, by: 2).contains {
        let c = cell($0)
        return terrain.waterLevel[c] - terrain.h[c] > WaterRender.pondContourLo
      }
      if apron { continue }
      checked += 1
      let alpha = Double(mesh.colors[v].w), width = halfWidth(v)
      // Deckkraft wie stromauf; die Breite darf an einer echten Biegung an der
      // Wasserlinie dem Krümmungs-Deckel folgen, aber nicht zur Spitze werden.
      if alpha < 0.9 * upstreamAlpha || width < 0.5 * upstream {
        failures.append(String(format: "Band %d: Deckkraft %.2f von %.2f, Halbbreite %.2f von %.2f",
                               s, alpha, upstreamAlpha, width, upstream))
        if width < 0.25 * upstream {
          spikes.append(String(format: "Band %d: Halbbreite %.2f von %.2f", s, width, upstream))
        }
      }
    }
    return (checked, failures, spikes)
  }

  /// Rinne durch den Strand: über dem Gerinne einer Mündung liegt kein Sand,
  /// daneben schon.
  func testBeachIsClearedOverTheRiverBedAtTheMouth() {
    let config = renderConfig(n: 48)
    let n = config.n, sea = config.sea
    let terrain = Terrain(allocating: config, seed: 1337)
    var state = terrain.state
    let cellArea = config.cellSize * config.cellSize
    for j in 0..<n {
      for i in 0..<n {
        let k = j * n + i
        state.h[k] = i < 20 ? sea - 0.002 : sea + 0.001 + 0.0002 * Double(i - 20)
        state.receiver[k] = i < 20 ? -1 : Int32(k - 1)
        state.area[k] = j == 24 && i >= 20 ? 20 * config.renderMinCells * cellArea : cellArea
      }
    }
    state.waterLevel = state.h
    terrain.restore(state)
    let shore = CoastMaterial.shore(terrain)
    let bed = 24 * n + 21, beside = 18 * n + 21
    XCTAssertGreaterThan(shore.beachReach[beside], 0.5, "Aufbau: flache Küste trägt Strand")
    XCTAssertEqual(shore.beachReach[bed], 0, "Sand über dem Gerinne der Mündung")
  }

  func testMouthPathAndOpenWaterSurfaceHandleNonFiniteAndOutOfBoundsInputs() {
    let badInputs = [Double.nan, Double.infinity, -Double.infinity, 1e300, -1e300]
    let terrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    for bad in badInputs {
      XCTAssertTrue(mouthPath(terrain, fromX: bad, fromZ: 5).isEmpty)
      XCTAssertTrue(mouthPath(terrain, fromX: 5, fromZ: bad).isEmpty)
    }

    // Ungültiger Empfängerindex außerhalb des Gitters
    terrain.setReceiverForTests(at: 0, to: 999_999)
    XCTAssertTrue(mouthPath(terrain, fromX: 0, fromZ: 0).isEmpty)
    terrain.setReceiverForTests(at: 0, to: -5)
    XCTAssertTrue(mouthPath(terrain, fromX: 0, fromZ: 0).isEmpty)

    // openWaterSurface mit ungültigen Indizes
    XCTAssertNil(openWaterSurface(-1, h: terrain.h, wl: terrain.waterLevel, sea: terrain.cfg.sea))
    XCTAssertNil(openWaterSurface(terrain.h.count + 10, h: terrain.h, wl: terrain.waterLevel, sea: terrain.cfg.sea))
  }

  /// Puffergrößen, Schrittweite und Lauf-Knoten prüft seit Issue #270 die
  /// Lade-Grenze (`WorldSnapshotTests.testBrokenWorldIsRejectedOnLoad`), nicht
  /// mehr der Band-Bau. Altarme liegen außerhalb dieser Invariante.
  func testRiverRibbonRendererSkipsOxbowsWithNonFiniteNodes() {
    let renderer = RiverRibbonRenderer()
    let oxbowTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    var oxbowNodes = (0..<24).map { MeanderNode(x: Double($0 % 16), z: Double($0 % 16)) }
    oxbowNodes[5] = MeanderNode(x: Double.infinity, z: 0)
    oxbowTerrain.meander.oxbows = [oxbowNodes]
    oxbowTerrain.meander.oxbowAge = [10.0]
    let oxbowMesh = renderer.build(oxbowTerrain, hscale: 24, lift: 0.35)
    XCTAssertTrue(oxbowMesh.vertices.isEmpty, "Altarm mit inf-Knoten darf nicht trappen")
  }

  func testWaterFieldRendererHandlesReceiverOutOfBoundsAndCorruptedNodes() {
    let renderer = WaterFieldRenderer()

    // 1. Ungültige Empfängerindizes außerhalb des Gitters (r >= cnt oder r < 0)
    let testTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    var state = testTerrain.state
    state.streamMap = [Double](repeating: 0.5, count: 16 * 16)
    state.areaMFD = [Double](repeating: 10_000.0, count: 16 * 16)
    state.h = [Double](repeating: 0.5, count: 16 * 16)
    state.waterLevel = [Double](repeating: 0.5, count: 16 * 16)
    state.receiver = [Int32](repeating: 999_999, count: 16 * 16)
    testTerrain.restore(state)

    let bytesNormal = renderer.bytes(
      testTerrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesNormal.count, 16 * 16 * 4)

    let bytesDeferred = renderer.bytes(
      testTerrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [], deferTail: true)
    XCTAssertEqual(bytesDeferred.count, 16 * 16 * 4)

    state.receiver = [Int32](repeating: -5, count: 16 * 16)
    testTerrain.restore(state)
    let bytesNeg = renderer.bytes(
      testTerrain, blend: 1.0, geometryMode: true,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesNeg.count, 16 * 16 * 4)
    XCTAssertEqual(
      bytesNormal, bytesNeg,
      "Empfänger außerhalb des Gitters müssen neutral wie negative Empfänger behandelt werden")
    XCTAssertEqual(bytesNormal[2], 127, "Neutraler X-Flussrichtungs-Kanal")
    XCTAssertEqual(bytesNormal[3], 127, "Neutraler Z-Flussrichtungs-Kanal")

    // 2. Kanäle mit nicht-endlichen Koordinaten (NaN, ±inf) überspringen statt Int-Cast-Trap
    let nanTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    let badChannel = RiverChannel(
      nodes: [MeanderNode(x: Double.nan, z: 0), MeanderNode(x: 10, z: 10)],
      discharge: [500.0, 500.0]
    )
    nanTerrain.meander.channels = [badChannel]
    let bytesNan = WaterFieldRenderer().bytes(
      nanTerrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesNan.count, nanTerrain.cfg.count * 4)

    // Byteweiser Vergleich gegen Terrain ohne Kanäle: zeigt, dass der korrupte Kanal
    // nachweislich übersprungen und nicht (z. B. geklemmt) gestempelt wurde.
    let cleanTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    let bytesClean = WaterFieldRenderer().bytes(
      cleanTerrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(
      bytesNan, bytesClean,
      "Kanal mit nicht-endlichen Koordinaten darf nachweislich nicht gestempelt werden")

    // 3. Altarme mit nicht-endlichen Koordinaten überspringen statt Int-Cast-Trap
    let oxbowTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    var oxState = oxbowTerrain.state
    oxState.h = [Double](repeating: 0.5, count: 16 * 16)
    oxState.waterLevel = [Double](repeating: 0.51, count: 16 * 16)
    oxbowTerrain.restore(oxState)

    var oxbowNodes = (0..<24).map { MeanderNode(x: Double($0 % 16), z: Double($0 % 16)) }
    oxbowNodes[5] = MeanderNode(x: Double.infinity, z: 0)
    oxbowTerrain.meander.oxbows = [oxbowNodes]
    oxbowTerrain.meander.oxbowAge = [10.0]

    let bytesOxbowDeferred = renderer.bytes(
      oxbowTerrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [], deferTail: true)
    XCTAssertEqual(bytesOxbowDeferred.count, oxbowTerrain.cfg.count * 4)

    // Nachbarknoten 4 (4, 4) und 6 (6, 6) müssen im G-Kanal (See/Altarm) gestempelt sein
    // (pinnt die continue-Semantik: Schleife bricht bei inf nicht ab).
    let cell4 = 4 * 16 + 4
    let cell6 = 6 * 16 + 6
    XCTAssertGreaterThan(bytesOxbowDeferred[cell4 * 4 + 1], 0, "Knoten 4 vor inf-Knoten muss gestempelt werden")
    XCTAssertGreaterThan(bytesOxbowDeferred[cell6 * 4 + 1], 0, "Knoten 6 nach inf-Knoten muss gestempelt werden")

    // Der inf-Knoten selbst darf weder an seiner ursprünglichen Position (5, 5)
    // noch an einer geklemmten Randposition (15, 0) gestempelt worden sein.
    let cell5 = 5 * 16 + 5
    let cellClamp = 0 * 16 + 15
    XCTAssertEqual(bytesOxbowDeferred[cell5 * 4 + 1], 0, "inf-Knoten-Zelle darf ungestempelt bleiben")
    XCTAssertEqual(bytesOxbowDeferred[cellClamp * 4 + 1], 0, "inf-Knoten darf nicht an den Rand geklemmt gestempelt werden")

    let bytesOxbow = renderer.bytes(
      oxbowTerrain, blend: 1.0, geometryMode: false,
      bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesOxbow.count, oxbowTerrain.cfg.count * 4)
    XCTAssertGreaterThan(bytesOxbow[cell4 * 4 + 1], 0)
    XCTAssertGreaterThan(bytesOxbow[cell6 * 4 + 1], 0)
    XCTAssertEqual(bytesOxbow[cellClamp * 4 + 1], 0)
  }

  /// Regression: ohne definierte Schrittweite (`cellSize == 0`, etwa bei `world <= 0`)
  /// erzeugt `WaterFieldRenderer` weder Fluss-Intensität im R-Kanal des Wasserfelds
  /// noch Voll-Aussteuerung (255) im Flow-Detail-Feld durch ungesicherte Division
  /// durch 0 (`pa[k] / cellArea = +infinity`).
  func testWaterFieldWithoutCellSpacingEmitsNoRiverFlow() {
    var config = renderConfig(n: 16)
    config.world = 0
    XCTAssertEqual(config.cellSize, 0.0)
    let terrain = Terrain(allocating: config, seed: 1337)
    var state = terrain.state
    state.h = [Double](repeating: config.sea + 0.5, count: 16 * 16)
    state.waterLevel = state.h // trocken, kein See
    state.areaMFD = [Double](repeating: 50_000.0, count: 16 * 16)
    state.streamMap = [Double](repeating: 1.0, count: 16 * 16)
    terrain.restore(state)

    let renderer = WaterFieldRenderer()

    // 1. flowDetailField muss komplett 0 sein (ohne Zellfläche kein Abfluss-Detail)
    let detail = renderer.flowDetailField(terrain)
    XCTAssertEqual(detail.count, 16 * 16)
    XCTAssertTrue(detail.allSatisfy { $0 == 0 },
                  "Ohne Schrittweite darf kein Flow-Detail ausgesteuert werden")

    // 2. bytes() darf im R-Kanal (Fluss-Intensität) keine Flussbänder zeichnen
    let bytes = renderer.bytes(terrain, blend: 1.0, geometryMode: false,
                               bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytes.count, 16 * 16 * 4)
    for k in 0..<(16 * 16) {
      XCTAssertEqual(bytes[k * 4], 0,
                     "Ohne Schrittweite darf im R-Kanal kein Fluss gezeichnet werden")
    }

    // Gegenprobe mit gültiger Weltgröße: Derselbe Zustand steuert Fluss-Intensität aus
    var normalConfig = renderConfig(n: 16)
    normalConfig.world = calibrationWorld
    let normalTerrain = Terrain(allocating: normalConfig, seed: 1337)
    normalTerrain.restore(state)
    let normalDetail = renderer.flowDetailField(normalTerrain)
    XCTAssertFalse(normalDetail.allSatisfy { $0 == 0 },
                   "Gegenprobe: Mit gültiger Schrittweite muss Flow-Detail aktiv sein")
    let normalBytes = renderer.bytes(normalTerrain, blend: 1.0, geometryMode: false,
                                     bandChannelFlags: [], bandCoverage: [])
    var hasStream = false
    for k in 0..<(16 * 16) where normalBytes[k * 4] > 0 { hasStream = true; break }
    XCTAssertTrue(hasStream,
                  "Gegenprobe: Mit gültiger Schrittweite muss Fluss im R-Kanal gezeichnet werden")
  }

  // MARK: Nasse Wiese statt Tümpel-Teppich (Issue #174, Paket C)

  /// Land auf 0,3 mit einem quadratischen Tümpel (`side`² Zellen, 0,05 tief)
  /// ab Zelle (8, 8); optional ein Band-Kanal entlang Zeile 6 direkt daneben.
  private func pondWorld(side: Int, withBand: Bool) -> Terrain {
    let config = renderConfig(n: 48)
    let n = config.n
    let terrain = Terrain(allocating: config, seed: 1337)
    var state = terrain.state
    for k in 0..<(n * n) {
      state.h[k] = 0.3
      state.receiver[k] = -1
      state.area[k] = 0
      state.areaMFD[k] = 0
      state.streamMap[k] = 0
    }
    state.waterLevel = state.h
    for j in 8..<(8 + side) {
      for i in 8..<(8 + side) { state.waterLevel[j * n + i] = 0.35 }
    }
    terrain.restore(state)
    if withBand {
      terrain.meander.channels = [
        RiverChannel(
          nodes: (2..<40).map { MeanderNode(x: Double($0), z: 6) },
          discharge: Array(repeating: 2 * config.renderMinCells, count: 38))
      ]
    }
    return terrain
  }

  private func waterBytes(_ terrain: Terrain, banded: Bool) -> (bytes: [UInt8], field: WaterFieldRenderer) {
    let field = WaterFieldRenderer()
    let bytes = field.bytes(
      terrain, blend: 1, geometryMode: true,
      bandChannelFlags: banded ? [true] : [],
      bandCoverage: [])
    return (bytes, field)
  }

  func testSmallPondIsPaintedAsWetMeadowNotAsWater() {
    // 8 × 8 = 64 Zellen: über dem Komponenten-Fade (voll ab 50), unter der
    // Wiesen-Schwelle — vor #174 ein sichtbarer Tümpel.
    XCTAssertGreaterThan(64, Int(WaterRender.componentFadeHiCells))
    XCTAssertLessThan(64, WaterRender.wetMeadowMaxCells)
    let terrain = pondWorld(side: 8, withBand: false)
    let n = terrain.cfg.n
    let (bytes, field) = waterBytes(terrain, banded: false)
    let center = 12 * n + 12
    XCTAssertEqual(bytes[center * 4 + 1], 0, "kleiner Tümpel trägt kein See-Gate")
    XCTAssertTrue(field.wetMeadow[center], "kleiner Tümpel ist nasse Wiese")
    XCTAssertEqual(field.wetMeadow.filter { $0 }.count, 64)
  }

  func testLargePondStaysWater() {
    let side = 16
    XCTAssertGreaterThanOrEqual(side * side, WaterRender.wetMeadowMaxCells)
    let terrain = pondWorld(side: side, withBand: false)
    let n = terrain.cfg.n
    let (bytes, field) = waterBytes(terrain, banded: false)
    let center = 16 * n + 16
    XCTAssertGreaterThanOrEqual(bytes[center * 4 + 1], byte01(WaterRender.lakeGateHi))
    XCTAssertFalse(field.wetMeadow.contains(true))
  }

  func testPondAtABandCorridorStaysWater() {
    // Die Übergabe Band ↔ Raster darf keine Lücke bekommen: ein Tümpel am
    // Korridor eines gebauten Bands bleibt, wie er ist.
    let terrain = pondWorld(side: 8, withBand: true)
    let n = terrain.cfg.n
    let (bytes, field) = waterBytes(terrain, banded: true)
    let center = 12 * n + 12
    XCTAssertGreaterThan(bytes[center * 4 + 1], 0, "Tümpel am Band bleibt Wasser")
    XCTAssertFalse(field.wetMeadow[center])
  }

  func testWetMeadowReachesMaterialAndProtectMask() {
    let terrain = pondWorld(side: 8, withBand: false)
    let n = terrain.cfg.n
    let center = 12 * n + 12
    // Ohne nasse Wiese (Referenz direkt am Renderer, kein Wasser gelaufen):
    let dry = WetMeadow.apply(TerrainColorRenderer.buffers(terrain, bars: BarMaterial.field(terrain)),
                             mask: []).surfaces
    let overlays = frameOverlays(RenderState(geometryMode: true), terrain)
    XCTAssertGreaterThanOrEqual(
      overlays.surfaces[center * 4], byte01(WaterRender.wetMeadowVegetation * 0.99),
      "nasse Wiese hebt das Vegetationsgewicht (Material-Cache fiel mit der Maske)")
    XCTAssertLessThan(dry[center * 4], overlays.surfaces[center * 4])
    XCTAssertEqual(overlays.protectMask[center], 255,
                   "kein Wald und keine Verschiebung auf der nassen Wiese")
    XCTAssertEqual(overlays.forestMask[center], 0)
    XCTAssertLessThan(overlays.colors[center * 4], overlays.colors[center * 4 + 1],
                     "Makrofarbe grün getönt")
  }
}
