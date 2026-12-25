import Foundation
import SimCore

/// Makrofarbe und Materialgewichte des Geländes als drei RGBA8-Puffer. Die Farbe trägt nur
/// großräumige Sim-Signale wie Biom, Salz und Eis; die Oberfläche baut der Renderer daraus
/// mit `surfaces` und `covers`. Kalibrierung: `SimCore.MaterialRender` (Fels auf
/// steil-konvexen Formen, Schutthalden darunter, blankes Gletschereis getrennt vom Schnee,
/// Rohboden nur auf gestörten Flächen, helle Talboden-Wiese).
enum TerrainColorRenderer {
    struct Buffers {
        /// RGB = Makrofarbe, A = Sandgewicht als `max(Strand, Bank)` aus `CoastMaterial` und
        /// `BarMaterial`; 0 = kein Sand.
        let colors: [UInt8]
        /// R = Vegetation, G = freier Fels, B = Schnee/Eis,
        /// A = Lithologie-Härte von −1 ... +1 auf 0 ... 1 abgebildet.
        let surfaces: [UInt8]
        /// Bodenbedeckung: R = Schutthalde, G = blankes Gletschereis als Anteil an der
        /// Kältedeckung (B von `surfaces`), B = Rohboden (frisch gestört), A = Talboden-Wiese
        /// (Tönung, kein eigenes Gewicht).
        let covers: [UInt8]
    }

    /// Konvexität einer Zelle in Sim-Höhe: eigene Höhe minus Mittel der vier
    /// Nachbarn im Abstand 2 (Stencil-Weite von `Terrain.macroSlope`).
    /// Positiv auf Graten, negativ in Rinnen. Nur für 2 ≤ i,j ≤ n−3 gültig.
    @inline(__always)
    static func convexity(_ p: UnsafePointer<Double>, _ k: Int, _ n: Int) -> Double {
        p[k] - (p[k + 2] + p[k - 2] + p[k + 2 * n] + p[k - 2 * n]) * 0.25
    }

    /// Felsanteil eines Standorts (0 … 1) aus Weltsteigung und Konvexität
    /// (Welteinheiten): die Steigungsschwellen rücken auf Graten nach unten
    /// und in Rinnen nach oben (`MaterialRender.convexSlopeShift`).
    @inline(__always)
    static func rockTarget(worldSlope: Double, convexity: Double) -> Double {
        let c = min(1, max(-1, convexity / MaterialRender.convexRef))
        let shift = c * MaterialRender.convexSlopeShift
        return smoothstep(MaterialRender.rockSlopeLo - shift, MaterialRender.rockSlopeHi - shift,
                          worldSlope)
    }

    /// Haldenanteil (0 … 1): verbreiterter Felsanteil in der Nähe (`source`),
    /// Steigung im Bereich des Schüttwinkels und eine Hohlform — Schutt
    /// sammelt sich in Rinnen und am Hangfuß (`screeConcavity`), Rippen und
    /// gerade Hänge tragen Fels oder Bewuchs.
    @inline(__always)
    static func screeTarget(worldSlope: Double, source: Double, convexity: Double) -> Double {
        smoothstep(MaterialRender.screeSourceLo, MaterialRender.screeSourceHi, source)
            * smoothstep(MaterialRender.screeSlopeLo, MaterialRender.screeSlopeHi, worldSlope)
            * smoothstep(0, MaterialRender.screeConcavity, -convexity)
    }

    /// Berechnet alle drei Puffer zusammen, sie brauchen dieselben teuren Standortwerte. Drei
    /// Durchgänge: (1) Felsanteil je Zelle, (2) quer verbreitert (Maximum-Filter, Quelle der
    /// Halden), (3) Farbe und Gewichte. Jeder schreibt nur seine eigene Zelle, parallel also
    /// bit-identisch zur sequenziellen Schleife.
    static func buffers(_ terrain: Terrain) -> Buffers {
        buffers(terrain, bars: BarMaterial.field(terrain))
    }

    /// Mit dem Gürtel-Material von außen (`RenderState` gibt es auch der Schutzmaske). Passt
    /// `bars` nicht zum Gitter, bleibt der Gürtel unsichtbar statt falsch.
    static func buffers(_ terrain: Terrain, bars: BarMaterial.Field) -> Buffers {
        let n = terrain.cfg.n
        let h = terrain.h
        let rain = terrain.rain, veg = terrain.veg
        let salt = terrain.saltCrust
        // Diese vier Felder liest die Pixelschleife immer. Stimmt eine Länge nicht oder ist
        // das Terrain leer, kommen leere Puffer: Ein Absturz mitten im Frame wäre schlechter.
        // Die übrigen Felder sind leer, wenn ihr Teil der Sim aus ist, und stehen hinter
        // ihrem Schalter (`lithOn` …).
        guard n > 0,
              h.count == n * n,
              rain.count == n * n,
              veg.count == n * n,
              salt.count == n * n else {
            return Buffers(colors: [], surfaces: [], covers: [])
        }
        let sea = terrain.cfg.sea
        let lith = terrain.lithHardness, lithOn = lith.count == n * n
        let snow = terrain.snow, snowOn = snow.count == n * n
        let snowRef = terrain.cfg.snowCoverRef
        let ice = terrain.ice, iceOn = ice.count == n * n
        let iceRef = terrain.cfg.iceCoverRef
        let disturb = terrain.disturb, rawOn = disturb.count == n * n
        let temp = terrain.temperature, tempOn = temp.count == n * n
        let iceFirnTemp = terrain.cfg.iceFirnTemp
        let bands = terrain.heightBands
        // Weltsteigung aus `macroSlope` wie in `ForestCanopyMask`; ohne Schrittweite tragen
        // nur die Höhenbänder Fels.
        let cell = terrain.cfg.world / Double(n)
        let slopeScale = cell > 0 && cell.isFinite ? 2 * RenderContract.heightScale / cell : 0
        let hscale = RenderContract.heightScale
        // Strand und Felsküste. Ein zu kurzes Feld (n ≤ 2) lässt die Küste aus.
        let shore = CoastMaterial.shore(terrain)
        let shoreOn = shore.beachWidth.count == n * n && shore.cliff.count == n * n
            && shore.beachReach.count == n * n && shore.cliffReach.count == n * n
        let barsOn = bars.fits(n * n)
        // Aue: alte Bänke des Mäandergürtels tragen Talboden-Wiese (s. unten).
        let barAge = terrain.barAge, aueOn = barAge.count == n * n
        let reedColor = WaterRender.oxbowReedColor
        let vegMax = MaterialRender.vegAmountMax, mineralTint = MaterialRender.mineralTint

        var colors = [UInt8](repeating: 255, count: n * n * 4)
        var surfaces = [UInt8](repeating: 0, count: n * n * 4)
        var covers = [UInt8](repeating: 0, count: n * n * 4)

        // (1) Felsanteil aus Weltsteigung und Konvexität, nur auf Land und
        // innerhalb des ±2-Stencils (am Rand ist Meer).
        var rockField = [Float](repeating: 0, count: n * n)
        h.withUnsafeBufferPointer { hb in
        rockField.withUnsafeMutableBufferPointer { rfb in
            let ph = hb.baseAddress!, prock = rfb.baseAddress!
            parallelChunks(n) { jLo, jHi in
                for j in jLo..<jHi where j > 1 && j < n - 2 {
                    for i in 2..<max(2, n - 2) {
                        let k = j * n + i
                        guard ph[k] > sea + 0.012 else { continue }
                        prock[k] = Float(rockTarget(
                            worldSlope: Terrain.macroSlope(ph, k, n) * slopeScale,
                            convexity: convexity(ph, k, n) * hscale))
                    }
                }
            }
        }}
        // (2) Quer verbreitert über ±`screeReachCells`.
        var rowSpread = [Float](repeating: 0, count: n * n)
        var reach = [Float](repeating: 0, count: n * n)
        maxFilter(rockField, radius: max(0, MaterialRender.screeReachCells), n: n,
                  rows: &rowSpread, into: &reach)

        // (3) Farbe und Gewichte.
        h.withUnsafeBufferPointer { hb in
        rain.withUnsafeBufferPointer { rnb in
        veg.withUnsafeBufferPointer { vgb in
        salt.withUnsafeBufferPointer { slb in
        lith.withUnsafeBufferPointer { ltb in
        snow.withUnsafeBufferPointer { snb in
        ice.withUnsafeBufferPointer { icb in
        disturb.withUnsafeBufferPointer { dsb in
        temp.withUnsafeBufferPointer { tmb in
        rockField.withUnsafeBufferPointer { rfb in
        reach.withUnsafeBufferPointer { reb in
        shore.cliffReach.withUnsafeBufferPointer { cdb in
        shore.beachReach.withUnsafeBufferPointer { bwb in
        shore.cliff.withUnsafeBufferPointer { scb in
        bars.sand.withUnsafeBufferPointer { bsb in
        bars.vegShift.withUnsafeBufferPointer { bvb in
        bars.reed.withUnsafeBufferPointer { brb in
        barAge.withUnsafeBufferPointer { bab in
        colors.withUnsafeMutableBufferPointer { cb in
        surfaces.withUnsafeMutableBufferPointer { sb in
        covers.withUnsafeMutableBufferPointer { cvb in
        // Optional bleiben die Zeiger, deren Feld leer sein darf; gelesen wird dort nur
        // hinter dem passenden Schalter (lithOn, shoreOn, barsOn …).
        let ph = hb.baseAddress!, prain = rnb.baseAddress!, pveg = vgb.baseAddress!
        let psalt = slb.baseAddress!, plith = ltb.baseAddress
        let psnow = snb.baseAddress, pice = icb.baseAddress, pdist = dsb.baseAddress
        let ptemp = tmb.baseAddress
        let prock = rfb.baseAddress!, preach = reb.baseAddress!
        let pcolor = cb.baseAddress!, psurface = sb.baseAddress!, pcover = cvb.baseAddress!
        let pcoast = cdb.baseAddress, pbeach = bwb.baseAddress, pshoreCliff = scb.baseAddress
        let pbsand = bsb.baseAddress, pbveg = bvb.baseAddress, pbreed = brb.baseAddress
        let pbage = bab.baseAddress

        parallelChunks(n) { jLo, jHi in
            for j in jLo..<jHi {
                for i in 0..<n {
                    let k = j * n + i
                    let v = ph[k]
                    let hard = lithOn ? min(1, max(-1, plith![k])) : 0
                    var r = 0.0, g = 0.0, b = 0.0
                    var vegWeight = 0.0, rockWeight = 0.0, coldWeight = 0.0
                    var screeWeight = 0.0, bareIce = 0.0, rawWeight = 0.0, valley = 0.0
                    let interior = i > 1 && i < n - 2 && j > 1 && j < n - 2
                    var sand = 0.0

                    // Nur Meeresgrund läuft über die Farbrampe. Land nimmt bis an die
                    // Wasserlinie den normalen Weg, sonst entstünde ein Küstenring.
                    if v <= sea {
                        (r, g, b) = gradColor(v)
                    } else {
                        var slope = 0.0, convex = 0.0
                        if interior {
                            slope = Terrain.macroSlope(ph, k, n)
                            convex = convexity(ph, k, n) * hscale
                        }
                        let worldSlope = slope * slopeScale
                        let steep = clamp01(slope * 45)

                        // Dunkler Grundfels, nur die großräumige Tönung: Materialdetail und
                        // Rauheit ergänzt der Renderer.
                        r = 0.29 + 0.035 * steep
                        g = 0.30 + 0.035 * steep
                        b = 0.31 + 0.04 * steep

                        let habitat = Terrain.vegetationSuitability(
                            height: v, slope: slope, rain: prain[k], bands: bands)
                        let vegAmount = clamp01((0.5 + 0.5 * pveg[k]) * habitat * 1.3) * vegMax
                        r += (0.15 - r) * vegAmount
                        g += (0.32 - g) * vegAmount
                        b += (0.10 - b) * vegAmount

                        let highRock = bands.rockAmount(v)
                        if highRock > 0 {
                            r += (0.34 - r) * highRock
                            g += (0.35 - g) * highRock
                            b += (0.37 - b) * highRock
                        }

                        // Steilflanken halten keinen Schnee (`MaterialRender.snowShed*`).
                        let snowCover = (snowOn
                            ? Terrain.snowCoverage(swe: psnow![k], ref: snowRef)
                            : bands.snowAmount(v))
                            * (1 - smoothstep(MaterialRender.snowShedSlopeLo,
                                              MaterialRender.snowShedSlopeHi, worldSlope))
                        if snowCover > 0 {
                            r += (0.88 - r) * snowCover
                            g += (0.90 - g) * snowCover
                            b += (0.93 - b) * snowCover
                        }

                        let iceCover = iceOn
                            ? Terrain.iceCoverage(thickness: pice![k], ref: iceRef)
                                * (1 - smoothstep(MaterialRender.iceShedSlopeLo,
                                                  MaterialRender.iceShedSlopeHi, worldSlope))
                            : 0
                        if iceCover > 0 {
                            r += (0.68 - r) * iceCover
                            g += (0.81 - g) * iceCover
                            b += (0.92 - b) * iceCover
                        }

                        let saltCover = clamp01(psalt[k]) * 0.9
                        if saltCover > 0 {
                            r += (0.78 - r) * saltCover
                            g += (0.74 - g) * saltCover
                            b += (0.64 - b) * saltCover
                        }

                        // Der A-Kanal gibt dem Renderer die Härte für Schichtkontrast,
                        // Körnung und Rauheit.
                        r -= hard * 0.065
                        g -= hard * 0.075
                        b -= hard * 0.09

                        // Die Gewichte werden hierarchisch abgeschwächt und summieren sich
                        // auf höchstens 1, der Rest ist Grund (Trockenrasen, in der Höhe
                        // steinig). Reihenfolge: Kälte, Fels, Halde, Rohboden, Vegetation;
                        // stünde sie vor dem Fels, deckte sie ihn auf jedem bewachsbaren Hang
                        // zu. Wächter der Summe: `MaterialTests.testWeightsNeverExceedOne`.
                        coldWeight = max(snowCover, iceCover)
                        let open = (1 - coldWeight) * (1 - saltCover)
                        // Hochlagen-Grau nur, wo nichts wächst.
                        let rockShare = max(Double(prock[k]), highRock * 0.82 * (1 - vegAmount))
                        let screeShare = screeTarget(worldSlope: worldSlope, source: Double(preach[k]),
                                                     convexity: convex) * (1 - rockShare)
                        let mineral = rockShare + screeShare
                        let rawShare = rawOn
                            ? smoothstep(MaterialRender.rawDisturbLo, MaterialRender.rawDisturbHi, pdist![k])
                            : 0
                        // Bewuchs weicht erst, wenn Fels und Schutt den Standort überwiegend
                        // decken: Der Wald hängt an diesem Gewicht.
                        var vegShare = vegAmount * (1 - rawShare)
                            * (1 - smoothstep(MaterialRender.vegYieldLo, MaterialRender.vegYieldHi, mineral))
                        // Mäandergürtel (`BarMaterial`): Altarme färben die Makrofarbe als
                        // Ried, Scroll-Rippen und alte Bögen verschieben den Bewuchs,
                        // gedeckelt auf den Bereich, den `vegAmount` selbst erreichen kann
                        // (0,78).
                        if barsOn {
                            let reed = Double(pbreed![k]) * WaterRender.oxbowReedTint * open
                            if reed > 0 {
                                r += (reedColor.r - r) * reed
                                g += (reedColor.g - g) * reed
                                b += (reedColor.b - b) * reed
                            }
                            vegShare = min(vegMax, max(0, vegShare + Double(pbveg![k])))
                        }
                        let free = 1 - vegShare
                        vegWeight = vegShare * open
                        rockWeight = rockShare * free * open
                        screeWeight = screeShare * free * open
                        rawWeight = rawShare * (1 - mineral) * free * open
                        // Küste: In Reichweite der Brandung wird steile Küste Fels, flache
                        // knapp über dem Meer Sand. Beide verdrängen die übrigen Gewichte
                        // anteilig, die Summe (ohne Sand) bleibt ≤ 1.
                        let cliffCoast = CoastMaterial.cliff(reach: shoreOn ? pcoast![k] : 0, slope: slope,
                                                             relief: shoreOn ? pshoreCliff![k] : 0)
                            * (1 - coldWeight)
                        if cliffCoast > 0 {
                            vegWeight *= 1 - cliffCoast
                            screeWeight *= 1 - cliffCoast
                            rawWeight *= 1 - cliffCoast
                            // Der Rest neben der Kälte, nicht neben 0: Unter teilweiser
                            // Schneedeckung stiege die Summe sonst über 1.
                            rockWeight = max(rockWeight, cliffCoast
                                * max(0, (1 - coldWeight) - (vegWeight + screeWeight + rawWeight)))
                        }
                        // EIN Sand-Kanal für Strand und Bank, der stärkere gewinnt.
                        let coastSand = CoastMaterial.sand(reach: shoreOn ? pbeach![k] : 0,
                                                           slope: slope, height: v - sea)
                        let barSandHere = barsOn ? Double(pbsand![k]) : 0
                        sand = max(coastSand, barSandHere) * (1 - coldWeight)
                        vegWeight *= 1 - sand
                        rockWeight *= 1 - sand
                        screeWeight *= 1 - sand
                        rawWeight *= 1 - sand
                        // Die Makrofarbe folgt dem Mineral, sonst trüge jede Felswand den
                        // Grünstich des Habitats darunter. Verworfen: 0,37 als Ton, das hob
                        // jede Wand um ein Drittel über ihren eigenen Grauton.
                        let tint = rockWeight + screeWeight
                        r += (mineralTint.r - r) * tint
                        g += (mineralTint.g - g) * tint
                        b += (mineralTint.b - b) * tint

                        // Blankes Eis nur im Zehrgebiet (wärmer als `iceFirnTemp`), darüber
                        // Firn. Als Anteil an der Kältedeckung, damit der Renderer Eis- und
                        // Schneefarbe innerhalb von B mischt.
                        let ablation = tempOn
                            ? smoothstep(iceFirnTemp + MaterialRender.firnTempLo,
                                         iceFirnTemp + MaterialRender.firnTempHi, ptemp![k])
                            : 1
                        let bare = iceCover * ablation
                            * (1 - MaterialRender.iceSnowHide * snowCover * (1 - ablation))
                        bareIce = coldWeight > 0 ? clamp01(bare / coldWeight) : 0

                        // Talboden: flach und unterhalb des Nadelwald-Bands, dazu die Aue,
                        // also Bänke, die der Fluss verlassen hat. Die Höhenbänder allein
                        // verfehlen sie: Der Gürtel liegt zu 83–97 % über `coniferLow`.
                        let lowland = 1 - smoothstep(bands.coniferLow,
                                                     max(bands.coniferHigh, bands.coniferLow + 1e-6), v)
                        valley = (1 - smoothstep(MaterialRender.valleySlopeLo,
                                                 MaterialRender.valleySlopeHi, worldSlope))
                            * lowland * open
                        if aueOn, pbage![k] >= 0 {
                            let aue = smoothstep(WaterRender.barSandYearsLo,
                                                 WaterRender.barSandYearsHi, pbage![k])
                            valley = max(valley, aue * open)
                        }
                    }

                    // 0…1 → Byte nur über `byte01`, das auch NaN abfängt.
                    let o = k * 4
                    pcolor[o] = byte01(r)
                    pcolor[o + 1] = byte01(g)
                    pcolor[o + 2] = byte01(b)
                    pcolor[o + 3] = byte01(sand)
                    psurface[o] = byte01(vegWeight)
                    psurface[o + 1] = byte01(rockWeight)
                    psurface[o + 2] = byte01(coldWeight)
                    psurface[o + 3] = byte01(hard * 0.5 + 0.5)
                    pcover[o] = byte01(screeWeight)
                    pcover[o + 1] = byte01(bareIce)
                    pcover[o + 2] = byte01(rawWeight)
                    pcover[o + 3] = byte01(valley)
                }
            }
        }
        }}}}}}}}}}}}}}}}}}}}}

        softenSand(&colors, h: h, sea: sea, n: n)
        return Buffers(colors: colors, surfaces: surfaces, covers: covers)
    }

    /// Weiche Sandkante: Die Sand-Rampe ist höchstens eine Zelle breit und knickt bilinear
    /// gefiltert je Zelle ab (Treppen und Rauten). Ein 3×3-Binomialfilter (1-2-1) verbreitert
    /// sie auf zwei Zellen, gemittelt nur über Land, damit der Strand an der Wasserlinie
    /// nicht ausbleicht. Der Sand liegt beim Zeichnen obenauf, die Gewichtssumme der übrigen
    /// Materialien bleibt unberührt. Liest eine Kopie und schreibt je Zelle nur sich selbst:
    /// parallel bit-identisch.
    static func softenSand(_ colors: inout [UInt8], h: [Double], sea: Double, n: Int) {
        guard n > 2, colors.count == n * n * 4, h.count == n * n else { return }
        let source = colors
        source.withUnsafeBufferPointer { sb in
        h.withUnsafeBufferPointer { hb in
        colors.withUnsafeMutableBufferPointer { cb in
            let ps = sb.baseAddress!, ph = hb.baseAddress!, pc = cb.baseAddress!
            parallelChunks(n) { jLo, jHi in
                for j in jLo..<jHi {
                    for i in 0..<n {
                        let k = j * n + i
                        guard ph[k] > sea else { continue }
                        var sum = 0, weight = 0
                        for dj in -1...1 {
                            let jj = j + dj
                            guard jj >= 0, jj < n else { continue }
                            for di in -1...1 {
                                let ii = i + di
                                guard ii >= 0, ii < n else { continue }
                                let nb = jj * n + ii
                                guard ph[nb] > sea else { continue }
                                let w = (2 - abs(di)) * (2 - abs(dj))
                                sum += w * Int(ps[nb * 4 + 3])
                                weight += w
                            }
                        }
                        if weight > 0 { pc[k * 4 + 3] = UInt8((sum + weight / 2) / weight) }
                    }
                }
            }
        }}}
    }

    // Farbe des Meeresgrunds.
    private static let stops: [(Double, Double, Double, Double)] = [
        (-0.3, 0.015, 0.04, 0.11),
        (0.00, 0.04, 0.13, 0.27),
        (0.15, 0.12, 0.28, 0.38),
        (0.17, 0.53, 0.46, 0.34),
        (0.28, 0.24, 0.42, 0.19),
    ]

    // `@inline(__always)`, weil die Pixelschleife sie je Meeresgrund-Zelle ruft.
    @inline(__always)
    static func gradColor(_ v: Double) -> (Double, Double, Double) {
        for k in 0..<(stops.count - 1) {
            if v <= stops[k + 1].0 {
                let a = stops[k], c = stops[k + 1]
                let t = clamp01((v - a.0) / (c.0 - a.0))
                return (a.1 + (c.1 - a.1) * t,
                        a.2 + (c.2 - a.2) * t,
                        a.3 + (c.3 - a.3) * t)
            }
        }
        let c = stops[stops.count - 1]
        return (c.1, c.2, c.3)
    }
}
