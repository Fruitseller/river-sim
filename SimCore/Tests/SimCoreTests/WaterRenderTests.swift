import XCTest
@testable import SimCore

/// Wächter für die Render-Kalibrierung des Wasserfelds (Issue #32, `WaterRender`).
///
/// Die Zahlen selbst sind reine Arithmetik; genau ihre PAARUNGEN sind fragil:
/// Komponenten-Fade ↔ Sichtbarkeits-Fenster ↔ Altarm-Stempel. Diese Tests
/// halten die Beziehungen und die Kurven; `WaterRendererTests` führt ihre
/// Anwendung in `SimRender` aus und prüft insbesondere die Band↔Raster-Übergabe.
///
/// „Sichtbar" und „malt" meinen hier die Fenster in `WaterRender`, an denen
/// Wasserfeld, Schutz- und Waldmaske hängen. Das Spiel zeichnet sein Wasser aus
/// `crates/scene/src/channel`; vom Wasserfeld liest es nur den See-Kanal.
final class WaterRenderTests: XCTestCase {

    // MARK: Kohärenz-Fade: reine Funktion der Komponentengröße

    func testComponentFadeWindow() {
        // Fenster 10 → 50 Zellen, linear; außerhalb geklemmt.
        XCTAssertEqual(WaterRender.componentFade(cells: 0), 0.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 10), 0.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 11), 0.025, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.componentFade(cells: 30), 0.5, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.componentFade(cells: 50), 1.0)
        XCTAssertEqual(WaterRender.componentFade(cells: 100_000), 1.0)
    }

    // MARK: Wo die Fenster den Fade schneiden (Sichtbarkeits-Grenzen)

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
        XCTAssertEqual(WaterRender.streamGateCells, 28)
        XCTAssertEqual(WaterRender.streamGate(componentFade: WaterRender.componentFade(cells: 27)), 0)
        XCTAssertEqual(WaterRender.streamGate(componentFade: WaterRender.componentFade(cells: 28)), 1)
        // Am Gate deckt ein voller Lauf sofort — nur so kann beim Einschalten
        // kein Saum ohne Wasser stehenbleiben.
        XCTAssertEqual(WaterRender.riverMask(stream: WaterRender.streamGateFade), 1.0, accuracy: 1e-12)
    }

    func testGateSaturatesBeforeRiverMask() {
        // Verworfene Variante festhalten: die Gate-Kurve NICHT auch auf den
        // Fluss-Kanal legen. Sie sättigt früher (0.35 < 0.45) — kombiniert wären
        // 18-Zell-Fetzen voll sichtbar, genau die Sprenkel, die der Fade abwehrt.
        XCTAssertLessThan(WaterRender.lakeGateHi, WaterRender.riverMaskHi)
        XCTAssertLessThan(WaterRender.lakeGateLo, WaterRender.riverMaskLo)
    }

    func testHaloStaysBelowTheWaterWindow() {
        // Der Ribbon-Saum (#31) bleibt Nass-Halo, nie ein eigener Fluss unter
        // dem Band.
        XCTAssertGreaterThan(WaterRender.ribbonHaloIntensity, 0)
        XCTAssertLessThan(WaterRender.ribbonHaloIntensity, WaterRender.riverMaskLo)
    }

    // MARK: Geometrie-Wasser (Issue #34): Übergabe Band ↔ Raster

    func testGeometryHandsOverExactlyWhereTheRasterStarts() {
        // Der Kern von #34: das Band malt das Flachwasser, das der See-Kanal
        // NICHT malen darf, und hört auf, wo dieser übernimmt. Die Delta-Front
        // liegt über dem Fuß der Uferkontur: dazwischen liegt das Band.
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.deltaFrontDepth)
        // Kein Spalt: die Ausblende-Rampe des Bands beginnt am Kontur-Fuß, also
        // dort, wo der Shader die Uferlinie überhaupt erst zeichnet.
        XCTAssertLessThan(WaterRender.pondContourLo, WaterRender.pondContourHi)
        XCTAssertLessThanOrEqual(WaterRender.pondContourHi, WaterRender.deltaFrontDepth)
    }

    func testDeltaArmGeometryStaysASubordinatePlume() {
        // Ein Delta-Arm liegt IM Wasser des Beckens — er darf es tönen, nicht
        // ersetzen: Deckkraft deutlich unter 1, Fächer-Winkel unter 45°.
        XCTAssertGreaterThan(WaterRender.deltaArmOpacity, 0)
        XCTAssertLessThan(WaterRender.deltaArmOpacity, 0.5)
        XCTAssertGreaterThan(WaterRender.deltaArmSpread, 0)
        XCTAssertLessThan(WaterRender.deltaArmSpread, Double.pi / 4)
    }

    // MARK: Kanalbreiten (Issue #51)

    func testRibbonWidthFollowsDischarge() {
        // w ∝ √Q (Leopold/Maddock): am Referenz-Abfluss genau die Stempel-Optik,
        // darüber breiter, darunter schmaler — mit Boden und Deckel.
        let reference = 280.0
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
        XCTAssertGreaterThan(WaterRender.oxbowHalfWidthCells,
                             WaterRender.ribbonHalfWidthFloorCells)
        XCTAssertLessThan(WaterRender.oxbowHalfWidthCells,
                          WaterRender.ribbonHalfWidthCapCells)
    }

    func testHaloAlwaysCoversTheBand() {
        // Der Nass-Halo im Wasserfeld wird um die BAND-Halbbreite gestempelt.
        // Ohne Rand endete er an der Bandkante — dann steht das Band auf einer
        // harten Farbkante statt in einem Ufer (Rückbau-Ursache f3556c8).
        XCTAssertGreaterThan(WaterRender.ribbonHaloMarginCells, 0)
    }

    func testDeltaArmIsWiderThanTheChannelItComesFrom() {
        // Der Strom verliert an der Mündung seine Tiefe, nicht sein Wasser.
        XCTAssertGreaterThan(WaterRender.deltaArmWidthAtMouth, 1)
        // Er läuft zur Front hin schmaler aus, ohne je auf 0 zu fallen (das
        // macht der Taper am Ende, nicht das Breiten-Profil).
        XCTAssertGreaterThan(WaterRender.deltaArmWidthAtMouth
                             - WaterRender.deltaArmWidthTaper, 0)
        XCTAssertLessThan(WaterRender.deltaArmWidthAtMouth
                          - WaterRender.deltaArmWidthTaper, 1)
    }

    func testBandEndsAndGatesStayInOrder() {
        // Die Quelle blendet länger ein, als das Ende ausblendet: ein Oberlauf
        // soll wachsen, ein Ende nur die Kante brechen.
        XCTAssertGreaterThan(WaterRender.ribbonSourceTaperCells,
                             WaterRender.ribbonTailTaperCells)
        // Strahler 3 rein, Strahler 2 raus — genau das ist die Hierarchie-Gate.
        // (Von 4/3 gesenkt, Begründung und Messung: `ribbonMinimumRank`.)
        XCTAssertLessThan(2 / WaterRender.ribbonRankDivisor, WaterRender.ribbonMinimumRank)
        XCTAssertLessThan(WaterRender.ribbonMinimumRank, 3 / WaterRender.ribbonRankDivisor)
        // Die Mündungs-Suche muss weiter reichen als die Überlappung, sonst
        // findet sie das Wasser nie tief genug (Band endet vor der Uferlinie).
        XCTAssertGreaterThan(Double(WaterRender.mouthSearchCells),
                             WaterRender.mouthOverlapCells)
        // Kaskaden-Übergabe: unter Lo bleibt das Band voll, ab Lo + Span malt
        // nur noch das Raster.
        XCTAssertEqual(WaterRender.cascadeWeight(slope: 0.01), 0)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: 0.05), 1)
        XCTAssertEqual(WaterRender.cascadeWeight(slope: -0.05), 1,
                       "Gefälle-Richtung darf die Übergabe nicht umgehen")
    }

    func testOxbowFilterIsSharedAndSelfConsistent() {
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
        XCTAssertLessThan(WaterRender.corridorTrackLo, WaterRender.trackMaskLo)
        XCTAssertEqual(WaterRender.corridorMask(streamMap: 0.2), 0.5, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.corridorWeight(mask: 0), WaterRender.corridorWeightFloor)
        XCTAssertEqual(WaterRender.corridorWeight(mask: 1), 1, accuracy: 1e-12)
        XCTAssertLessThan(WaterRender.corridorWeightFloor, WaterRender.trackWeightFloor)
        // Band-Kohärenz liest dieselbe Maske, gemittelt über den ganzen Kanal.
        XCTAssertLessThan(WaterRender.ribbonSupportLo + WaterRender.ribbonSupportSpan, 1)
    }

    func testStreamGradingIsMonotonicAndBounded() {
        let creek = 280.0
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
        // Das Fluss-Feld hält sich an nahezu ungeflutete Zellen; alles Tiefere
        // gehört dem See-Kanal.
        XCTAssertLessThan(WaterRender.streamPondTolerance, WaterRender.lakeRawWetDepth)
    }

    func testWideningKeepsTheHierarchy() {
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

    /// Eine unbrauchbare Referenzfläche (`renderMinCells` aus einem Spielstand,
    /// die der Lader nicht prüft) gibt den Bodenwert statt voller Deckung.
    func testUnusableReferenceFallsBackToTheFloor() {
        for reference in [0, -280, Double.nan] {
            XCTAssertEqual(WaterRender.ribbonHalfWidthCells(dischargeCells: 280, referenceCells: reference),
                           WaterRender.ribbonHalfWidthFloorCells, "Referenz \(reference)")
            XCTAssertEqual(WaterRender.streamIntensity(dischargeCells: 280, creekCells: reference),
                           WaterRender.streamIntensityBase, "Referenz \(reference)")
            let flow = WaterRender.flowDetailIntensity(dischargeCells: 10, creekCells: reference)
            XCTAssertTrue(flow > 0 && flow <= 1, "Referenz \(reference): \(flow)")
        }
    }
}
