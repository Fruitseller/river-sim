import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter der geomorphologischen Materialverteilung (Issue #174, Paket D).
///
/// WO Fels, Schutthalde, Gletschereis, Rohboden und Talboden-Wiese liegen,
/// rechnet `SimRender.TerrainColorRenderer` auf der CPU; das ist hier
/// ausführbar geprüft:
///  - die Gewichte summieren sich auf höchstens 1 (der Shader mischt sie als
///    Gewichtssumme, der Rest ist Grund),
///  - Fels sitzt auf steilen, konvexen Formen, Halden in Hohlformen unter Fels,
///  - blankes Eis nur im Zehrgebiet, darüber Firn (liest sich als Schnee),
///  - brauner Rohboden nur, wo der Pinsel gestört hat,
///  - Talboden-Wiese auf flachem Tiefland, nicht am Hang.
/// WIE es aussieht, rechnet der Terrain-Shader; davon ist headless nur die
/// STRUKTUR des Uniform-Wegs prüfbar (Muster `CanopyTests`).
/// Flächenanteile auf den Matrix-Welten: `testMaterialCoverageDiagnostic`.
final class MaterialTests: XCTestCase {

    private func aged(years: Double = 2000, seed: UInt32 = 1337) -> Terrain {
        agedWorld(renderConfig(n: 192), years: years, seed: seed)
    }

    private func weight(_ buffer: [UInt8], _ k: Int, _ channel: Int) -> Double {
        Double(buffer[k * 4 + channel]) / 255
    }

    // MARK: - Gewichte

    /// Vegetation + Fels + Kälte + Halde + Rohboden ≤ 1 je Zelle (bis auf die
    /// Byte-Rundung), auch nach einem Pinselstrich, der Rohboden erzeugt.
    func testWeightsNeverExceedOne() {
        let terrain = aged()
        let n = terrain.cfg.n
        terrain.sculpt(gx: Double(n) / 2, gz: Double(n) / 2, radiusWorld: 6, dir: -1, strength: 2)
        let b = TerrainColorRenderer.buffers(terrain)
        XCTAssertEqual(b.covers.count, n * n * 4)
        var worst = 0.0
        for k in 0..<(n * n) {
            let sum = weight(b.surfaces, k, 0) + weight(b.surfaces, k, 1) + weight(b.surfaces, k, 2)
                + weight(b.covers, k, 0) + weight(b.covers, k, 2)
            worst = max(worst, sum)
        }
        XCTAssertLessThanOrEqual(worst, 1 + 5.0 / 255, "Materialgewichte summieren sich über 1")

        // Nasse Wiese (`WetMeadow`) hebt die Vegetation auf jeder Maskenzelle;
        // die Summe darf dabei nicht über 1 steigen (Review zu #174 C).
        let wet = WetMeadow.apply(b, mask: [Bool](repeating: true, count: n * n))
        var worstWet = 0.0
        for k in 0..<(n * n) {
            let sum = weight(wet.surfaces, k, 0) + weight(wet.surfaces, k, 1) + weight(wet.surfaces, k, 2)
                + weight(wet.covers, k, 0) + weight(wet.covers, k, 2)
            worstWet = max(worstWet, sum)
        }
        XCTAssertLessThanOrEqual(worstWet, 1 + 5.0 / 255, "Gewichte auf nasser Wiese summieren sich über 1")
    }

    /// Vier Zellen, jede mit einem anderen Mischungsfall unter nasser Wiese:
    /// Halde, Rohboden samt Bewuchs und Sand, Kälte mit Fels und Halde, reiner
    /// Sand. Vegetation geht auf `wetMeadowVegetation`, die übrigen Gewichte
    /// (Fels, Halde, Rohboden, Sand) teilen sich PROPORTIONAL, was neben Kälte
    /// und Vegetation bleibt; vorher blieben Halde, Rohboden und Sand stehen
    /// (Summe bis ~1,85).
    func testWetMeadowScalesTheOtherWeightsProportionally() {
        func bytes(_ values: Double...) -> [UInt8] { values.map { byte01($0) } }
        // je Zelle RGBA; colors A = Sand, surfaces = (Vegetation, Fels, Kälte, Härte),
        // covers = (Halde, Eis, Rohboden, Talboden).
        let colors = bytes(0.3, 0.3, 0.3, 0,   0.3, 0.3, 0.3, 0.5,   0.3, 0.3, 0.3, 0,   0.3, 0.3, 0.3, 1)
        let surfaces = bytes(0, 0, 0, 0.5,   0.2, 0, 0, 0.5,   0.1, 0.3, 0.4, 0.5,   0, 0, 0, 0.5)
        let covers = bytes(0.9, 0, 0, 0,   0, 0, 0.6, 0,   0.2, 0, 0, 0,   0, 0, 0, 0)
        let input = TerrainColorRenderer.Buffers(colors: colors, surfaces: surfaces, covers: covers)
        let out = WetMeadow.apply(input, mask: [true, true, true, true])
        let tol = 5.0 / 255
        for k in 0..<4 {
            let veg = weight(out.surfaces, k, 0), rock = weight(out.surfaces, k, 1)
            let cold = weight(out.surfaces, k, 2)
            let scree = weight(out.covers, k, 0), raw = weight(out.covers, k, 2)
            let sand = weight(out.colors, k, 3)
            XCTAssertEqual(cold, weight(input.surfaces, k, 2), accuracy: 1e-9, "Kälte bleibt (Zelle \(k))")
            XCTAssertGreaterThanOrEqual(veg, WaterRender.wetMeadowVegetation * (1 - cold) - 1.0 / 255,
                                        "Vegetation wird gehoben (Zelle \(k))")
            XCTAssertLessThanOrEqual(veg + rock + cold + scree + raw, 1 + tol, "Summe Zelle \(k)")
            XCTAssertLessThanOrEqual(veg + rock + cold + scree + raw + sand, 1 + tol,
                                     "Summe samt Sand, Zelle \(k)")
        }
        // Zelle 1: Rohboden und Sand behalten ihr Verhältnis (0,6 : 0,5).
        XCTAssertEqual(weight(out.covers, 1, 2) / weight(out.colors, 1, 3), 0.6 / 0.5, accuracy: 0.05,
                       "übrige Gewichte werden proportional skaliert")
        // Zelle 3: reiner Sand weicht der Wiese bis auf den Rest.
        XCTAssertLessThan(weight(out.colors, 3, 3), 1 - WaterRender.wetMeadowVegetation + 2.0 / 255)
        // Zelle 2: Fels und Halde schrumpfen anteilig, verschwinden aber nicht.
        XCTAssertGreaterThan(weight(out.surfaces, 2, 1), 0)
        XCTAssertGreaterThan(weight(out.covers, 2, 0), 0)
    }

    /// Gleiche Welt, gleiche Puffer (der Pass läuft parallel über disjunkte
    /// Zeilen und muss bit-identisch zur sequenziellen Schleife sein).
    func testSameWorldYieldsIdenticalCovers() {
        let a = TerrainColorRenderer.buffers(aged())
        let b = TerrainColorRenderer.buffers(aged())
        XCTAssertEqual(a.covers, b.covers)
        XCTAssertEqual(a.surfaces, b.surfaces)
    }

    func testEmptyTerrainYieldsEmptyCovers() {
        let empty = Terrain(allocating: renderConfig(n: 0), seed: 1337)
        XCTAssertEqual(TerrainColorRenderer.buffers(empty).covers, [])
        XCTAssertEqual(frameOverlays(RenderState(geometryMode: true), empty).covers, [UInt8]())
    }

    // MARK: - Fels und Halde

    /// Fels wächst mit der Steigung und bricht auf Graten früher durch als in
    /// Rinnen; die Halde braucht Fels in Reichweite, eine Hohlform und eine
    /// Steigung im Schüttwinkel.
    func testRockPrefersSteepConvexAndScreeConcaveBelowRock() {
        let mid = (MaterialRender.rockSlopeLo + MaterialRender.rockSlopeHi) / 2
        XCTAssertEqual(TerrainColorRenderer.rockTarget(worldSlope: 0.2, convexity: 0), 0)
        XCTAssertEqual(TerrainColorRenderer.rockTarget(worldSlope: 5, convexity: 0), 1)
        let ridge = TerrainColorRenderer.rockTarget(worldSlope: mid, convexity: MaterialRender.convexRef)
        let plain = TerrainColorRenderer.rockTarget(worldSlope: mid, convexity: 0)
        let gully = TerrainColorRenderer.rockTarget(worldSlope: mid, convexity: -MaterialRender.convexRef)
        XCTAssertGreaterThan(ridge, plain, "Grate tragen früher Fels")
        XCTAssertGreaterThan(plain, gully, "Rinnen tragen später Fels")

        let slope = MaterialRender.screeSlopeHi + 0.1
        let concave = -MaterialRender.screeConcavity
        XCTAssertEqual(TerrainColorRenderer.screeTarget(worldSlope: slope, source: 1, convexity: concave), 1)
        XCTAssertEqual(TerrainColorRenderer.screeTarget(worldSlope: slope, source: 0, convexity: concave), 0,
                       "Keine Halde ohne Fels in Reichweite")
        XCTAssertEqual(TerrainColorRenderer.screeTarget(worldSlope: slope, source: 1, convexity: 0.05), 0,
                       "Keine Halde auf Rippen")
        XCTAssertEqual(TerrainColorRenderer.screeTarget(worldSlope: 0.1, source: 1, convexity: concave), 0,
                       "Keine Halde auf flachem Boden")
    }

    /// Auf einer gealterten Welt liegt der Fels im Mittel steiler und
    /// konvexer als Halde und Bewuchs, und jede Halde hat Fels in Reichweite.
    func testAgedWorldPutsRockOnSteepRidgesAndScreeBelow() {
        let terrain = aged()
        let n = terrain.cfg.n
        let h = terrain.h
        let b = TerrainColorRenderer.buffers(terrain)
        let slopeScale = 2 * RenderContract.heightScale / terrain.cfg.cellSize
        var rock: [(Double, Double)] = [], scree: [(Double, Double)] = [], veg: [(Double, Double)] = []
        let r = MaterialRender.screeReachCells
        for j in (2 + r)..<(n - 2 - r) {
            for i in (2 + r)..<(n - 2 - r) {
                let k = j * n + i
                guard h[k] > terrain.cfg.sea + 0.012 else { continue }
                let site = (Terrain.macroSlope(h, k, n) * slopeScale,
                            TerrainColorRenderer.convexity(h, k, n) * RenderContract.heightScale)
                if weight(b.surfaces, k, 1) >= 0.5 { rock.append(site) }
                if weight(b.covers, k, 0) >= 0.5 {
                    scree.append(site)
                    var near = 0.0
                    for dj in -r...r { for di in -r...r { near = max(near, weight(b.surfaces, k + dj * n + di, 1)) } }
                    XCTAssertGreaterThan(near, 0.1, "Halde an (\(i), \(j)) ohne Fels in Reichweite")
                }
                if weight(b.surfaces, k, 0) >= 0.3 { veg.append(site) }
            }
        }
        func mean(_ a: [(Double, Double)], _ f: ((Double, Double)) -> Double) -> Double {
            a.map(f).reduce(0, +) / Double(max(a.count, 1))
        }
        XCTAssertGreaterThan(rock.count, 50, "Testwelt braucht Fels")
        XCTAssertGreaterThan(scree.count, 20, "Testwelt braucht Halden")
        XCTAssertGreaterThan(veg.count, 50, "Testwelt braucht Bewuchs")
        XCTAssertGreaterThan(mean(rock, \.0), mean(veg, \.0), "Fels steiler als Bewuchs")
        XCTAssertGreaterThan(mean(rock, \.1), mean(scree, \.1), "Fels konvexer als Halde")
        XCTAssertLessThan(mean(scree, \.1), 0, "Halden liegen in Hohlformen")
    }

    // MARK: - Schnee und Gletscher

    /// Weltsteigung einer Zelle wie im Renderer (`macroSlope` × 2·Überhöhung/Zelle).
    private func worldSlope(_ t: Terrain, _ k: Int) -> Double {
        Terrain.macroSlope(t.h, k, t.cfg.n) * 2 * RenderContract.heightScale / t.cfg.cellSize
    }

    /// Blankes Eis nur im Zehrgebiet (wärmer als die Eis-Firn-Grenze, Testwelt
    /// bei 0 °C), darüber Firn; ohne Eis keines. Die Kältedeckung (B von
    /// `surfaces`) bleibt in allen drei Fällen voll — Wald und Kronendach sehen
    /// Schnee und Eis gleich. Auf FLACHEN Zellen: an Steilflanken gleitet der
    /// Schnee im Bild ab (`testSteepFacesShedSnowAndIce`).
    func testBareIceOnlyBelowTheEquilibriumLine() {
        let terrain = aged()
        let n = terrain.cfg.n
        var state = terrain.state
        let land = (0..<(n * n)).first { k in
            let i = k % n, j = k / n
            return i > 4 && i < n - 6 && j > 4 && j < n - 4
                && (0..<3).allSatisfy { state.h[k + $0] > terrain.cfg.sea + 0.05
                                        && worldSlope(terrain, k + $0) < 0.5 * MaterialRender.snowShedSlopeLo }
        }!
        XCTAssertEqual(state.ice.count, n * n, "Testwelt braucht das Klima")
        let tongue = land, firn = land + 1, snowfield = land + 2
        for k in [tongue, firn, snowfield] { state.snow[k] = 0; state.ice[k] = 0 }
        state.ice[tongue] = 0.2; state.temperature[tongue] = 3
        state.ice[firn] = 0.2; state.temperature[firn] = -3
        state.snow[snowfield] = 2; state.temperature[snowfield] = -3
        terrain.restore(state)
        let b = TerrainColorRenderer.buffers(terrain)
        XCTAssertGreaterThan(weight(b.covers, tongue, 1), 0.9, "Zunge im Zehrgebiet ist blankes Eis")
        XCTAssertEqual(weight(b.covers, firn, 1), 0, "Nährgebiet ist Firn")
        XCTAssertEqual(weight(b.covers, snowfield, 1), 0, "Schnee ohne Eis ist kein Gletscher")
        for k in [tongue, firn, snowfield] {
            XCTAssertGreaterThan(weight(b.surfaces, k, 2), 0.9, "Kältedeckung bleibt voll (\(k))")
        }
    }

    /// Steilflanken halten im Bild weder Schnee noch (steiler) Eis: dieselbe
    /// Schnee- bzw. Eismenge deckt an einer Wand jenseits der Schwellen nichts,
    /// auf flachem Grund voll; dazwischen fällt die Deckung monoton.
    func testSteepFacesShedSnowAndIce() {
        let terrain = aged()
        let n = terrain.cfg.n
        var state = terrain.state
        let interior = (0..<(n * n)).filter { k in
            let i = k % n, j = k / n
            return i > 4 && i < n - 4 && j > 4 && j < n - 4 && state.h[k] > terrain.cfg.sea + 0.05
        }
        let flat = interior.first { worldSlope(terrain, $0) < 0.5 * MaterialRender.snowShedSlopeLo }!
        let wall = interior.first { worldSlope(terrain, $0) > MaterialRender.iceShedSlopeHi * 1.1 }!
        for k in [flat, wall] { state.ice[k] = 0; state.snow[k] = 2; state.temperature[k] = -5 }
        terrain.restore(state)
        var b = TerrainColorRenderer.buffers(terrain)
        XCTAssertGreaterThan(weight(b.surfaces, flat, 2), 0.9, "flacher Schnee deckt voll")
        XCTAssertLessThan(weight(b.surfaces, wall, 2), 0.05, "Wand hält keinen Schnee")
        state = terrain.state
        for k in [flat, wall] { state.snow[k] = 0; state.ice[k] = 0.3 }
        terrain.restore(state)
        b = TerrainColorRenderer.buffers(terrain)
        XCTAssertGreaterThan(weight(b.surfaces, flat, 2), 0.9, "flaches Eis deckt voll")
        XCTAssertLessThan(weight(b.surfaces, wall, 2), 0.05, "Wand hält kein Eis")
        XCTAssertLessThan(MaterialRender.snowShedSlopeLo, MaterialRender.iceShedSlopeLo,
                          "Eis hält sich steiler als Schnee")
        XCTAssertLessThan(MaterialRender.snowShedSlopeLo, MaterialRender.snowShedSlopeHi)
        XCTAssertLessThan(MaterialRender.iceShedSlopeLo, MaterialRender.iceShedSlopeHi)
    }

    // MARK: - Rohboden

    /// Ohne Eingriff gibt es keinen Rohboden; ein Pinselstrich legt ihn frei,
    /// und er klingt mit der Regeneration der Sim wieder ab.
    func testRawSoilOnlyOnDisturbedGround() {
        let terrain = aged()
        let n = terrain.cfg.n
        XCTAssertTrue(TerrainColorRenderer.buffers(terrain).covers.enumerated()
                        .allSatisfy { $0.offset % 4 != 2 || $0.element == 0 },
                      "Rohboden ohne Eingriff")
        terrain.sculpt(gx: Double(n) / 2, gz: Double(n) / 2, radiusWorld: 6, dir: 1, strength: 2)
        let after = TerrainColorRenderer.buffers(terrain).covers
        var raw = 0
        for k in 0..<(n * n) where after[k * 4 + 2] > 0 {
            raw += 1
            XCTAssertGreaterThan(terrain.disturb[k], 0, "Rohboden nur auf gestörten Zellen")
        }
        XCTAssertGreaterThan(raw, 0, "Pinselstrich legt Rohboden frei")
        terrain.step(dtYears: terrain.cfg.disturbanceRecoveryYears * 6)
        let healed = TerrainColorRenderer.buffers(terrain).covers
        XCTAssertLessThan((0..<(n * n)).filter { healed[$0 * 4 + 2] > 0 }.count, raw,
                          "Rohboden wächst wieder zu")
    }

    // MARK: - Talboden

    /// Talboden-Wiese nur auf flachem Tiefland: flach unter dem Nadelwald-Band
    /// ja, steil oder hoch nein.
    func testValleyMeadowOnFlatLowlandOnly() {
        var config = renderConfig(n: 64)
        config.world = 10 // Zellgröße wie in Produktion (~0,156)
        let terrain = Terrain(config: config, seed: 1337)
        let n = terrain.cfg.n
        let bands = terrain.heightBands
        var state = terrain.state
        let perCell = terrain.cfg.cellSize / RenderContract.heightScale
        let low = max(terrain.cfg.sea + 0.05, bands.coniferLow - 0.05)
        let high = bands.coniferHigh + 0.05
        for j in 0..<n {
            for i in 0..<n {
                let k = j * n + i
                switch i {
                case ..<20: state.h[k] = low                                       // Talboden
                case ..<40: state.h[k] = low + Double(i - 20) * perCell * 1.5       // Hang
                default:    state.h[k] = high                                      // Hochfläche
                }
            }
        }
        terrain.restore(state)
        let covers = TerrainColorRenderer.buffers(terrain).covers
        for j in 4..<(n - 4) {
            XCTAssertGreaterThan(weight(covers, j * n + 10, 3), 0.9, "Talboden an (10, \(j))")
            XCTAssertEqual(weight(covers, j * n + 30, 3), 0, "Kein Talboden am Hang (30, \(j))")
            XCTAssertEqual(weight(covers, j * n + 55, 3), 0, "Kein Talboden über dem Band (55, \(j))")
        }
    }

    // MARK: - Kalibrier-Vertrag (CPU)

    /// Review zu #174: Bewuchs-Deckel und Mineral-Tönung standen als Literale
    /// im `TerrainColorRenderer` (der Deckel sogar doppelt). Sie liegen im
    /// Vertrag `MaterialRender`; der Renderer liest sie von dort.
    func testRendererReadsItsMaterialCalibrationFromTheContract() throws {
        XCTAssertEqual(MaterialRender.vegAmountMax, 0.78, "Wert unverändert gegenüber den Literalen")
        XCTAssertEqual(MaterialRender.mineralTint.r, 0.13)
        XCTAssertEqual(MaterialRender.mineralTint.g, 0.13)
        XCTAssertEqual(MaterialRender.mineralTint.b, 0.135)
        let source = try RepoSource.probe("SimCore/Sources/SimRender/TerrainColorRenderer.swift")
        for literal in ["* 0.78", "min(0.78", "(0.13 - r)", "(0.135 - b)"] {
            XCTAssertFalse(source.contains(literal),
                           "TerrainColorRenderer trägt \(literal) als Literal statt aus MaterialRender")
        }
        XCTAssertEqual(source.count(of: "MaterialRender.vegAmountMax"), 1, "eine Quelle, vor der Schleife gelesen")
        XCTAssertEqual(source.count(ofIdentifier: "vegMax"), 3,
                       "Bewuchs-Anteil und Gürtel-Deckel teilen DEN einen Wert")
        XCTAssertEqual(source.count(of: "MaterialRender.mineralTint"), 1)
    }

    // MARK: - Uniform-Weg (Struktur)

    /// Schnee- und Fels-Umverteilung setzen an ihrer Schwelle ein und blenden
    /// von dort ein (#268): Bedingung UND Einblend-Fenster lesen dieselbe
    /// Uniform, sonst sprängen sie wieder hart an einer Shader-Zahl. Die
    /// Werte pinnt der Spiegel in `CalibrationRegistryTests`.
    func testRedistributionStartsAtTheOnsetFromTheContract() throws {
        let shader = try RepoSource.probe("game/shaders/terrain.gdshader")
        for (weight, onset) in [("cold", "material_snow_redistribute_onset"),
                                ("rock", "material_rock_redistribute_onset")] {
            assertContains(shader, "if (\(weight) > \(onset)) {",
                           hint: "Umverteilung setzt an MaterialRender-Schwelle ein (\(weight))")
            assertContains(shader, "calib_window(\(onset), material_redistribute_fade, \(weight))",
                           hint: "Einblendung beginnt an derselben Schwelle (\(weight))")
        }
    }

    /// Die `material_*`-Zahlen selbst (Spiegel, default-freie Deklaration,
    /// nichts am Register vorbei) prüft `CalibrationRegistryTests`; hier
    /// bleibt, woher der Terrain-Shader die Verteilung nimmt.
    func testTerrainShaderTakesTheDistributionFromTheCover() throws {
        let shader = try RepoSource.probe("game/shaders/terrain.gdshader")
        assertContains(shader, "uniform sampler2D cover_tex",
                       hint: "WO Schutt, Eis, Rohboden und Talboden liegen, sagt allein cover_tex")
        XCTAssertFalse(shader.contains("study_material"),
                       "Die PBR-Materialien der Studie sind durch #174 D ersetzt")
    }

    /// #237: Fels, Schutt, Kies und Sand kommen aus gescannten Materialien
    /// (Textur-Arrays, triplanar auf Wänden), nicht mehr aus Rausch-Klüftung.
    /// Die Rausch-Klüftung von #174 D (Review PR #177: kein `fract`-Gitter)
    /// ist ersetzt; ihre senkrechten Runsen in Fallrichtung waren der Befund
    /// „senkrechte Streifen“. Gepinnt wird, dass der Terrain-Shader das Include
    /// bindet, Fels und Schutt triplanar abfragt und die Scan-Normale als Form
    /// übernimmt; das Bild prüft der Mensch.
    func testRockAndScreeComeFromTheScans() throws {
        let shader = try RepoSource.probe("game/shaders/terrain.gdshader")
        assertContains(shader, "\n#include \"res://shaders/scan_material.gdshaderinc\"\n",
                       hint: "Scan-Materialien als eigenes Include (#237)")
        assertContains(shader, "scan_triplanar(SCAN_ROCK_BEDDED, material_pos,",
                       hint: "Fels triplanar aus dem Scan")
        assertContains(shader, "scan_triplanar(SCAN_SCREE, material_pos,",
                       hint: "Schutt aus dem Scan")
        assertContains(shader, "n_ws = normalize(n_ws + rock_bump * rock + scree_bump * scree);",
                       hint: "Die Scan-Normale ist Form: sie kippt die Normale")
        XCTAssertFalse(shader.contains("rock_joints("), "Rausch-Klüftung ist durch die Scans ersetzt")
        let include = try RepoSource.file("game/shaders/scan_material.gdshaderinc")
        XCTAssertTrue(include.contains("uniform sampler2DArray scan_albedo"),
                      "Scans als Texture2DArray")
        XCTAssertFalse(include.contains("texture(scan_"),
                       "Scan-Abfragen nur über textureGrad (laufen hinter Verzweigungen je Pixel)")
    }

    /// Review zu #174: zwei Fallen, die Fels, Schutt, Spalten und Kräuselung
    /// still glätteten bzw. undefiniert machten.
    ///  - Das Wertrauschen hasht über `vhash`, das den Zellindex ZUERST auf
    ///    [0, 17) faltet. Über `ehash` (Float-Produkt x·y·(x+y) auf dem rohen
    ///    Index) erstarrte es ab einigen Dutzend Zellen vom Ursprung:
    ///    Schutt-Körnung bei `material_pos / 0.05` auf großen Teilen der Karte
    ///    konstant, Spalten und Riffel als Gitter. Ein Ganzzahl-Hash wäre
    ///    ebenso genau, kostete aber gemessen +2,5 ms je Bild.
    ///  - Ableitungen nur im gleichförmigen Kontrollfluss: `fwidth` steht
    ///    genau zweimal oben in fragment(); Klüftung, Körnung, Spalten und
    ///    Kronen laufen hinter Verzweigungen je Pixel und bekommen die
    ///    Pixelgröße übergeben.
    func testNoiseHashAndDerivativesStayDefined() throws {
        let shader = try RepoSource.probe("game/shaders/terrain.gdshader")
        let vnoise = try shader.captures(pattern: "float vnoise\\(vec2 p\\) \\{([\\s\\S]*?)\\n\\}")
        XCTAssertEqual(vnoise.count, 1, "vnoise gefunden")
        XCTAssertFalse(vnoise.joined().contains("ehash"), "Wertrauschen ohne Float-Hash")
        XCTAssertTrue(vnoise.joined().contains("vhash("), "Wertrauschen über den gefalteten Hash")
        assertContains(shader, "vec2 x = fract(c * k) * 17.0 + k.yx;",
                       hint: "vhash faltet den Zellindex, bevor er multipliziert")
        XCTAssertEqual(shader.count(of: "fwidth("), 2,
                       "fwidth nur oben in fragment(), nie hinter einer Verzweigung je Pixel")
        assertContains(shader, "float px_wp = length(fwidth(wp));", hint: "Pixelgröße in der Ebene")
        assertContains(shader, "float px_mat = length(fwidth(material_pos));",
                       hint: "Pixelgröße der triplanaren Materialien")
    }

    /// Die Baum-Platzierung (`tree_place.glsl`, RD-Compute, #236) rechnet die
    /// Bestände mit demselben Wertrauschen wie der Terrain-Shader. Eine
    /// gemeinsame Datei geht dort nicht ohne Umbau: der Compute-Shader wird
    /// beim Import vorübersetzt (`RDShaderFile`), und Godots Import sieht eine
    /// geänderte eingebundene Datei nicht als Grund zum Neu-Import. Deshalb
    /// vergleicht dieser Wächter die Funktionskörper (Issue #264); der
    /// Parameter heißt im Compute-Shader `q`, weil `p` dort der
    /// Parameter-Block ist.
    func testTreePlacementUsesTheTerrainValueNoise() throws {
        let terrain = try RepoSource.probe("game/shaders/terrain.gdshader")
        let trees = try RepoSource.probe("game/shaders/tree_place.glsl")
        let body = shaderFunctionBody
        XCTAssertEqual(try body(trees, "float vhash(vec2 c)"), try body(terrain, "float vhash(vec2 c)"),
                       "vhash in tree_place.glsl weicht vom Terrain-Shader ab")
        let treeNoise = try body(trees, "float vnoise(vec2 q)")
            .replacingOccurrences(of: "(q)", with: "(p)")
        XCTAssertEqual(treeNoise, try body(terrain, "float vnoise(vec2 p)"),
                       "vnoise in tree_place.glsl weicht vom Terrain-Shader ab")
    }

    /// Aus demselben Grund wie oben hält die Baum-Platzierung ihre eigene
    /// Abbildung Welt → Textur (`world_uv`); sie muss rechnerisch
    /// `grid_uv` aus `grid.gdshaderinc` sein, sonst stehen die Bäume um bis
    /// zu einen halben Texel versetzt zur Waldmaske (Issue #264). Verglichen
    /// werden die Körper, mit den Feldern des Parameter-Blocks
    /// (`p.grid.x` = `grid_n`, `p.relief.w` = `world_size`) statt der Uniforms.
    func testTreePlacementUsesTheGridMapping() throws {
        let grid = try RepoSource.probe("game/shaders/grid.gdshaderinc")
        let trees = try RepoSource.probe("game/shaders/tree_place.glsl")
        let treeMapping = try shaderFunctionBody(trees, "vec2 world_uv(vec2 xz)")
            .replacingOccurrences(of: "p.grid.x", with: "grid_n")
            .replacingOccurrences(of: "p.relief.w", with: "world_size")
        XCTAssertEqual(treeMapping, try shaderFunctionBody(grid, "vec2 grid_uv(vec2 xz)"),
                       "world_uv in tree_place.glsl weicht von grid_uv ab")
    }

    /// Körper einer Shader-Funktion (genau einmal definiert), Leerraum
    /// zusammengefasst; für die Körpervergleiche mit `tree_place.glsl`.
    private func shaderFunctionBody(_ probe: SourceProbe, _ signature: String) throws -> String {
        let pattern = NSRegularExpression.escapedPattern(for: signature) + " \\{([\\s\\S]*?)\\n\\}"
        let found = try probe.captures(pattern: pattern)
        XCTAssertEqual(found.count, 1, "\(signature) genau einmal")
        return (found.first ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    func testBridgeAndMainCarryTheMaterials() throws {
        let bridge = try RepoSource.extensionSources()
        for needle in ["out[Variant(\"cover\")]"] {
            assertContains(bridge, needle, hint: "Brücke marshallt Material-Kalibrierung und Bodenbedeckung")
        }
        let main = try RepoSource.probe("game/scripts/Main.gd")
        for needle in ["frame[\"cover\"]", "apply_calibration(sim, \"material\", [terrain_mat])"] {
            assertContains(main, needle, hint: "Main.gd liest Material und Bodenbedeckung über die Brücke")
        }
    }

    /// Wolkenkörper und Wolkenschatten teilen EINE Rauschquelle (#174 D): der
    /// Körper-Shader bindet das gemeinsame Include und rechnet seine Deckung
    /// mit derselben Funktion wie der Schatten, alle drei Schatten-Shader
    /// übergeben die Weltposition samt Höhe (Projektion entlang der Sonne).
    func testCloudBodiesShareTheShadowNoise() throws {
        let body = try RepoSource.probe("game/shaders/cloud_body.gdshader")
        assertContains(body, "\n#include \"res://shaders/clouds.gdshaderinc\"\n",
                       hint: "Wolkenkörper lesen dieselbe Rauschquelle wie die Schatten")
        assertContains(body, "float density = cloud_density(xz, u_time);",
                       hint: "Körper aus derselben Dichte wie der Schatten")
        let include = try RepoSource.probe("game/shaders/clouds.gdshaderinc")
        assertContains(include, "return 1.0 - cloud_cover(at, t) * cloud_strength * fade;",
                       hint: "Schatten aus derselben Deckung wie der Körper")
        for path in ["game/shaders/terrain.gdshader", "game/shaders/water.gdshader",
                     "game/shaders/ocean.gdshader"] {
            let shader = try RepoSource.probe(path)
            XCTAssertTrue(try shader.captures(pattern: "cloud_light\\(([^,]+),").allSatisfy {
                !$0.hasSuffix(".xz") && !$0.contains("world_size * 0.5")
            }, "\(path) übergibt die Weltposition mit Höhe")
        }
    }
}
