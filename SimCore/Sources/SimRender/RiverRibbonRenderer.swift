import Foundation
import SimCore

/// Fluss-Bänder: glatte Läufe entlang der Mäander-Zentrumslinien, samt Mündungen, Delta-Armen
/// und Altarmen, und welche Zellen sie wie stark decken. Wasserfeld, Schutz- und Waldmaske
/// lesen die Deckung.
///
/// Raster bleiben (`WaterFieldRenderer`; Messung: `docs/geometry-water-measurements.md` § D)
/// die Zubringer unter der Mäander-Schwelle, denn sie haben keine Zentrumslinie, dazu Seen
/// und Meer, deren Kontur aus der Wassersäule kommt, und der Nass-Saum.
///
/// Breiten, Taper und Altarm-Filter stehen gemeinsam mit dem Raster-Pfad in `WaterRender`:
/// Das Wasserfeld nimmt genau die Zellen zurück, die die Bänder decken. Driften die Filter,
/// entsteht doppeltes Wasser oder ein Loch.
struct RiverBands: Equatable {
    /// Je Kanal-Index: hat der Build tatsächlich ein Band emittiert?
    var bandChannelFlags: [Bool] = []
    /// Je Rasterzelle die vom gebauten Band gemalte Deckkraft.
    var bandCoverage: [Double] = []
    /// Je Rasterzelle der Kanal-Index des Fluss-Bands, das dort am stärksten
    /// deckt (−1 = keins, Delta, Altarm oder versiegender Arm). Das Wasserfeld
    /// unterscheidet damit die Abkürzung über die Bank (zurück zum SELBEN
    /// Band) vom Abzweig (`WaterRender.departureMaxCells`).
    var bandOwner: [Int32] = []
    /// Die Bänder, aus denen die Deckung entstand: Messfühler der Wächter.
    var strips: [Strip] = []

    struct Strip: Equatable {
        enum Kind { case river, delta, oxbow }
        /// Stützpunkt in GITTER-Koordinaten mit gemalter Halbbreite (Zellen)
        /// und Deckkraft.
        struct Point: Equatable {
            var x: Double
            var z: Double
            var halfWidth: Double
            var alpha: Double
            /// Strahler-Rang 0…1, mit dem der Lauf das Band-Gate passiert hat.
            var rank = 0.0
        }
        var kind: Kind
        /// Kanal-Index (−1 = Delta-Arm, Altarm oder versiegender Arm).
        var channel: Int32
        var points: [Point]
    }
}

final class RiverRibbonRenderer {

    /// Zentrumslinien-Stand beim letzten Bau: Knotenzahlen und Positionen, flach (der Abfluss
    /// ändert sich nur zusammen mit ihnen). `nil` = kein Vergleichspunkt und bewusst nicht
    /// `[]`: Auf `[]` flacht auch eine Welt ohne Zentrumslinien ab, der Neubau nach einem
    /// Weltwechsel bliebe dann aus.
    private var riverSnapshot: [Double]?
    /// Letztes Bau-Ergebnis.
    private(set) var bands = RiverBands()
    /// Je Kanal: Hat der letzte Bau für ihn ein Fluss-Band emittiert? Nur unter echten
    /// Bändern stempelt `WaterFieldRenderer` den Saum und deckelt das D8-Raster; die
    /// verworfenen Kanäle malt das Raster ganz, sonst stünde dort Saum ohne Wasser. Gelesen
    /// wird das Bau-Ergebnis, keine zweite Gate-Formel, die wegdriften könnte.
    var bandChannelFlags: [Bool] { bands.bandChannelFlags }

    // MARK: Einwachsen und Versiegen (#174)

    /// Deckung des letzten Baus NUR durch ausgewachsene Bänder (Wachstum 1).
    /// Ein frisch eingesetzter Knoten, der in diesem Feld liegt, war schon
    /// Wasser und gilt als ausgewachsen (s. `WaterRender.ribbonGrowYears`).
    private var matureCoverage: [Double] = []
    private var previousMatureCoverage: [Double] = []
    /// Gesamte Band-Deckung des vorigen Baus (vor dem Zurücksetzen gemerkt).
    private var previousCoverage: [Double] = []
    /// Je Zelle das Sim-Jahr der Kopplung, nach der hier ein Band-Stück erstmals sichtbar
    /// wurde (−∞ = keins). Auch ÜBERNOMMENE Strecken werden bei einer Kopplung sichtbar
    /// (Rang, Kohärenz und Verdeckung hängen am ganzen Lauf) und wachsen ein; das Feld trägt
    /// den Zustand durch die folgenden Bauten.
    private var youngYear: [Double] = []
    /// Kanal, dessen Band `stampCoverage` gerade stempelt (−1 = keins), und
    /// der Arbeitspuffer für `RiverBands.bandOwner`.
    private var stampOwner: Int32 = -1
    private var owners: [Int32] = []
    /// Die Fluss-Bänder des letzten Baus (Stützpunkte vor der Verdeckung), aus
    /// denen eine Kopplung die versiegenden Arme nimmt.
    private var lastRiverBands: [[RibbonSample]] = []
    /// Versiegende Arme: Band-Stand vor einer Kopplung und deren Sim-Jahr.
    private var ghosts: [(bands: [[RibbonSample]], year: Double)] = []
    /// Sim-Jahr des letzten Baus; eine Kopplung dazwischen erkennt der Bau an
    /// einem jüngeren `RiverChannel.born`.
    private var lastBuildYear: Double?
    /// Wächst noch ein Band ein oder versiegt eines? Dann baut `RenderState`
    /// auch ohne Knoten-Bewegung neu, sonst blieben die Übergänge stehen.
    private(set) var inTransition = false
    /// Zahl der versiegenden Band-Stände (Diagnose und Wächter).
    var ghostCount: Int { ghosts.count }

    /// Beendet laufende Übergänge (Pinsel, Laden, Neugenerieren): der nächste
    /// Bau zeigt den Stand ohne versiegende Arme. `otherWorld` verwirft auch
    /// die ausgewachsene Deckung, die zu einer anderen Welt gehört.
    func endTransitions(otherWorld: Bool) {
        ghosts = []
        lastRiverBands = []
        lastBuildYear = nil
        inTransition = false
        youngYear = []
        if otherWorld {
            matureCoverage = []
            previousMatureCoverage = []
            previousCoverage = []
        }
    }

    /// Je Zelle die Deckkraft, mit der die gebauten Bänder sie wirklich decken. Das Raster
    /// nimmt sein Wasser genau so weit zurück. Ein Ja/Nein je Zelle reicht nicht:
    /// Enden-Taper, Abfluss-Rampe, Kohärenz und Kaskaden ziehen die Deckkraft bis auf 0, und
    /// dort riss der Lauf ab, weil weder Band noch Raster malte.
    var bandCoverage: [Double] { bands.bandCoverage }
    /// Je Zelle die Deckkraft der Bänder, deren WASSERKÖRPER sie deckt: bis zur äußersten
    /// Lage der verrauschten Wasserlinie (`WaterRender.ribbonWaterlineReach`), mindestens die
    /// Zelle der Zentrumslinie. Ein Band mit Deckkraft p zeigt nur den Anteil
    /// `WaterRender.ribbonVisibleWidth(p)` seiner Breite; `bandCoverage` meldet dagegen die
    /// volle Breite plus eine halbe Zelle. Das Kronendach endet (mit
    /// `CanopyRender.waterSeamCells` Saum) an dieser Deckung (Wächter
    /// `CanopyTests.testNoForestOverRiversLakesOrBands`).
    private(set) var bandVisibleCoverage: [Double] = []
    /// Fluss-Band je Zelle des letzten Baus (s. `RiverBands.bandOwner`).
    var bandOwner: [Int32] { bands.bandOwner }

    /// Stützpunkt eines Wasser-Bands in GITTER-Koordinaten, für Fluss, Delta-Arm und Altarm.
    private struct RibbonSample {
        var x: Double
        var z: Double
        /// Halbbreite in Zellen.
        var halfWidth: Double
        var alpha: Double
        /// Wasserspiegel (Sim-Höhe), auf dem das Band aufliegt; `nil` = das Band
        /// folgt dem Gelände.
        var surface: Double?
        /// Ausbildung des Arms (0 frisch eingesetzt … 1 ausgewachsen,
        /// `WaterRender.ribbonGrowth`). Nur ausgewachsene Stücke tragen in
        /// `matureCoverage` ein.
        var growth = 1.0
        /// Strahler-Rang 0…1 eines Laufs; Delta-Arme und Altarme haben keinen.
        var rank = 0.0
    }

    // MARK: Dirty-Vertrag

    private func flattenedChannelPositions(_ terrain: Terrain) -> [Double] {
        let totalCount = terrain.meander.channels.reduce(0) { $0 + 1 + $1.nodes.count * 2 }
        var flat: [Double] = []
        flat.reserveCapacity(totalCount)
        for ch in terrain.meander.channels {
            flat.append(Double(ch.nodes.count))
            for nd in ch.nodes { flat.append(nd.x); flat.append(nd.z) }
        }
        return flat
    }

    /// Größte Knoten-Verschiebung (Zellen) seit `markBuilt`. „Riesig" (`rebuildSentinel`) vor
    /// dem ersten Bau, bei Struktur-Änderung (Cutoff, Resample, Laden) und bei
    /// nicht-endlicher Differenz, die `max(maxD, NaN)` sonst verschluckte. Während die Sim
    /// läuft, meldet sie fast jeden Schritt eine Änderung (`Terrain.meanderBeltStep`
    /// resampelt); der Vergleich spart im Stillstand.
    func maxDelta(_ terrain: Terrain) -> Double {
        guard let snapshot = riverSnapshot else { return Self.rebuildSentinel }
        var idx = 0
        var maxD = 0.0
        for ch in terrain.meander.channels {
            let count = ch.nodes.count
            guard idx < snapshot.count else { return Self.rebuildSentinel }
            if snapshot[idx] != Double(count) { return Self.rebuildSentinel }
            idx += 1
            guard idx + count * 2 <= snapshot.count else { return Self.rebuildSentinel }
            for nd in ch.nodes {
                let dx = abs(nd.x - snapshot[idx])
                let dz = abs(nd.z - snapshot[idx + 1])
                guard dx.isFinite && dz.isFinite else { return Self.rebuildSentinel }
                maxD = max(maxD, max(dx, dz))
                idx += 2
            }
        }
        guard idx == snapshot.count else { return Self.rebuildSentinel }
        return maxD
    }

    /// „Riesiges" `maxDelta`: weit über `RenderState.ribbonRebuildDelta`.
    static let rebuildSentinel = 1e9

    /// Setzt den Rebuild-Vergleichspunkt auf die aktuellen Zentrumslinien.
    func markBuilt(_ terrain: Terrain) { riverSnapshot = flattenedChannelPositions(terrain) }

    /// Verwirft den Vergleichspunkt (geladene Welt) → `maxDelta` meldet „riesig"
    /// und der nächste Frame baut die Bänder neu.
    func invalidateSnapshot() { riverSnapshot = nil }

    // MARK: Bau

    /// Baut die Bänder aus den Mäander-Zentrumslinien: Catmull-Rom-geglättet,
    /// Breite ∝ √Abfluss, Deckkraft = Abfluss-Rampe × Kanal-Kohärenz × Taper.
    @discardableResult
    func build(_ terrain: Terrain) -> RiverBands {
        bands.strips.removeAll(keepingCapacity: true)
        let n = terrain.cfg.n
        bands.bandChannelFlags = [Bool](repeating: false,
                                       count: terrain.meander.channels.count)
        let cnt = n * n
        // Gitter und Feldlängen sichern `Terrain.init` und `WorldSnapshot.decode` zu; die
        // `assert`s hier und unten prüfen das nur im Debug-Build. Kein `precondition`:
        // `testWaterFieldRendererHandlesEmptyTerrain` fährt ein leeres Terrain (n = 0) durch
        // den ganzen Frame.
        assert((cnt == 0 || terrain.cfg.gridViolation == nil) && terrain.h.count == cnt
               && terrain.waterLevel.count == cnt && terrain.streamMap.count == cnt)
        // Die Deckung des vorigen Baus bleibt für die Übergänge stehen.
        swap(&previousCoverage, &bands.bandCoverage)
        // Kanal je Zelle: eigener Puffer während des Baus (`stampCoverage`
        // schreibt ihn neben `bands.bandCoverage`), am Ende dorthin getauscht.
        swap(&owners, &bands.bandOwner)
        refill(&owners, with: -1, count: cnt)
        stampOwner = -1
        refill(&bandVisibleCoverage, with: 0, count: cnt)
        refill(&bands.bandCoverage, with: 0, count: cnt)
        let cs = terrain.cfg.cellSize
        // Übergänge (Einwachsen/Versiegen): ausgewachsene Deckung des vorigen
        // Baus merken; eine Kopplung seit dem letzten Bau (jüngerer Knoten)
        // legt dessen Fluss-Bänder als versiegende Arme ab.
        let year = terrain.years
        swap(&previousMatureCoverage, &matureCoverage)
        refill(&matureCoverage, with: 0, count: cnt)
        var coupled = -Double.infinity
        if let since = lastBuildYear, year >= since {
            for ch in terrain.meander.channels {
                for b in ch.born where b.isFinite && b >= since { coupled = max(coupled, b) }
            }
            if coupled.isFinite, !lastRiverBands.isEmpty {
                ghosts.append((bands: lastRiverBands, year: coupled))
            }
        } else if lastBuildYear != nil {
            ghosts = []      // Uhr lief rückwärts: keine fremden Übergänge
        }
        lastRiverBands = []
        lastBuildYear = year
        // Nach einer Kopplung (und nur dann) wächst ein, was der vorige Bau
        // nicht zeigte; sonst wäre jede vorlaufende Kante eines wandernden
        // Bogens „neu".
        let couplingBuild = coupled.isFinite && previousCoverage.count == cnt
        if youngYear.count != cnt { youngYear = [Double](repeating: -.infinity, count: cnt) }
        var growing = false
        let creek = terrain.cfg.renderMinCells
        let smap = terrain.streamMap
        // Strahler-Rang (D8-Netz ab Mäander-Schwelle): Hohe Ordnungen bleiben auch dort
        // sichtbar, wo die Abfluss-Rampe allein sie ausblenden würde. Je Bau frisch, weil
        // `computeFlow` Empfänger und Netzmaske auch ohne neuen Knoten ändert.
        let orders = terrain.strahlerOrders(minCells: terrain.cfg.meanderMinCells)
        assert(orders.count == cnt)
        // D8 und Zentrumslinie liegen nicht zellgenau übereinander: Ohne diesen Saum von
        // einer Zelle blendete ein Band beim Überqueren EINER Zellgrenze zwischen Ordnung 2
        // und 3 komplett ein oder aus.
        func orderNear(_ k: Int) -> Double {
            let i = k % n, j = k / n
            var highest: Int32 = 0
            for oj in max(0, j - 1)...min(n - 1, j + 1) {
                for oi in max(0, i - 1)...min(n - 1, i + 1) { highest = max(highest, orders[oj * n + oi]) }
            }
            return Double(highest)
        }

        let subdivisions = 3 // Samples je Knoten-Segment (Knotenabstand ~1.5 Zellen)
        // Große Läufe ZUERST: jedes Band blendet dort aus, wo ein früheres
        // schon deckt (`emitRibbon`). In Abfluss-Reihenfolge endet so der
        // Zubringer am Hauptlauf statt umgekehrt, und Stummel-Kanäle auf
        // demselben Bett verschwinden unter dem Lauf, den sie doppeln.
        // Gleichstand nach Index: der Bau bleibt deterministisch.
        let channels = terrain.meander.channels
        let peak = channels.map { $0.discharge.max() ?? 0 }
        let order = channels.indices.sorted {
            peak[$0] != peak[$1] ? peak[$0] > peak[$1] : $0 < $1
        }
        // Mündungen, an denen schon ein Delta-Fächer steht (s. unten).
        var fanMouths: [(x: Double, z: Double)] = []
        for chIndex in order {
            let ch = channels[chIndex]
            let nodes = ch.nodes
            // Ohne das lange Endsegment zum Anschluss im Hauptlauf: Dort faltete sich das
            // Band über sich selbst.
            let mTrim = renderNodeCount(nodes)
            if mTrim < 2 { continue }
            assert(ch.discharge.count == nodes.count
                   && (ch.born.isEmpty || ch.born.count == nodes.count))
            // Ohne Haarnadeln: Die Sim lässt Knoten stehen, an denen die Linie fast auf sich
            // selbst zurückläuft, das Band läge dort in drei Lagen übereinander.
            let keep = hairpinFreeIndices(nodes, count: mTrim)
            let rNodes = keep.map { nodes[$0] }, rQ = keep.map { ch.discharge[$0] }
            let rBorn = keep.map { ch.bornAt($0) }
            let m = keep.count
            if m < 2 { continue }
            // Catmull-Rom-Subdivision der Zentrumslinie; Abfluss linear je Segment.
            var px: [Double] = [], pz: [Double] = [], pq: [Double] = []
            var pBorn: [Double] = []
            px.reserveCapacity(m * subdivisions)
            pz.reserveCapacity(m * subdivisions)
            pq.reserveCapacity(m * subdivisions)
            for i in 0..<(m - 1) {
                let p0 = rNodes[max(i - 1, 0)], p1 = rNodes[i]
                let p2 = rNodes[i + 1], p3 = rNodes[min(i + 2, m - 1)]
                for s in 0..<subdivisions {
                    let t = Double(s) / Double(subdivisions)
                    let t2 = t * t, t3 = t2 * t
                    px.append(0.5 * (2 * p1.x + (p2.x - p0.x) * t
                        + (2 * p0.x - 5 * p1.x + 4 * p2.x - p3.x) * t2
                        + (3 * p1.x - p0.x - 3 * p2.x + p3.x) * t3))
                    pz.append(0.5 * (2 * p1.z + (p2.z - p0.z) * t
                        + (2 * p0.z - 5 * p1.z + 4 * p2.z - p3.z) * t2
                        + (3 * p1.z - p0.z - 3 * p2.z + p3.z) * t3))
                    pq.append(rQ[i] + (rQ[i + 1] - rQ[i]) * t)
                    // Geburtsjahr wie `MeanderState.resample`: linear, neben −∞
                    // das des näheren Knotens.
                    let b0 = rBorn[i], b1 = rBorn[i + 1]
                    pBorn.append(b0.isFinite && b1.isFinite ? b0 + (b1 - b0) * t : (t < 0.5 ? b0 : b1))
                }
            }
            px.append(rNodes[m - 1].x); pz.append(rNodes[m - 1].z); pq.append(rQ[m - 1])
            pBorn.append(rBorn[m - 1])
            let cnt = px.count
            // Deckkraft: Abfluss-Rampe je Sample (fein auslaufen statt harter
            // renderMinCells-Kante) × Stream-Map-Kohärenz des ganzen Kanals
            // (verwaiste/verknäulte Linien als Einheit ausblenden) × Strahler-Boden.
            var alpha = [Double](repeating: 0, count: cnt)
            var rank = [Double](repeating: 0, count: cnt)
            var supportSum = 0.0, supportWeight = 0.0
            for a in 0..<cnt {
                let ord = orderNear(nearestCell(px[a], pz[a], n: n))
                rank[a] = clamp01(ord / WaterRender.ribbonRankDivisor)
                // Bilinear: Nearest-Cell erzeugt bei Zellwechseln einzelne Alpha-Spitzen.
                let stream = bilinearGrid(smap, px[a], pz[a], n: n)
                // Dasselbe Fenster wie der Korridor-Stempel im Wasserfeld.
                let mM = WaterRender.corridorMask(streamMap: stream)
                let ramp = smoothstep(0, creek, pq[a])
                var aQ = ramp
                if ord >= 3 { aQ = max(aQ, 0.5) }
                alpha[a] = aQ
                // Die Stream-Map entscheidet je KANAL: Als lokales Alpha ergäben ihre
                // Raster-Spitzen isolierte Dreiecksfächer.
                let weight = max(ramp, 0.05)
                supportSum += mM * weight
                supportWeight += weight
            }
            // KASKADEN-Übergabe (`WaterRender.cascadeWeight`): An Steilstrecken blendet das
            // Band aus, dort malt das Raster. Erst die lokale Neigung (±2 Samples, rund 1
            // Zelle), dann das Maximum über ±4 Samples: Stufenbecken sind selbst eben,
            // gehören aber zur Kaskade. VOR der Glättung, damit der Übergang weich ausläuft.
            let hgrid = terrain.h
            let slopeWindow = 2
            var cascade = [Double](repeating: 0, count: cnt)
            for a in 0..<cnt {
                let a0 = max(0, a - slopeWindow), a1 = min(cnt - 1, a + slopeWindow)
                let dxs = (px[a1] - px[a0]) * cs, dzs = (pz[a1] - pz[a0]) * cs
                let run = (dxs * dxs + dzs * dzs).squareRoot()
                if run < 1e-9 { continue }
                let drop = bilinearGrid(hgrid, px[a0], pz[a0], n: n)
                         - bilinearGrid(hgrid, px[a1], pz[a1], n: n)
                cascade[a] = WaterRender.cascadeWeight(slope: drop / run)
            }
            let cascadeReach = 4
            for a in 0..<cnt {
                var w = 0.0
                for b in max(0, a - cascadeReach)...min(cnt - 1, a + cascadeReach) {
                    w = max(w, cascade[b])
                }
                alpha[a] *= 1 - w
            }
            let supportMean = supportSum / max(supportWeight, 1e-9)
            let channelOpacity = smoothstep(0, 1, (supportMean - WaterRender.ribbonSupportLo)
                                                  / WaterRender.ribbonSupportSpan)
            // Abfluss-Vertrauen: Ein großer Lauf bleibt sichtbar, auch wenn die Stream-Map
            // ihn nicht trackt. Je Stützpunkt, damit sein feiner Oberlauf weiter an der
            // Stütze hängt. Den Strahler-Rang (unten) braucht auch er.
            for a in 0..<cnt {
                alpha[a] *= max(channelOpacity,
                                WaterRender.ribbonTrust(dischargeCells: pq[a], referenceCells: creek))
            }
            // Einwachsen (`WaterRender.ribbonGrowYears`): Ein von der Kopplung eingesetzter
            // Arm beginnt unsichtbar und bildet sich über Sim-Jahre aus; wo der vorige Bau
            // schon ein ausgewachsenes Band hatte, war schon Fluss. Auf die Deckkraft wirkt
            // es erst NACH der Längs-Glättung, sonst zöge ein junger Stützpunkt ausgewachsene
            // Nachbarn mit herunter. Die Naht glätten danach `limitAlphaSteps` und der
            // Breiten-Begrenzer.
            var growth = [Double](repeating: 1, count: cnt)
            let mature = previousMatureCoverage.count == n * n ? previousMatureCoverage : []
            // Roh-Zeiger: `youngYear` ist ein Klassen-Property, je Zelle
            // gelesen und im Kopplungsbau flächig gestempelt.
            youngYear.withUnsafeMutableBufferPointer { yb in
                let py = yb.baseAddress!
                for a in 0..<cnt {
                    var g = 1.0
                    if pBorn[a].isFinite {
                        g = WaterRender.ribbonGrowth(ageYears: year - pBorn[a])
                        if g < 1, !mature.isEmpty, bilinearGrid(mature, px[a], pz[a], n: n) >= 0.5 { g = 1 }
                    }
                    let cell = nearestCell(px[a], pz[a], n: n), ci = cell % n, cj = cell / n
                    if couplingBuild, g >= 1,
                       bilinearGrid(previousCoverage, px[a], pz[a], n: n) < WaterRender.ribbonGrowVisibleCoverage {
                        // Übernommen, aber bisher unsichtbar: wächst ab der Kopplung ein.
                        g = WaterRender.ribbonGrowth(ageYears: year - coupled)
                        let r = Int((ribbonHalfWidthCells(pq[a], cfg: terrain.cfg) + 1).rounded(.up))
                        for jj in max(0, cj - r)...min(n - 1, cj + r) {
                            for ii in max(0, ci - r)...min(n - 1, ci + r) where py[jj * n + ii] < coupled {
                                py[jj * n + ii] = coupled
                            }
                        }
                    } else if g >= 1, py[cell].isFinite {
                        g = WaterRender.ribbonGrowth(ageYears: year - py[cell])
                    }
                    growth[a] = g
                }
            }

            // Sprünge an Netz-Kreuzungen längs glätten, symmetrisch und ohne zeitliche
            // Verzögerung.
            alpha = RiverRibbonRenderer.boxMean(alpha, radius: 6) // Samples à ~0.5 Zellen → ±3 Zellen
            for a in 0..<cnt where growth[a] < 1 { alpha[a] *= growth[a] }
            // Unsichtbare Schwänze (Deckkraft ≈ 0) nicht emittieren; 2 Samples
            // Vorlauf bleiben für den weichen Einstieg.
            guard var lo = alpha.firstIndex(where: { $0 > WaterRender.ribbonMinimumAlpha }),
                  var hi = alpha.lastIndex(where: { $0 > WaterRender.ribbonMinimumAlpha })
            else { continue }
            lo = max(0, lo - 2)
            if hi - lo < 2 { continue }
            // Nur Zentrumslinien, die Strahler 3 erreichen (`ribbonMinimumRank`); der feine
            // Oberlauf desselben Bands bleibt. Der abgeschnittene Anschluss im Hauptlauf
            // zählt mit, bei vielen Zubringern trägt er den Rang.
            var junctionRank = 0.0
            for k in mTrim..<nodes.count where nodes[k].x.isFinite && nodes[k].z.isFinite {
                junctionRank = max(junctionRank, clamp01(orderNear(nearestCell(nodes[k].x, nodes[k].z, n: n))
                                                         / WaterRender.ribbonRankDivisor))
            }
            // Er hebt aber nur Läufe, die selbst schon Strahler 2 erreichen
            // (`ribbonJunctionOwnRank`): Kleinstarme kämen sonst als Fäden über die Schwelle.
            let ownRank = rank[lo...hi].max() ?? 0
            if ownRank < WaterRender.ribbonMinimumRank,
               junctionRank < WaterRender.ribbonMinimumRank || ownRank < WaterRender.ribbonJunctionOwnRank { continue }
            // Das Laufende liegt im Anschluss, dort gilt dessen Rang, eingeblendet über die
            // letzten Stützpunkte. Davon hängt ab, ob ein an der Wasserlinie gekürztes Band
            // seinen Anschluss behält (s. MÜNDUNG).
            let ramp = WaterRender.ribbonJunctionRankRampSamples
            for a in max(lo, hi - ramp)...hi {
                let t = Double(a - (hi - ramp)) / Double(ramp)
                rank[a] = max(rank[a], rank[a] + (junctionRank - rank[a]) * t * t * (3 - 2 * t))
            }
            // Der Rang fällt stromab nie: Die Strahler-Ordnung wächst nur an Zusammenflüssen.
            // Driftet die Zentrumslinie mehr als eine Zelle vom D8-Netz weg, fiele sonst ein
            // einzelner Stützpunkt auf Rang 0. Die Stützpunkte laufen von der Quelle zur
            // Mündung.
            for a in 1..<cnt { rank[a] = max(rank[a], rank[a - 1]) }
            // Ab hier wird das Band sicher emittiert.
            bands.bandChannelFlags[chIndex] = true

            // Bogenlängen (Welt) für die Taper.
            var arc = [Double](repeating: 0, count: cnt)
            for a in (lo + 1)...hi {
                let dx = (px[a] - px[a - 1]) * cs, dz = (pz[a] - pz[a - 1]) * cs
                arc[a] = arc[a - 1] + (dx * dx + dz * dz).squareRoot()
            }

            // Stützpunkte des Laufs (Quellen-Taper über ~4 Zellen, bei einem
            // breit beginnenden Lauf über `ribbonLandTaperHalfWidths`
            // Halbbreiten). Wo die Zentrumslinie unter Wasser liegt —
            // geflutete Senke, Seemündung — blendet das Band mit der Wassersäule
            // aus (`lakeHandoverFade`).
            var samples: [RibbonSample] = []
            samples.reserveCapacity(hi - lo + 1 + WaterRender.mouthSearchCells)
            let sourceTaperCells = max(WaterRender.ribbonSourceTaperCells,
                                       WaterRender.ribbonLandTaperHalfWidths
                                       * ribbonHalfWidthCells(pq[lo], cfg: terrain.cfg))
            for a in lo...hi {
                let taper = clamp01(arc[a] / (sourceTaperCells * cs))
                let grow = WaterRender.ribbonGrowWidth(growth[a])
                samples.append(RibbonSample(x: px[a], z: pz[a],
                                            halfWidth: ribbonHalfWidthCells(pq[a], cfg: terrain.cfg) * taper * grow,
                                            alpha: alpha[a] * taper,
                                            surface: nil, growth: growth[a], rank: rank[a]))
            }

            // MÜNDUNG: Endete das Band auf der zell-gerundeten Zentrumslinie, bliebe zur
            // Uferkontur ein Spalt. Es folgt deshalb dem D8-Empfänger bis IN die Wasserfläche
            // und blendet dort aus: im Meer über `mouthOverlapCells`, im See nach der Tiefe
            // (`lakeHandoverFade`).
            //
            // Läuft die Zentrumslinie selbst ins MEER, endet sie hier am letzten Stützpunkt
            // an Land: Im Meer krümmt sie sich oft, und der Krümmungs-Deckel verengte die
            // Mündung. Von dort läuft sie geradeaus weiter (`mouthPath`).
            if let wet = (lo...hi).first(where: { a in
                terrain.h[nearestCell(px[a], pz[a], n: n)] <= terrain.cfg.sea
            }), wet - 1 > lo + 2, wet <= hi,
               // Der Strahler-Anschluss (s. oben) muss auch auf dem gekürzten
               // Band liegen, sonst stünde ein Band ohne ihn.
               rank[lo...(wet - 1)].contains(where: { $0 >= WaterRender.ribbonMinimumRank }) {
                let cut = hi - (wet - 1)
                samples.removeLast(cut)
                hi = wet - 1
            }
            let tail = max(lo, hi - 2)
            let mouth = mouthPath(terrain, fromX: px[hi], fromZ: pz[hi],
                                  dirX: px[hi] - px[tail], dirZ: pz[hi] - pz[tail])
            let join = mouth.isEmpty ? bandJoinPath(fromX: px[hi], fromZ: pz[hi], terrain: terrain) : nil
            if let join {
                // MÜNDUNG IN EINEN GRÖSSEREN FLUSS: Dessen Band liegt bis zu einem Spielraum
                // neben der D8-Zelle, der Zubringer liefe sonst als Keil VOR dem Hauptlauf
                // aus. Er folgt dem D8-Empfänger in voller Breite bis in das Band
                // (`WaterRender.ribbonJoinSearchCells`); die Verdeckung in `emitRibbon`
                // blendet den Teil darunter aus.
                if let last = samples.last {
                    var prevX = px[hi], prevZ = pz[hi]
                    for point in join {
                        for mid in [false, true] {
                            var s2 = last
                            s2.x = mid ? point.x : (prevX + point.x) * 0.5
                            s2.z = mid ? point.z : (prevZ + point.z) * 0.5
                            s2.surface = nil
                            samples.append(s2)
                        }
                        prevX = point.x; prevZ = point.z
                    }
                }
            } else if mouth.isEmpty {
                // Kein Wasser in Reichweite: Der Lauf versickert oder endet vor einer
                // Steilstrecke, die das Raster weitermalt. Dort läuft das Band spitz aus, je
                // breiter, desto länger.
                let tailTaperCells = max(WaterRender.ribbonTailTaperCells,
                                         WaterRender.ribbonLandTaperHalfWidths
                                         * ribbonHalfWidthCells(pq[hi], cfg: terrain.cfg))
                for a in samples.indices {
                    let t = clamp01((arc[hi] - arc[lo + a]) / (tailTaperCells * cs))
                    samples[a].halfWidth *= t
                    samples[a].alpha *= t
                }
            } else {
                // Deckkraft-Halt (`WaterRender.mouthAlphaHoldCells`): auf den
                // letzten Zellen vor dem Wasser fällt die Deckkraft stromab
                // nicht mehr, und die Mündungs-Kette übernimmt den Endwert.
                if let last = samples.indices.last {
                    var first = last
                    while first > 0, arc[hi] - arc[lo + first - 1] <= WaterRender.mouthAlphaHoldCells * cs {
                        first -= 1
                    }
                    if first < last {
                        for a in (first + 1)...last { samples[a].alpha = max(samples[a].alpha, samples[a - 1].alpha) }
                    }
                }
                let mouthWidth = ribbonHalfWidthCells(pq[hi], cfg: terrain.cfg)
                    * WaterRender.ribbonGrowWidth(growth[hi])
                let mouthAlpha = max(alpha[hi], samples.last?.alpha ?? 0)
                // Die D8-Kette schreitet in ganzen Zellen. Ein Mittelpunkt je Glied halbiert
                // die Schrittweite auf die der regulären Samples, sonst fiele der Enden-Taper
                // in Stufen von ~0,5 (Glattheits-Vertrag: höchstens 0,40 je Segment,
                // `testProductionWorldRibbonsHoldGeometryAndHandover`).
                var prevX = px[hi], prevZ = pz[hi]
                for point in mouth {
                    samples.append(RibbonSample(x: (prevX + point.x) * 0.5,
                                                z: (prevZ + point.z) * 0.5,
                                                halfWidth: mouthWidth,
                                                alpha: mouthAlpha,
                                                surface: nil, growth: growth[hi], rank: rank[hi]))
                    samples.append(RibbonSample(x: point.x, z: point.z,
                                                halfWidth: mouthWidth,
                                                alpha: mouthAlpha,
                                                surface: point.surface, growth: growth[hi], rank: rank[hi]))
                    prevX = point.x
                    prevZ = point.z
                }
                // Die Linie endet oft eine Zelle neben dem D8-Lauf, die Kette setzt dann
                // unter 30–80° an, und am Knick verengte der Krümmungs-Deckel die Mündung zur
                // Spitze. Deshalb die letzten Laufknoten und die Kette glätten, beide Enden
                // fest: mindestens drei Durchgänge, und weiter, solange der Deckel die
                // Halbbreite unter die Hälfte drücken würde. Biegt die Kette rechtwinklig ins
                // Meer, reichen drei nicht.
                let junction = hi - lo + 1
                let first = max(1, junction - WaterRender.mouthJunctionSmoothSamples)
                let last = samples.count - 2
                if last > first {
                    func pinched() -> Bool {
                        for a in first...last where samples[a].halfWidth > 0 {
                            let r = RiverRibbonRenderer.curvatureRadiusCells(samples[a - 1], samples[a], samples[a + 1])
                                * WaterRender.ribbonCurvatureWidthFactor
                            if r < 0.5 * samples[a].halfWidth { return true }
                        }
                        return false
                    }
                    var pass = 0
                    while pass < 3 || (pass < WaterRender.mouthJunctionMaxSmoothPasses && pinched()) {
                        let raw = samples
                        for a in first...last {
                            samples[a].x = 0.5 * raw[a].x + 0.25 * (raw[a - 1].x + raw[a + 1].x)
                            samples[a].z = 0.5 * raw[a].z + 0.25 * (raw[a - 1].z + raw[a + 1].z)
                        }
                        pass += 1
                    }
                }
                // Das Band läuft über die letzten 2 Zellen weich aus; im flachen Apron
                // übernehmen die Delta-Arme. Im MEER nur über das Stück unter der
                // Meeresfläche: Endet die Mündung früh, läge der Taper sonst auf dem Strand.
                var taper = WaterRender.ribbonTailTaperCells
                if let firstSea = samples.indices.first(where: { a in
                    guard a >= junction else { return false }
                    return terrain.h[nearestCell(samples[a].x, samples[a].z, n: n)] <= terrain.cfg.sea
                }) {
                    var wet = 0.0
                    for a in (firstSea + 1)..<max(firstSea + 1, samples.count) {
                        let dx = samples[a].x - samples[a - 1].x, dz = samples[a].z - samples[a - 1].z
                        wet += (dx * dx + dz * dz).squareRoot()
                    }
                    taper = min(taper, max(wet, 1e-6))
                }
                RiverRibbonRenderer.taperTail(&samples, cells: taper)
            }

            // Wasser-Übergabe in EINEM Pass über den fertigen Lauf (die
            // Meer-Regel braucht die Strecke SEIT der Uferlinie, also die
            // Reihenfolge der Stützpunkte).
            applyWaterHandover(&samples, terrain)
            fadeUphill(&samples, terrain)
            RiverRibbonRenderer.limitAlphaSteps(&samples)
            lastRiverBands.append(samples)
            if samples.contains(where: { $0.growth < 1 }) { growing = true }
            stampOwner = Int32(chIndex)
            emitRibbon(samples, terrain, kind: .river)
            stampOwner = -1

            // DELTA: Am Eintritt ins stehende Wasser fächert der Lauf über den
            // Ablagerungskörper auf. EIN Fächer je Mündung: Münden mehrere Kanäle in dieselbe
            // Zelle, lägen sonst gleiche Fächer übereinander und malten einen dunklen Block.
            if let mouthIndex = samples.firstIndex(where: { $0.surface != nil }),
               mouthIndex > 0,
               !fanMouths.contains(where: {
                   let dx = $0.x - samples[mouthIndex].x, dz = $0.z - samples[mouthIndex].z
                   return dx * dx + dz * dz < WaterRender.deltaFanSpacingCells * WaterRender.deltaFanSpacingCells
               }) {
                let entry = samples[mouthIndex], before = samples[mouthIndex - 1]
                fanMouths.append((x: entry.x, z: entry.z))
                var dx = entry.x - before.x, dz = entry.z - before.z
                let dl = (dx * dx + dz * dz).squareRoot()
                if dl > 1e-9 {
                    dx /= dl; dz /= dl
                    appendDeltaArms(terrain, mouthX: entry.x, mouthZ: entry.z, dirX: dx, dirZ: dz,
                                    halfWidth: entry.halfWidth)
                }
            }
        }

        // ALTARME.
        appendOxbowRibbons(terrain)

        // VERSIEGENDE ARME (`WaterRender.ribbonGhostYears`): Der Band-Stand vor einer
        // Kopplung blendet in Sim-Jahren aus. ZULETZT, damit die Verdeckung in `emitRibbon`
        // ihn überall ausblendet, wo heute ein Band liegt. Solange er zu sehen ist, deckelt
        // er das Raster und hält den Wald ab wie jedes Band.
        ghosts.removeAll { WaterRender.ribbonGhostFade(ageYears: year - $0.year) <= 1e-3 }
        for ghost in ghosts {
            let fade = WaterRender.ribbonGhostFade(ageYears: year - ghost.year)
            for band in ghost.bands {
                // Nur die Stücke, die kein heutiges Band verdeckt. Strenger als `emitRibbon`:
                // Auch die Böschung verdeckt hier ganz. Das ganze alte Netz auszugeben
                // kostete Bau-Zeit für fast nur unsichtbare Stücke.
                var visible = [Bool](repeating: false, count: band.count)
                for a in band.indices {
                    let occ = bilinearGrid(bands.bandCoverage, band[a].x, band[a].z, n: n)
                    let alpha = band[a].alpha * fade * (1 - smoothstep(WaterRender.ribbonOcclusionLo,
                                                                       WaterRender.ribbonOcclusionHi, occ))
                    visible[a] = alpha > WaterRender.ribbonMinimumAlpha
                }
                var a = 0
                while a < band.count {
                    guard visible[a] else { a += 1; continue }
                    var b = a
                    while b + 1 < band.count && visible[b + 1] { b += 1 }
                    // Zwei Stützpunkte Vorlauf je Seite für den weichen Einstieg.
                    let lo = max(0, a - 2), hi = min(band.count - 1, b + 2)
                    if hi - lo >= 2 {
                        var faded = Array(band[lo...hi])
                        for c in faded.indices {
                            faded[c].alpha *= fade
                            faded[c].growth = 0
                        }
                        emitRibbon(faded, terrain, kind: .river)
                    }
                    a = b + 1
                }
            }
        }
        inTransition = growing || !ghosts.isEmpty
        swap(&bands.bandOwner, &owners)
        return bands
    }

    /// Längs-Filter für Werte, die eher zu FRÜH als zu spät abfallen sollen: Minimum über
    /// ±`radius`, dann Kastenmittel. Aus hoch/tief/hoch wird eine stetige Senke statt eines
    /// Streifenmusters, eine 0 bleibt 0.
    static func erodeAndSmooth(_ values: [Double], radius: Int) -> [Double] {
        let cnt = values.count
        guard cnt > 1, radius > 0 else { return values }
        var eroded = values
        for a in 0..<cnt {
            var v = values[a]
            for b in max(0, a - radius)...min(cnt - 1, a + radius) { v = min(v, values[b]) }
            eroded[a] = v
        }
        return boxMean(eroded, radius: radius)
    }

    private static func boxMean(_ values: [Double], radius: Int) -> [Double] {
        let cnt = values.count
        var prefix = [Double](repeating: 0, count: cnt + 1)
        for a in 0..<cnt { prefix[a + 1] = prefix[a] + values[a] }
        var out = values
        for a in 0..<cnt {
            let aLo = max(0, a - radius), aHi = min(cnt, a + radius + 1)
            out[a] = (prefix[aHi] - prefix[aLo]) / Double(aHi - aLo)
        }
        return out
    }

    // MARK: Übergabe an die Raster-Wasserflächen

    /// Blendet die letzten `cells` Zellen eines Bands auf 0 aus. In BOGENLÄNGE, weil der
    /// Abstand der Stützpunkte je Bandtyp verschieden ist (Fluss ~0,5, Delta-Arm 1 Zelle).
    private static func taperTail(_ samples: inout [RibbonSample], cells: Double) {
        guard samples.count >= 2, cells > 0 else { return }
        var distance = 0.0
        for a in stride(from: samples.count - 1, through: 0, by: -1) {
            if a < samples.count - 1 {
                let dx = samples[a + 1].x - samples[a].x
                let dz = samples[a + 1].z - samples[a].z
                distance += (dx * dx + dz * dz).squareRoot()
            }
            let t = clamp01(distance / cells)
            samples[a].alpha *= t
            if t >= 1 { break }
        }
    }

    /// Deckkraft-Faktor eines Stützpunkts auf einem SEE: 1 an der Uferlinie, 0 ab der
    /// Raster-See-Schwelle. Eine Funktion der WASSERSÄULE statt einer Länge: Das Band malt
    /// genau das Flachwasser, das der See-Kanal nicht malt (`rawWet`), also bleibt weder
    /// Spalt noch doppeltes Wasser. Gilt für den ganzen Lauf, auch durch eine geflutete
    /// Senke.
    @inline(__always)
    private static func lakeHandoverFade(pond: Double) -> Double {
        1 - smoothstep(WaterRender.pondContourLo, WaterRender.deltaFrontDepth, pond)
    }

    /// Dasselbe fürs MEER, dort nach der STRECKE seit der Uferlinie: Die Meeresfläche deckt
    /// ab der ersten Zelle unter `sea` vollständig, eine Tiefen-Rampe hätte nichts zu
    /// überbrücken. Bis zur Wasserlinie bleibt das Band voll breit und deckend (Wächter
    /// `testRiverBandsReachTheSeaAtFullWidthAndOpacity`).
    @inline(__always)
    private static func seaHandoverFade(submergedCells: Double) -> Double {
        1 - smoothstep(0.0, WaterRender.mouthOverlapCells, submergedCells)
    }

    /// Legt jeden Stützpunkt unter Wasser auf dessen Spiegel und blendet ihn nach der Regel
    /// des Gewässers aus. An Land beginnt die Meeres-Strecke neu: Hinter einer Pfütze ist der
    /// Lauf wieder voll sichtbar.
    private func applyWaterHandover(_ samples: inout [RibbonSample], _ terrain: Terrain) {
        let n = terrain.cfg.n
        let h = terrain.h, wl = terrain.waterLevel
        let sea = terrain.cfg.sea
        var submergedCells = 0.0
        var fade = [Double](repeating: 1, count: samples.count)
        for a in samples.indices {
            let k = nearestCell(samples[a].x, samples[a].z, n: n)
            // BILINEAR wie beim Alpha-Pass: Nearest-Cell spränge an den Zellkanten des Ufers
            // um bis zu ~0,5 Deckkraft in einem Segment (Wächter:
            // `testProductionWorldRibbonsHoldGeometryAndHandover`). Die Blende beginnt damit
            // schon auf dem letzten trockenen Stück. `wlS > sea` hält das Meer draußen, dort
            // gilt die Strecken-Regel.
            let wlS = bilinearGrid(wl, samples[a].x, samples[a].z, n: n)
            let lakePond = wlS > sea
                ? max(wlS - bilinearGrid(h, samples[a].x, samples[a].z, n: n), 0) : 0
            guard let surface = openWaterSurface(k, h: h, wl: wl, sea: sea) else {
                submergedCells = 0
                // Über TROCKENEM Boden folgt das Band dem Gelände, auch wenn der Stützpunkt
                // einen Spiegel mitbringt: `mouthPath` liest ihn an den Zellzentren und
                // glättet die Punkte danach, ein Punkt kann also in einer trockenen
                // Nachbarzelle landen und schwebte dort.
                samples[a].surface = nil
                fade[a] = RiverRibbonRenderer.lakeHandoverFade(pond: lakePond)
                continue
            }
            if a > 0 {
                let dx = samples[a].x - samples[a - 1].x, dz = samples[a].z - samples[a - 1].z
                submergedCells += (dx * dx + dz * dz).squareRoot()
            }
            samples[a].surface = surface
            fade[a] = surface <= sea
                ? RiverRibbonRenderer.seaHandoverFade(submergedCells: submergedCells)
                : RiverRibbonRenderer.lakeHandoverFade(pond: lakePond)
        }
        // Kurze nasse Strecken eines Sees mit Land auf beiden Seiten
        // (`WaterRender.ribbonPondBridgeSamples`) gelten für die Deckkraft als Land, sonst
        // ginge sie an einem Kolk im Gerinne je Stützpunkt an und aus. Die Höhe bleibt die
        // des Spiegels: `fadeUphill` läse den Kolkgrund sonst als Senke, hinter der alles
        // bergauf läuft.
        var a = 0
        while a < samples.count {
            guard let s0 = samples[a].surface, s0 > sea else { a += 1; continue }
            var b = a
            while b + 1 < samples.count, let s1 = samples[b + 1].surface, s1 > sea { b += 1 }
            if a > 0, b + 1 < samples.count, samples[a - 1].surface == nil, samples[b + 1].surface == nil,
               b - a + 1 <= WaterRender.ribbonPondBridgeSamples {
                for c in a...b { fade[c] = 1 }
            }
            a = b + 1
        }
        // Entlang einer SEE-Uferlinie wechseln die Stützpunkte zwischen nass und trocken,
        // ungeglättet gäbe das Querstreifen. Das MEER bleibt vom Minimum-Filter ausgenommen,
        // er zöge die Blende auf den Strand zurück (Wächter
        // `testRiverBandsReachTheSeaAtFullWidthAndOpacity`).
        var lakeFade = fade
        for a in samples.indices {
            let s = samples[a].surface ?? 1.0
            if s <= sea { lakeFade[a] = 1.0 }
        }
        lakeFade = RiverRibbonRenderer.erodeAndSmooth(lakeFade, radius: WaterRender.ribbonHandoverSmoothSamples)
        for a in samples.indices {
            let s = samples[a].surface ?? 1.0
            let f = s <= sea ? fade[a] : lakeFade[a]
            samples[a].alpha *= f
        }
        // `limitAlphaSteps` läuft beim Aufrufer nach `fadeUphill` und erfasst beide Blenden.
    }

    /// Wasser fließt nicht bergauf (`WaterRender.ribbonUphillFade`): blendet
    /// jeden Stützpunkt aus, dessen Höhe über dem tiefsten Punkt stromauf
    /// liegt. Höhe = Spiegel auf Wasser, sonst das Gelände unter der Mitte.
    /// Ein stromab fallender Lauf bleibt bit-gleich (Faktor exakt 1).
    private func fadeUphill(_ samples: inout [RibbonSample], _ terrain: Terrain) {
        let n = terrain.cfg.n, h = terrain.h
        var lowest = Double.infinity
        for a in samples.indices {
            let y = samples[a].surface ?? bilinearGrid(h, samples[a].x, samples[a].z, n: n)
            if y > lowest { samples[a].alpha *= WaterRender.ribbonUphillFade(rise: y - lowest) }
            lowest = min(lowest, y)
        }
    }

    /// Deckelt den Deckkraft-Sprung je Segment auf `WaterRender.ribbonMaxAlphaStep`, vorwärts
    /// und rückwärts je einmal, danach gilt der Deckel überall. Er SENKT nur ab: Das Band
    /// blendet vor einer tiefen Pfütze etwas früher aus, eine zweite Wasserfläche entsteht
    /// nie.
    private static func limitAlphaSteps(_ samples: inout [RibbonSample]) {
        guard samples.count >= 2 else { return }
        let step = WaterRender.ribbonMaxAlphaStep
        for a in 1..<samples.count {
            samples[a].alpha = min(samples[a].alpha, samples[a - 1].alpha + step)
        }
        for a in stride(from: samples.count - 2, through: 0, by: -1) {
            samples[a].alpha = min(samples[a].alpha, samples[a + 1].alpha + step)
        }
    }

    // MARK: Band-Emission

    /// Weg vom Ende eines Laufs ohne Mündung ins Band eines früher gebauten
    /// (größeren) Laufs: D8-Zellen bis zur ersten, die dieses Band zu
    /// `WaterRender.ribbonJoinCoverage` deckt, und noch
    /// `WaterRender.ribbonJoinOverlapCells` weiter. Leer, wenn das Ende
    /// schon darin liegt; nil, wenn binnen `ribbonJoinSearchCells` kein Band
    /// kommt (dann läuft das Band spitz aus).
    private func bandJoinPath(fromX: Double, fromZ: Double, terrain: Terrain) -> [(x: Double, z: Double)]? {
        // Bis ins sichtbare Wasser des Hauptlaufs (s. Verdeckung in `emitRibbon`).
        RiverRibbonRenderer.joinPath(fromX: fromX, fromZ: fromZ,
                                     coverage: bandVisibleCoverage, terrain: terrain)
    }

    /// s. `bandJoinPath`; statisch, damit der Wächter es mit einer
    /// vorgegebenen Deckung prüft.
    static func joinPath(fromX: Double, fromZ: Double, coverage cover: [Double],
                         terrain: Terrain) -> [(x: Double, z: Double)]? {
        let n = terrain.cfg.n, cnt = n * n
        guard fromX.isFinite, fromZ.isFinite, cover.count == cnt,
              terrain.receiver.count == cnt, terrain.h.count == cnt else { return nil }
        var k = nearestCell(fromX, fromZ, n: n)
        if cover[k] >= WaterRender.ribbonJoinCoverage { return [] }
        var path: [(x: Double, z: Double)] = []
        for _ in 0..<WaterRender.ribbonJoinSearchCells {
            let r = Int(terrain.receiver[k])
            guard r >= 0, r < cnt, terrain.h[r] > terrain.cfg.sea else { return nil }
            k = r
            path.append((Double(k % n), Double(k / n)))
            if cover[k] >= WaterRender.ribbonJoinCoverage {
                // Noch `ribbonJoinOverlapCells` Zellen ins Wasser hinein: Endete der
                // Zubringer an der Wasserlinie des Hauptlaufs, liefe die Blende auf einer
                // Zelle ab, also stumpf.
                for _ in 0..<WaterRender.ribbonJoinOverlapCells {
                    let r2 = Int(terrain.receiver[k])
                    guard r2 >= 0, r2 < cnt, terrain.h[r2] > terrain.cfg.sea else { break }
                    k = r2
                    path.append((Double(k % n), Double(k / n)))
                }
                return smoothedChain(path, fromX: fromX, fromZ: fromZ)
            }
        }
        return nil
    }

    /// Trägt ein Band aus `samples` in die Deckung ein: Verdeckung durch
    /// frühere Bänder, gemalte Breite, dann der Stempel je Segment.
    private func emitRibbon(_ samples: [RibbonSample], _ terrain: Terrain,
                            kind: RiverBands.Strip.Kind) {
        guard samples.count >= 2 else { return }
        let n = terrain.cfg.n
        let cs = terrain.cfg.cellSize
        // Keine Bänder übereinander: Wo ein FRÜHER gebautes Band schon deckt, blendet dieses
        // aus, sonst addierten sich zwei halbtransparente zu dunklen Blöcken.
        var samples = samples
        var occludedMature: [Int] = []
        for a in samples.indices {
            // Verdeckt wird vom SICHTBAREN Wasser früherer Bänder; über deren Böschung
            // (Deckung ohne Wasser) nur halb (`ribbonBankOcclusion`). So läuft ein Zubringer
            // blasser bis ans Wasser, statt vor dem Hauptlauf stumpf zu enden.
            let occ = max(bilinearGrid(bandVisibleCoverage, samples[a].x, samples[a].z, n: n),
                          WaterRender.ribbonBankOcclusion * bilinearGrid(bands.bandCoverage, samples[a].x, samples[a].z, n: n))
            let before = samples[a].alpha
            samples[a].alpha *= 1 - smoothstep(WaterRender.ribbonOcclusionLo,
                                               WaterRender.ribbonOcclusionHi, occ)
            if samples[a].growth >= 1, before > WaterRender.ribbonMinimumAlpha,
               samples[a].alpha <= WaterRender.ribbonMinimumAlpha {
                occludedMature.append(a)
            }
        }
        // Ausgewachsen, aber verdeckt: Auch hier war schon Fluss (`matureCoverage`). Sonst
        // zählte ein Knoten, den die Kopplung dort einsetzt, als neu und zöge über die
        // Längs-Glättung die sichtbaren Nachbarn mit herunter.
        if !occludedMature.isEmpty {
            matureCoverage.withUnsafeMutableBufferPointer { mb in
                let pm = mb.baseAddress!
                for a in occludedMature {
                    let r = max(0, samples[a].halfWidth) + 0.5
                    let ci = samples[a].x, cj = samples[a].z
                    let i0 = max(0, Int((ci - r).rounded(.down))), i1 = min(n - 1, Int((ci + r).rounded(.up)))
                    let j0 = max(0, Int((cj - r).rounded(.down))), j1 = min(n - 1, Int((cj + r).rounded(.up)))
                    guard i0 <= i1, j0 <= j1 else { continue }
                    for j in j0...j1 {
                        for i in i0...i1 {
                            let dx = Double(i) - ci, dz = Double(j) - cj
                            if dx * dx + dz * dz <= r * r { pm[j * n + i] = 1 }
                        }
                    }
                }
            }
        }
        RiverRibbonRenderer.limitAlphaSteps(&samples)
        // Bogenlänge (Welt) für die Breiten-Begrenzung unten.
        var arc = [Double](repeating: 0, count: samples.count)
        for a in 1..<samples.count {
            let dx = (samples[a].x - samples[a - 1].x) * cs
            let dz = (samples[a].z - samples[a - 1].z) * cs
            arc[a] = arc[a - 1] + (dx * dx + dz * dz).squareRoot()
        }
        // Gemalte Halbbreite (Zellen): am Krümmungsradius gedeckelt, sonst faltet sich das
        // Band an engen Schlingen (`WaterRender.ribbonCurvatureWidthFactor`). Danach die
        // Änderung je Bogenlänge nach unten begrenzt (`ribbonMaxHalfWidthSlope`), sonst
        // wechselten gedeckelte und ungedeckelte Punkte ab und das Band zerfiele in versetzte
        // Blöcke.
        var halfWidthCells = [Double](repeating: 0, count: samples.count)
        for a in 0..<samples.count {
            let maxRadius = RiverRibbonRenderer.curvatureRadiusCells(
                                samples[max(0, a - 1)], samples[a],
                                samples[min(samples.count - 1, a + 1)])
                            * WaterRender.ribbonCurvatureWidthFactor
            halfWidthCells[a] = min(maxRadius, max(0, samples[a].halfWidth))
        }
        let widthSlope = WaterRender.ribbonMaxHalfWidthSlope
        for a in 1..<samples.count {
            let len = (arc[a] - arc[a - 1]) / cs
            halfWidthCells[a] = min(halfWidthCells[a], halfWidthCells[a - 1] + widthSlope * len)
        }
        for a in stride(from: samples.count - 2, through: 0, by: -1) {
            let len = (arc[a + 1] - arc[a]) / cs
            halfWidthCells[a] = min(halfWidthCells[a], halfWidthCells[a + 1] + widthSlope * len)
        }
        // Deckung je SEGMENT mit der Fläche und dem Alpha, die das Band wirklich malt, also
        // `halfWidthCells` nach dem Krümmungs-Deckel und NICHT `halfWidth`: Das Raster nähme
        // sonst Wasser zurück, das das Band nicht ersetzt.
        for a in 1..<samples.count {
            let p = samples[a - 1], s = samples[a]
            stampCoverage(fromX: p.x, fromZ: p.z,
                          fromHalfWidthCells: halfWidthCells[a - 1], fromAlpha: p.alpha,
                          toX: s.x, toZ: s.z,
                          toHalfWidthCells: halfWidthCells[a], toAlpha: s.alpha,
                          // Erstes/letztes Segment: dort endet das Band mit
                          // einer geraden Kante, nicht an einer Naht.
                          openStart: a == 1, openEnd: a == samples.count - 1,
                          mature: min(p.growth, s.growth) >= 1,
                          n: n)
        }
        bands.strips.append(.init(kind: kind, channel: stampOwner,
                                  points: samples.indices.map {
            .init(x: samples[$0].x, z: samples[$0].z, halfWidth: halfWidthCells[$0],
                  alpha: clamp01(samples[$0].alpha), rank: samples[$0].rank)
        }))
    }

    /// Krümmungsradius (Zellen) durch drei Stützpunkte — Menger-Krümmung.
    /// Kollineare oder zusammenfallende Punkte ergeben `.infinity` (Gerade),
    /// der Breiten-Deckel greift dort also nicht.
    private static func curvatureRadiusCells(_ a: RibbonSample, _ b: RibbonSample,
                                             _ c: RibbonSample) -> Double {
        let abx = b.x - a.x, abz = b.z - a.z
        let bcx = c.x - b.x, bcz = c.z - b.z
        let cax = a.x - c.x, caz = a.z - c.z
        let ab = (abx * abx + abz * abz).squareRoot()
        let bc = (bcx * bcx + bcz * bcz).squareRoot()
        let ca = (cax * cax + caz * caz).squareRoot()
        let cross = abs(abx * bcz - abz * bcx)      // = 2 · Dreiecksfläche
        guard cross > 1e-9 else { return .infinity }
        return ab * bc * ca / (2 * cross)
    }

    /// Trägt die Deckkraft eines Bandstücks zwischen zwei Stützpunkten in `bandCoverage` ein
    /// (Maximum je Zelle). Gestempelt wird der Streifen, nicht Kreise um die Punkte: Sie
    /// liegen bis zu ~1,5 Zellen auseinander, an schmalen Stücken bliebe die Kante dazwischen
    /// frei.
    ///
    /// Eine Zelle gilt als gedeckt, sobald ihr Mittelpunkt höchstens eine halbe Zelle neben
    /// der gemalten Fläche liegt (`+ 0.5`). An inneren Nähten deckt eine Kappe um den
    /// Stützpunkt auch den Knick; an den Band-ENDEN (`openStart`/`openEnd`) endet das Band
    /// mit gerader Kante, dort ist längs nur die halbe Zelle Überhang erlaubt, sonst meldete
    /// die Kappe Deckung, wo kein Band liegt.
    private func stampCoverage(fromX: Double, fromZ: Double,
                               fromHalfWidthCells: Double, fromAlpha: Double,
                               toX: Double, toZ: Double,
                               toHalfWidthCells: Double, toAlpha: Double,
                               openStart: Bool, openEnd: Bool,
                               mature: Bool, n: Int) {
        guard fromAlpha > 0 || toAlpha > 0 else { return }
        let hw0 = max(0, fromHalfWidthCells), hw1 = max(0, toHalfWidthCells)
        let reach = max(hw0, hw1) + 0.5
        let i0 = max(0, Int((min(fromX, toX) - reach).rounded(.down)))
        let i1 = min(n - 1, Int((max(fromX, toX) + reach).rounded(.up)))
        let j0 = max(0, Int((min(fromZ, toZ) - reach).rounded(.down)))
        let j1 = min(n - 1, Int((max(fromZ, toZ) + reach).rounded(.up)))
        guard i0 <= i1, j0 <= j1 else { return }
        let dx = toX - fromX, dz = toZ - fromZ
        let len2 = dx * dx + dz * dz
        // Zulässiger LÄNGS-Überhang an einem offenen Bandende, in Segment-Parametern. Ein
        // degeneriertes Segment hat keine Richtung, dort bleibt es beim Kreis um den Punkt.
        let overhang = len2 > 1e-12 ? 0.5 / len2.squareRoot() : 0
        // Roh-Zeiger je Segment: Ein Klassen-Property je Zelle kostete den Band-Bau gemessen
        // ~5 ms.
        let owner = stampOwner
        bands.bandCoverage.withUnsafeMutableBufferPointer { cb in
        owners.withUnsafeMutableBufferPointer { ob in
        matureCoverage.withUnsafeMutableBufferPointer { mb in
        bandVisibleCoverage.withUnsafeMutableBufferPointer { vb in
            guard let pc = cb.baseAddress, let po = ob.baseAddress else { return }
            let pm = mb.baseAddress
            let pv = vb.baseAddress
            for j in j0...j1 {
                for i in i0...i1 {
                    // Fußpunkt auf der Strecke (geklemmt: die Nähte sind Kappen).
                    let px = Double(i) - fromX, pz = Double(j) - fromZ
                    let tRaw = len2 > 1e-12 ? (px * dx + pz * dz) / len2 : 0
                    // Hinter einem offenen Bandende hört die gemalte Fläche auf.
                    if openStart && tRaw < -overhang { continue }
                    if openEnd && tRaw > 1 + overhang { continue }
                    let t = clamp01(tRaw)
                    let ex = px - dx * t, ez = pz - dz * t
                    let hwRaw = hw0 + (hw1 - hw0) * t
                    let hw = hwRaw + 0.5
                    let e2 = ex * ex + ez * ez
                    if e2 > hw * hw { continue }
                    let value = clamp01(fromAlpha + (toAlpha - fromAlpha) * t)
                    let k = j * n + i
                    if pc[k] < value { pc[k] = value; po[k] = owner }
                    if let pv, pv[k] < value {
                        let hv = max(hwRaw * WaterRender.ribbonVisibleWidth(value)
                                     * WaterRender.ribbonWaterlineReach, 0.5)
                        if e2 <= hv * hv { pv[k] = value }
                    }
                    // Ausgewachsen deckt jedes sichtbare Stück voll: auch ein
                    // schwach deckender Bach war schon Fluss.
                    if mature, value > 0 { pm![k] = 1 }
                }
            }
        }}}}
    }

    /// Delta-Fächer an einer Mündung: bis zu drei Arme über den Apron zwischen Uferlinie und
    /// `WaterRender.deltaFrontDepth`, das Flachwasser, das der See-Kanal nicht malt. Ein Arm
    /// endet an der Delta-FRONT oder am Rand des Wassers, zu kurze fallen weg. Die Arme
    /// laufen GERADE aus der Mündung heraus: Die Form des Fächers kommt aus dem
    /// Ablagerungskörper, nicht aus einer erfundenen Kurve.
    private func appendDeltaArms(_ terrain: Terrain,
                                 mouthX: Double, mouthZ: Double, dirX: Double, dirZ: Double,
                                 halfWidth: Double) {
        let n = terrain.cfg.n
        let h = terrain.h, wl = terrain.waterLevel
        let sea = terrain.cfg.sea
        let spread = WaterRender.deltaArmSpread
        let maxCells = WaterRender.deltaMaxArmCells
        for angle in [-spread, 0.0, spread] {
            let ca = cos(angle), sa = sin(angle)
            let ax = dirX * ca - dirZ * sa, az = dirX * sa + dirZ * ca
            var samples: [RibbonSample] = []
            var reachedFront = false
            var onSea = false
            for stepIndex in 0...maxCells {
                let t = Double(stepIndex)
                let x = mouthX + ax * t, z = mouthZ + az * t
                guard x.isFinite, z.isFinite, abs(x) < 1e9, abs(z) < 1e9 else { break }
                let ci = Int(x.rounded()), cj = Int(z.rounded())
                if ci < 0 || cj < 0 || ci >= n || cj >= n { break }
                let k = cj * n + ci
                guard let surface = openWaterSurface(k, h: h, wl: wl, sea: sea) else { break }
                if surface <= sea { onSea = true }
                if surface - h[k] >= WaterRender.deltaFrontDepth { reachedFront = true; break }
                let f = t / Double(maxCells)
                // Ein Delta-Arm ist BREITER als sein Lauf: Der Strom verliert an der Mündung
                // Tiefe, nicht Wasser. Das Mindestmaß hält den Fächer als Fläche lesbar.
                let armWidth = max(halfWidth, WaterRender.deltaArmMinHalfWidthCells)
                samples.append(RibbonSample(x: x, z: z,
                                            halfWidth: armWidth * (WaterRender.deltaArmWidthAtMouth
                                                - WaterRender.deltaArmWidthTaper * f),
                                            alpha: WaterRender.deltaArmOpacity * (1 - f * f),
                                            surface: surface))
            }
            if samples.count < WaterRender.deltaMinArmCells { continue }
            // Der Fächer muss an SICHTBARES Wasser anschließen, an die Delta-Front oder ans
            // Meer. Ein Apron, der trocken ausläuft, ist eine überschwemmte Ebene, dort malt
            // auch das Raster nichts.
            if !reachedFront && !onSea { continue }
            // Weich in die Wasserfläche auslaufen (letzte 2 Zellen).
            RiverRibbonRenderer.taperTail(&samples, cells: WaterRender.ribbonTailTaperCells)
            emitRibbon(samples, terrain, kind: .delta)
        }
    }

    /// Altarm-Bänder: abgeschnürte Schleifen als Stillwasser. Filter, Trimmung und
    /// Alters-Fade teilt das Wasserfeld, beide müssen dieselben Schleifen meinen. Verlandung
    /// braucht keinen eigenen Mechanismus: Ein Stützpunkt ohne Wassersäule hat Deckkraft 0.
    private func appendOxbowRibbons(_ terrain: Terrain) {
        let n = terrain.cfg.n
        let h = terrain.h, wl = terrain.waterLevel
        let sea = terrain.cfg.sea
        for index in terrain.meander.oxbows.indices {
            let oxbow = terrain.meander.oxbows[index]
            guard let nodeRange = oxbowNodeRange(count: oxbow.count) else { continue }
            let first = nodeRange.lowerBound, last = nodeRange.upperBound
            let age = index < terrain.meander.oxbowAge.count
                ? terrain.meander.oxbowAge[index] : 0
            let fade = clamp01(1 - age / WaterRender.oxbowVisibleYears)
            if fade <= 0 { continue }
            var samples: [RibbonSample] = []
            samples.reserveCapacity(nodeRange.count)
            for nodeIndex in nodeRange {
                let node = oxbow[nodeIndex]
                guard node.x.isFinite, node.z.isFinite,
                      abs(node.x) < 1e9, abs(node.z) < 1e9 else { continue }
                let k = nearestCell(node.x, node.z, n: n)
                let edgeSteps = min(nodeIndex - first, last - nodeIndex)
                let endFade = clamp01(Double(edgeSteps + 1) / WaterRender.oxbowEndFadeSteps)
                var alpha = 0.0
                // Ohne offenes Seewasser in der EIGENEN Zelle liegt der Stützpunkt auf dem
                // Gelände: `waterLevel` ist auf trockenem Boden nur der nachlaufende
                // Darstellungsspiegel (s. `applyWaterHandover`).
                var surface: Double? = nil
                if let s = openWaterSurface(k, h: h, wl: wl, sea: sea), s > sea {
                    surface = s
                    // Übergabe wie beim Fluss-Band, sonst lägen dunkle Altarm-Haken über der
                    // Seefläche.
                    alpha = WaterRender.oxbowMaximumOpacity * fade * endFade
                        * RiverRibbonRenderer.lakeHandoverFade(pond: s - h[k])
                }
                samples.append(RibbonSample(x: node.x, z: node.z,
                                            halfWidth: WaterRender.oxbowHalfWidthCells,
                                            alpha: alpha, surface: surface))
            }
            if !samples.contains(where: { $0.alpha > WaterRender.ribbonMinimumAlpha }) { continue }
            emitRibbon(samples, terrain, kind: .oxbow)
        }
    }
}
