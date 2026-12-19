import XCTest
@testable import SimCore

/// Wächter für die Render-Kalibrierung des Wasserfelds (Issue #32, `WaterRender`).
///
/// Die Zahlen selbst sind reine Arithmetik; genau ihre PAARUNGEN sind fragil:
/// Komponenten-Fade ↔ Shader-Smoothstep ↔ Altarm-Stempel. Diese Tests pinnen
/// die Kalibrierung. Die Shader tragen die Zahlen seit #92 nicht mehr selbst —
/// sie reisen als `water_*`-Uniforms über die Brücke (`SimRender.CalibrationRegistry`,
/// Wächter: `WaterUniformsTests` + `game/tests/water_uniforms.gd`); die
/// Quelltext-Wächter hier prüfen nur noch STRUKTUR: welche Shader-Stelle
/// welche Uniform liest.
/// `WaterRendererTests` führt die Anwendung im godot-freien `SimRender`-Target
/// aus und prüft insbesondere die Band↔Raster-Übergabe.
final class WaterRenderTests: XCTestCase {

    // MARK: Kohärenz-Fade: reine Funktion der Komponentengröße

    func testComponentFadeWindow() {
        // Fenster 10 → 50 Zellen, linear; außerhalb geklemmt.
        XCTAssertEqual(WaterRender.componentFadeLoCells, 10.0)
        XCTAssertEqual(WaterRender.componentFadeHiCells, 50.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 0), 0.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 10), 0.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 11), 0.025, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.componentFade(cells: 30), 0.5, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.componentFade(cells: 50), 1.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 100_000), 1.0)
    }

    func testComponentFadeIsMonotonicAndBounded() {
        var previous = -1.0
        for cells in 0...200 {
            let fade = WaterRender.componentFade(cells: cells)
            XCTAssertGreaterThanOrEqual(fade, previous, "Fade darf nicht fallen")
            XCTAssertGreaterThanOrEqual(fade, 0.0)
            XCTAssertLessThanOrEqual(fade, 1.0)
            previous = fade
        }
    }

    func testFadeReplacesHardCutoffWithoutJump() {
        // Kern der Umstellung (#32): kein Sprung mehr an der alten harten Schwelle
        // 25 Zellen — dort PLOPPTEN wachsende Seen. Der größte Schritt zwischen
        // benachbarten Größen ist eine Zelle Fenster-Breite.
        let step = 1.0 / (WaterRender.componentFadeHiCells - WaterRender.componentFadeLoCells)
        for cells in 0..<200 {
            let delta = WaterRender.componentFade(cells: cells + 1)
                - WaterRender.componentFade(cells: cells)
            XCTAssertLessThanOrEqual(delta, step + 1e-12)
        }
        XCTAssertGreaterThan(WaterRender.componentFade(cells: 25), 0.0)
        XCTAssertLessThan(WaterRender.componentFade(cells: 25), 1.0,
                          "25 Zellen liegen MITTEN im Fade — nicht wieder als Kante")
    }

    // MARK: Wo die Shader-Fenster den Fade schneiden (Sichtbarkeits-Grenzen)

    func testLakeGateVisibilityThresholds() {
        // See-Kanal = GATE: smoothstep(0.04, 0.35, fade). Unsichtbar bis ~11,
        // voll ab 24 Zellen (Herleitung im WaterRender-Kommentar).
        XCTAssertLessThanOrEqual(WaterRender.componentFade(cells: 11), WaterRender.lakeGateLo)
        XCTAssertGreaterThan(WaterRender.componentFade(cells: 12), WaterRender.lakeGateLo)
        XCTAssertLessThan(WaterRender.componentFade(cells: 23), WaterRender.lakeGateHi)
        XCTAssertGreaterThanOrEqual(WaterRender.componentFade(cells: 24), WaterRender.lakeGateHi)
    }

    func testStreamChannelIsGatedNotFaded() {
        // Fluss-Kanal = GATE, kein weicher Fade: unter 28 Zellen trägt eine
        // Komponente nichts, ab 28 ihre volle Intensität. Das Gate sitzt bei
        // riverMaskHi — der Fade-Höhe, ab der ein voller Lauf schon deckt.
        XCTAssertEqual(WaterRender.streamGateFade, WaterRender.riverMaskHi)
        XCTAssertEqual(WaterRender.streamGateCells, 28)
        XCTAssertEqual(WaterRender.streamGate(componentFade: WaterRender.componentFade(cells: 27)), 0)
        XCTAssertEqual(WaterRender.streamGate(componentFade: WaterRender.componentFade(cells: 28)), 1)
        // Am Gate deckt ein voller Lauf sofort — nur so kann beim Einschalten
        // kein Saum ohne Wasser stehenbleiben.
        XCTAssertEqual(WaterRender.riverMask(stream: WaterRender.streamGateFade), 1.0, accuracy: 1e-12)
    }

    func testSmallStreamComponentPaintsNeitherWaterNorShore() {
        // REGRESSION (Review zu #32/#31): mit `sd *= fade` landete eine isolierte
        // 16-Zell-Komponente mit voller Intensität bei stream = 0.15 — riverMask 0
        // (kein Wasser), shore aber ≈ 0.94: ein sandbrauner Fleck, wo der alte
        // harte Cutoff exakt 0 lieferte. Über den ganzen kritischen Bereich prüfen,
        // nicht nur an einer Stelle.
        for cells in 0...(WaterRender.streamGateCells - 1) {
            let stream = 1.0 * WaterRender.streamGate(componentFade: WaterRender.componentFade(cells: cells))
            XCTAssertEqual(stream, 0.0, "\(cells) Zellen dürfen den Fluss-Kanal nicht speisen")
            XCTAssertEqual(WaterRender.riverMask(stream: stream), 0.0)
            XCTAssertEqual(WaterRender.shore(stream: stream, lakeGateChannel: 0, pond: 0), 0.0,
                           "\(cells) Zellen: kein Ufer-Saum ohne Wasser")
        }
    }

    func testFadingLakeShowsWaterBeforeShore() {
        // REGRESSION: der Saum sättigt bei Kanal 0.16, das See-Gate erst bei 0.35 —
        // ohne den `dry`-Faktor im Shader tönte eine halb eingeblendete Seefläche
        // ihren eigenen Grund sandbraun, bevor das Wasser sichtbar wird.
        // Im Seeinneren (Wassersäule über der Kontur) gibt es NIE Saum …
        let deepPond = WaterRender.pondContourHi + 0.01
        for cells in 0...60 {
            let gate = WaterRender.componentFade(cells: cells)
            XCTAssertEqual(WaterRender.shore(stream: 0, lakeGateChannel: gate, pond: deepPond), 0.0,
                           accuracy: 1e-12, "\(cells) Zellen: Saum im Wasser")
        }
        // … und auf dem trockenen Uferring bleibt der gemessene Saum erhalten
        // (docs/lake-shore-contour-measurements.md: Ring-Kanalwert ≈ 0.11 → 0.27).
        XCTAssertEqual(WaterRender.shore(stream: 0, lakeGateChannel: 0.1135, pond: 0), 0.27,
                       accuracy: 0.02)
    }

    func testGateSaturatesBeforeRiverMask() {
        // Verworfene Variante festhalten: die Gate-Kurve NICHT auch auf den
        // Fluss-Kanal legen. Sie sättigt früher (0.35 < 0.45) — kombiniert wären
        // 18-Zell-Fetzen voll sichtbar, genau die Sprenkel, die der Fade abwehrt.
        XCTAssertLessThan(WaterRender.lakeGateHi, WaterRender.riverMaskHi)
        XCTAssertLessThan(WaterRender.lakeGateLo, WaterRender.riverMaskLo)
    }

    func testShoreWindowSitsUnderTheWaterWindow() {
        // Der Grund, warum der Fluss-Kanal kein weiches Fade verträgt: sein
        // Saum-Fenster liegt KOMPLETT unter seinem Wasser-Fenster.
        XCTAssertLessThan(WaterRender.shoreLo, WaterRender.shoreHi)
        XCTAssertLessThanOrEqual(WaterRender.shoreHi, WaterRender.riverMaskLo)
        // Der Ribbon-Saum (#31) lebt genau in diesem Fenster: sichtbar als Nass-
        // Halo, aber nie als eigener Fluss unter dem Band.
        XCTAssertGreaterThan(WaterRender.ribbonHaloIntensity, WaterRender.shoreLo)
        XCTAssertLessThan(WaterRender.ribbonHaloIntensity, WaterRender.riverMaskLo)
    }

    // MARK: Uferkontur ↔ Altarm-Stempel

    func testPondWindowsStayInOrder() {
        // Drei Fenster lesen dieselbe Wassersäule; ihre Reihenfolge IST die
        // Kalibrierung: erst Farb-Kontur (die Farbe reicht bis fast an die echte
        // Uferlinie), dann der Geometrie-Hub, die Tiefen-Rampe füllt dazwischen.
        XCTAssertEqual(WaterRender.pondContourLo, 0.003)
        XCTAssertEqual(WaterRender.pondContourHi, 0.02)
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.pondContourHi)
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.geometryLiftLo)
        XCTAssertLessThan(WaterRender.geometryLiftLo, WaterRender.geometryLiftHi)
        XCTAssertLessThan(WaterRender.lakeDepthLo, WaterRender.geometryLiftLo)
        XCTAssertGreaterThan(WaterRender.lakeDepthSpan, 0)
    }

    // MARK: Schutzmaske (Issue #154)

    func testProtectMaskReadsVisibilityFromTheShaderWindows() {
        // „Sichtbar" heißt für die Schutzmaske dasselbe wie im Shader: wandert
        // eine smoothstep-Unterkante, wandert die Maske mit, statt Wasser
        // ungeschützt zu lassen oder trockenes Ufer zu sperren.
        XCTAssertEqual(WaterRender.protectRiverThreshold, WaterRender.riverMaskLo)
        XCTAssertEqual(WaterRender.protectLakeThreshold, WaterRender.lakeGateLo)
        XCTAssertEqual(WaterRender.protectBandThreshold, 0.01)
        // Der Saum muss die zwei Blur-Pässe des See-Kanals decken, die der
        // RS_WATER_GPU-Pfad CPU-seitig auslässt (Begründung am Wert).
        XCTAssertEqual(WaterRender.protectSeamCells, 2)
    }

    func testShaderReadsEveryWindowFromItsUniform() throws {
        // Die ZAHLEN reisen seit #92 über die Brücke; was hier bleibt, ist der
        // Struktur-Vertrag: WELCHE Shader-Stelle WELCHES Fenster liest. Ein
        // vertauschtes Fenster (etwa shore-Uniforms im See-Gate) käme durch
        // jeden End-to-End-Setz-Test — nur dieser Vergleich sieht es.
        // Die Fenster laufen über `calib_window` (Review zu #105): ohne
        // SimNode stehen die Uniforms auf 0, und smoothstep mit edge0 >= edge1
        // ist laut GLSL-Spec undefiniert — das Epsilon dort ist Totalität,
        // keine Kalibrier-Kopie.
        let shader = try repoFile("game/shaders/terrain.gdshader")
        assertContains(shader,
            "float calib_window(float lo, float hi, float x)",
            hint: "Fenster-Helfer existiert (Totalität der Editor-Vorschau)")
        assertContains(shader,
            "smoothstep(lo, max(hi, lo + 1e-6), x)",
            hint: "Fenster-Helfer klemmt gegen edge0 >= edge1 (GLSL-UB)")
        assertContains(shader,
            "calib_window(water_pond_contour_lo, water_pond_contour_hi, pond)",
            hint: "Kontur-Fuß/Sattel der Uferlinie liest WaterRender.pondContour*")
        assertContains(shader,
            "calib_window(water_lake_gate_lo, water_lake_gate_hi, water_at(uv).g)",
            hint: "See-GATE liest WaterRender.lakeGate*")
        assertContains(shader,
            "calib_window(water_river_mask_lo, water_river_mask_hi, stream)",
            hint: "Fluss-INTENSITÄT liest WaterRender.riverMask*")
        assertContains(shader,
            "calib_window(water_river_depth_lo, water_river_depth_hi, stream)",
            hint: "Fluss-TIEFE liest WaterRender.riverDepth* (bis zum Review zu #174 eine Zahl im Shader)")
        assertContains(shader,
            "calib_window(water_lake_gate_lo, water_lake_gate_hi, lake_gate)",
            hint: "Pixel-Stufe liest das See-Gate aus demselben Abgriff wie den Fluss-Kanal")
        // Die Aufrufstellen im Terrain-Fragment selbst, auf der NICHT
        // aufgelösten Datei: die Körper in lake_mask.gdshaderinc erfüllen die
        // Prüfungen oben immer, auch wenn das Terrain die See-Maske anders
        // rechnete (#264).
        let terrainOwn = try RepoSource.probe("game/shaders/terrain.gdshader")
        for call in ["float lakeMask = lake_mask_of(pond, lake_gate);",
                     "float dry = 1.0 - pond_contour(pond);"] {
            XCTAssertTrue(terrainOwn.contains(call), "terrain.gdshader ruft nicht mehr: \(call)")
        }
        // Gegenseite: das Band blendet über DIESELBE See-Maske aus. Hängt an
        // einer Zeile; eine eigene Rechnung dort ließe Band und Raster-See
        // still auseinanderlaufen.
        let waterOwn = try RepoSource.probe("game/shaders/water.gdshader")
        XCTAssertEqual(waterOwn.count(of: "float lake = lake_mask_at(guv);"), 1,
                       "water.gdshader nimmt die See-Maske nicht mehr aus lake_mask.gdshaderinc")
        assertContains(shader,
            "calib_window(water_shore_lo, water_shore_hi, max(stream, lake_gate))",
            hint: "Ufer-Saum liest WaterRender.shore*")
        assertContains(shader,
            "calib_window(water_geometry_lift_lo, water_geometry_lift_hi, pond)",
            hint: "Hub der Wasser-Geometrie liest WaterRender.geometryLift*")
        assertContains(shader,
            "clamp((pond - water_lake_depth_lo) / max(water_lake_depth_span, 1e-6), 0.0, 1.0)",
            hint: "See-Tiefenrampe liest WaterRender.lakeDepth* (max: 0/0-NaN-Schutz)")
    }

    // MARK: Geometrie-Wasser (Issue #34): Übergabe Band ↔ Raster

    func testGeometryHandsOverExactlyWhereTheRasterStarts() {
        // Der Kern von #34: das Band malt das Flachwasser, das der See-Kanal
        // NICHT malen darf, und hört auf, wo dieser übernimmt. Genau EINE Zahl
        // trennt beide — deshalb ist die Delta-Front die rawWet-Schwelle selbst
        // und keine zweite Kalibrierung daneben.
        XCTAssertEqual(WaterRender.lakeRawWetDepth, 0.03)
        XCTAssertEqual(WaterRender.deltaFrontDepth, WaterRender.lakeRawWetDepth)
        // Und sie liegt über dem Fuß der Uferkontur: dazwischen liegt das Band.
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.deltaFrontDepth)
        // Kein Spalt: die Ausblende-Rampe des Bands beginnt am Kontur-Fuß, also
        // dort, wo der Shader die Uferlinie überhaupt erst zeichnet.
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.pondContourHi)
        XCTAssertLessThanOrEqual(WaterRender.pondContourHi, WaterRender.deltaFrontDepth)
    }

    func testDeltaArmGeometryStaysASubordinatePlume() {
        // Ein Delta-Arm liegt IM Wasser des Beckens — er darf es tönen, nicht
        // ersetzen. Deckkraft deutlich unter 1, Fächer-Winkel unter 45°, und
        // eine sinnvolle Armlänge.
        XCTAssertGreaterThan(WaterRender.deltaArmOpacity, 0)
        XCTAssertLessThan(WaterRender.deltaArmOpacity, 0.5)
        XCTAssertGreaterThan(WaterRender.deltaArmSpread, 0)
        XCTAssertLessThan(WaterRender.deltaArmSpread, Double.pi / 4)
        XCTAssertLessThan(WaterRender.deltaMinArmCells, WaterRender.deltaMaxArmCells)
        XCTAssertGreaterThanOrEqual(WaterRender.deltaMinArmCells, 2)
        XCTAssertGreaterThan(WaterRender.mouthOverlapCells, 0)
    }

    func testBandsSitOnTheWaterSurfaceNotAboveIt() {
        // Das Meer ist eine eigene Ebene: darüber liegt nichts, sonst schwebt das
        // Band als Platte. Der See wird vom Terrain-Gitter getragen, das im
        // Apron noch UNTER dem Spiegel liegt: dort ein Hauch darüber.
        XCTAssertLessThan(WaterRender.ribbonSeaSurfaceSink, 0)
        XCTAssertGreaterThan(WaterRender.ribbonLakeSurfaceLift, 0)
        // Beide deutlich kleiner als der Land-Lift (`RenderContract.riverLift`,
        // über die Brücke auch in den Godot-Wächtern), sonst wäre die Wasser-Sonderbehandlung
        // wirkungslos. Die Schichten-Kopplung prüft `RenderContractTests`.
        XCTAssertLessThan(abs(WaterRender.ribbonSeaSurfaceSink), RenderContract.riverLift)
        XCTAssertLessThan(WaterRender.ribbonLakeSurfaceLift, RenderContract.riverLift)
    }

    func testRibbonKindsMapToTheShaderWeights() {
        // Der Typ-Kanal (UV2.x) trägt drei diskrete Werte, der Shader liest sie
        // als weiche Gewichte. Jeder Typ muss GENAU sein Gewicht bekommen —
        // sonst kräuselt ein Altarm wie ein Fluss oder ein Delta-Arm wird
        // tiefblau statt trüb.
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: WaterRender.ribbonKindRiver), 0)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: WaterRender.ribbonKindRiver), 0)
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: WaterRender.ribbonKindDelta), 0)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: WaterRender.ribbonKindDelta), 1)
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: WaterRender.ribbonKindOxbow), 1)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: WaterRender.ribbonKindOxbow), 0)
    }

    func testWaterShaderMatchesRibbonContract() throws {
        // Wie beim Terrain-Shader: die Zahlen reisen, die STRUKTUR (welches
        // Fenster den Typ-Kanal liest) bleibt der Quelltext-Vertrag.
        let shader = try repoFile("game/shaders/water.gdshader")
        assertContains(shader,
            "smoothstep(lo, max(hi, lo + 1e-6), x)",
            hint: "Fenster-Helfer klemmt gegen edge0 >= edge1 (GLSL-UB, s. Terrain)")
        assertContains(shader,
            "calib_window(water_ribbon_still_lo, water_ribbon_still_hi, v_kind)",
            hint: "Stillwasser-Gewicht liest WaterRender.ribbonStill*")
        assertContains(shader,
            "calib_window(water_ribbon_delta_lo, water_ribbon_delta_hi, v_kind)",
            hint: "Delta-Gewicht liest WaterRender.ribbonDelta*")
        assertContains(shader, "v_kind = UV2.x",
            hint: "Typ-Kanal des Vertex-Vertrags == UV2.x")
    }




    // MARK: Kanalbreiten (Issue #51)

    func testRibbonWidthFollowsDischarge() {
        // w ∝ √Q (Leopold/Maddock): am Referenz-Abfluss genau die Stempel-Optik,
        // darüber breiter, darunter schmaler — mit Boden und Deckel.
        let reference = 280.0
        XCTAssertEqual(WaterRender.ribbonHalfWidthAtReference, 0.8)
        XCTAssertEqual(WaterRender.ribbonHalfWidthFloorCells, 0.12)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCapCells, 3.2)
        // Quergefälle-Klemme der Band-Kanten: quer zur Fließrichtung steht eine
        // Wasserfläche praktisch eben — Kanten steiler als diese Neigung sind
        // Schluchtwände, keine Ufer.
        XCTAssertEqual(WaterRender.ribbonMaxCrossSlope, 0.4)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: reference,
                                                        referenceCells: reference),
                       WaterRender.ribbonHalfWidthAtReference, accuracy: 1e-12)
        // Vierfacher Abfluss = doppelte Breite (der Exponent, nicht nur der Trend).
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: 4 * reference,
                                                        referenceCells: reference),
                       2 * WaterRender.ribbonHalfWidthAtReference, accuracy: 1e-12)
        // Boden und Deckel greifen an beiden Enden — auch bei Unsinns-Eingaben.
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: -5,
                                                        referenceCells: reference),
                       WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: 1e9,
                                                        referenceCells: reference),
                       WaterRender.ribbonHalfWidthCapCells)
        // Der Altarm ist konstant breit und liegt im selben Fenster.
        XCTAssertEqual(WaterRender.oxbowHalfWidthCells, 1.0)
        XCTAssertGreaterThan(WaterRender.oxbowHalfWidthCells,
                             WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertLessThan(WaterRender.oxbowHalfWidthCells,
                          WaterRender.ribbonHalfWidthCapCells)
    }

    func testHaloAlwaysCoversTheBand() {
        // Der Nass-Halo im Wasserfeld wird um die BAND-Halbbreite gestempelt.
        // Ohne Rand endete er an der Bandkante — dann steht das Band auf einer
        // harten Farbkante statt in einem Ufer (Rückbau-Ursache f3556c8).
        XCTAssertEqual(WaterRender.ribbonHaloMarginCells, 1.0)
        XCTAssertGreaterThan(WaterRender.ribbonHaloMarginCells, 0)
        XCTAssertEqual(WaterRender.ribbonHaloIntensity, 0.14)
    }

    func testDeltaArmIsWiderThanTheChannelItComesFrom() {
        // Der Strom verliert an der Mündung seine Tiefe, nicht sein Wasser.
        XCTAssertEqual(WaterRender.deltaArmMinHalfWidthCells, 1.5)
        XCTAssertGreaterThan(WaterRender.deltaArmWidthAtMouth, 1)
        // … und läuft zur Front hin schmaler aus, ohne je auf 0 zu fallen (das
        // macht der Taper am Ende, nicht das Breiten-Profil).
        XCTAssertGreaterThan(WaterRender.deltaArmWidthAtMouth
                             - WaterRender.deltaArmWidthTaper, 0)
        XCTAssertLessThan(WaterRender.deltaArmWidthAtMouth
                          - WaterRender.deltaArmWidthTaper, 1)
        XCTAssertLessThan(WaterRender.deltaArmRankFactor, 1)
        XCTAssertGreaterThan(WaterRender.deltaArmRankFactor, 0)
    }

    func testBandEndsAndGatesStayInOrder() {
        XCTAssertEqual(WaterRender.ribbonSourceTaperCells, 4.0)
        XCTAssertEqual(WaterRender.ribbonTailTaperCells, 2.0)
        // Die Quelle blendet länger ein, als das Ende ausblendet: ein Oberlauf
        // soll wachsen, ein Ende nur die Kante brechen.
        XCTAssertGreaterThan(WaterRender.ribbonSourceTaperCells,
                             WaterRender.ribbonTailTaperCells)
        XCTAssertEqual(WaterRender.ribbonMinimumAlpha, 0.02)
        // Strahler 3 rein, Strahler 2 raus — genau das ist die Hierarchie-Gate.
        // (Von 4/3 gesenkt, Begründung und Messung: `ribbonMinimumRank`.)
        XCTAssertEqual(WaterRender.ribbonRankDivisor, 6.0)
        XCTAssertLessThan(2 / WaterRender.ribbonRankDivisor, WaterRender.ribbonMinimumRank)
        XCTAssertLessThan(WaterRender.ribbonMinimumRank, 3 / WaterRender.ribbonRankDivisor)
        // Die Mündungs-Suche muss weiter reichen als die Überlappung, sonst
        // findet sie das Wasser nie tief genug (Band endet vor der Uferlinie).
        XCTAssertGreaterThan(Double(WaterRender.mouthSearchCells),
                             WaterRender.mouthOverlapCells)
        // Kaskaden-Übergabe: unter Lo bleibt das Band voll, ab Lo + Span malt
        // nur noch das Raster.
        XCTAssertEqual(WaterRender.cascadeSlopeLo, 0.02)
        XCTAssertEqual(WaterRender.cascadeSlopeSpan, 0.03)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: 0.01), 0)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: 0.05), 1)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: -0.05), 1,
                       "Gefälle-Richtung darf die Übergabe nicht umgehen")
    }

    /// Raster an Steilwänden (Befund #174, Seed 1337 / Jahr 2.305): das
    /// Raster weicht erst dort, wo das Band die Kaskade schon VOLL abgegeben
    /// hat — dazwischen bliebe sonst eine Strecke ohne jedes Wasser. Und es
    /// weicht am Abfluss-Kanal selbst, damit Wasser und Ufersaum zusammen gehen.
    func testRasterLeavesWallsOnlyAboveTheBandCascade() throws {
        XCTAssertEqual(WaterRender.rasterWallSlopeLo,
                       (WaterRender.cascadeSlopeLo + WaterRender.cascadeSlopeSpan) * RenderContract.heightScale,
                       accuracy: 1e-12, "Wand-Fenster beginnt an der vollen Kaskaden-Übergabe des Bands")
        XCTAssertGreaterThan(WaterRender.rasterWallSlopeHi, WaterRender.rasterWallSlopeLo)
        let shader = try repoFile("game/shaders/terrain.gdshader")
        // `world_slope` selbst (sichtbare Neigung, dieselbe wie die
        // Gletscherspalten) pinnt RenderContractTests über `hscale`.
        assertContains(shader,
            "float stream = w.r * (1.0 - calib_window(water_wall_slope_lo, water_wall_slope_hi, world_slope));",
            hint: "Wand-Fenster liest WaterRender.rasterWallSlope* am Abfluss-Kanal")
    }

    func testOxbowFilterIsSharedAndSelfConsistent() {
        XCTAssertEqual(WaterRender.oxbowMinimumNodes, 20)
        XCTAssertEqual(WaterRender.oxbowMaximumTrimmedNodes, 3)
        XCTAssertEqual(WaterRender.oxbowEndFadeSteps, 3.0)
        XCTAssertEqual(WaterRender.oxbowMaximumOpacity, 0.7)
        XCTAssertEqual(WaterRender.oxbowVisibleYears, 6000.0)
        // Eine gerade noch zugelassene Schleife muss nach dem Trimmen der
        // Hals-Enden noch einen Bogen übrig haben — sonst emittieren beide
        // Pfade (Geometrie und Stempel) nichts und der Filter wäre wirkungslos.
        XCTAssertGreaterThan(WaterRender.oxbowMinimumNodes,
                             2 * WaterRender.oxbowMaximumTrimmedNodes)
        // Ein Altarm ist trübes Stillwasser, nie volle Deckkraft.
        XCTAssertLessThan(WaterRender.oxbowMaximumOpacity, 1)
    }

    // MARK: Track-Maske, Abstufung, Verbreiterung (Issue #51)

    func testTrackMaskWindow() {
        XCTAssertEqual(WaterRender.trackMaskLo, 0.18)
        XCTAssertEqual(WaterRender.trackMaskSpan, 0.24)
        XCTAssertEqual(WaterRender.trackMask(streamMap: 0.18), 0)
        XCTAssertEqual(WaterRender.trackMask(streamMap: 0.0), 0)
        XCTAssertEqual(WaterRender.trackMask(streamMap: 0.3), 0.5, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.trackMask(streamMap: 0.42), 1, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.trackMask(streamMap: 9), 1)
        // Wer die Maske passiert, ist ein echter Lauf: das Gewicht startet auf
        // dem Sockel und erreicht bei voller Maske exakt 1.
        XCTAssertEqual(WaterRender.trackWeight(mask: 0), WaterRender.trackWeightFloor)
        XCTAssertEqual(WaterRender.trackWeight(mask: 1), 1, accuracy: 1e-12)
    }

    func testCorridorMaskSitsUnderTheTrackMask() {
        // Der Korridor IST per Definition ein echter Lauf (Zentrumslinie) — sein
        // Fenster liegt deshalb tiefer als das der freien Raster-Läufe, und sein
        // Sockel ebenfalls (er darf verblassen, nicht verschwinden).
        XCTAssertEqual(WaterRender.corridorTrackLo, 0.1)
        XCTAssertEqual(WaterRender.corridorTrackSpan, 0.2)
        XCTAssertLessThan(WaterRender.corridorTrackLo, WaterRender.trackMaskLo)
        XCTAssertEqual(WaterRender.corridorMask(streamMap: 0.2), 0.5, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.corridorWeight(mask: 0), WaterRender.corridorWeightFloor)
        XCTAssertEqual(WaterRender.corridorWeight(mask: 1), 1, accuracy: 1e-12)
        XCTAssertLessThan(WaterRender.corridorWeightFloor, WaterRender.trackWeightFloor)
        // Band-Kohärenz liest dieselbe Maske, gemittelt über den ganzen Kanal.
        XCTAssertEqual(WaterRender.ribbonSupportLo, 0.35)
        XCTAssertEqual(WaterRender.ribbonSupportSpan, 0.3)
        XCTAssertLessThan(WaterRender.ribbonSupportLo + WaterRender.ribbonSupportSpan, 1)
    }

    func testStreamGradingIsMonotonicAndBounded() {
        let creek = 280.0
        XCTAssertEqual(WaterRender.streamIntensityBase, 0.4)
        XCTAssertEqual(WaterRender.streamIntensityLogDivisor, 4.0)
        var previous = 0.0
        for q in stride(from: creek, through: 400 * creek, by: creek) {
            let value = WaterRender.streamIntensity(dischargeCells: q, creekCells: creek)
            XCTAssertGreaterThanOrEqual(value, previous)
            XCTAssertLessThanOrEqual(value, 1)
            previous = value
        }
        // An der Render-Schwelle trägt ein Lauf schon sichtbar — sonst begänne
        // jeder Fluss als Saum-ohne-Wasser (s. `riverMaskLo`).
        XCTAssertGreaterThan(WaterRender.streamIntensity(dischargeCells: creek,
                                                         creekCells: creek),
                             WaterRender.riverMaskLo)
        // Wie die Geschwister-Funktionen klemmt die Abstufung ihren Abfluss
        // selbst: ein negativer Wert darf kein NaN ins Wasserfeld tragen.
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: -10 * creek,
                                                   creekCells: creek),
                       WaterRender.streamIntensityBase)
        XCTAssertEqual(WaterRender.streamPondTolerance, 0.01)
        // Das Fluss-Feld hält sich an nahezu ungeflutete Zellen; alles Tiefere
        // gehört dem See-Kanal.
        XCTAssertLessThan(WaterRender.streamPondTolerance, WaterRender.lakeRawWetDepth)
    }

    func testWideningKeepsTheHierarchy() {
        XCTAssertEqual(WaterRender.widenThresholds, [0.55, 0.8])
        XCTAssertEqual(WaterRender.widenFalloff, 0.09)
        XCTAssertEqual(WaterRender.widenBarTolerance, 0.004)
        // Aufsteigend und unter 1: jeder Pass verbreitert nur noch kräftigere
        // Läufe (Bäche bleiben fadendünn).
        XCTAssertEqual(WaterRender.widenThresholds, WaterRender.widenThresholds.sorted())
        for thresh in WaterRender.widenThresholds {
            XCTAssertGreaterThan(thresh, WaterRender.riverMaskLo)
            XCTAssertLessThan(thresh, 1)
        }
        // Ein verbreiterter Nachbar muss über der Wasser-Schwelle des Shaders
        // landen, sonst malte die Dilatation nur unsichtbaren Saum.
        XCTAssertGreaterThan(WaterRender.widenThresholds[0] - WaterRender.widenFalloff,
                             WaterRender.riverMaskLo)
        // Die Bank-Toleranz ist eine HÖHE (Wassersäule), kein Intensitätswert:
        // sie muss unter dem Fuß der Uferkontur bleiben, sonst übermalte die
        // Kosmetik-Breite echte Mittelbänke.
        XCTAssertLessThan(WaterRender.widenBarTolerance, WaterRender.pondContourHi)
    }

    func testContinuityChainStaysVisible() {
        XCTAssertEqual(WaterRender.continuityDecayPerCell, 0.015)
        XCTAssertEqual(WaterRender.continuityFloor, 0.3)
        // Die bergab propagierte Kette bricht ab, BEVOR sie unsichtbar wird —
        // sonst liefe ein Faden unter der Wasser-Schwelle weiter und malte nur
        // noch Saum ohne Wasser.
        XCTAssertGreaterThan(WaterRender.continuityFloor, WaterRender.riverMaskLo)
        // Und sie reicht über viele Zellen: der Zweck des Passes ist, dass ein
        // sichtbarer Fluss durchgängig bis Mündung/See läuft.
        XCTAssertGreaterThan(WaterRender.continuityDecayPerCell, 0)
        XCTAssertGreaterThan((1 - WaterRender.continuityFloor)
                             / WaterRender.continuityDecayPerCell, 30)
    }

    func testLegacyStampPathKeepsItsGrading() {
        let creek = 280.0
        XCTAssertEqual(WaterRender.stampHalfWidthCapCells, 1.0)
        // Der Stempel deckelt bei 1 Zelle Halbbreite (war 3 — Blob-Felder auf
        // den verknäulten Ebenen).
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: 1e9,
                                                       creekCells: creek),
                       WaterRender.stampHalfWidthCapCells)
        XCTAssertGreaterThan(WaterRender.stampHalfWidthCells(dischargeCells: 0,
                                                             creekCells: creek), 0)
        // Eine Zentrumslinie IST ein Fluss: höherer Sockel als das Abfluss-Feld,
        // und über der Wasser-Schwelle des Shaders.
        XCTAssertGreaterThan(WaterRender.stampIntensityBase, WaterRender.streamIntensityBase)
        XCTAssertGreaterThan(WaterRender.stampIntensity(dischargeCells: 0, creekCells: creek),
                             WaterRender.riverMaskLo)
        XCTAssertLessThanOrEqual(WaterRender.stampIntensity(dischargeCells: 1e9,
                                                            creekCells: creek), 1)
    }

    // MARK: Gemeinsame Wasser-Optik aller drei Shader (Issue #51)

    func testAllWaterShadersShareTheSameWater() throws {
        // Raster-Wasser, Band-Geometrie und offenes Meer malen dasselbe Wasser.
        // Die Farb- und Glanzwerte reisen als Uniforms (#92); hier bleibt der
        // Struktur-Vertrag, dass alle drei Shader DIESELBEN Uniforms an den
        // gleichgeformten Stellen lesen — läse einer eine andere (oder gar
        // keine), zerfielen Küste und Mündung sichtbar in Materialien.
        let terrain = try repoFile("game/shaders/terrain.gdshader")
        let water = try repoFile("game/shaders/water.gdshader")
        let ocean = try repoFile("game/shaders/ocean.gdshader")
        // Die Grundfarbe aus Seicht/Tief und der Strömungs-Schimmer gelten nur
        // fürs Binnenwasser; das offene Meer färbt seit #155 nach der echten
        // Wassertiefe über dem Schelf (`WaterRender.ocean*`, eigener Test unten).
        for (name, shader) in [("terrain", terrain), ("water", water)] {
            assertContains(shader, "mix(water_shallow_color, water_deep_color, depth)",
                           hint: "\(name): Wasserfarbe liest WaterRender.water*Color")
            assertContains(shader, "flow * water_flow_shimmer_color",
                           hint: "\(name): Strömungs-Schimmer liest WaterRender.flowShimmerColor")
        }
        for (name, shader) in [("terrain", terrain), ("water", water), ("ocean", ocean)] {
            assertContains(shader, "pow(1.0 - ndv, max(water_fresnel_exponent, 1e-6))",
                           hint: "\(name): Fresnel liest WaterRender.fresnelExponent "
                               + "(max: pow(0.0, 0.0) ist GLSL-UB, Null-Uniform der "
                               + "Editor-Vorschau)")
            // Spiegelung statt Farbe (Befund #174 „See milchig"): den Himmel
            // spiegelt Godot über SPECULAR/ROUGHNESS, der Wasserkörper tritt
            // mit dem Fresnel-Anteil zurück. Eine Himmelsfarbe in der Albedo
            // würde die Sonne wie Farbe beleuchten — genau der milchige Film.
            assertContains(shader, "*= 1.0 - fresnel;",
                hint: "\(name): Wasserkörper tritt mit Fresnel hinter die Spiegelung zurück")
            XCTAssertFalse(shader.contains("sky_reflect"),
                "\(name): keine Himmelsfarbe in der Albedo (Godot spiegelt die Umgebung selbst)")
            // Look-Iteration 14: Schaum macht die Fläche matt, fließendes
            // Binnenwasser spiegelt mit `waterRiverSpecular` schwächer.
            XCTAssertTrue(shader.contains("ROUGHNESS = water_roughness;")
                          || shader.contains("mix(land_roughness, mix(water_roughness, 0.7, foam), wet)")
                          || shader.contains("mix(water_roughness, 0.55, still)"),
                "\(name): Rauheit liest WaterRender.waterRoughness")
            XCTAssertTrue(shader.contains("SPECULAR = water_specular;")
                          || shader.contains("mix(water_specular, water_river_specular,"),
                "\(name): Specular liest WaterRender.waterSpecular/waterRiverSpecular")
        }
        // Flüsse und Seen lassen ihr lokales Bett durchscheinen. Das offene Meer
        // bleibt opak, weil sonst bei flacher Kamera die rechteckige Unterseite
        // des Terrain-Heightfields sichtbar wird.
        for (name, shader) in [("terrain", terrain), ("water", water)] {
            assertContains(shader, "mix(water_opacity_shallow, water_opacity_deep, depth)",
                           hint: "\(name): Deckkraft liest WaterRender.waterOpacity*")
        }
        assertContains(ocean, "ALPHA = 1.0;", hint: "Offenes Meer ist opak")
        // Nur die Band-Geometrie kennt Typen: Delta-Fahne und Altarm-Wasser.
        assertContains(water, "mix(water, water_delta_plume_color, delta * 0.5)",
                       hint: "Trübungsfahne liest WaterRender.deltaPlumeColor")
        assertContains(water, "mix(water, water_oxbow_water_color, still * 0.5)",
                       hint: "Altarm-Wasser liest WaterRender.oxbowWaterColor")
    }

    // MARK: Offenes Meer (Issue #155)

    func testOceanColorDarkensWithDepth() {
        // Flach türkis, tief dunkelblau: jede Stufe der Tiefen-Rampe ist
        // dunkler als die davor, sonst liest sich der Schelf nicht als Schelf.
        func luminance(_ c: (r: Double, g: Double, b: Double)) -> Double {
            0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
        }
        XCTAssertGreaterThan(luminance(WaterRender.oceanShallowColor),
                             luminance(WaterRender.oceanMidColor))
        XCTAssertGreaterThan(luminance(WaterRender.oceanMidColor),
                             luminance(WaterRender.oceanDeepColor))
        // Die Brandung ist heller als jedes Wasser, sonst verschwindet der Saum.
        XCTAssertGreaterThan(luminance(WaterRender.oceanSurfColor),
                             luminance(WaterRender.oceanShallowColor))
    }

    func testOceanDepthWindowsStayInOrder() {
        // Die Tiefe ist (sea_level − h) / oceanDepthSpan, geklemmt auf 0…1.
        // Der Saum liegt an der Wasserlinie, die Brecher enden vor dem
        // Übergang in mitteltiefes Wasser.
        XCTAssertGreaterThan(WaterRender.oceanDepthSpan, 0)
        XCTAssertGreaterThan(WaterRender.oceanSurfDepth, 0)
        XCTAssertLessThan(WaterRender.oceanSurfDepth, WaterRender.oceanBreakerDepth)
        XCTAssertLessThanOrEqual(WaterRender.oceanBreakerDepth, WaterRender.oceanMidDepth)
        XCTAssertGreaterThan(WaterRender.oceanBreakerWidth, 0)
        XCTAssertLessThan(2 * WaterRender.oceanBreakerWidth, WaterRender.oceanBreakerSpacing,
                          "Zwischen den Wellenkämmen bleibt offenes Wasser")
        XCTAssertTrue((0...1).contains(WaterRender.oceanBreakerStrength))
        XCTAssertTrue((0...1).contains(WaterRender.oceanShoalDepthVariation),
                      "Die Schlieren lassen die Schelftiefe positiv")
        XCTAssertLessThan(WaterRender.oceanMidDepth, 1)
        XCTAssertGreaterThan(WaterRender.oceanSurfStrength, 0)
        XCTAssertLessThanOrEqual(WaterRender.oceanSurfStrength, 1)
        XCTAssertLessThan(WaterRender.oceanSurfNoiseLo, WaterRender.oceanSurfNoiseHi)
        // Der Schelf ist breiter als das Ufer-Fenster des Binnenwassers: das
        // Meer darf über einer tiefen Uferkante nicht schon voll tiefblau sein.
        XCTAssertGreaterThan(WaterRender.oceanDepthSpan, WaterRender.lakeRawWetDepth)
    }

    func testOceanWavesFadeBeforeTheyAlias() {
        // Rausch-Oktaven werden feiner (Lacunarity > 1) und schwächer
        // (Gain < 1), und jede blendet aus, bevor ihre Wellenlänge unter die
        // Pixelgröße fällt. Genau das Fehlen dieses Ausblendens machte aus
        // den Sinuswellen das Streifenmuster bis zum Horizont.
        XCTAssertGreaterThan(WaterRender.oceanWaveFrequency, 0)
        XCTAssertGreaterThan(WaterRender.oceanWaveAmplitude, 0)
        XCTAssertGreaterThan(WaterRender.oceanWaveLacunarity, 1)
        XCTAssertLessThan(WaterRender.oceanWaveGain, 1)
        XCTAssertGreaterThan(WaterRender.oceanWaveGain, 0)
        XCTAssertLessThan(WaterRender.oceanWaveFadeLo, WaterRender.oceanWaveFadeHi)
        // `footprint · freq` ist die Zahl der Rausch-Zellen je Pixel. Die
        // Oktave ist aus, bevor eine Zelle kleiner als ein Pixel wird.
        XCTAssertLessThanOrEqual(WaterRender.oceanWaveFadeHi, 1)
    }

    func testOceanShaderReadsTheOceanContract() throws {
        // Struktur wie bei Terrain und Bändern: die Zahlen reisen als
        // Uniforms, hier steht nur, WELCHE Stelle WELCHEN Wert liest.
        let ocean = try repoFile("game/shaders/ocean.gdshader")
        assertContains(ocean, "smoothstep(lo, max(hi, lo + 1e-6), x)",
                       hint: "Fenster-Helfer klemmt gegen edge0 >= edge1 (GLSL-UB, s. Terrain)")
        assertContains(ocean,
            "clamp((sea_level - h_shelf) / max(water_ocean_depth_span, 1e-6), 0.0, 1.0)",
            hint: "Tiefe über dem Schelf liest WaterRender.oceanDepthSpan (max: 0/0-Schutz)")
        assertContains(ocean,
            "calib_window(0.0, water_ocean_mid_depth, depth)",
            hint: "Rampe seicht → mittel liest WaterRender.oceanMidDepth")
        assertContains(ocean,
            "calib_window(water_ocean_mid_depth, 1.0, depth)",
            hint: "Rampe mittel → tief liest WaterRender.oceanMidDepth")
        assertContains(ocean,
            "1.0 - calib_window(0.0, water_ocean_surf_depth, line_depth)",
            hint: "Brandungssaum liest WaterRender.oceanSurfDepth")
        assertContains(ocean,
            "clamp((sea_level - h) / max(water_ocean_depth_span, 1e-6), 0.0, 1.0)",
            hint: "Saum misst die scharfe Wassersäule an der Küstenlinie (Hill-Climber Nr. 8)")
        assertContains(ocean,
            "clamp(1.0 - plume * water_ocean_surf_plume_cut, 0.0, 1.0)",
            hint: "Vor Mündungen keine Brandung (WaterRender.oceanSurfPlumeCut)")
        assertContains(ocean,
            "calib_window(water_ocean_surf_noise_lo, water_ocean_surf_noise_hi,",
            hint: "Brechung des Saums liest WaterRender.oceanSurfNoise*")
        assertContains(ocean,
            "1.0 - calib_window(water_ocean_wave_fade_lo, water_ocean_wave_fade_hi, footprint * freq)",
            hint: "Wellen blenden mit ihrer Pixelgröße aus (WaterRender.oceanWaveFade*)")
        assertContains(ocean, "length(fwidth(p))",
                       hint: "Pixelgröße der Welle aus den Bildschirm-Ableitungen")
        // Der eigentliche Fehler, den #155 behebt: periodische Wellen bilden
        // aus der Übersicht ein Streifenmuster. Kein Sinus, kein Kosinus.
        XCTAssertFalse(ocean.contains("sin("), "Ozean ohne Sinuswellen (#155: Streifenmuster)")
        XCTAssertFalse(ocean.contains("cos("), "Ozean ohne Kosinuswellen (#155: Streifenmuster)")
    }

    func testExtensionKeepsWaterCalibrationOutOfMarshalling() throws {
        // Die Code-Sicht der Probe lässt Kommentare weg: ein Verweis „s.
        // WaterRender.…" im Kommentar bleibt erlaubt, nur Code zählt.
        let bridge = try RepoSource.extensionSources()
        XCTAssertFalse(
            bridge.contains("WaterRender."),
            "Die GDExtension darf im Code nicht auf `WaterRender.` verweisen; "
                + "Wasser-Kalibrierung und ihre Verwendung gehören nach SimRender"
        )
    }

    // MARK: Nicht-endliche Werte und Grenzfälle (NaN-Sicherheit)

    func testWaterRenderFunctionsHandleNonFiniteAndEdgeInputs() {
        let creek = 280.0

        // Kaskaden-Übergabe: NaN muss auf 0 (ruhig) fallen, Unendlich auf 1 (Kaskade)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: Double.nan), 0.0)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: Double.infinity), 1.0)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: -Double.infinity), 1.0)

        // Track- und Korridor-Maske: NaN muss zu 0 (keine Maske) fallen
        XCTAssertEqual(WaterRender.trackMask(streamMap: Double.nan), 0.0)
        XCTAssertEqual(WaterRender.trackMask(streamMap: Double.infinity), 1.0)
        XCTAssertEqual(WaterRender.trackMask(streamMap: -Double.infinity), 0.0)
        XCTAssertEqual(WaterRender.corridorMask(streamMap: Double.nan), 0.0)
        XCTAssertEqual(WaterRender.corridorMask(streamMap: Double.infinity), 1.0)
        XCTAssertEqual(WaterRender.corridorMask(streamMap: -Double.infinity), 0.0)

        // Track- und Korridor-Gewicht: NaN und negative Maskenwerte fallen auf den Bodenwert, Unendlich auf 1.0
        XCTAssertEqual(WaterRender.trackWeight(mask: Double.nan), WaterRender.trackWeightFloor)
        XCTAssertEqual(WaterRender.trackWeight(mask: -1.0), WaterRender.trackWeightFloor)
        XCTAssertEqual(WaterRender.trackWeight(mask: -Double.infinity), WaterRender.trackWeightFloor)
        XCTAssertEqual(WaterRender.trackWeight(mask: Double.infinity), 1.0, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.corridorWeight(mask: Double.nan), WaterRender.corridorWeightFloor)
        XCTAssertEqual(WaterRender.corridorWeight(mask: -1.0), WaterRender.corridorWeightFloor)
        XCTAssertEqual(WaterRender.corridorWeight(mask: -Double.infinity), WaterRender.corridorWeightFloor)
        XCTAssertEqual(WaterRender.corridorWeight(mask: Double.infinity), 1.0, accuracy: 1e-12)

        // Ufer-Saum: NaN in einem Kanal darf den anderen nicht auslöschen
        XCTAssertGreaterThan(WaterRender.shore(stream: Double.nan, lakeGateChannel: 0.2, pond: 0.0), 0.0)
        XCTAssertGreaterThan(WaterRender.shore(stream: 0.2, lakeGateChannel: Double.nan, pond: 0.0), 0.0)
        XCTAssertEqual(WaterRender.shore(stream: Double.nan, lakeGateChannel: Double.nan, pond: 0.0), 0.0)

        // Band-Typ-Gewichte: NaN fällt auf 0.0
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: Double.nan), 0.0)
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: Double.infinity), 1.0)
        XCTAssertEqual(WaterRender.ribbonStillWeight(kind: -Double.infinity), 0.0)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: Double.nan), 0.0)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: Double.infinity), 0.0)
        XCTAssertEqual(WaterRender.ribbonDeltaWeight(kind: -Double.infinity), 0.0)

        // Band-Halbbreite: NaN oder ungültige Referenzzellen fallen auf den Bodenwert
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: Double.nan, referenceCells: creek),
                       WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: creek, referenceCells: 0),
                       WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: creek, referenceCells: -creek),
                       WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: creek, referenceCells: Double.nan),
                       WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: Double.infinity, referenceCells: creek),
                       WaterRender.ribbonHalfWidthCapCells)

        // Fluss-Intensität: NaN darf nicht über min(1, NaN) fälschlich 1.0 (Voll-Wasser) liefern
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: Double.nan, creekCells: creek),
                       WaterRender.streamIntensityBase)
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: creek, creekCells: 0),
                       WaterRender.streamIntensityBase)
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: creek, creekCells: -creek),
                       WaterRender.streamIntensityBase)
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: creek, creekCells: Double.nan),
                       WaterRender.streamIntensityBase)
        XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: Double.infinity, creekCells: creek), 1.0)

        // Stempel-Halbbreite und -Intensität
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: creek, creekCells: 0),
                       WaterRender.stampHalfWidthBase)
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: creek, creekCells: -creek),
                       WaterRender.stampHalfWidthBase)
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: creek, creekCells: Double.nan),
                       WaterRender.stampHalfWidthBase)
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: Double.nan, creekCells: creek),
                       WaterRender.stampHalfWidthBase)
        XCTAssertEqual(WaterRender.stampHalfWidthCells(dischargeCells: Double.infinity, creekCells: creek),
                       WaterRender.stampHalfWidthCapCells)

        XCTAssertEqual(WaterRender.stampIntensity(dischargeCells: creek, creekCells: 0),
                       WaterRender.stampIntensityBase)
        XCTAssertEqual(WaterRender.stampIntensity(dischargeCells: creek, creekCells: -creek),
                       WaterRender.stampIntensityBase)
        XCTAssertEqual(WaterRender.stampIntensity(dischargeCells: creek, creekCells: Double.nan),
                       WaterRender.stampIntensityBase)
        XCTAssertEqual(WaterRender.stampIntensity(dischargeCells: Double.nan, creekCells: creek),
                       WaterRender.stampIntensityBase)
        XCTAssertEqual(WaterRender.stampIntensity(dischargeCells: Double.infinity, creekCells: creek), 1.0)

        // Shader-Detail-Intensität
        XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: Double.nan, creekCells: creek), 0.0)
        XCTAssertEqual(WaterRender.flowDetailIntensity(dischargeCells: 1.0, creekCells: creek), 0.0)
        XCTAssertGreaterThan(WaterRender.flowDetailIntensity(dischargeCells: 10.0, creekCells: Double.nan), 0.0)
        XCTAssertLessThanOrEqual(WaterRender.flowDetailIntensity(dischargeCells: 10.0, creekCells: Double.nan), 1.0)
    }

    /// Issue #264: Welt → Textur, Kalibrier-Fenster, See-Maske samt
    /// überblendeten Lesezugriffen und das Wertrauschen der Wasserflächen
    /// stehen je EINMAL in einem Include. Jeder Shader, der sie braucht,
    /// bindet das Include ein und definiert keine eigene Fassung — sonst
    /// malten Band und Raster-See wieder nach zwei verschiedenen Masken.
    /// (Wolkenkörper und Talnebel klemmen `world_size` gegen 0 und behalten
    /// ihre eigene Abbildung. `tree_place.glsl` ist ein vorübersetzter
    /// Compute-Shader ohne Include und hält Kopien: Abbildung und Rauschen
    /// pinnen `MaterialTests.testTreePlacementUsesTheGridMapping` und
    /// `testTreePlacementUsesTheTerrainValueNoise` per Körpervergleich.)
    func testSharedShaderHelpersHaveOneSource() throws {
        let homes: [String: [String]] = [
            "game/shaders/grid.gdshaderinc": ["vec2 grid_uv("],
            "game/shaders/calib.gdshaderinc": ["float calib_window("],
            "game/shaders/value_noise.gdshaderinc": ["float hash21(", "float noise2("],
            "game/shaders/lake_mask.gdshaderinc": [
                "float height_at(", "float hf_at(", "vec4 water_at(", "float pond_of(",
                "float pond_at(", "float pond_contour(", "float lake_gate_at(", "float lake_mask_of(",
                "float lake_mask_at(",
            ],
        ]
        let users: [String: [String]] = [
            "game/shaders/terrain.gdshader": ["grid", "lake_mask"],
            "game/shaders/water.gdshader": ["calib", "grid", "lake_mask", "value_noise"],
            "game/shaders/ocean.gdshader": ["calib", "grid", "value_noise"],
            "game/shaders/relief_bake.gdshader": ["calib"],
            "game/shaders/corridor_common.gdshaderinc": ["grid"],
            "game/shaders/corridor.gdshaderinc": ["value_noise"],
        ]
        for (path, includes) in users {
            // Präprozessor-Zeilen auf dem Rohtext: die Code-Sicht der Probe
            // behält sie nicht.
            let raw = try RepoSource.file(path).components(separatedBy: "\n")
                .map { $0.trimmingCharacters(in: .whitespaces) }
            for inc in includes {
                XCTAssertTrue(raw.contains("#include \"res://shaders/\(inc).gdshaderinc\""),
                              "\(path) bindet \(inc).gdshaderinc ein")
            }
        }
        // Keine eigene Fassung in IRGENDEINEM Godot-Shader außer der Heimat,
        // auch nicht in einem, der (noch) in keiner Liste steht. Die
        // RD-Compute-Shader (`.glsl`) sind vorübersetzt und können kein
        // `.gdshaderinc` einbinden. Die Kopien der Baum-Platzierung
        // (`tree_place.glsl`) pinnen die Körpervergleiche in `MaterialTests`;
        // das Fenster der Verfeinerung (`amplify/common.glsl`, `shaped`, mit
        // Swizzle-Operanden) und die 1e-4-Fassung der Wolkenkörper
        // (`cloud_body.gdshader`) prüft hier niemand.
        // Umbenannte Kopien (vor #264 der Normalfall: `ribbon_hash`,
        // `corridor_grid_uv`, `cor_noise`) fängt die Signatur nicht; dafür
        // die charakteristischen Rümpfe: je einer für Wertrauschen, Gitter-
        // Abbildung und See-Tiefe (die alte See-Maske in water.gdshader war
        // genau so eine inline umbenannte Kopie), dazu das Fenster
        // (`calib_window`) als Muster mit beliebigen Namen (relief_bake
        // rechnete es inline nach). Wolkenkörper und Talnebel behalten ihre Abbildung mit gegen
        // 0 geklemmtem `world_size` und sind unten an `grid_uv` gepinnt.
        let bodies = ["fract(p * vec2(123.34, 345.45))", "* (n - 1.0) + 0.5) / n",
                      "* step(sea_level, "]
        // Das Fenster mit beliebigen Namen: `smoothstep(lo, max(hi, lo + 1e-6), x)`.
        let windowCopy = #"smoothstep\(\s*(\w+)\s*,\s*max\(\s*\w+\s*,\s*\1\s*\+\s*1e-6\s*\)"#
        let ownMapping: Set = ["game/shaders/cloud_body.gdshader", "game/shaders/valley_fog.gdshader"]
        for path in try RepoSource.files(under: "game/shaders", suffixes: [".gdshader", ".gdshaderinc"])
        where homes[path] == nil {
            let own = try RepoSource.probe(path)
            for definitions in homes.values {
                for definition in definitions {
                    XCTAssertFalse(own.contains(definition),
                                   "\(path) definiert \(definition)…) selbst — Kopie statt Include (#264)")
                }
            }
            for body in bodies where !(ownMapping.contains(path) && body.hasPrefix("* (n")) {
                XCTAssertFalse(own.contains(body),
                               "\(path) enthält den Rumpf „\(body)“ — umbenannte Kopie statt Include (#264)")
            }
            XCTAssertTrue(try own.captures(pattern: windowCopy).isEmpty,
                          "\(path) rechnet calib_window inline nach — Include statt Kopie (#264)")
        }
        // Die geklemmten Abbildungen rechnen `grid_uv` mit
        // `max(world_size, 1e-4)` statt `world_size`.
        let grid = try RepoSource.probe("game/shaders/grid.gdshaderinc")
        let mapping = try XCTUnwrap(
            try grid.captures(pattern: #"return (\(\(xz / world_size[^;]*);"#).first,
            "grid_uv: Rückgabe-Ausdruck nicht gefunden")
        let clamped = mapping.replacingOccurrences(of: "world_size", with: "max(world_size, 1e-4)")
        for path in ownMapping.sorted() {
            let own = try RepoSource.probe(path)
            XCTAssertTrue(own.contains(clamped), "\(path) weicht von grid_uv ab (erwartet \(clamped))")
            XCTAssertTrue(own.contains("float n = max(grid_n, 2.0);"), "\(path): Gitterkante wie grid_uv")
        }
        for (path, definitions) in homes {
            let home = try RepoSource.probe(path)
            for definition in definitions {
                XCTAssertEqual(home.count(of: definition), 1, "\(path): \(definition)…) genau einmal")
            }
        }
    }

    // MARK: Hilfen

    /// Quelltext einer anderen Schicht — s. `RepoSource` (gemeinsam mit
    /// `RenderContractTests`). Shader samt Includes (#264): Fenster-Helfer
    /// und See-Maske liegen in gemeinsamen `*.gdshaderinc`.
    private func repoFile(_ relativePath: String) throws -> SourceProbe {
        relativePath.hasSuffix(".gdshader")
            ? try RepoSource.shader(relativePath) : try RepoSource.probe(relativePath)
    }
}
