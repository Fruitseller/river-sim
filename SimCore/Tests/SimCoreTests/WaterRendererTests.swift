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

  func testRibbonBuildIsDeterministicAndPhysicsNeutral() {
    let terrain = agedTerrain(years: 4000)
    let renderer = RiverRibbonRenderer()
    let heights = terrain.h

    XCTAssertGreaterThan(renderer.maxDelta(terrain), 1)
    let first = renderer.build(terrain)
    XCTAssertEqual(terrain.h, heights)
    XCTAssertFalse(first.strips.isEmpty, "Testwelt emittiert keine Flussbänder")
    assertRibbonGeometry(ribbonGeometry(first))

    XCTAssertEqual(first, renderer.build(terrain))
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
    let bands = ribbons.build(terrain)
    XCTAssertFalse(bands.strips.isEmpty, "Testwelt emittiert keine Bänder")
    XCTAssertTrue(
      bands.bandChannelFlags.contains(true),
      "Kein Kanal hat das Band-Gate passiert")
    XCTAssertEqual(bands.bandCoverage.count, terrain.cfg.count)
    XCTAssertTrue(bands.bandCoverage.allSatisfy { $0 >= 0 && $0 <= 1 })
    XCTAssertTrue(
      bands.bandCoverage.contains { $0 > 0 },
      "Gebaute Bänder melden keine gemalte Deckung")

    let handover = bandRasterHandover(terrain, bands)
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
      terrain, bandChannelFlags: bands.bandChannelFlags,
      bandCoverage: bands.bandCoverage)
    XCTAssertEqual(coupled.count, terrain.cfg.count * 4)
    let uncoupled = WaterFieldRenderer().bytes(
      terrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertNotEqual(
      coupled, uncoupled,
      "Wasserfeld ignoriert das echte Band-Bauergebnis")
  }

  /// Produktionsnaher Pflicht-Wächter der Band-Geometrie und der Übergabe
  /// Band ↔ Raster (Issue #258). Die Kalibrierwelten der beiden Tests oben
  /// (n = 192 bzw. gepinnte Großform, `SimConfig()`) sind eine andere
  /// Realisierung. Wie über die Brücke sind hier `SimConfig.production`,
  /// `RenderContract.defaultSeed`, `SimConfig.productionSettleYears` und der
  /// Frame über `RenderState`. Die Schritte sind gröber als im Spiel, das
  /// höchstens 240 Jahre im Zeitraffer und 2000 je Stück eines Sprungs rechnet
  /// (`crates/sim/src/engine.rs`).
  /// Jede Weltänderung meldet ihre Art an `RenderState.invalidate` wie
  /// `WorldSession.step` (`.advanced`) und `recomputeFlow` (`.edited`):
  /// `.edited` erzwingt den Band-Neubau im nächsten Frame, beendet laufende
  /// Übergänge und verwirft die Caches, wie `rsb_recompute_flow`.
  /// Den Glattheits-Vertrag nennen die Kommentare in `RiverRibbonRenderer`
  /// „gekippt auf eingelaufenen Welten" — genau die deckt dieser Lauf.
  ///
  /// Zwei Zustände:
  /// - A: EIN `step(4000)` nach dem Einlauf, dann der erste Frame; geprüft auf
  ///   Fluss-Bändern Rang und Breite, auf allen der Deckkraft-Sprung.
  /// - B: 1000er-Schritte, ab Jahr 20.000 je Schritt `recomputeFlow` + Frame,
  ///   bis der erste Zustand Altarm- UND Delta-Bänder trägt (höchstens
  ///   80.000); geprüft Mündungsspalt (nur mit `insideOtherRiver` als
  ///   Ausnahme), doppeltes Wasser und Altarm-Deckkraft.
  ///
  /// Gemessen auf dem M4 Max (macOS, 2026-12-19): A 106 Fluss-Bänder,
  /// Alpha-Sprung 0,35 (Vertrag 0,40); B ist Jahr 20.000 (Bänder {Fluss 119,
  /// Delta 35, Altarm 1}), Mündungsspalte 0, doppeltes Wasser 0,0.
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

    // A
    let ribbonRender = RenderState()
    ribbonWorld.step(dtYears: 4000)
    ribbonRender.invalidate(.advanced)
    _ = ribbonRender.frame(ribbonWorld)
    let geometry = ribbonGeometry(ribbonRender.riverBands)
    print("Produktion A (4000 J.):", geometry)
    assertRibbonGeometry(geometry)

    // B
    let handoverWorld = try WorldSnapshot.decode(settled)
    let handoverRender = RenderState()
    var years = 0.0
    var handover: BandRasterHandover?
    while years < 80_000 {
      handoverWorld.step(dtYears: 1000)
      handoverRender.invalidate(.advanced)
      years += 1000
      guard years >= 20_000 else { continue }
      handoverWorld.recomputeFlowAfterEdit()
      handoverRender.invalidate(.edited)
      _ = handoverRender.frame(handoverWorld)
      let candidate = bandRasterHandover(
        handoverWorld, handoverRender.riverBands, joinOverlap: false)
      if candidate.oxbowCount > 0 && candidate.deltaCount > 0 {
        handover = candidate
        break
      }
    }
    guard let handover else {
      return XCTFail("Kein Zustand bis Jahr 80.000 trägt Altarm- UND Delta-Bänder")
    }
    print("Produktion B (\(Int(years)) J.):", handover)
    // Schranke 0,02 (gemessen 0,0 im Zustand B); die Kalibrierwelt braucht
    // 0,045 (s. Test oben, #108). Im Zustand A stand der Rest bei 0,026, die
    // Schranke gilt für B.
    assertBandRasterHandover(handover, doubleWaterBound: 0.02)
  }

  // MARK: - Band-Verträge als Helfer (Issue #258)
  //
  // Die Kalibrierwelten oben und der Produktionswächter
  // (`testProductionWorldRibbonsHoldGeometryAndHandover`) prüfen mit DENSELBEN
  // Helfern.

  /// Messwerte des Rang-, Breiten- und Glattheits-Vertrags gebauter Bänder:
  /// Rang und Breite (Zellen) der Fluss-Bänder, der Deckkraft-Sprung aller.
  struct RibbonGeometry {
    var riverStrips = 0
    var stripsWithoutRank = 0
    var minimumHalfWidth = Double.infinity
    var maximumHalfWidth = 0.0
    var maximumAlphaJump = 0.0
  }

  func ribbonGeometry(_ bands: RiverBands) -> RibbonGeometry {
    var out = RibbonGeometry()
    for strip in bands.strips {
      for (a, b) in zip(strip.points, strip.points.dropFirst()) {
        out.maximumAlphaJump = max(out.maximumAlphaJump, abs(b.alpha - a.alpha))
      }
      guard strip.kind == .river else { continue }
      out.riverStrips += 1
      for p in strip.points {
        out.minimumHalfWidth = min(out.minimumHalfWidth, p.halfWidth)
        out.maximumHalfWidth = max(out.maximumHalfWidth, p.halfWidth)
      }
      if !strip.points.contains(where: { $0.rank >= WaterRender.ribbonMinimumRank }) {
        out.stripsWithoutRank += 1
      }
    }
    return out
  }

  func assertRibbonGeometry(
    _ g: RibbonGeometry, file: StaticString = #filePath, line: UInt = #line
  ) {
    XCTAssertGreaterThan(g.riverStrips, 0, file: file, line: line)
    XCTAssertEqual(g.stripsWithoutRank, 0, "Band ohne Strahler-3-Anschluss", file: file, line: line)
    XCTAssertGreaterThan(
      g.maximumHalfWidth / max(g.minimumHalfWidth, 1e-6), 1.5,
      "Bandbreite folgt dem Abfluss nicht", file: file, line: line)
    XCTAssertLessThanOrEqual(
      g.maximumAlphaJump, 0.40, "Segmentierte Alpha-Spitze in einem Band", file: file, line: line)
  }

  /// Messwerte der Übergabe Band ↔ Raster (Issue #34): Mündungsspalt,
  /// doppeltes Wasser und Altarm-Deckkraft.
  struct BandRasterHandover {
    var riverCount = 0
    var deltaCount = 0
    var oxbowCount = 0
    var oxbowMaximumAlpha = 0.0
    /// Größte Fluss-Deckkraft über Raster-Seewasser (`lakeRawWetDepth`).
    var deepestRiverAlpha = 0.0
    var mouthGaps = 0
  }

  /// `joinOverlap`: die Zubringer-Ausnahme (Fall 2 unten) zulassen. Die
  /// Produktionswelt prüft ohne sie.
  func bandRasterHandover(
    _ terrain: Terrain, _ bands: RiverBands, joinOverlap: Bool = true
  ) -> BandRasterHandover {
    var out = BandRasterHandover()
    let n = terrain.cfg.n
    for (index, strip) in bands.strips.enumerated() {
      switch strip.kind {
      case .river:
        out.riverCount += 1
      case .delta:
        out.deltaCount += 1
      case .oxbow:
        out.oxbowCount += 1
        out.oxbowMaximumAlpha = max(out.oxbowMaximumAlpha, strip.points.map(\.alpha).max() ?? 0)
      }
      guard strip.kind == .river, let last = strip.points.last else { continue }

      for p in strip.points where pondDepth(terrain, p.cell(n: n)) >= WaterRender.lakeRawWetDepth {
        out.deepestRiverAlpha = max(out.deepestRiverAlpha, p.alpha)
      }

      let cell = last.cell(n: n)
      if isMouthWater(terrain, cell) { continue }
      // Kein Spalt, wenn ein ANDERES Band das Ende aufnimmt; das eigene zählt
      // nie, sonst hielte ein Band ohne Enden-Taper sich selbst für den
      // Zusammenfluss. Das Max-Feld `bandCoverage` taugt dafür allein nicht:
      // an seinen eigenen Zellen überdeckt der Zubringer den Hauptlauf. Zwei
      // Fälle, je mit eigener Prüfung:
      // 1. Der Lauf blendet auf Deckkraft 0 aus und geht als nächster Strip
      //    weiter (derselbe Kanal), oder sein Ende liegt in einem fremden
      //    Band: `insideOtherRiver`, geometrisch, nur der eigene STRIP
      //    ausgenommen.
      // 2. Ein Zubringer mündet in einen größeren Lauf
      //    (`WaterRender.ribbonJoin*`) und läuft `ribbonJoinOverlapCells`
      //    über den Eintritt hinaus, bei schmalem Hauptlauf bis neben dessen
      //    Band (Kalibrierwelt: fremd 0,77 … 1,0 in 1–2 Zellen). Gesucht wird
      //    deshalb in diesem Umkreis eine Zelle, die ein FREMDER Kanal
      //    (`bandOwner`) zu `ribbonJoinCoverage` deckt. Nur auf der
      //    Kalibrierwelt (`joinOverlap`); die Produktionswelt braucht ihn
      //    nicht und prüft damit strenger.
      if insideOtherRiver(bands.strips, own: index, x: last.x, z: last.z) { continue }
      if !joinOverlap {
        if mouthGapDownstream(terrain, from: cell) { out.mouthGaps += 1 }
        continue
      }
      let reach = WaterRender.ribbonJoinOverlapCells
      var joinsOther = false
      for j in max(0, cell / n - reach)...min(n - 1, cell / n + reach) where !joinsOther {
        for i in max(0, cell % n - reach)...min(n - 1, cell % n + reach) {
          let k = j * n + i
          if bands.bandOwner[k] >= 0, bands.bandOwner[k] != strip.channel,
             bands.bandCoverage[k] >= WaterRender.ribbonJoinCoverage {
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

  /// Selbsttest für `insideOtherRiver`: das eigene Band, schwach deckende
  /// Segmente (< `ribbonJoinCoverage`), unsichtbare Quellenanfänge,
  /// degenerierte Nullbreiten und Punkte hinter dem offenen Bandende dürfen
  /// die Spaltprüfung nicht überspringen; ein deckendes Fremdsegment schon.
  func testInsideOtherRiverIgnoresOwnWeakAndDegenerateBands() {
    func river(_ points: [(x: Double, halfWidth: Double, alpha: Double)]) -> RiverBands.Strip {
      .init(kind: .river, channel: 0,
            points: points.map { .init(x: $0.x, z: 0, halfWidth: $0.halfWidth, alpha: $0.alpha) })
    }
    let low = WaterRender.ribbonJoinCoverage * 0.5
    let strips = [
      // Eigen: voll deckend am Ursprung.
      river([(0, 1, 1), (2, 1, 1)]),
      // Fremd, aber schwach deckend.
      river([(0, 1, low), (2, 1, low)]),
      // Fremd, Quellenanfang (Breite 0, Deckkraft 0) bei x = 3, deckendes
      // Segment ab x = 7 … 9 (der Quellenpunkt liegt außerhalb dessen
      // Überhangs von Halbbreite + 1 Zelle).
      river([(3, 0, 0), (7, 1, 1), (9, 1, 1)]),
      // Fremd, Deckkraft 1, aber Halbbreite 0 bei x = 15 … 17.
      river([(15, 0, 1), (17, 0, 1)]),
    ]
    XCTAssertFalse(insideOtherRiver(strips, own: 0, x: 1, z: 0), "eigenes oder zu schwach deckendes Band")
    XCTAssertFalse(insideOtherRiver(strips, own: 0, x: 3, z: 0),
                   "unsichtbarer Quellenanfang (Deckkraft 0, Breite 0)")
    XCTAssertFalse(insideOtherRiver(strips, own: 0, x: 9.75, z: 0), "Punkt hinter offenem Bandende")
    XCTAssertFalse(insideOtherRiver(strips, own: 0, x: 16, z: 0), "degeneriertes Band mit Halbbreite 0")
    XCTAssertTrue(insideOtherRiver(strips, own: 0, x: 8, z: 0.5), "gedeckter Zusammenfluss im Hauptlauf")
  }

  /// Liegt der Punkt (Gitterkoordinaten) in einem ANDEREN Fluss-Strip als
  /// `own`, der dort zu mindestens `ribbonJoinCoverage` deckt? Spiegelbild von
  /// `RiverRibbonRenderer.stampCoverage` und `joinPath`: Segment zwischen zwei
  /// Stützpunkten mit linear interpolierter Halbbreite und Deckkraft, halbe
  /// Zelle Längsüberhang an offenen Enden. QUER gilt Halbbreite + 1 Zelle statt
  /// + ½ Zelle: gefragt ist der exakte Endpunkt, `stampCoverage` urteilt über
  /// Zellmitten. Unsichtbare Quellenanfänge (Halbbreite 0) und schwach deckende
  /// Ausläufer zählen nicht.
  func insideOtherRiver(_ strips: [RiverBands.Strip], own: Int, x: Double, z: Double) -> Bool {
    let join = WaterRender.ribbonJoinCoverage
    for (index, strip) in strips.enumerated() where index != own && strip.kind == .river {
      for q in 1..<strip.points.count {
        let a = strip.points[q - 1], b = strip.points[q]
        if max(a.alpha, b.alpha) < join || max(a.halfWidth, b.halfWidth) <= 0 { continue }
        let dx = b.x - a.x, dz = b.z - a.z
        let len2 = dx * dx + dz * dz
        let tRaw = len2 > 1e-12 ? ((x - a.x) * dx + (z - a.z) * dz) / len2 : 0
        let overhang = len2 > 1e-12 ? 0.5 / len2.squareRoot() : 0
        if q == 1 && tRaw < -overhang { continue }
        if q == strip.points.count - 1 && tRaw > 1 + overhang { continue }
        let t = min(max(tRaw, 0), 1)
        let halfWidth = a.halfWidth + (b.halfWidth - a.halfWidth) * t
        let ex = x - (a.x + dx * t), ez = z - (a.z + dz * t)
        if a.alpha + (b.alpha - a.alpha) * t >= join, halfWidth > 0,
           (ex * ex + ez * ez).squareRoot() <= halfWidth + 1 {
          return true
        }
      }
    }
    return false
  }

  func assertBandRasterHandover(
    _ h: BandRasterHandover, doubleWaterBound: Double,
    file: StaticString = #filePath, line: UInt = #line
  ) {
    XCTAssertGreaterThan(h.riverCount, 0, file: file, line: line)
    XCTAssertLessThanOrEqual(
      h.oxbowMaximumAlpha, WaterRender.oxbowMaximumOpacity + 0.001,
      file: file, line: line)
    XCTAssertLessThanOrEqual(
      h.deepestRiverAlpha, doubleWaterBound,
      "Band und Raster malen tiefes Wasser doppelt", file: file, line: line)
    XCTAssertEqual(h.mouthGaps, 0, "Flussband endet vor erreichbarem Wasser", file: file, line: line)
  }

  /// Wasser für die Mündungsprüfung: jede Zelle unter dem Meeresspiegel, sonst Wassersäule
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

  /// Abfluss-Feld `flow` (PR #106): log-normierte Abfluss-Dichte. Im Spiel
  /// lichtet es den Wald auf steilen Abflussbahnen (`site.wgsl`). Hier das
  /// Kalibrier-Verhalten plus die Feld-Eigenschaften.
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
    // … und gesättigt ab der Render-Schwelle (dort beginnt das Wasserfeld).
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

  /// Prüft, dass `WaterFieldRenderer.bytes` deterministisch auswertet, mit und
  /// ohne Blur, und pinnt den Inhalt über eine Gegenprobe (geblurrt gegen
  /// ungeblurrt sowie sequenzielle Referenz).
  func testWaterFieldBytesIsDeterministicAndBlursOnlyTheEdges() {
    let terrain = agedTerrain(years: 4000)
    let renderer = WaterFieldRenderer()
    let heights = terrain.h

    let normalFirst = renderer.bytes(
      terrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(normalFirst.count, terrain.cfg.count * 4)
    XCTAssertEqual(terrain.h, heights, "Render-Aufbereitung darf Terrain nicht verändern")

    let normalSecond = renderer.bytes(
      terrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(normalFirst, normalSecond, "Normaler Pfad muss bit-deterministisch sein")

    let deferred = renderer.bytes(
      terrain, bandChannelFlags: [], bandCoverage: [], blurred: false)
    XCTAssertEqual(deferred.count, terrain.cfg.count * 4)
    XCTAssertEqual(
      deferred,
      renderer.bytes(
        terrain, bandChannelFlags: [], bandCoverage: [], blurred: false),
      "ungeblurrter Pfad muss deterministisch sein")

    // Gegenprobe auf Inhalt — Regressionen der Parallelisierung
    // (z. B. fehlerhafte Chunk-Grenzen, doppelt oder gar nicht geschriebene Zellen)
    // pinnen, anstatt nur Doppel-Läufe gegen sich selbst zu vergleichen.
    //
    // 1. Geblurrt vs. ungeblurrt:
    //    - Die Richtungsvektoren (Kanäle 2 & 3) verändert der Blur nicht, sie
    //      müssen an jeder Zelle bit-identisch sein.
    //    - Der Normal-Pfad wendet blurMax auf Fluss (Kanal 0) und See (Kanal 1) an;
    //      dadurch muss an jeder Zelle normal >= deferred gelten.
    //    - Durch die Weichzeichnung müssen an den Gewässerrändern Zellen existieren,
    //      an denen der Normal-Pfad echt größer als der ungefilterte Pfad ist.
    XCTAssertNotEqual(
      normalFirst, deferred,
      "ungeblurrter Pfad muss sich vom geblurrten unterscheiden")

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
    XCTAssertTrue(nonZeroLake, "Feld muss Seezellen mit Intensität > 0 enthalten")
    XCTAssertTrue(blurExpandedLake, "Normal-Pfad muss Seeränder durch Blur aufgeweitet haben")
    // Ein Pass trägt eine Zelle weit: Der Fluss behält seinen Kern, der See überdeckt den
    // seichten Ufersaum (`WaterFieldRenderer.lakeBlurPasses`).
    func reach(_ channel: Int) -> Int {
      (0..<terrain.cfg.count).filter { normalFirst[4 * $0 + channel] > 0 }.map { k in
        (0...n).first { r in
          (max(0, k / n - r)...min(n - 1, k / n + r)).contains { j in
            (max(0, k % n - r)...min(n - 1, k % n + r)).contains { deferred[4 * (j * n + $0) + channel] > 0 }
          }
        }!
      }.max() ?? 0
    }
    XCTAssertEqual(reach(0), 1, "Der Fluss-Saum ist eine Zelle breit")
    XCTAssertEqual(reach(1), 2, "Der See-Saum ist zwei Zellen breit")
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

  func testBilinearGridHandlesEmptyAndNonFiniteInputs() {
    let emptyField: [Double] = []
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 0), 0)
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 1), 0)
    XCTAssertEqual(bilinearGrid(emptyField, 0, 0, n: 2), 0)

    let singleField = [42.0]
    XCTAssertEqual(bilinearGrid(singleField, 0, 0, n: 1), 42.0)

    // 2x2-Gitter: [10, 20, 30, 40]
    let field = [10.0, 20.0, 30.0, 40.0]
    // Mitte (0.5, 0.5) -> Bilinear-Mittelwert 25.0
    XCTAssertEqual(bilinearGrid(field, 0.5, 0.5, n: 2), 25.0)

    let badInputs = [Double.nan, Double.infinity, -Double.infinity, 1e300, -1e300]
    for bad in badInputs {
      XCTAssertEqual(bilinearGrid(field, bad, 0.5, n: 2), 0)
      XCTAssertEqual(bilinearGrid(field, 0.5, bad, n: 2), 0)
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
    let bands = RiverRibbonRenderer().build(terrain)
    let n = terrain.cfg.n, sea = terrain.cfg.sea
    var checked = 0
    var failures: [String] = [], spikes: [String] = []
    for (s, strip) in bands.strips.enumerated() where strip.kind == .river {
      let points = strip.points
      func height(_ p: RiverBands.Strip.Point) -> Double { terrain.h[p.cell(n: n)] }
      guard points.count >= 12, height(points[points.count - 1]) <= sea else { continue }  // endet nicht im Meer
      // Letzte Landstelle vor dem Meer: wie im Renderer (Schnitt an der
      // Wasserlinie) der Übergang ins Meer von der QUELLE her. Rückwärts vom
      // Bandende fand die Suche bei einer Linie, die ein Stück über den Schelf
      // läuft, eine einzelne Inselzelle im Meer statt der Wasserlinie (Linux,
      // Seed 1337: Halbbreite 0,31 an einem Knick über einer Inselzelle).
      guard let firstSea = points.firstIndex(where: { height($0) <= sea }) else { continue }
      let v = firstSea - 1
      guard v >= 10 else { continue }
      let upstream = points[(v - 10)..<v].map(\.halfWidth).max() ?? 0
      let upstreamAlpha = points[(v - 10)..<v].map(\.alpha).max() ?? 0
      guard upstream > 1, upstreamAlpha > 0.5 else { continue }      // kein sichtbarer Hauptlauf
      // Mündung über einen Seespiegel (Lagune, nachlaufender `waterLevel`):
      // dort gilt die See-Übergabe nach der Wassersäule, nicht diese.
      let apron = points[(v - 3)...v].contains {
        let c = $0.cell(n: n)
        return terrain.waterLevel[c] - terrain.h[c] > WaterRender.pondContourLo
      }
      if apron { continue }
      checked += 1
      let alpha = points[v].alpha, width = points[v].halfWidth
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
    XCTAssertTrue(renderer.build(oxbowTerrain).strips.isEmpty, "Altarm mit inf-Knoten darf nicht trappen")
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
      testTerrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesNormal.count, 16 * 16 * 4)

    let bytesSharp = renderer.bytes(
      testTerrain, bandChannelFlags: [], bandCoverage: [], blurred: false)
    XCTAssertEqual(bytesSharp.count, 16 * 16 * 4)

    state.receiver = [Int32](repeating: -5, count: 16 * 16)
    testTerrain.restore(state)
    let bytesNeg = renderer.bytes(
      testTerrain, bandChannelFlags: [], bandCoverage: [])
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
      nanTerrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesNan.count, nanTerrain.cfg.count * 4)

    // Byteweiser Vergleich gegen Terrain ohne Kanäle: zeigt, dass der korrupte Kanal
    // nachweislich übersprungen und nicht (z. B. geklemmt) gestempelt wurde.
    let cleanTerrain = Terrain(allocating: renderConfig(n: 16), seed: 1337)
    let bytesClean = WaterFieldRenderer().bytes(
      cleanTerrain, bandChannelFlags: [], bandCoverage: [])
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

    let bytesOxbowSharp = renderer.bytes(
      oxbowTerrain, bandChannelFlags: [], bandCoverage: [], blurred: false)
    XCTAssertEqual(bytesOxbowSharp.count, oxbowTerrain.cfg.count * 4)

    // Nachbarknoten 4 (4, 4) und 6 (6, 6) müssen den Altarm-Saum im R-Kanal tragen
    // (pinnt die continue-Semantik: Schleife bricht bei inf nicht ab).
    let cell4 = 4 * 16 + 4
    let cell6 = 6 * 16 + 6
    XCTAssertGreaterThan(bytesOxbowSharp[cell4 * 4], 0, "Knoten 4 vor inf-Knoten muss gestempelt werden")
    XCTAssertGreaterThan(bytesOxbowSharp[cell6 * 4], 0, "Knoten 6 nach inf-Knoten muss gestempelt werden")

    // Der inf-Knoten selbst darf weder an seiner ursprünglichen Position (5, 5)
    // noch an einer geklemmten Randposition (15, 0) gestempelt worden sein.
    let cell5 = 5 * 16 + 5
    let cellClamp = 0 * 16 + 15
    XCTAssertEqual(bytesOxbowSharp[cell5 * 4], 0, "inf-Knoten-Zelle darf ungestempelt bleiben")
    XCTAssertEqual(bytesOxbowSharp[cellClamp * 4], 0, "inf-Knoten darf nicht an den Rand geklemmt gestempelt werden")

    let bytesOxbow = renderer.bytes(
      oxbowTerrain, bandChannelFlags: [], bandCoverage: [])
    XCTAssertEqual(bytesOxbow.count, oxbowTerrain.cfg.count * 4)
    XCTAssertGreaterThan(bytesOxbow[cell4 * 4], 0)
    XCTAssertGreaterThan(bytesOxbow[cell6 * 4], 0)
    XCTAssertEqual(bytesOxbow[cellClamp * 4], 0)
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
    let bytes = renderer.bytes(terrain, bandChannelFlags: [], bandCoverage: [])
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
    let normalBytes = renderer.bytes(normalTerrain, bandChannelFlags: [], bandCoverage: [])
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
      terrain, bandChannelFlags: banded ? [true] : [],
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
    let overlays = RenderState().frame(terrain)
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
