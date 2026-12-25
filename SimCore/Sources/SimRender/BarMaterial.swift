import Foundation
import SimCore

/// Material des Mäandergürtels je Zelle, zustandslos aus dem Sim-Zustand abgeleitet:
///
/// 1. **Sand** nur auf der JUNGEN Gleithang-Bank direkt am Gerinne: jung nach
///    `Terrain.barAge` UND nah am Gleithang-Ufer der aktuellen Zentrumslinie
///    (`lineDistance`). Was der Lauf früher überstrichen hat, ist Aue.
/// 2. **Pionier-Grün** dahinter (`barPioneer`): Die Sim setzt den Bewuchs beim Stempeln
///    auf 0, die junge Bank läse sich sonst als kahler Trockenrasen.
/// 3. **Scroll-Bars** als leise Rippen im Bewuchs über den Isolinien des Bankalters:
///    Senken grüner, Rücken magerer, nie heller Sand. Die Höhe kann sie auf diesem
///    Gitter nicht tragen. Unter `barScrollMinSpacingLo` Zellen Abstand blenden sie aus.
/// 4. **Altarme** nach ihrem Alter (`MeanderState.oxbowAge`): Ried in der feuchten
///    Senke, später ein Vegetationsbogen.
///
/// Leser: `TerrainColorRenderer` und `WaterProtectMask`; den Cache hält `RenderState`.
/// Kalibrierung: `SimCore.WaterRender` § Mäandergürtel im Render; Wächter:
/// `BarMaterialTests`.
enum BarMaterial {

    struct Field: Equatable {
        /// Sandgewicht 0 … 1 (junge Bank am Gerinne).
        var sand: [Float]
        /// Verschiebung des Vegetationsgewichts (−1 … +1): Pionier-Grün auf
        /// junger Bank, Rippen-Senken und alte Altarm-Bögen grüner,
        /// Rippen-Rücken magerer.
        var vegShift: [Float]
        /// Ried-Gewicht 0 … 1 (verlandender Altarm): Makrofarbe olivbraun.
        var reed: [Float]

        static let empty = Field(sand: [], vegShift: [], reed: [])

        /// Passt das Feld zu einem n×n-Gitter?
        func fits(_ count: Int) -> Bool {
            sand.count == count && vegShift.count == count && reed.count == count
        }
    }

    /// Feld für das ganze Gitter. Ohne Bank-Zustand (`barAge` leer oder
    /// falsch lang) bleiben Sand und Rippen 0; Altarme wirken trotzdem.
    static func field(_ terrain: Terrain) -> Field {
        let n = terrain.cfg.n
        let cnt = n * n
        guard n > 2 else { return .empty }
        var sand = [Float](repeating: 0, count: cnt)
        var vegShift = [Float](repeating: 0, count: cnt)
        var reed = [Float](repeating: 0, count: cnt)
        let age = terrain.barAge
        let hasBars = age.count == cnt

        if hasBars {
            let near = lineDistance(terrain, barAge: age, reachWidths: WaterRender.barSandReachHi)
            age.withUnsafeBufferPointer { ab in
            near.withUnsafeBufferPointer { nb in
            sand.withUnsafeMutableBufferPointer { sb in
            vegShift.withUnsafeMutableBufferPointer { vb in
                let pa = ab.baseAddress!, pn = nb.baseAddress!
                let ps = sb.baseAddress!, pv = vb.baseAddress!
                parallelChunks(n) { jLo, jHi in
                    for j in jLo..<jHi {
                        for i in 0..<n {
                            let k = j * n + i
                            let a = pa[k]
                            guard a >= 0 else { continue }
                            let ripple = WaterRender.barScroll(
                                age: a, gradientYearsPerCell: ageGradient(pa, i, j, n))
                            let s = WaterRender.barSand(age: a, lineDistanceWidths: Double(pn[k]))
                            ps[k] = Float(s)
                            // Hinter dem Sand: Pionier-Grün und Scroll-Rippen (Senke +,
                            // Rücken −). Der Sand-Abzug folgt nach dem Entsprenkeln (s.
                            // unten).
                            pv[k] = Float(WaterRender.barPioneer(age: a)
                                          + WaterRender.barScrollVegGain * ripple)
                        }
                    }
                }
            }}}}
        }

        if hasBars {
            sand = despeckle(sand, n: n)
            // Auf dem Sand, der NACH dem Entsprenkeln bleibt, wirkt weder Pionier-Grün noch
            // Rippe. Mit dem rohen Sand gerechnet bliebe von einer entfernten Sandzelle ein
            // kahler Punkt.
            for k in 0..<cnt { vegShift[k] *= 1 - sand[k] }
        }
        stampOxbows(terrain, n: n, barAge: hasBars ? age : [], vegShift: &vegShift, reed: &reed)
        return Field(sand: sand, vegShift: vegShift, reed: reed)
    }

    /// Einzelne Sandzellen (feste Läufe stempeln je Schritt einzelne Zellen frisch) sind
    /// Sprenkel in der Aue, keine Bank. Sand bleibt nur, wo genug der 8 Nachbarn selbst Sand
    /// tragen (`barSandNeighbours*`).
    private static func despeckle(_ sand: [Float], n: Int) -> [Float] {
        var out = sand
        let lo = WaterRender.barSandNeighboursLo, hi = WaterRender.barSandNeighboursHi
        let minNeighbour = Float(WaterRender.barSandNeighbourMin)
        sand.withUnsafeBufferPointer { sb in
        out.withUnsafeMutableBufferPointer { ob in
            let ps = sb.baseAddress!, po = ob.baseAddress!
            parallelChunks(n) { jLo, jHi in
                for j in jLo..<jHi {
                    for i in 0..<n where ps[j * n + i] > 0 {
                        var count = 0
                        for nj in max(0, j - 1)...min(n - 1, j + 1) {
                            for ni in max(0, i - 1)...min(n - 1, i + 1)
                            where (ni != i || nj != j) && ps[nj * n + ni] > minNeighbour { count += 1 }
                        }
                        po[j * n + i] = ps[j * n + i] * Float(smoothstep(lo, hi, Double(count)))
                    }
                }
            }
        }}
        return out
    }

    /// Wirksamer Abstand jeder BANK-Zelle (`barAge` ≥ 0) zum Gleithang-Ufer der nächsten
    /// AKTUELLEN Zentrumslinie, in örtlichen Kanalbreiten (`MeanderState.beltWidthCells`).
    /// Gemessen ab der Wasserlinie (`WaterRender.barSandWaterlineWidths`), ≤ 0 im Wasser, und
    /// geteilt durch den Innenbogen-Anteil der Seite (`WaterRender.barSandInnerShare`): am
    /// Gleithang voll, auf gerader Strecke halb, am Prallhang kein Sand. Ab der Mitte und
    /// beidseitig gemessen läge der Sand als breiter heller Streifen um das Wasser.
    ///
    /// Bis `reachWidths`, sonst `.infinity`. Parallel über Zeilenbereiche: Jeder schreibt nur
    /// seine Zeilen, das Minimum ist reihenfolgeunabhängig.
    static func lineDistance(_ terrain: Terrain, barAge: [Double], reachWidths: Double) -> [Float] {
        let n = terrain.cfg.n, cnt = n * n
        var dist = [Float](repeating: .infinity, count: cnt)
        guard reachWidths > 0, barAge.count == cnt else { return dist }
        struct Segment { var ax, az, sx, sz, invL2, invL, b, bend: Double; var x0, x1, z0, z1: Int }
        var segments: [Segment] = []
        let edge = WaterRender.barSandWaterlineWidths
        let h = terrain.h
        for ch in terrain.meander.channels where ch.nodes.count >= 2 && ch.discharge.count >= ch.nodes.count {
            let nodes = ch.nodes
            let bend = MeanderState.bendStrength(ch, config: terrain.cfg,
                                                 heightAt: { bilinearGrid(h, $0.x, $0.z, n: n) })
            var wA = MeanderState.beltWidthCells(discharge: ch.discharge[0], config: terrain.cfg)
            // Dieselben Knoten wie das Band; an Haarnadeln wäre die Bogenstärke extrem.
            let keep = hairpinFreeIndices(nodes, count: renderNodeCount(nodes))
            for k in 0..<(keep.count - 1) {
                let s = keep[k], s1 = keep[k + 1]
                let wB = MeanderState.beltWidthCells(discharge: ch.discharge[s1], config: terrain.cfg)
                defer { wA = wB }
                let a = nodes[s], e = nodes[s1]
                guard a.x.isFinite, a.z.isFinite, e.x.isFinite, e.z.isFinite,
                      abs(a.x) < 1e9, abs(a.z) < 1e9, abs(e.x) < 1e9, abs(e.z) < 1e9 else { continue }
                let b = max(1e-6, 0.5 * (wA + wB))
                let r = (edge + reachWidths) * b
                let x0 = max(0, Int((min(a.x, e.x) - r).rounded(.down)))
                let x1 = min(n - 1, Int((max(a.x, e.x) + r).rounded(.up)))
                let z0 = max(0, Int((min(a.z, e.z) - r).rounded(.down)))
                let z1 = min(n - 1, Int((max(a.z, e.z) + r).rounded(.up)))
                guard x0 <= x1, z0 <= z1 else { continue }
                let sx = e.x - a.x, sz = e.z - a.z
                let l2 = max(1e-12, sx * sx + sz * sz)
                let beta = s1 < bend.count ? 0.5 * (bend[s] + bend[s1]) : 0
                segments.append(Segment(ax: a.x, az: a.z, sx: sx, sz: sz,
                                        invL2: 1 / l2, invL: 1 / l2.squareRoot(), b: b, bend: beta,
                                        x0: x0, x1: x1, z0: z0, z1: z1))
            }
        }
        guard !segments.isEmpty else { return dist }
        // Zeilenbänder → Strecken, deren Kasten sie berührt.
        let band = 8
        var buckets = [[Int32]](repeating: [], count: (n + band - 1) / band)
        for (si, sg) in segments.enumerated() {
            for bi in (sg.z0 / band)...(sg.z1 / band) { buckets[bi].append(Int32(si)) }
        }
        let shareLo = -WaterRender.barSandInnerShare, shareHi = WaterRender.barSandInnerShare
        barAge.withUnsafeBufferPointer { ab in
        dist.withUnsafeMutableBufferPointer { db in
            let pa = ab.baseAddress!, pd = db.baseAddress!
            parallelChunks(n) { jLo, jHi in
                for bi in (jLo / band)...((jHi - 1) / band) {
                    let r0 = max(jLo, bi * band), r1 = min(jHi, bi * band + band)
                    for si in buckets[bi] {
                        let sg = segments[Int(si)]
                        let zLo = max(r0, sg.z0), zHi = min(r1, sg.z1 + 1)
                        guard zLo < zHi else { continue }
                        for j in zLo..<zHi {
                            let pz = Double(j) - sg.az
                            for i in sg.x0...sg.x1 {
                                let k = j * n + i
                                guard pa[k] >= 0 else { continue }
                                let px = Double(i) - sg.ax
                                let u = max(0, min(1, (px * sg.sx + pz * sg.sz) * sg.invL2))
                                let dx = px - u * sg.sx, dz = pz - u * sg.sz
                                let beyond = (dx * dx + dz * dz).squareRoot() / sg.b - edge
                                var d = beyond
                                if beyond > 0 {
                                    // Querlage: + rechts der Laufrichtung, `(-tz, tx)`;
                                    // Gleithang, wo sie das Vorzeichen der Bogenstärke
                                    // trägt.
                                    let side = (pz * sg.sx - px * sg.sz) * sg.invL
                                    let inner = smoothstep(shareLo, shareHi, side >= 0 ? sg.bend : -sg.bend)
                                    guard inner > 1e-3 else { continue }
                                    d = beyond / inner
                                }
                                if d <= reachWidths, Float(d) < pd[k] { pd[k] = Float(d) }
                            }
                        }
                    }
                }
            }
        }}
        return dist
    }

    /// Betrag des Altersgradienten (Jahre je Zelle) über die Nachbarn, die
    /// selbst Bank sind; 0, wo keine Nachbarbank da ist.
    @inline(__always)
    private static func ageGradient(_ pa: UnsafePointer<Double>, _ i: Int, _ j: Int, _ n: Int) -> Double {
        let k = j * n + i
        @inline(__always) func axis(_ lo: Int?, _ hi: Int?) -> Double {
            let a = lo.map { pa[$0] } ?? -1, b = hi.map { pa[$0] } ?? -1
            if a >= 0 && b >= 0 { return 0.5 * (b - a) }
            if b >= 0 { return b - pa[k] }
            if a >= 0 { return pa[k] - a }
            return 0
        }
        let gx = axis(i > 0 ? k - 1 : nil, i < n - 1 ? k + 1 : nil)
        let gz = axis(j > 0 ? k - n : nil, j < n - 1 ? k + n : nil)
        return (gx * gx + gz * gz).squareRoot()
    }

    /// Ried und Vegetationsbogen der Altarme, über die Bandbreite gestempelt (Auswahl:
    /// `oxbowNodeRange`). Je Zelle zählt der JÜNGSTE Altarm; eine jüngere Bank hat den Bogen
    /// überschüttet und gewinnt.
    private static func stampOxbows(_ terrain: Terrain, n: Int, barAge: [Double],
                                    vegShift: inout [Float], reed: inout [Float]) {
        let oxbows = terrain.meander.oxbows, ages = terrain.meander.oxbowAge
        guard !oxbows.isEmpty else { return }
        let cnt = n * n
        var youngest = [Double](repeating: .infinity, count: cnt)
        let radius = WaterRender.oxbowHalfWidthCells + 0.5
        let reach = Int(radius.rounded(.up))
        for (index, loop) in oxbows.enumerated() {
            guard let nodeRange = oxbowNodeRange(count: loop.count) else { continue }
            let age = index < ages.count ? ages[index] : 0
            guard age.isFinite, age >= 0 else { continue }
            for nodeIndex in nodeRange {
                let node = loop[nodeIndex]
                guard node.x.isFinite, node.z.isFinite, abs(node.x) < 1e9, abs(node.z) < 1e9 else { continue }
                let ci = Int(node.x.rounded()), cj = Int(node.z.rounded())
                // Ein Knoten weit jenseits des Gitters stempelt nichts; Untergrenze über
                // Obergrenze wäre ein Abbruch.
                let jLo = max(0, cj - reach), jHi = min(n - 1, max(0, cj + reach))
                let iLo = max(0, ci - reach), iHi = min(n - 1, max(0, ci + reach))
                guard jLo <= jHi, iLo <= iHi else { continue }
                for j in jLo...jHi {
                    for i in iLo...iHi {
                        let dx = Double(i) - node.x, dz = Double(j) - node.z
                        if dx * dx + dz * dz > radius * radius { continue }
                        let k = j * n + i
                        if age < youngest[k] { youngest[k] = age }
                    }
                }
            }
        }
        let maxAge = terrain.cfg.oxbowMaxAge
        let hasBars = barAge.count == cnt
        for k in 0..<cnt where youngest[k].isFinite {
            if hasBars, barAge[k] >= 0, barAge[k] < youngest[k] { continue }
            let stage = WaterRender.oxbowStages(age: youngest[k], maxAge: maxAge)
            reed[k] = max(reed[k], Float(stage.reed))
            vegShift[k] += Float(stage.reed * WaterRender.oxbowReedVeg
                                 + stage.arc * WaterRender.oxbowArcVeg)
        }
    }
}
