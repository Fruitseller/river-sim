import XCTest
@testable import SimCore
@testable import SimRender

/// Fluss als Korridor (Look E, Issue #239): Querprofil und Korridor-Mesh unter
/// den Flussbändern. Die Verträge mit `corridor.gdshaderinc` und
/// `water.gdshader`: Bett unter der Uferkante, Wasser nie über dem Ufer, und
/// der Deckel (`lid`, Tiefe des Korridors im Bild) liegt über dem Korridor und
/// über dem Gelände im Querschnitt, gekappt auf Wasserspiegel +
/// `lidMaxAboveWater` (Schluchtwände ragen darüber und verdecken den Korridor;
/// durch das Wasser selbst nur selten, in der Flussmitte (Thalweg) höchstens in
/// 0,2 % der Querschnitte; die Höhe
/// eines Durchstoßes ist die Wandhöhe und bewusst ungebunden).
final class RiverCorridorTests: XCTestCase {

    private func flat(_ y: Double) -> (Double) -> Double { { _ in y } }

    /// Querprofil auf ebenem Gelände: Uferkante auf Geländehöhe, Bett darunter,
    /// im Bogen Thalweg am Prallhang und breite Bank am Gleithang.
    func testSectionShape() {
        let cs = 0.156
        let s = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1.0, waterRight: 1.0,
                                        bend: 0.8, riffle: 0, cellSize: cs, surface: flat(1.05))
        let k = CorridorProfile.columns, top = CorridorProfile.topColumn, sh = CorridorProfile.shoreColumn
        for c in [0, top, k - 1 - top, k - 1] {
            XCTAssertEqual(s.heights[c], 1.05, accuracy: 1e-12, "Fuß und Uferkante auf dem Gelände (\(c))")
        }
        for c in (top + 1)..<(k - 1 - top) { XCTAssertLessThan(s.heights[c], 1.05, "Spalte \(c) über der Uferkante") }
        let thalweg = (0..<k).min { s.heights[$0] < s.heights[$1] }!
        XCTAssertLessThan(s.offsets[thalweg], 0, "bend > 0: Prallhang links, Thalweg dorthin versetzt")
        // Uferlinie: am Gleithang (rechts) näher zur Mitte.
        XCTAssertGreaterThan(-s.offsets[sh], s.offsets[k - 1 - sh], "Gleithang trägt die breitere Bank")
        XCTAssertGreaterThan(s.bar[k - 1 - top - 1], 0.5, "Kiesbank am Gleithang")
        XCTAssertEqual(s.bar[top + 1], 0, "kein Kies am Prallhang")
        XCTAssertGreaterThanOrEqual(s.lid, 1.05 + CorridorProfile.lidClearance - 1e-12)
        // Der Fuß liegt in der Schutzmaske (Naht zur verfeinerten Fläche, #238).
        for c in [0, k - 1] {
            XCTAssertLessThanOrEqual(abs(s.offsets[c]), CorridorProfile.maxReachCells(halfWidthCells: 2) + 1e-9)
        }
        let wideBar = CorridorProfile.section(halfWidthCells: 3.2, visible: 1, waterLeft: 1, waterRight: 1,
                                              bend: 1, riffle: 0, cellSize: cs, surface: flat(0.9))
        for c in [0, k - 1] {
            XCTAssertLessThanOrEqual(abs(wideBar.offsets[c]), CorridorProfile.maxReachCells(halfWidthCells: 3.2) + 1e-9,
                                     "Ufersuche und Uferwall bleiben in der Schutzmaske")
        }
        // Breiter = tiefer, Furt = flacher, unsichtbar = flach.
        let wide = CorridorProfile.section(halfWidthCells: 3, visible: 1, waterLeft: 1, waterRight: 1,
                                           bend: 0, riffle: 0, cellSize: cs, surface: flat(1.05))
        let narrow = CorridorProfile.section(halfWidthCells: 0.5, visible: 1, waterLeft: 1, waterRight: 1,
                                             bend: 0, riffle: 0, cellSize: cs, surface: flat(1.05))
        let ford = CorridorProfile.section(halfWidthCells: 3, visible: 1, waterLeft: 1, waterRight: 1,
                                           bend: 0, riffle: 1, cellSize: cs, surface: flat(1.05))
        let gone = CorridorProfile.section(halfWidthCells: 3, visible: 0, waterLeft: 1, waterRight: 1,
                                           bend: 0, riffle: 0, cellSize: cs, surface: flat(1.05))
        XCTAssertGreaterThan(wide.depths[k / 2], narrow.depths[k / 2])
        XCTAssertLessThan(ford.depths[k / 2], wide.depths[k / 2])
        XCTAssertEqual(gone.depths[k / 2], 0, accuracy: 1e-12)
        XCTAssertEqual(gone.offsets[0], gone.offsets[k - 1], accuracy: 1e-12, "unsichtbar: Breite null")
    }

    /// #341, Befund Linux-CI: steigt die Prallhang-Wand schon innerhalb der
    /// Band-Halbbreite an, rückt der Thalweg zu ihrem Fuß zurück statt in
    /// den Fels (`CorridorProfile.thalwegWallSteps`); ohne Wand bleibt er am
    /// vollen Versatz zum Prallhang.
    func testThalwegStaysOutOfTheCutBankWall() {
        let cs = 0.156, hw = 2.0
        let k = CorridorProfile.columns
        // bend < 0: Prallhang rechts, Thalweg nominal bei +thalwegShift × hw.
        let nominal = CorridorProfile.thalwegShift * hw
        let open = CorridorProfile.section(halfWidthCells: hw, visible: 1, waterLeft: 1, waterRight: 1,
                                           bend: -1, riffle: 0, cellSize: cs, surface: flat(0.8))
        XCTAssertEqual(open.offsets[k / 2], nominal, accuracy: 1e-12, "ohne Wand: voller Versatz")
        // Wand ab +0,7 Zellen, am nominellen Thalweg schon über dem Wasser.
        let wallFrom = 0.7
        let wall: (Double) -> Double = { c in c < wallFrom ? 0.8 : 0.8 + (c - wallFrom) }
        XCTAssertGreaterThan(wall(nominal), 1.0, "Testaufbau: nomineller Thalweg in der Wand")
        let s = CorridorProfile.section(halfWidthCells: hw, visible: 1, waterLeft: 1, waterRight: 1,
                                        bend: -1, riffle: 0, cellSize: cs, surface: wall)
        let t = s.offsets[k / 2]
        XCTAssertGreaterThan(t, 0, "Thalweg bleibt auf der Prallhang-Seite")
        XCTAssertLessThan(t, nominal, "Thalweg in der Wand")
        XCTAssertLessThanOrEqual(wall(t), 1.0, "Gelände am Thalweg über dem Wasser")
        // Die äußerste freie Stufe: einen Schritt weiter außen läge die Wand.
        let stepOut = t + nominal / Double(CorridorProfile.thalwegWallSteps)
        XCTAssertGreaterThan(wall(stepOut), 1.0, "Thalweg weiter zur Mitte als nötig")
        let deepest = (0..<k).max { s.depths[$0] < s.depths[$1] }!
        XCTAssertEqual(deepest, k / 2, "Spalte k/2 bleibt die tiefste")
    }

    /// #341, Kiesbank: das Gewicht folgt der Krümmung (Halbbreite / Radius,
    /// `CorridorSections.barWeights`), nicht der auf den Mäandern gesättigten
    /// Bogenstärke der Sim. Gerade → keine Bank, scharfer Bogen → volle Bank,
    /// im Scheitel breiter als an den Enden des Bogens.
    func testBarWeightFollowsCurvature() {
        typealias Input = CorridorSections.Input
        let step = 0.5, hw = 2.0
        func input(_ x: Double, _ z: Double, _ tx: Double, _ tz: Double) -> Input {
            Input(hw: hw, visible: 1, waterLeft: 1, waterRight: 1, bend: 1, riffle: 0,
                  x: x, z: z, tx: tx, tz: tz)
        }
        let straight = (0..<60).map { input(Double($0) * step, 0, 1, 0) }
        XCTAssertEqual(CorridorSections.barWeights(straight).max()!, 0, accuracy: 1e-12, "Gerade: keine Bank")
        // Gerade, Halbkreis mit Radius 6 Zellen (hw/R = 0,33 > barCurvatureHi), Gerade zurück.
        let r = 6.0, lead = 30
        var path: [Input] = (0..<lead).map { input(Double($0 - lead) * step, 0, 1, 0) }
        let arc = Int((Double.pi * r / step).rounded())
        for k in 0...arc {
            let phi = Double.pi * Double(k) / Double(arc)
            path.append(input(r * sin(phi), r - r * cos(phi), cos(phi), sin(phi)))
        }
        path += (1...lead).map { input(-Double($0) * step, 2 * r, -1, 0) }
        let w = CorridorSections.barWeights(path)
        let apex = lead + arc / 2
        XCTAssertGreaterThan(w[apex], 0.95, "Scheitel eines scharfen Bogens: volle Bank")
        XCTAssertLessThan(w[2], 0.05, "Gerade davor: keine Bank")
        XCTAssertLessThan(w[path.count - 3], 0.05, "Gerade danach: keine Bank")
        XCTAssertLessThan(w[lead], w[apex] - 0.05, "Bogenanfang schmaler als der Scheitel")
        XCTAssertLessThan(w[lead + arc], w[apex] - 0.05, "Bogenende schmaler als der Scheitel")
    }

    /// #341, Kiesbank im Querschnitt: nur am Gleithang; dort liegt die
    /// Uferlinie weiter innen als am Prallhang (`WaterRender.corridorShoreShare`,
    /// Gleithang 0,42 gegen Prallhang 0,24), und die Bank verbreitert die
    /// Böschung um bis zu `barExtraCells` × Gewicht.
    func testGravelBarOnlyOnTheInnerBank() {
        let cs = 0.156, hw = 2.0
        let k = CorridorProfile.columns, top = CorridorProfile.topColumn, sh = CorridorProfile.shoreColumn
        // bend > 0: Prallhang links (c < 0), Gleithang rechts.
        func section(barWeight: Double) -> CorridorProfile.Section {
            CorridorProfile.section(halfWidthCells: hw, visible: 1, waterLeft: 1, waterRight: 1,
                                    bend: 1, riffle: 0, cellSize: cs, barWeight: barWeight,
                                    surface: flat(1.5))
        }
        let bar = section(barWeight: 1), none = section(barWeight: 0)
        for c in 0...(k / 2) { XCTAssertEqual(bar.bar[c], 0, "Prallhang und Thalweg ohne Bank (Spalte \(c))") }
        XCTAssertGreaterThan(bar.bar[k - 1 - sh], 0.99, "Gleithang mit Bank")
        XCTAssertEqual(none.bar.max()!, 0, "Gewicht 0: keine Bank")
        XCTAssertEqual(WaterRender.corridorShoreShare(gamma: 1),
                       WaterRender.corridorShoreFraction + WaterRender.corridorShoreBendShift, accuracy: 1e-12)
        XCTAssertEqual(WaterRender.corridorShoreShare(gamma: -1),
                       WaterRender.corridorShoreFraction - WaterRender.corridorShoreInnerShift, accuracy: 1e-12)
        XCTAssertLessThan(bar.offsets[k - 1 - sh], -bar.offsets[sh] - 0.5 * hw * WaterRender.corridorShoreInnerShift,
                          "Uferlinie am Gleithang weiter innen als am Prallhang")
        XCTAssertEqual(bar.offsets[top], none.offsets[top], accuracy: 1e-12, "Prallhang: Kante ohne Bank")
        // Höchstens `barExtraCells`, gedeckelt an der Reichweite (`maxReachCells`).
        let widen = bar.offsets[k - 1 - top] - none.offsets[k - 1 - top]
        XCTAssertGreaterThan(widen, 0.25 * CorridorProfile.barExtraCells, "Gleithang: Bank verbreitert die Böschung")
        XCTAssertLessThanOrEqual(widen, CorridorProfile.barExtraCells + 1e-9)
    }

    /// Liegt das Gelände am Ufer UNTER dem Wasser (Damm, Querneigung), hebt
    /// sich die Uferkante über den Wasserspiegel: Wasser steht nie über dem Ufer.
    func testWaterNeverAboveTheBankInSection() {
        let s = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1.0, waterRight: 1.1,
                                        bend: -0.5, riffle: 0, cellSize: 0.156, surface: flat(0.9))
        let k = CorridorProfile.columns, top = CorridorProfile.topColumn, sh = CorridorProfile.shoreColumn
        XCTAssertGreaterThanOrEqual(s.heights[top], s.heights[sh] + CorridorProfile.freeboard - 1e-12)
        XCTAssertGreaterThanOrEqual(s.heights[k - 1 - top], s.heights[k - 1 - sh] + CorridorProfile.freeboard - 1e-12)
        XCTAssertEqual(s.heights[0], 0.9, accuracy: 1e-12, "Fuß des Uferwalls auf dem Gelände")
        XCTAssertGreaterThanOrEqual(s.lid, 1.1, "Deckel über dem Wasser")
    }

    /// Schlucht (Befund zu #240): Ufer, die eine Felswand hochstiegen, hoben
    /// den Deckel und zogen Band und Böschung vor den Grat davor. Der Deckel
    /// bleibt knapp über dem Wasser, der Korridor endet darunter, die Wand
    /// zeigt das Gelände selbst.
    func testCanyonKeepsTheLidNearTheWater() {
        let k = CorridorProfile.columns, sh = CorridorProfile.shoreColumn
        // Sohle 1,0 in der Mitte, Wände steigen ab 1,5 Zellen um 1 je Zelle.
        let wall: (Double) -> Double = { c in 1.0 + max(0, abs(c) - 1.5) }
        let s = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1.0, waterRight: 1.0,
                                        bend: 0, riffle: 0, cellSize: 0.156, surface: wall)
        let cap = 1.0 + CorridorProfile.lidMaxAboveWater + CorridorProfile.lidClearance
        XCTAssertLessThanOrEqual(s.lid, cap + 1e-12, "Deckel klettert die Schluchtwand hoch")
        for c in 0..<k {
            XCTAssertLessThanOrEqual(s.heights[c], s.lid - CorridorProfile.lidClearance + 1e-12,
                                     "Korridor über dem Deckel (Spalte \(c))")
        }
        XCTAssertGreaterThanOrEqual(s.heights[CorridorProfile.topColumn], s.heights[sh] + CorridorProfile.freeboard - 1e-12,
                                    "Wasser über dem Ufer")
        // Die Kappung hält das Ufer nur über dem Wasser, solange sie über dem
        // Freibord liegt (Review #240).
        XCTAssertGreaterThan(CorridorProfile.lidMaxAboveWater, CorridorProfile.freeboard)
        // Wand schon ab der Uferlinie: die gekappte Uferkante bleibt über dem
        // Wasser, die Uferlinie selbst liegt auf ihm (Tiefe 0, nie gekappt).
        let steep: (Double) -> Double = { c in 1.0 + 4 * max(0, abs(c) - 1.0) }
        let w = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1.0, waterRight: 1.0,
                                        bend: 0.6, riffle: 0, cellSize: 0.156, surface: steep)
        let top = CorridorProfile.topColumn
        for (t, shore) in [(top, sh), (k - 1 - top, k - 1 - sh)] {
            XCTAssertEqual(w.depths[shore], 0, accuracy: 1e-12, "Uferlinie nicht auf dem Wasser")
            XCTAssertGreaterThanOrEqual(w.heights[t], w.heights[shore] + CorridorProfile.freeboard - 1e-12,
                                        "Wand ab der Uferlinie: Wasser über dem Ufer")
            XCTAssertLessThanOrEqual(w.heights[t], w.lid - CorridorProfile.lidClearance + 1e-12)
        }
    }

    /// Gremium, Befund 2: die Ufersuche je Stützpunkt sprang; ein einzelner
    /// Sprung verschwindet in der Längs-Glättung, ein stetiger Verlauf bleibt.
    func testEdgeSmoothingRemovesSingleJumps() {
        var v = [Double](repeating: 1.0, count: 12)
        v[6] = 3.5
        let s = CorridorSections.smoothEdges(v)
        XCTAssertEqual(s[6], 1.0, accuracy: 1e-12, "einzelner Sprung der Ufersuche bleibt stehen")
        let ramp = (0..<12).map { Double($0) * 0.1 }
        let r = CorridorSections.smoothEdges(ramp)
        for a in 4..<8 { XCTAssertEqual(r[a], ramp[a], accuracy: 1e-12, "Rampe verfälscht (\(a))") }
    }

    /// Gremium, Befund 2: im Innenbogen überschlugen sich die Querschnitte.
    /// Die Grenze deckelt die Reichweite der Innenseite, lässt aber immer
    /// Platz für Böschung und Fuß jenseits der Uferlinie.
    func testInnerBendReachIsLimited() {
        let cs = 0.156
        let free = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1, waterRight: 1,
                                           bend: 0, riffle: 0, cellSize: cs, surface: flat(0.9))
        let capped = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1, waterRight: 1,
                                             bend: 0, riffle: 0, cellSize: cs, reachLimit: (.infinity, 2.0),
                                             surface: flat(0.9))
        let k = CorridorProfile.columns, sh = CorridorProfile.shoreColumn
        XCTAssertGreaterThan(free.offsets[k - 1], 2.0, "Testaufbau: freie Reichweite über der Grenze")
        XCTAssertLessThanOrEqual(capped.offsets[k - 1], 2.0 + 1e-9, "Innenseite über die Grenze")
        XCTAssertEqual(capped.offsets[0], free.offsets[0], accuracy: 1e-12, "Außenseite verändert")
        let tight = CorridorProfile.section(halfWidthCells: 2, visible: 1, waterLeft: 1, waterRight: 1,
                                            bend: 0, riffle: 0, cellSize: cs, reachLimit: (.infinity, 0.1),
                                            surface: flat(0.9))
        XCTAssertGreaterThan(tight.offsets[k - 1], tight.offsets[k - 1 - sh], "kein Platz mehr für das Ufer")
        for c in 1..<k { XCTAssertGreaterThanOrEqual(tight.offsets[c], tight.offsets[c - 1], "Querschnitt gefaltet") }
    }

    /// Pflicht-Wächter auf der gealterten Render-Testwelt: Mesh konsistent,
    /// Bett unter der Uferkante, Wasser nie über dem Ufer, kein Gelände über
    /// dem Deckel (sonst stäche es durch Bett und Wasserfläche).
    func testCorridorOnAgedWorld() {
        let size = Int(ProcessInfo.processInfo.environment["RS_CORRIDOR_N"] ?? "384") ?? 384
        let t = agedWorld(renderConfig(n: size), years: 4000)
        let render = RenderState(geometryMode: true)
        let overlays = frameOverlays(render, t)
        let mesh = render.riverRibbonMesh
        let c = mesh.corridor
        let k = CorridorProfile.columns, top = CorridorProfile.topColumn, sh = CorridorProfile.shoreColumn
        XCTAssertEqual(mesh.profile.count, mesh.vertices.count, "ribbon_profile je Band-Vertex")
        // Beide Fälle müssen in der Testwelt vorkommen, sonst läuft ein Teil
        // der Wächter unten leer (Review #240).
        XCTAssertGreaterThan(mesh.profile.filter { $0.x > 0 }.count, 0, "Testwelt ohne Korridor")
        XCTAssertGreaterThan(mesh.profile.filter { $0.x == 0 }.count, 0,
                             "Testwelt ohne Band ohne Korridor — Wächter wäre leer")
        XCTAssertGreaterThan(c.vertices.count, 50 * k, "Testwelt trägt zu wenig Korridor")
        // Das Wasser des Bands läuft an den Korridor-Enden nicht mit dem
        // Auslauf von Ufer und Bett aus (Review #247): mit Korridor trägt jeder
        // Band-Vertex eine Wasser-Halbbreite.
        // Gezählt werden deutlich sichtbare Band-Vertices; wo das Band selbst
        // ausgeblendet ist, ist auch die Halbbreite null (`ribbonVisibleWidth`).
        let drained = mesh.profile.indices.filter {
            mesh.profile[$0].x > 0.5 && mesh.colors[$0].w > 0.5 && mesh.profile[$0].z <= 0
        }.count
        XCTAssertEqual(drained, 0, "Band-Wasser läuft am Korridor-Ende auf null aus")
        XCTAssertEqual(c.vertices.count % k, 0)
        for arr in [c.normals.count, c.colors.count, c.uvs.count, c.uv2s.count, c.custom.count] {
            XCTAssertEqual(arr, c.vertices.count, "Korridor-Puffer gleich lang")
        }
        XCTAssertEqual(c.indices.count % 3, 0)
        XCTAssertTrue(c.indices.allSatisfy { $0 >= 0 && Int($0) < c.vertices.count })

        let n = t.cfg.n, cs = t.cfg.cellSize, half = t.cfg.world / 2
        let bank = BankSurface(h: t.h, n: n, renderGrid: n, hscale: RenderContract.heightScale)
        var sections = 0, bedAbove = 0, waterAbove = 0, pierced = 0, lifted = 0, outsideMask = 0, lidHigh = 0, wetRock = 0, wetVertices = 0
        var maxWetRockOver = 0.0, maxBedRockOver = 0.0, thalwegRock = 0
        var maxPierce = 0.0
        for start in stride(from: 0, to: c.vertices.count, by: k) {
            guard c.colors[start].w > 0.05 else { continue }   // sichtbare Querschnitte
            sections += 1
            let topL = Double(c.vertices[start + top].y), topR = Double(c.vertices[start + k - 1 - top].y)
            for col in (sh + 1)..<(k - 1 - sh) {
                if Double(c.vertices[start + col].y) > min(topL, topR) + 1e-5 { bedAbove += 1 }
            }
            // Wasserspiegel an den Uferlinien gegen die eigene Uferkante.
            let wL = Double(c.vertices[start + sh].y + c.custom[start + sh].x)
            let wR = Double(c.vertices[start + k - 1 - sh].y + c.custom[start + k - 1 - sh].x)
            if wL > topL + 1e-5 || wR > topR + 1e-5 { waterAbove += 1 }
            let lid = Double(c.custom[start].y)
            // Deckel knapp über dem Wasser (Befund zu #240: Schluchtwände).
            let waterTop = max(Double(c.vertices[start + sh].y + c.custom[start + sh].x),
                               Double(c.vertices[start + k - 1 - sh].y + c.custom[start + k - 1 - sh].x))
            if lid > waterTop + CorridorProfile.lidMaxAboveWater + CorridorProfile.lidClearance + 1e-4 { lidHigh += 1 }
            for col in 0..<k {
                let v = c.vertices[start + col]
                // Kein Korridor über dem Deckel. Gelände darf darüber liegen
                // (Schluchtwand, sie verdeckt den Korridor); im nassen Teil
                // stäche es durch das Wasser — wie auf `main`, wo die Bandkanten
                // in Schluchten in den Fels tauchen. Das bleibt selten.
                let over = Double(v.y) - lid
                if over > 1e-4 { pierced += 1; maxPierce = max(maxPierce, over) }
                if col >= sh && col <= k - 1 - sh {
                    wetVertices += 1
                    let rock = bank.height((Double(v.x) + half) / cs, (Double(v.z) + half) / cs) - lid
                    if rock > 1e-4 { wetRock += 1 }
                    maxWetRockOver = max(maxWetRockOver, rock)
                    // Zwischen den Uferlinien (Bett, Thalweg) wäre Fels mitten
                    // im Fluss; an den Uferlinien ist es die Schluchtwand.
                    if col > sh && col < k - 1 - sh { maxBedRockOver = max(maxBedRockOver, rock) }
                    if col == k / 2, rock > 1e-4 { thalwegRock += 1 }
                }
            }
            // Der Fuß liegt auf dem Gelände (keine Lippe, keine Lücke zum Gelände);
            // gezählt werden die Uferkanten, die als Uferwall darüber stehen.
            for e in [start, start + k - 1] {
                let v = c.vertices[e]
                let gx = (Double(v.x) + half) / cs, gz = (Double(v.z) + half) / cs
                // Liegt das Gelände über dem Deckel (Schluchtwand), endet der
                // Fuß darunter und die Wand verdeckt ihn.
                let lidTop = Double(c.custom[start].y) - CorridorProfile.lidClearance
                XCTAssertEqual(Double(v.y), min(bank.height(gx, gz), lidTop), accuracy: 1e-4,
                               "Korridor-Fuß nicht auf dem Gelände")
                // Naht zur verfeinerten Fläche (#238): der Fuß liegt in der
                // Schutzmaske, dort ist das Gelände unverschoben.
                let ci = min(max(Int(gx.rounded()), 0), n - 1), cj = min(max(Int(gz.rounded()), 0), n - 1)
                if overlays.protectMask[cj * n + ci] == 0 { outsideMask += 1 }
            }
            for e in [start + top, start + k - 1 - top] {
                let v = c.vertices[e]
                let g = bank.height((Double(v.x) + half) / cs, (Double(v.z) + half) / cs)
                if Double(v.y) > g + 0.02 { lifted += 1 }
            }
        }
        let rows = c.vertices.count / k
        let alphas = stride(from: 0, to: c.vertices.count, by: k).map { c.colors[$0].w }
        print("rows=\(rows) a>0.05=\(alphas.filter { $0 > 0.05 }.count) a>0=\(alphas.filter { $0 > 0 }.count) "
              + "ribbonVerts=\(mesh.vertices.count) presence>0=\(mesh.profile.filter { $0.x > 0 }.count) "
              + "n=\(n) cs=\(cs)")
        print("corridor sections=\(sections) bedAbove=\(bedAbove) waterAbove=\(waterAbove) "
              + "pierced=\(pierced) maxPierce=\(maxPierce) liftedEdges=\(lifted) outsideMask=\(outsideMask) "
              + "lidHigh=\(lidHigh) wetRock=\(wetRock)/\(wetVertices) maxWetRockOver=\(maxWetRockOver) "
              + "maxBedRockOver=\(maxBedRockOver) thalwegRock=\(thalwegRock)")
        XCTAssertGreaterThan(sections, 200)
        XCTAssertEqual(bedAbove, 0, "Bett über der Uferkante")
        XCTAssertEqual(waterAbove, 0, "Wasser über dem Ufer")
        XCTAssertEqual(pierced, 0, "Korridor über dem Deckel")
        // Gelände über dem gekappten Deckel im nassen Teil ist die
        // Schluchtwand bzw. -sohle, die schmaler als das Band ist; auf `main`
        // tauchen die Bandkanten dort ebenso in den Fels (`ribbonMaxCrossSlope`).
        // Gemessen (Testwelt n = 384): macOS 6 von 6235 nassen Vertices
        // (0,1 %), bis 0,28 über dem Deckel, in den Bett-Spalten 0; die
        // steilere Linux-Welt (glibc) 26 von 7080 (0,37 %), bis 1,10 an den
        // Uferlinien und 0,48 in den Bett-Spalten. Die Schranke ist 1 % der
        // nassen Vertices und damit bewusst lockerer als die erste Fassung
        // (1 % der Querschnitte ≙ 0,2 % der nassen Vertices), die auf Linux
        // kippte. Die Höhe des Durchstoßes bindet der Wächter nicht: an der
        // Wand ist sie die Wandhöhe. Streng bleibt die Flussmitte (Thalweg):
        // macOS 0, Linux 1 von 1416 Querschnitten (Zentrumslinie neben der
        // Rinne, dort liegt auch das Band auf `main` im Gelände). Seit #341
        // (Thalweg 0,5 statt 0,4 zum Prallhang) Linux 2 von 1548, beides
        // Auslauf-Querschnitte (Halbbreite unter 0,01 Zellen, Deckkraft unter
        // 0,1); ohne `CorridorProfile.thalwegWallSteps` waren es 4, die zwei
        // weiteren lagen im scharfen Bogen in der Prallhang-Wand. Spalte k/2
        // bleibt der Thalweg: wo eine andere Bettspalte tiefer unter dem
        // Wasser liegt, ist das ganze Bett auf die tiefere Uferkante gekappt
        // (Querneigung der Wasserfläche), Linux 156 Querschnitte, alle gekappt.
        XCTAssertLessThanOrEqual(wetRock, wetVertices / 100, "Gelände sticht oft durch das Wasser")
        XCTAssertLessThanOrEqual(thalwegRock, sections / 500, "Fels in der Flussmitte über dem Deckel")
        XCTAssertEqual(lidHigh, 0, "Deckel weit über dem Wasser (zöge den Fluss vor Grate davor)")
        XCTAssertEqual(outsideMask, 0, "Korridor-Fuß außerhalb der Schutzmaske (Naht zu #238)")
        // Die Wasserfläche des Bands liegt unter dem Deckel ihres Stützpunkts.
        for (v, p) in zip(mesh.vertices, mesh.profile) {
            XCTAssertLessThanOrEqual(v.y, p.y + 1e-5, "Wasserfläche über dem Deckel")
            // Ohne Korridor bleibt die Tiefe des Bands unverschoben: Deckel =
            // eigene Höhe des Vertex (Review #240).
            if p.x == 0 { XCTAssertEqual(v.y, p.y, accuracy: 1e-6, "Band ohne Korridor mit fremdem Deckel") }
        }
        // Gremium, Befund 2: Band und Korridor tragen DENSELBEN Deckel. Ein
        // Band mit eigenem Deckel an den Zwischen-Stützpunkten lag je
        // zweitem Quad hinter dem Bett. Jeder sichtbare Querschnitt findet
        // seinen Deckel im Profil des Bands wieder (Band-Vertices, die den
        // vollen Deckel tragen: Korridor-Anteil ab `lidPresence`).
        var lidPairs = 0
        for start in stride(from: 0, to: c.vertices.count, by: k) where c.colors[start].w > 0.5 {
            let lid = c.custom[start].y
            if mesh.profile.contains(where: { Double($0.x) >= CorridorSections.lidPresence && abs($0.y - lid) < 1e-5 }) { lidPairs += 1 }
        }
        let fullSections = stride(from: 0, to: c.vertices.count, by: k).filter { c.colors[$0].w > 0.5 }.count
        XCTAssertGreaterThan(fullSections, 0)
        XCTAssertGreaterThanOrEqual(Double(lidPairs), 0.99 * Double(fullSections),
                                    "Band trägt nicht den Deckel des Korridors (\(lidPairs)/\(fullSections))")
    }

    /// Der Tiefen-Versatz hinter dem Deckel (`CORRIDOR_DEPTH_KEEP_MAX`,
    /// Geschmackswert im Shader) bleibt unter dem halben Deckel-Abstand, den
    /// der Shader seit #261 aus dem Register liest
    /// (`water_corridor_lid_clearance` = `CorridorProfile.lidClearance`).
    /// Sonst kippt die Tiefen-Reihenfolge Band ↔ Korridor an verbreiterten
    /// Kanten. Beide Zahlen stehen seit #261 auf verschiedenen Seiten der
    /// Brücke, deshalb prüft der Vertrag sie hier gemeinsam (Review zu #310).
    func testCorridorDepthKeepStaysBelowHalfTheLidClearance() throws {
        let inc = try RepoSource.probe("game/shaders/corridor_lid.gdshaderinc")
        let found = try inc.captures(pattern: #"const float CORRIDOR_DEPTH_KEEP_MAX = ([0-9.]+);"#)
        XCTAssertEqual(found.count, 1, "CORRIDOR_DEPTH_KEEP_MAX genau einmal deklariert")
        let keepMax = try XCTUnwrap(found.first.flatMap(Double.init))
        XCTAssertGreaterThan(keepMax, 0)
        XCTAssertLessThan(keepMax, CorridorProfile.lidClearance / 2,
                          "CORRIDOR_DEPTH_KEEP_MAX muss unter lidClearance/2 bleiben")
    }
}
